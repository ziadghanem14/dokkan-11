//! Phase 4 import & migration. Rows arrive parsed from CSV by the
//! client; each row succeeds, is skipped as a duplicate, or fails with
//! a row-level message — one bad row never blocks the rest, and
//! re-running an import is safe. Opening stock and opening party
//! balances post real journal entries against OpeningBalanceEquity.

use crate::models::{NewItem, NewItemUnit, NewParty};
use crate::posting::{
    audit, check_period_lock, insert_journal, next_document_number, JournalInsert,
};
use crate::{Db, DbError, DbResult};
use chrono::NaiveDate;
use dokkan_core::accounting::{Account, JournalEntry, JournalLine};
use dokkan_core::stock::{ItemId, NegativeStockPolicy, StockLedger, StockMovement, StockPosition};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Default)]
pub struct ImportResult {
    pub created: usize,
    pub skipped: usize,
    pub errors: Vec<RowError>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RowError {
    /// 1-based data row number (header excluded).
    pub row: usize,
    pub message: String,
}

impl Db {
    /// Claim an opening-import batch by content hash. Re-running the
    /// same file (dropped connection, double click) is refused instead
    /// of doubling opening stock/balances.
    async fn claim_import_batch(
        &self,
        company_id: Uuid,
        kind: &str,
        rows_debug: &str,
    ) -> DbResult<()> {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        rows_debug.hash(&mut hasher);
        let content_hash = format!("{:016x}", hasher.finish());
        let claimed: Option<Uuid> = sqlx::query_scalar(
            "INSERT INTO import_batches (id, company_id, kind, content_hash)
             VALUES ($1,$2,$3,$4)
             ON CONFLICT (company_id, kind, content_hash) DO NOTHING
             RETURNING id",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(kind)
        .bind(&content_hash)
        .fetch_optional(&self.pool)
        .await?;
        if claimed.is_none() {
            return Err(DbError::Validation(
                "هذا الملف استُورد من قبل، ولن نكرر استيراده حتى لا تتضاعف الأرصدة. إن كان ملفًا جديدًا عدّل أي قيمة فيه ثم أعد الاستيراد".into(),
            ));
        }
        Ok(())
    }
}

impl ImportResult {
    fn fail(&mut self, row: usize, error: impl std::fmt::Display) {
        self.errors.push(RowError {
            row,
            message: error.to_string(),
        });
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportItemRow {
    pub sku: String,
    pub name: String,
    pub base_unit: String,
    pub selling_price: Option<Decimal>,
    pub barcode: Option<String>,
    pub tax_rate_percent: Option<Decimal>,
    pub price_includes_tax: Option<bool>,
    pub big_unit: Option<String>,
    pub big_factor: Option<Decimal>,
    pub big_price: Option<Decimal>,
    pub big_barcode: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportPartyRow {
    pub kind: String,
    pub name: String,
    pub phone: Option<String>,
    pub tax_id: Option<String>,
    pub credit_limit: Option<Decimal>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OpeningStockRow {
    pub sku: String,
    pub quantity: Decimal,
    pub unit_cost: Decimal,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OpeningBalanceRow {
    pub party_name: String,
    pub kind: String,
    pub amount: Decimal,
    pub due_date: Option<NaiveDate>,
}

fn clean(value: &Option<String>) -> Option<String> {
    value
        .as_ref()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

impl Db {
    pub async fn import_items(
        &self,
        company_id: Uuid,
        rows: Vec<ImportItemRow>,
    ) -> DbResult<ImportResult> {
        let existing: HashSet<String> =
            sqlx::query_scalar("SELECT lower(sku) FROM items WHERE company_id = $1")
                .bind(company_id)
                .fetch_all(&self.pool)
                .await?
                .into_iter()
                .collect();
        let mut seen = existing;
        let mut result = ImportResult::default();
        for (index, row) in rows.into_iter().enumerate() {
            let row_no = index + 1;
            let sku = row.sku.trim().to_string();
            if sku.is_empty() || row.name.trim().is_empty() || row.base_unit.trim().is_empty() {
                result.fail(row_no, "الرمز والاسم والوحدة الأساسية مطلوبة");
                continue;
            }
            if !seen.insert(sku.to_lowercase()) {
                result.skipped += 1;
                continue;
            }
            let mut units = vec![NewItemUnit {
                name: row.base_unit.trim().to_string(),
                factor_to_base: Decimal::ONE,
                barcode: clean(&row.barcode),
                selling_price: row.selling_price,
                is_base: true,
            }];
            if let (Some(big_unit), Some(big_factor)) = (clean(&row.big_unit), row.big_factor) {
                units.push(NewItemUnit {
                    name: big_unit,
                    factor_to_base: big_factor,
                    barcode: clean(&row.big_barcode),
                    selling_price: row.big_price,
                    is_base: false,
                });
            }
            let new = NewItem {
                sku,
                name: row.name.trim().to_string(),
                base_unit_name: Some(row.base_unit.trim().to_string()),
                tax_rate_percent: row.tax_rate_percent,
                price_includes_tax: row.price_includes_tax,
                track_stock: Some(true),
                min_stock: None,
                category: String::new(),
                units,
            };
            match self.create_item(company_id, &new).await {
                Ok(_) => result.created += 1,
                Err(error) => result.fail(row_no, error),
            }
        }
        Ok(result)
    }

    pub async fn import_parties(
        &self,
        company_id: Uuid,
        rows: Vec<ImportPartyRow>,
    ) -> DbResult<ImportResult> {
        let existing: Vec<(String, String)> =
            sqlx::query_as("SELECT kind, lower(name) FROM parties WHERE company_id = $1")
                .bind(company_id)
                .fetch_all(&self.pool)
                .await?;
        let mut seen: HashSet<(String, String)> = existing.into_iter().collect();
        let mut result = ImportResult::default();
        for (index, row) in rows.into_iter().enumerate() {
            let row_no = index + 1;
            let kind = row.kind.trim().to_lowercase();
            let name = row.name.trim().to_string();
            if !matches!(kind.as_str(), "customer" | "supplier") || name.is_empty() {
                result.fail(row_no, "يجب أن يكون النوع customer أو supplier والاسم مطلوب");
                continue;
            }
            if !seen.insert((kind.clone(), name.to_lowercase())) {
                result.skipped += 1;
                continue;
            }
            let new = NewParty {
                kind,
                name,
                phone: clean(&row.phone),
                tax_id: clean(&row.tax_id),
                credit_limit: row.credit_limit,
                credit_policy: None,
            };
            match self.create_party(company_id, &new).await {
                Ok(_) => result.created += 1,
                Err(error) => result.fail(row_no, error),
            }
        }
        Ok(result)
    }

    /// Opening stock: movement + position merge at moving average +
    /// Dr Inventory / Cr OpeningBalanceEquity, one transaction per row.
    pub async fn import_opening_stock(
        &self,
        company_id: Uuid,
        warehouse_id: Uuid,
        business_date: NaiveDate,
        created_by: Option<Uuid>,
        rows: Vec<OpeningStockRow>,
    ) -> DbResult<ImportResult> {
        self.claim_import_batch(company_id, "opening_stock", &format!("{rows:?}"))
            .await?;
        let mut result = ImportResult::default();
        for (index, row) in rows.into_iter().enumerate() {
            let row_no = index + 1;
            match self
                .opening_stock_row(company_id, warehouse_id, business_date, created_by, &row)
                .await
            {
                Ok(()) => result.created += 1,
                Err(error) => result.fail(row_no, error),
            }
        }
        Ok(result)
    }

    async fn opening_stock_row(
        &self,
        company_id: Uuid,
        warehouse_id: Uuid,
        business_date: NaiveDate,
        created_by: Option<Uuid>,
        row: &OpeningStockRow,
    ) -> DbResult<()> {
        if row.quantity <= Decimal::ZERO || row.unit_cost < Decimal::ZERO {
            return Err(DbError::Validation(
                "يجب أن تكون الكمية أكبر من صفر والتكلفة صفرًا أو أكثر".into(),
            ));
        }
        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, business_date).await?;
        let item: Option<(Uuid, bool)> = sqlx::query_as(
            "SELECT id, track_stock FROM items WHERE company_id = $1 AND lower(sku) = lower($2)",
        )
        .bind(company_id)
        .bind(row.sku.trim())
        .fetch_optional(&mut *tx)
        .await?;
        let (item_id, track_stock) = item.ok_or_else(|| {
            DbError::Validation(format!(
                "صنف بالرمز {} غير موجود، استورد الأصناف أولًا",
                row.sku
            ))
        })?;
        if !track_stock {
            return Err(DbError::Validation("هذا الصنف دون تتبع مخزون".into()));
        }
        sqlx::query(
            "INSERT INTO stock_positions (company_id, warehouse_id, item_id)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(company_id)
        .bind(warehouse_id)
        .bind(item_id)
        .execute(&mut *tx)
        .await?;
        let (quantity, average_cost): (Decimal, Decimal) = sqlx::query_as(
            "SELECT quantity, average_cost FROM stock_positions
              WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3 FOR UPDATE",
        )
        .bind(company_id)
        .bind(warehouse_id)
        .bind(item_id)
        .fetch_one(&mut *tx)
        .await?;

        let mut ledger = StockLedger::seeded(
            NegativeStockPolicy::Reject,
            [(
                ItemId(item_id.as_u128()),
                StockPosition {
                    quantity,
                    average_cost,
                },
            )],
        );
        ledger.apply(StockMovement::inbound(
            ItemId(item_id.as_u128()),
            row.quantity,
            row.unit_cost,
        ))?;
        let position = ledger.position(ItemId(item_id.as_u128()));
        sqlx::query(
            "UPDATE stock_positions SET quantity = $4, average_cost = $5, updated_at = now()
              WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3",
        )
        .bind(company_id)
        .bind(warehouse_id)
        .bind(item_id)
        .bind(position.quantity)
        .bind(position.average_cost)
        .execute(&mut *tx)
        .await?;

        let document_id = Uuid::now_v7();
        let total_cost = (row.quantity * row.unit_cost).round_dp(2);
        sqlx::query(
            "INSERT INTO stock_movements (id, company_id, warehouse_id, item_id, kind, quantity,
                unit_cost, total_cost, document_type, document_id, business_date, created_by)
             VALUES ($1,$2,$3,$4,'inbound',$5,$6,$7,'opening_stock',$8,$9,$10)",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(warehouse_id)
        .bind(item_id)
        .bind(row.quantity)
        .bind(row.unit_cost)
        .bind(total_cost)
        .bind(document_id)
        .bind(business_date)
        .bind(created_by)
        .execute(&mut *tx)
        .await?;

        if total_cost > Decimal::ZERO {
            let entry = JournalEntry::new(vec![
                JournalLine::debit(Account::Inventory, total_cost),
                JournalLine::credit(Account::OpeningBalanceEquity, total_cost),
            ])?;
            insert_journal(
                &mut tx,
                JournalInsert {
                    company_id,
                    business_date,
                    memo: &format!("مخزون افتتاحي {}", row.sku.trim()),
                    document_type: "opening_stock",
                    document_id,
                    created_by,
                    entry: &entry,
                    party_id: None,
                },
            )
            .await?;
        }
        audit(
            &mut tx,
            company_id,
            created_by,
            "import.opening_stock",
            "item",
            item_id,
            serde_json::json!({ "sku": row.sku, "quantity": row.quantity.to_string() }),
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Opening party balances as open `opening_balance` documents:
    /// allocatable in vouchers, aged, in statements, but never counted
    /// as new sales/purchases or VAT.
    pub async fn import_opening_balances(
        &self,
        company_id: Uuid,
        branch_id: Uuid,
        warehouse_id: Uuid,
        business_date: NaiveDate,
        created_by: Option<Uuid>,
        rows: Vec<OpeningBalanceRow>,
    ) -> DbResult<ImportResult> {
        self.claim_import_batch(company_id, "opening_balances", &format!("{rows:?}"))
            .await?;
        let mut result = ImportResult::default();
        for (index, row) in rows.into_iter().enumerate() {
            let row_no = index + 1;
            match self
                .opening_balance_row(
                    company_id,
                    branch_id,
                    warehouse_id,
                    business_date,
                    created_by,
                    &row,
                )
                .await
            {
                Ok(()) => result.created += 1,
                Err(error) => result.fail(row_no, error),
            }
        }
        Ok(result)
    }

    async fn opening_balance_row(
        &self,
        company_id: Uuid,
        branch_id: Uuid,
        warehouse_id: Uuid,
        business_date: NaiveDate,
        created_by: Option<Uuid>,
        row: &OpeningBalanceRow,
    ) -> DbResult<()> {
        let kind = row.kind.trim().to_lowercase();
        if !matches!(kind.as_str(), "customer" | "supplier") {
            return Err(DbError::Validation("يجب أن يكون النوع customer أو supplier".into()));
        }
        if row.amount <= Decimal::ZERO {
            return Err(DbError::Validation("يجب أن يكون المبلغ أكبر من صفر".into()));
        }
        let amount = row.amount.round_dp(2);
        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, business_date).await?;
        let party_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM parties
              WHERE company_id = $1 AND kind = $2 AND lower(name) = lower($3)",
        )
        .bind(company_id)
        .bind(&kind)
        .bind(row.party_name.trim())
        .fetch_optional(&mut *tx)
        .await?;
        let party_id = party_id.ok_or_else(|| {
            DbError::Validation(format!(
                "{} بالاسم {} غير موجود، استورد العملاء والموردين أولًا",
                if kind == "customer" {
                    "عميل"
                } else {
                    "مورد"
                },
                row.party_name
            ))
        })?;

        let (sequence, document_number) = next_document_number(
            &mut tx,
            company_id,
            branch_id,
            "import",
            "opening_balance",
            "OPEN",
        )
        .await?;
        let invoice_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO invoices (id, company_id, branch_id, warehouse_id, party_id,
                invoice_type, device_id, sequence, document_number, business_date, due_date,
                settlement, gross, net, total, remaining_amount, created_by)
             VALUES ($1,$2,$3,$4,$5,'opening_balance','import',$6,$7,$8,$9,'credit',
                     $10,$10,$10,$10,$11)",
        )
        .bind(invoice_id)
        .bind(company_id)
        .bind(branch_id)
        .bind(warehouse_id)
        .bind(party_id)
        .bind(sequence)
        .bind(&document_number)
        .bind(business_date)
        .bind(row.due_date)
        .bind(amount)
        .bind(created_by)
        .execute(&mut *tx)
        .await?;

        let entry = if kind == "customer" {
            JournalEntry::new(vec![
                JournalLine::debit(Account::Receivables, amount),
                JournalLine::credit(Account::OpeningBalanceEquity, amount),
            ])?
        } else {
            JournalEntry::new(vec![
                JournalLine::debit(Account::OpeningBalanceEquity, amount),
                JournalLine::credit(Account::Payables, amount),
            ])?
        };
        insert_journal(
            &mut tx,
            JournalInsert {
                company_id,
                business_date,
                memo: &format!("رصيد افتتاحي {document_number}"),
                document_type: "opening_balance",
                document_id: invoice_id,
                created_by,
                entry: &entry,
                party_id: Some(party_id),
            },
        )
        .await?;
        audit(
            &mut tx,
            company_id,
            created_by,
            "import.opening_balance",
            "invoice",
            invoice_id,
            serde_json::json!({ "party": row.party_name, "amount": amount.to_string() }),
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
