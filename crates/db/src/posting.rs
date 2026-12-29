//! Atomic invoice posting: document + lines + stock movements/positions +
//! journal entry + document number, all in one PostgreSQL transaction.
//! Every calculation (invoice totals, moving average, COGS, journal shape)
//! comes from dokkan-core; this module only loads state and saves results.

use crate::models::{Invoice, InvoiceDetail, InvoiceLineRow, Item, ItemUnit, Party};
use crate::{Db, DbError, DbResult};
use chrono::NaiveDate;
use dokkan_core::accounting::{
    purchase_invoice_entry_money, sales_invoice_entry_money, sales_return_entry_money, MoneyAccount,
    Account, JournalEntry, Settlement,
};
use dokkan_core::invoice::{
    adjusted_line_totals, invoice_totals_adjusted, Discount, InvoiceAdjustments, InvoiceLine,
};
use dokkan_core::money::round_cost;
use dokkan_core::parties::{check_credit, CreditCheck, CreditPolicy};
use dokkan_core::stock::{ItemId, NegativeStockPolicy, StockLedger, StockMovement, StockPosition};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InvoiceKind {
    Sale,
    Purchase,
    SaleReturn,
    PurchaseReturn,
}

impl InvoiceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            InvoiceKind::Sale => "sale",
            InvoiceKind::Purchase => "purchase",
            InvoiceKind::SaleReturn => "sale_return",
            InvoiceKind::PurchaseReturn => "purchase_return",
        }
    }
    fn prefix(&self) -> &'static str {
        match self {
            InvoiceKind::Sale => "INV",
            InvoiceKind::Purchase => "PINV",
            InvoiceKind::SaleReturn => "SRET",
            InvoiceKind::PurchaseReturn => "PRET",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscountInput {
    #[serde(rename = "type")]
    pub kind: String,
    pub value: Decimal,
}

impl DiscountInput {
    pub fn none() -> Self {
        Self {
            kind: "none".into(),
            value: Decimal::ZERO,
        }
    }
    fn to_core(&self) -> DbResult<Discount> {
        match self.kind.as_str() {
            "none" => Ok(Discount::None),
            "percent" => Ok(Discount::Percent(self.value)),
            "amount" => Ok(Discount::Amount(self.value)),
            other => Err(DbError::Validation(format!(
                "يجب أن يكون نوع الخصم none أو percent أو amount، والقيمة {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostInvoiceLine {
    pub item_id: Option<Uuid>,
    pub description: Option<String>,
    pub unit_name: String,
    pub quantity_in_unit: Decimal,
    pub unit_price: Decimal,
    #[serde(default = "DiscountInput::none")]
    pub discount: DiscountInput,
    /// Overrides the item's tax rate when set.
    pub tax_rate_percent: Option<Decimal>,
    pub price_includes_tax: Option<bool>,
}

fn default_payment_method() -> String {
    "cash".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostInvoice {
    pub company_id: Uuid,
    pub branch_id: Uuid,
    pub warehouse_id: Uuid,
    pub party_id: Option<Uuid>,
    pub invoice_type: InvoiceKind,
    pub device_id: String,
    pub business_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    /// "cash" or "credit"
    pub settlement: String,
    /// "cash" | "wallet" | "bank" — where cash-settled money lands.
    /// Wallet/bank go to account 106, never the drawer.
    #[serde(default = "default_payment_method")]
    pub payment_method: String,
    #[serde(default = "DiscountInput::none")]
    pub invoice_discount: DiscountInput,
    #[serde(default)]
    pub table_tax_percent: Decimal,
    pub lines: Vec<PostInvoiceLine>,
    pub created_by: Option<Uuid>,
    /// Optional sales rep display name (مندوب) for rep analysis.
    #[serde(default)]
    pub sales_rep: Option<String>,
    /// Free-text note saved on the invoice and searchable in history.
    #[serde(default)]
    pub note: Option<String>,
    /// Set by the server from the user's below_cost permission; any
    /// client-sent value is overwritten there.
    #[serde(default)]
    pub allow_below_cost: bool,
    /// Set by the server from the user's price_override permission; any
    /// client-sent value is overwritten there. Without it, sale lines
    /// must use the system selling price and carry no discount.
    #[serde(default)]
    pub allow_price_override: bool,
    /// Company setting later; default false = reject overselling.
    #[serde(default)]
    pub allow_negative_stock: bool,
    /// Offline idempotency key: re-posting the same client_uuid returns
    /// the already-posted invoice instead of posting twice.
    #[serde(default)]
    pub client_uuid: Option<Uuid>,
    /// For returns: the sale/purchase invoice being reversed. Required
    /// unless the user holds price_override (owner/admin), and returned
    /// quantities are capped at the original minus prior returns.
    #[serde(default)]
    pub original_invoice_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PostedInvoice {
    pub invoice_id: Uuid,
    pub document_number: String,
    pub sequence: i64,
    pub gross: Decimal,
    pub discount: Decimal,
    pub invoice_discount: Decimal,
    pub net: Decimal,
    pub tax: Decimal,
    pub table_tax: Decimal,
    pub total: Decimal,
    pub cogs_total: Decimal,
    pub credit_warning: bool,
    /// True when this client_uuid was already posted (sync retry).
    pub duplicate: bool,
}

pub(crate) async fn check_period_lock(
    tx: &mut Transaction<'_, Postgres>,
    company_id: Uuid,
    business_date: NaiveDate,
) -> DbResult<()> {
    let locked: Option<NaiveDate> =
        sqlx::query_scalar("SELECT locked_through_date FROM period_locks WHERE company_id = $1")
            .bind(company_id)
            .fetch_optional(&mut **tx)
            .await?;
    if let Some(locked_through) = locked {
        if business_date <= locked_through {
            return Err(DbError::PeriodLocked {
                locked_through,
                business_date,
            });
        }
    }
    Ok(())
}

pub(crate) async fn next_document_number(
    tx: &mut Transaction<'_, Postgres>,
    company_id: Uuid,
    branch_id: Uuid,
    device_id: &str,
    document_type: &str,
    prefix: &str,
) -> DbResult<(i64, String)> {
    let sequence: i64 = sqlx::query_scalar(
        "INSERT INTO document_series (company_id, branch_id, device_id, document_type, last_sequence)
         VALUES ($1, $2, $3, $4, 1)
         ON CONFLICT (company_id, branch_id, device_id, document_type)
         DO UPDATE SET last_sequence = document_series.last_sequence + 1
         RETURNING last_sequence",
    )
    .bind(company_id)
    .bind(branch_id)
    .bind(device_id)
    .bind(document_type)
    .fetch_one(&mut **tx)
    .await?;
    // Branch/device in the display number are shortened UUIDs; the full
    // identity is in the row. Series uniqueness is what matters.
    let display = format!(
        "{}-{}-{}-{:06}",
        prefix,
        &branch_id.simple().to_string()[..8],
        device_id,
        sequence
    );
    Ok((sequence, display))
}

pub(crate) struct JournalInsert<'a> {
    pub company_id: Uuid,
    pub business_date: NaiveDate,
    pub memo: &'a str,
    pub document_type: &'a str,
    pub document_id: Uuid,
    pub created_by: Option<Uuid>,
    pub entry: &'a JournalEntry,
    pub party_id: Option<Uuid>,
}

pub(crate) async fn insert_journal(
    tx: &mut Transaction<'_, Postgres>,
    insert: JournalInsert<'_>,
) -> DbResult<Uuid> {
    let JournalInsert {
        company_id,
        business_date,
        memo,
        document_type,
        document_id,
        created_by,
        entry,
        party_id,
    } = insert;
    let entry_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO journal_entries (id, company_id, business_date, memo, document_type, document_id, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(entry_id)
    .bind(company_id)
    .bind(business_date)
    .bind(memo)
    .bind(document_type)
    .bind(document_id)
    .bind(created_by)
    .execute(&mut **tx)
    .await?;
    for line in entry.lines() {
        // Party subledger: receivables/payables lines carry the party so
        // statements and balances derive from the journal itself.
        let line_party = match line.account {
            Account::Receivables | Account::Payables => party_id,
            _ => None,
        };
        sqlx::query(
            "INSERT INTO journal_lines (id, company_id, entry_id, account_code, party_id, debit, credit)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(entry_id)
        .bind(line.account.code())
        .bind(line_party)
        .bind(line.debit)
        .bind(line.credit)
        .execute(&mut **tx)
        .await?;
    }
    Ok(entry_id)
}

pub(crate) async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    company_id: Uuid,
    user_id: Option<Uuid>,
    action: &str,
    entity_type: &str,
    entity_id: Uuid,
    details: serde_json::Value,
) -> DbResult<()> {
    sqlx::query(
        "INSERT INTO audit_log (id, company_id, user_id, action, entity_type, entity_id, details)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(company_id)
    .bind(user_id)
    .bind(action)
    .bind(entity_type)
    .bind(entity_id)
    .bind(details)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

struct PreparedLine {
    input: PostInvoiceLine,
    item: Option<Item>,
    system_price: Option<Decimal>,
    factor_to_base: Decimal,
    quantity_base: Decimal,
    core_line: InvoiceLine,
}

#[derive(Debug, Clone, Default)]
pub struct InvoiceFilter {
    pub party_id: Option<Uuid>,
    pub open_only: bool,
    pub invoice_type: Option<String>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub search: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct InvoiceListRow {
    #[serde(flatten)]
    pub invoice: Invoice,
    pub party_name: Option<String>,
}

impl Db {
    pub async fn invoice_by_client_uuid(
        &self,
        company_id: Uuid,
        client_uuid: Uuid,
    ) -> DbResult<Option<PostedInvoice>> {
        #[derive(sqlx::FromRow)]
        struct ExistingInvoice {
            id: Uuid,
            document_number: String,
            sequence: i64,
            gross: Decimal,
            discount: Decimal,
            invoice_discount: Decimal,
            net: Decimal,
            tax: Decimal,
            table_tax: Decimal,
            total: Decimal,
            cogs_total: Decimal,
        }
        let row: Option<ExistingInvoice> = sqlx::query_as(
            "SELECT id, document_number, sequence, gross, discount, invoice_discount,
                    net, tax, table_tax, total, cogs_total
               FROM invoices WHERE company_id = $1 AND client_uuid = $2",
        )
        .bind(company_id)
        .bind(client_uuid)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|existing| PostedInvoice {
            invoice_id: existing.id,
            document_number: existing.document_number,
            sequence: existing.sequence,
            gross: existing.gross,
            discount: existing.discount,
            invoice_discount: existing.invoice_discount,
            net: existing.net,
            tax: existing.tax,
            table_tax: existing.table_tax,
            total: existing.total,
            cogs_total: existing.cogs_total,
            credit_warning: false,
            duplicate: true,
        }))
    }

    pub async fn post_invoice(&self, input: &PostInvoice) -> DbResult<PostedInvoice> {
        // No future-dated documents: cash in the drawer today must
        // appear in today's sales. One day of timezone slack.
        let today = (chrono::Utc::now() + chrono::Duration::hours(2)).date_naive();
        if input.business_date > today + chrono::Duration::days(1) {
            return Err(DbError::Validation(
                "لا يجوز تسجيل مستند بتاريخ مستقبلي".into(),
            ));
        }
        for line in &input.lines {
            if line.unit_price.scale() > 2 {
                return Err(DbError::Validation(
                    "يجب ألا يزيد سعر الوحدة على منزلتين عشريتين".into(),
                ));
            }
        }
        if let Some(client_uuid) = input.client_uuid {
            if let Some(existing) = self
                .invoice_by_client_uuid(input.company_id, client_uuid)
                .await?
            {
                return Ok(existing);
            }
        }
        if input.lines.is_empty() {
            return Err(DbError::Validation("أضف صنفًا واحدًا على الأقل إلى الفاتورة".into()));
        }
        let settlement = match input.settlement.as_str() {
            "cash" => Settlement::Cash,
            "credit" => Settlement::Credit,
            other => {
                return Err(DbError::Validation(format!(
                    "يجب أن يكون السداد نقديًا أو آجلًا، والقيمة {other}"
                )))
            }
        };
        if settlement == Settlement::Credit && input.party_id.is_none() {
            return Err(DbError::Validation("اختر العميل أو المورد للفاتورة الآجلة".into()));
        }

        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, input.company_id, input.business_date).await?;

        // Party validation: sale -> customer, purchase -> supplier.
        let party: Option<Party> = match input.party_id {
            Some(party_id) => {
                let party = sqlx::query_as::<_, Party>(
                    "SELECT * FROM parties WHERE company_id = $1 AND id = $2 FOR UPDATE",
                )
                .bind(input.company_id)
                .bind(party_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(DbError::NotFound("الطرف"))?;
                let expected = match input.invoice_type {
                    InvoiceKind::Sale | InvoiceKind::SaleReturn => "customer",
                    InvoiceKind::Purchase | InvoiceKind::PurchaseReturn => "supplier",
                };
                if party.kind != expected {
                    return Err(DbError::Validation(
                        "طرف الفاتورة لا يناسب نوعها: البيع لعميل والشراء لمورد".into(),
                    ));
                }
                Some(party)
            }
            None => None,
        };

        // Prepare lines: resolve item, unit factor, tax settings.
        let mut prepared: Vec<PreparedLine> = Vec::with_capacity(input.lines.len());
        for line in &input.lines {
            let (item, factor_to_base, description, system_price) = match line.item_id {
                Some(item_id) => {
                    let item = sqlx::query_as::<_, Item>(
                        "SELECT * FROM items WHERE company_id = $1 AND id = $2",
                    )
                    .bind(input.company_id)
                    .bind(item_id)
                    .fetch_optional(&mut *tx)
                    .await?
                    .ok_or(DbError::NotFound("الصنف"))?;
                    if !item.is_active
                        && matches!(
                            input.invoice_type,
                            InvoiceKind::Sale | InvoiceKind::Purchase
                        )
                    {
                        return Err(DbError::Validation(format!(
                            "الصنف {} معطّل",
                            item.sku
                        )));
                    }
                    let unit = sqlx::query_as::<_, ItemUnit>(
                        "SELECT * FROM item_units
                          WHERE company_id = $1 AND item_id = $2 AND name = $3",
                    )
                    .bind(input.company_id)
                    .bind(item_id)
                    .bind(&line.unit_name)
                    .fetch_optional(&mut *tx)
                    .await?
                    .ok_or_else(|| {
                        DbError::Validation(format!(
                            "ليس للصنف {} وحدة باسم {}",
                            item.sku, line.unit_name
                        ))
                    })?;
                    let description = line
                        .description
                        .clone()
                        .unwrap_or_else(|| item.name.clone());
                    // System price mirrors the UI: the unit's own price,
                    // else base-unit price times the unit factor.
                    let system_price = match unit.selling_price {
                        Some(price) => Some(price),
                        None => {
                            let base_price: Option<Option<Decimal>> = sqlx::query_scalar(
                                "SELECT selling_price FROM item_units
                                  WHERE company_id = $1 AND item_id = $2 AND is_base",
                            )
                            .bind(input.company_id)
                            .bind(item_id)
                            .fetch_optional(&mut *tx)
                            .await?;
                            base_price
                                .flatten()
                                .map(|price| price * unit.factor_to_base)
                        }
                    };
                    (Some(item), unit.factor_to_base, description, system_price)
                }
                None => (
                    None,
                    Decimal::ONE,
                    line.description.clone().unwrap_or_default(),
                    None,
                ),
            };
            let tax_rate_percent = line
                .tax_rate_percent
                .or_else(|| item.as_ref().map(|i| i.tax_rate_percent))
                .unwrap_or_else(|| Decimal::from(14));
            let price_includes_tax = line
                .price_includes_tax
                .or_else(|| item.as_ref().map(|i| i.price_includes_tax))
                .unwrap_or(false);
            let core_line = InvoiceLine {
                item_id: line.item_id.map(|id| ItemId(id.as_u128())),
                description,
                quantity: line.quantity_in_unit,
                unit_price: line.unit_price,
                discount: line.discount.to_core()?,
                tax_rate_percent,
                price_includes_tax,
            };
            prepared.push(PreparedLine {
                quantity_base: line.quantity_in_unit * factor_to_base,
                factor_to_base,
                item,
                system_price,
                core_line,
                input: line.clone(),
            });
        }

        let core_lines: Vec<InvoiceLine> = prepared.iter().map(|p| p.core_line.clone()).collect();
        let adjustments = InvoiceAdjustments {
            invoice_discount: input.invoice_discount.to_core()?,
            table_tax_percent: input.table_tax_percent,
        };
        let totals = invoice_totals_adjusted(&core_lines, &adjustments)?;
        let (adjusted_lines, _) = adjusted_line_totals(&core_lines, &adjustments)?;
        // Owner/admin may give goods away: a zero-total sale is
        // allowed for price_override holders, never for cashiers.
        if totals.total < Decimal::ZERO
            || (totals.total == Decimal::ZERO
                && !(input.invoice_type == InvoiceKind::Sale && input.allow_price_override))
        {
            return Err(DbError::Validation(
                "الإجمالي صفر: أدخل سعر الوحدة قبل التسجيل".into(),
            ));
        }

        // Returns must reverse a real invoice: without an original,
        // only price_override holders (owner/admin) may post one, so a
        // cashier cannot invent a cash refund. With an original, the
        // returned quantity per item is capped at what that invoice
        // sold/bought minus prior linked returns.
        if matches!(
            input.invoice_type,
            InvoiceKind::SaleReturn | InvoiceKind::PurchaseReturn
        ) {
            match input.original_invoice_id {
                None if !input.allow_price_override => {
                    return Err(DbError::Validation(
                        "المرتجع يجب أن يكون من فاتورة أصلية: افتح الفاتورة من سجل المبيعات واضغط زر «مرتجع»، أو تواصل مع المالك".into(),
                    ));
                }
                Some(original_id) => {
                    let expected = match input.invoice_type {
                        InvoiceKind::SaleReturn => "sale",
                        _ => "purchase",
                    };
                    let original: Option<(String, String, Option<Uuid>)> = sqlx::query_as(
                        "SELECT invoice_type, status, party_id FROM invoices
                          WHERE company_id = $1 AND id = $2",
                    )
                    .bind(input.company_id)
                    .bind(original_id)
                    .fetch_optional(&mut *tx)
                    .await?;
                    let (original_type, original_status, original_party) =
                        original.ok_or(DbError::NotFound("الفاتورة الأصلية"))?;
                    if original_type != expected || original_status == "void" {
                        return Err(DbError::Validation(
                            "الفاتورة الأصلية لا تصلح لهذا المرتجع".into(),
                        ));
                    }
                    if original_party.is_some() && input.party_id != original_party {
                        return Err(DbError::Validation(
                            "طرف المرتجع يجب أن يكون طرف الفاتورة الأصلية نفسه".into(),
                        ));
                    }
                    for line in &prepared {
                        let Some(item) = &line.item else {
                            return Err(DbError::Validation(
                                "كل سطر في هذا المرتجع يجب أن يكون صنفًا مسجلًا، ولا يجوز فيه سطر حر".into(),
                            ));
                        };
                        let sold: Decimal = sqlx::query_scalar(
                            "SELECT COALESCE(SUM(quantity_base),0) FROM invoice_lines
                              WHERE company_id = $1 AND invoice_id = $2 AND item_id = $3",
                        )
                        .bind(input.company_id)
                        .bind(original_id)
                        .bind(item.id)
                        .fetch_one(&mut *tx)
                        .await?;
                        let already: Decimal = sqlx::query_scalar(
                            "SELECT COALESCE(SUM(il.quantity_base),0)
                               FROM invoice_lines il
                               JOIN invoices i
                                 ON i.company_id = il.company_id AND i.id = il.invoice_id
                              WHERE il.company_id = $1 AND i.original_invoice_id = $2
                                AND i.status <> 'void' AND il.item_id = $3",
                        )
                        .bind(input.company_id)
                        .bind(original_id)
                        .bind(item.id)
                        .fetch_one(&mut *tx)
                        .await?;
                        if line.quantity_base > sold - already {
                            return Err(DbError::Validation(format!(
                                "كمية مرتجع {} أكبر من المتبقي من الفاتورة الأصلية ({})",
                                item.name,
                                (sold - already).normalize()
                            )));
                        }
                    }
                }
                None => {}
            }
        }

        // Price guard: without price_override (the cashier case) a sale
        // or sale return must use the system selling price exactly and
        // carry no line or invoice discount. Purchases are exempt: the
        // entered price is the supplier cost, not a selling price.
        if matches!(
            input.invoice_type,
            InvoiceKind::Sale | InvoiceKind::SaleReturn
        ) && !input.allow_price_override
        {
            if input.invoice_discount.kind != "none" && input.invoice_discount.value > Decimal::ZERO
            {
                return Err(DbError::Validation(
                    "خصم الفاتورة يحتاج إلى صلاحية تغيير سعر البيع".into(),
                ));
            }
            for line in &prepared {
                // A free descriptive line has no system price to check,
                // so without override it would sell anything at any
                // price; only owner/admin may post one.
                let Some(item) = &line.item else {
                    return Err(DbError::Validation(
                        "السطر الحر دون صنف يحتاج إلى صلاحية تغيير سعر البيع".into(),
                    ));
                };
                if line.input.discount.kind != "none" && line.input.discount.value > Decimal::ZERO {
                    return Err(DbError::Validation(
                        "الخصم يحتاج إلى صلاحية تغيير سعر البيع".into(),
                    ));
                }
                match line.system_price {
                    None => {
                        return Err(DbError::Validation(format!(
                            "سعر بيع {} غير مسجل في النظام، تواصل مع المالك ليسجله أولًا",
                            item.name
                        )));
                    }
                    Some(system_price) if line.input.unit_price != system_price => {
                        return Err(DbError::Validation(format!(
                            "سعر {} في النظام {} ولا يجوز تغييره دون صلاحية تغيير سعر البيع",
                            item.name, system_price
                        )));
                    }
                    _ => {}
                }
            }
        }

        // Below-cost guard: selling under moving-average cost loses money
        // silently; only users with the below_cost permission may do it.
        if input.invoice_type == InvoiceKind::Sale && !input.allow_below_cost {
            for (line, adjusted) in prepared.iter().zip(adjusted_lines.iter()) {
                let Some(item) = &line.item else { continue };
                if !item.track_stock || line.quantity_base <= Decimal::ZERO {
                    continue;
                }
                let average_cost: Option<Decimal> = sqlx::query_scalar(
                    "SELECT average_cost FROM stock_positions
                      WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3",
                )
                .bind(input.company_id)
                .bind(input.warehouse_id)
                .bind(item.id)
                .fetch_optional(&mut *tx)
                .await?;
                let average_cost = average_cost.unwrap_or(Decimal::ZERO);
                if average_cost <= Decimal::ZERO {
                    continue;
                }
                let net_per_base = adjusted.net / line.quantity_base;
                if net_per_base < average_cost {
                    return Err(DbError::Validation(format!(
                        "سعر بيع {} ({}) أقل من تكلفته ({}). ارفع السعر أو تواصل مع المالك ليمنحك صلاحية البيع بأقل من التكلفة",
                        item.name,
                        net_per_base.round_dp(2),
                        average_cost.round_dp(2)
                    )));
                }
            }
        }

        // Credit limit check for credit sales, balance from the journal.
        let mut credit_warning = false;
        if input.invoice_type == InvoiceKind::Sale && settlement == Settlement::Credit {
            if let Some(party) = &party {
                let balance: Decimal = sqlx::query_scalar(
                    "SELECT COALESCE(SUM(debit - credit), 0) FROM journal_lines
                      WHERE company_id = $1 AND party_id = $2 AND account_code = '102'",
                )
                .bind(input.company_id)
                .bind(party.id)
                .fetch_one(&mut *tx)
                .await?;
                let policy = if party.credit_policy == "block" {
                    CreditPolicy::Block
                } else {
                    CreditPolicy::Warn
                };
                match check_credit(balance, party.credit_limit, totals.total, policy) {
                    CreditCheck::WithinLimit => {}
                    CreditCheck::ExceedsLimit {
                        limit,
                        balance_after,
                        ..
                    } => {
                        if policy == CreditPolicy::Block {
                            return Err(DbError::CreditLimitExceeded {
                                limit,
                                balance_after,
                            });
                        }
                        credit_warning = true;
                    }
                }
            }
        }

        // Stock: lock positions for tracked items in deterministic order,
        // seed the core ledger, apply movements through core logic.
        let tracked_item_ids: Vec<Uuid> = {
            let mut ids: Vec<Uuid> = prepared
                .iter()
                .filter(|p| p.item.as_ref().is_some_and(|i| i.track_stock))
                .filter_map(|p| p.input.item_id)
                .collect();
            ids.sort();
            ids.dedup();
            ids
        };
        for item_id in &tracked_item_ids {
            sqlx::query(
                "INSERT INTO stock_positions (company_id, warehouse_id, item_id)
                 VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            )
            .bind(input.company_id)
            .bind(input.warehouse_id)
            .bind(item_id)
            .execute(&mut *tx)
            .await?;
        }
        let mut seed: Vec<(ItemId, StockPosition)> = Vec::new();
        for item_id in &tracked_item_ids {
            let (quantity, average_cost): (Decimal, Decimal) = sqlx::query_as(
                "SELECT quantity, average_cost FROM stock_positions
                  WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3
                  FOR UPDATE",
            )
            .bind(input.company_id)
            .bind(input.warehouse_id)
            .bind(item_id)
            .fetch_one(&mut *tx)
            .await?;
            seed.push((
                ItemId(item_id.as_u128()),
                StockPosition {
                    quantity,
                    average_cost,
                },
            ));
        }
        let policy = if input.allow_negative_stock {
            NegativeStockPolicy::Allow
        } else {
            NegativeStockPolicy::Reject
        };
        let mut ledger = StockLedger::seeded(policy, seed);

        struct MovementRecord {
            item_id: Uuid,
            kind: &'static str,
            quantity: Decimal,
            unit_cost: Decimal,
            total_cost: Decimal,
        }
        let mut movements: Vec<MovementRecord> = Vec::new();
        let mut line_unit_costs: Vec<Option<Decimal>> = Vec::with_capacity(prepared.len());
        let mut cogs_total = Decimal::ZERO;

        for (index, line) in prepared.iter().enumerate() {
            let tracked = line.item.as_ref().is_some_and(|i| i.track_stock);
            if !tracked {
                line_unit_costs.push(None);
                continue;
            }
            let item_id = line.input.item_id.expect("tracked line has item");
            let core_item = ItemId(item_id.as_u128());
            match input.invoice_type {
                InvoiceKind::SaleReturn => {
                    // Goods come back at the original sale's applied
                    // cost when linked, else current average, else the
                    // last inbound cost, else 0.
                    let original_cost: Option<Decimal> = match input.original_invoice_id {
                        Some(original_id) => {
                            sqlx::query_scalar(
                                "SELECT unit_cost_applied FROM invoice_lines
                                  WHERE company_id = $1 AND invoice_id = $2
                                    AND item_id = $3 AND unit_cost_applied IS NOT NULL
                                  ORDER BY line_no LIMIT 1",
                            )
                            .bind(input.company_id)
                            .bind(original_id)
                            .bind(item_id)
                            .fetch_optional(&mut *tx)
                            .await?
                        }
                        None => None,
                    };
                    let position = ledger.position(core_item);
                    let unit_cost = if let Some(cost) = original_cost {
                        cost
                    } else if position.average_cost > Decimal::ZERO {
                        position.average_cost
                    } else {
                        let last: Option<Decimal> = sqlx::query_scalar(
                            "SELECT unit_cost FROM stock_movements
                              WHERE company_id = $1 AND item_id = $2 AND kind = 'inbound'
                              ORDER BY created_at DESC LIMIT 1",
                        )
                        .bind(input.company_id)
                        .bind(item_id)
                        .fetch_optional(&mut *tx)
                        .await?;
                        last.unwrap_or(Decimal::ZERO)
                    };
                    let outcome = ledger.apply(StockMovement::inbound(
                        core_item,
                        line.quantity_base,
                        unit_cost,
                    ))?;
                    cogs_total += outcome.total_cost;
                    line_unit_costs.push(Some(unit_cost));
                    movements.push(MovementRecord {
                        item_id,
                        kind: "inbound",
                        quantity: line.quantity_base,
                        unit_cost,
                        total_cost: outcome.total_cost,
                    });
                }
                InvoiceKind::PurchaseReturn => {
                    let outcome =
                        ledger.apply(StockMovement::outbound(core_item, line.quantity_base))?;
                    line_unit_costs.push(Some(outcome.unit_cost_applied));
                    movements.push(MovementRecord {
                        item_id,
                        kind: "outbound",
                        quantity: line.quantity_base,
                        unit_cost: outcome.unit_cost_applied,
                        total_cost: outcome.total_cost,
                    });
                }
                InvoiceKind::Sale => {
                    let outcome =
                        ledger.apply(StockMovement::outbound(core_item, line.quantity_base))?;
                    cogs_total += outcome.total_cost;
                    line_unit_costs.push(Some(outcome.unit_cost_applied));
                    movements.push(MovementRecord {
                        item_id,
                        kind: "outbound",
                        quantity: line.quantity_base,
                        unit_cost: outcome.unit_cost_applied,
                        total_cost: outcome.total_cost,
                    });
                }
                InvoiceKind::Purchase => {
                    // Cost into stock: adjusted line net plus its share of
                    // table tax (capitalized), per base unit.
                    let line_net = adjusted_lines[index].net;
                    let table_share = if totals.net > Decimal::ZERO {
                        totals.table_tax * line_net / totals.net
                    } else {
                        Decimal::ZERO
                    };
                    let unit_cost = round_cost((line_net + table_share) / line.quantity_base);
                    let outcome = ledger.apply(StockMovement::inbound(
                        core_item,
                        line.quantity_base,
                        unit_cost,
                    ))?;
                    line_unit_costs.push(Some(unit_cost));
                    movements.push(MovementRecord {
                        item_id,
                        kind: "inbound",
                        quantity: line.quantity_base,
                        unit_cost,
                        total_cost: outcome.total_cost,
                    });
                }
            }
        }

        // Document number inside the same transaction.
        let (sequence, document_number) = next_document_number(
            &mut tx,
            input.company_id,
            input.branch_id,
            &input.device_id,
            input.invoice_type.as_str(),
            input.invoice_type.prefix(),
        )
        .await?;

        let invoice_id = Uuid::now_v7();
        let is_return = matches!(
            input.invoice_type,
            InvoiceKind::SaleReturn | InvoiceKind::PurchaseReturn
        );
        let remaining = if settlement == Settlement::Credit && !is_return {
            totals.total
        } else {
            Decimal::ZERO
        };
        sqlx::query(
            "INSERT INTO invoices (id, company_id, branch_id, warehouse_id, party_id, invoice_type,
                device_id, sequence, document_number, business_date, due_date, settlement,
                gross, discount, invoice_discount, net, tax, table_tax, total, cogs_total,
                remaining_amount, created_by, client_uuid, sales_rep, original_invoice_id, payment_method, note)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23,$24,$25,$26,$27)",
        )
        .bind(invoice_id)
        .bind(input.company_id)
        .bind(input.branch_id)
        .bind(input.warehouse_id)
        .bind(input.party_id)
        .bind(input.invoice_type.as_str())
        .bind(&input.device_id)
        .bind(sequence)
        .bind(&document_number)
        .bind(input.business_date)
        .bind(input.due_date)
        .bind(&input.settlement)
        .bind(totals.gross)
        .bind(totals.discount)
        .bind(totals.invoice_discount)
        .bind(totals.net)
        .bind(totals.tax)
        .bind(totals.table_tax)
        .bind(totals.total)
        .bind(cogs_total)
        .bind(remaining)
        .bind(input.created_by)
        .bind(input.client_uuid)
        .bind(input.sales_rep.as_deref().map(str::trim).filter(|v| !v.is_empty()))
        .bind(input.original_invoice_id)
        .bind(&input.payment_method)
        .bind(input.note.as_deref().map(str::trim).unwrap_or(""))
        .execute(&mut *tx)
        .await
        .map_err(DbError::map_conflict)?;

        // A credit return settles part of the original invoice's debt:
        // reduce its remaining so it cannot be collected twice. A cash
        // refund leaves the debt untouched (cash went back instead).
        if is_return && settlement == Settlement::Credit {
            if let Some(original_id) = input.original_invoice_id {
                sqlx::query(
                    "UPDATE invoices
                        SET remaining_amount = GREATEST(remaining_amount - $3, 0)
                      WHERE company_id = $1 AND id = $2 AND status = 'posted'",
                )
                .bind(input.company_id)
                .bind(original_id)
                .bind(totals.total)
                .execute(&mut *tx)
                .await?;
            }
        }

        for (index, line) in prepared.iter().enumerate() {
            let adjusted = adjusted_lines[index];
            let (discount_type, discount_value) = match line.core_line.discount {
                Discount::None => ("none", Decimal::ZERO),
                Discount::Percent(v) => ("percent", v),
                Discount::Amount(v) => ("amount", v),
            };
            sqlx::query(
                "INSERT INTO invoice_lines (id, company_id, invoice_id, line_no, item_id, description,
                    unit_name, quantity_in_unit, quantity_base, unit_price, discount_type, discount_value,
                    tax_rate_percent, price_includes_tax, gross, discount, net, tax, total, unit_cost_applied)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20)",
            )
            .bind(Uuid::now_v7())
            .bind(input.company_id)
            .bind(invoice_id)
            .bind((index + 1) as i32)
            .bind(line.input.item_id)
            .bind(&line.core_line.description)
            .bind(&line.input.unit_name)
            .bind(line.input.quantity_in_unit)
            .bind(line.quantity_base)
            .bind(line.input.unit_price)
            .bind(discount_type)
            .bind(discount_value)
            .bind(line.core_line.tax_rate_percent)
            .bind(line.core_line.price_includes_tax)
            .bind(adjusted.gross)
            .bind(adjusted.discount)
            .bind(adjusted.net)
            .bind(adjusted.tax)
            .bind(adjusted.total)
            .bind(line_unit_costs[index])
            .execute(&mut *tx)
            .await?;
            let _ = line.factor_to_base;
        }

        for movement in &movements {
            sqlx::query(
                "INSERT INTO stock_movements (id, company_id, warehouse_id, item_id, kind, quantity,
                    unit_cost, total_cost, document_type, document_id, business_date, created_by)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
            )
            .bind(Uuid::now_v7())
            .bind(input.company_id)
            .bind(input.warehouse_id)
            .bind(movement.item_id)
            .bind(movement.kind)
            .bind(movement.quantity)
            .bind(movement.unit_cost)
            .bind(movement.total_cost)
            .bind(input.invoice_type.as_str())
            .bind(invoice_id)
            .bind(input.business_date)
            .bind(input.created_by)
            .execute(&mut *tx)
            .await?;
        }

        for item_id in &tracked_item_ids {
            let position = ledger.position(ItemId(item_id.as_u128()));
            sqlx::query(
                "UPDATE stock_positions
                    SET quantity = $4, average_cost = $5, updated_at = now()
                  WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3",
            )
            .bind(input.company_id)
            .bind(input.warehouse_id)
            .bind(item_id)
            .bind(position.quantity)
            .bind(position.average_cost)
            .execute(&mut *tx)
            .await?;
        }

        let money_account = if input.payment_method == "cash" {
            MoneyAccount::Cash
        } else {
            MoneyAccount::Bank
        };
        let entry = match input.invoice_type {
            InvoiceKind::Sale => {
                sales_invoice_entry_money(&totals, settlement, cogs_total, money_account)?
            }
            InvoiceKind::Purchase => {
                purchase_invoice_entry_money(&totals, settlement, money_account)?
            }
            InvoiceKind::SaleReturn => {
                sales_return_entry_money(&totals, settlement, cogs_total, money_account)?
            }
            InvoiceKind::PurchaseReturn => {
                // Stock leaves at average cost; the supplier credit is
                // at invoice value. The difference is an inventory
                // adjustment, so GL inventory always matches stock value.
                use dokkan_core::accounting::{Account, JournalEntry, JournalLine};
                let stock_value: Decimal = movements.iter().map(|m| m.total_cost).sum();
                let debit_account = match settlement {
                    Settlement::Cash => money_account.account(),
                    Settlement::Credit => Account::Payables,
                };
                let mut lines = vec![
                    JournalLine::debit(debit_account, totals.total),
                    JournalLine::credit(Account::Inventory, stock_value),
                    JournalLine::credit(Account::VatInput, totals.tax),
                ];
                let diff = (totals.net + totals.table_tax) - stock_value;
                if diff > Decimal::ZERO {
                    lines.push(JournalLine::credit(Account::InventoryAdjustment, diff));
                } else if diff < Decimal::ZERO {
                    lines.push(JournalLine::debit(Account::InventoryAdjustment, -diff));
                }
                JournalEntry::new(lines)?
            }
        };
        insert_journal(
            &mut tx,
            JournalInsert {
                company_id: input.company_id,
                business_date: input.business_date,
                memo: &format!("{} {}", input.invoice_type.as_str(), document_number),
                document_type: input.invoice_type.as_str(),
                document_id: invoice_id,
                created_by: input.created_by,
                entry: &entry,
                party_id: input.party_id,
            },
        )
        .await?;

        audit(
            &mut tx,
            input.company_id,
            input.created_by,
            "invoice.posted",
            "invoice",
            invoice_id,
            serde_json::json!({
                "document_number": document_number,
                "type": input.invoice_type.as_str(),
                "total": totals.total.to_string(),
            }),
        )
        .await?;

        tx.commit().await?;

        Ok(PostedInvoice {
            invoice_id,
            document_number,
            sequence,
            gross: totals.gross,
            discount: totals.discount,
            invoice_discount: totals.invoice_discount,
            net: totals.net,
            tax: totals.tax,
            table_tax: totals.table_tax,
            total: totals.total,
            cogs_total,
            credit_warning,
            duplicate: false,
        })
    }

    /// List invoices, optionally for one party and/or only open (remaining
    /// amount > 0) ones — the payment allocation screen needs open items.
    pub async fn list_invoices(
        &self,
        company_id: Uuid,
        party_id: Option<Uuid>,
        open_only: bool,
    ) -> DbResult<Vec<Invoice>> {
        self.list_invoices_filtered(
            company_id,
            &InvoiceFilter {
                party_id,
                open_only,
                ..Default::default()
            },
        )
        .await
        .map(|rows| rows.into_iter().map(|row| row.invoice).collect())
    }

    pub async fn list_invoices_filtered(
        &self,
        company_id: Uuid,
        filter: &InvoiceFilter,
    ) -> DbResult<Vec<InvoiceListRow>> {
        // Search matches document number, the free-text note, or the
        // party name; LIKE wildcards in the term are escaped.
        let search_pattern = filter.search.as_ref().map(|term| {
            format!(
                "%{}%",
                term.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
            )
        });
        let rows = sqlx::query_as::<_, Invoice>(
            "SELECT i.* FROM invoices i
              LEFT JOIN parties p ON p.company_id = i.company_id AND p.id = i.party_id
              WHERE i.company_id = $1
                AND ($2::uuid IS NULL OR i.party_id = $2)
                AND (NOT $3 OR i.remaining_amount > 0)
                AND ($4::text IS NULL OR i.invoice_type = $4)
                AND ($5::date IS NULL OR i.business_date >= $5)
                AND ($6::date IS NULL OR i.business_date <= $6)
                AND ($7::text IS NULL
                     OR i.document_number ILIKE $7 ESCAPE '\\'
                     OR i.note ILIKE $7 ESCAPE '\\'
                     OR p.name ILIKE $7 ESCAPE '\\')
              ORDER BY i.business_date DESC, i.created_at DESC
              LIMIT 300",
        )
        .bind(company_id)
        .bind(filter.party_id)
        .bind(filter.open_only)
        .bind(&filter.invoice_type)
        .bind(filter.from)
        .bind(filter.to)
        .bind(&search_pattern)
        .fetch_all(&self.pool)
        .await?;
        let mut result = Vec::with_capacity(rows.len());
        for invoice in rows {
            let party_name = match invoice.party_id {
                Some(party_id) => {
                    sqlx::query_scalar::<_, String>(
                        "SELECT name FROM parties WHERE company_id = $1 AND id = $2",
                    )
                    .bind(company_id)
                    .bind(party_id)
                    .fetch_optional(&self.pool)
                    .await?
                }
                None => None,
            };
            result.push(InvoiceListRow {
                invoice,
                party_name,
            });
        }
        Ok(result)
    }

    /// Void a posted invoice: reverse its stock movements and journal,
    /// keep the document visible as void with the reason. Refused when
    /// payments were allocated against it (unallocate via a return or
    /// voucher correction first) or the period is locked.
    pub async fn void_invoice(
        &self,
        company_id: Uuid,
        invoice_id: Uuid,
        voided_by: Option<Uuid>,
        reason: &str,
        business_date: NaiveDate,
    ) -> DbResult<Invoice> {
        if reason.trim().is_empty() {
            return Err(DbError::Validation("اكتب سبب إلغاء الفاتورة".into()));
        }
        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, business_date).await?;
        let invoice = sqlx::query_as::<_, Invoice>(
            "SELECT * FROM invoices WHERE company_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(company_id)
        .bind(invoice_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound("الفاتورة"))?;
        if invoice.status != "posted" {
            return Err(DbError::Validation("هذه الفاتورة ملغاة بالفعل".into()));
        }
        if invoice.invoice_type == "opening_balance" {
            return Err(DbError::Validation(
                "الرصيد الافتتاحي لا يُلغى من هنا، عدّله من الاستيراد".into(),
            ));
        }
        let allocated: Decimal = sqlx::query_scalar(
            "SELECT (SELECT COALESCE(SUM(amount), 0) FROM payment_allocations
                      WHERE company_id = $1 AND invoice_id = $2)
                  + (SELECT COALESCE(SUM(amount), 0) FROM document_allocations
                      WHERE company_id = $1 AND invoice_id = $2)",
        )
        .bind(company_id)
        .bind(invoice_id)
        .fetch_one(&mut *tx)
        .await?;
        if allocated > Decimal::ZERO {
            return Err(DbError::Validation(
                "توجد سندات أو شيكات أو أقساط مخصصة لهذه الفاتورة، ولا يجوز إلغاؤها قبل فك تخصيصها".into(),
            ));
        }
        let linked_returns: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM invoices
              WHERE company_id = $1 AND original_invoice_id = $2 AND status = 'posted'",
        )
        .bind(company_id)
        .bind(invoice_id)
        .fetch_one(&mut *tx)
        .await?;
        if linked_returns > 0 {
            return Err(DbError::Validation(
                "توجد مرتجعات مرتبطة بهذه الفاتورة، ولا يجوز إلغاؤها".into(),
            ));
        }

        // Reverse stock movements at their original unit costs.
        #[derive(sqlx::FromRow)]
        struct Movement {
            warehouse_id: Uuid,
            item_id: Uuid,
            kind: String,
            quantity: Decimal,
            unit_cost: Decimal,
        }
        let movements = sqlx::query_as::<_, Movement>(
            "SELECT warehouse_id, item_id, kind, quantity, unit_cost FROM stock_movements
              WHERE company_id = $1 AND document_id = $2 ORDER BY created_at",
        )
        .bind(company_id)
        .bind(invoice_id)
        .fetch_all(&mut *tx)
        .await?;
        for movement in &movements {
            sqlx::query(
                "INSERT INTO stock_positions (company_id, warehouse_id, item_id)
                 VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            )
            .bind(company_id)
            .bind(movement.warehouse_id)
            .bind(movement.item_id)
            .execute(&mut *tx)
            .await?;
            let (quantity, average_cost): (Decimal, Decimal) = sqlx::query_as(
                "SELECT quantity, average_cost FROM stock_positions
                  WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3 FOR UPDATE",
            )
            .bind(company_id)
            .bind(movement.warehouse_id)
            .bind(movement.item_id)
            .fetch_one(&mut *tx)
            .await?;
            let mut ledger = StockLedger::seeded(
                NegativeStockPolicy::Allow,
                [(
                    ItemId(movement.item_id.as_u128()),
                    StockPosition {
                        quantity,
                        average_cost,
                    },
                )],
            );
            let reversed = if movement.kind == "inbound" {
                StockMovement::outbound(ItemId(movement.item_id.as_u128()), movement.quantity)
            } else {
                StockMovement::inbound(
                    ItemId(movement.item_id.as_u128()),
                    movement.quantity,
                    movement.unit_cost,
                )
            };
            ledger.apply(reversed)?;
            let position = ledger.position(ItemId(movement.item_id.as_u128()));
            sqlx::query(
                "UPDATE stock_positions SET quantity = $4, average_cost = $5, updated_at = now()
                  WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3",
            )
            .bind(company_id)
            .bind(movement.warehouse_id)
            .bind(movement.item_id)
            .bind(position.quantity)
            .bind(position.average_cost)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO stock_movements (id, company_id, warehouse_id, item_id, kind,
                    quantity, unit_cost, total_cost, document_type, document_id,
                    business_date, created_by)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'invoice_void',$9,$10,$11)",
            )
            .bind(Uuid::now_v7())
            .bind(company_id)
            .bind(movement.warehouse_id)
            .bind(movement.item_id)
            .bind(if movement.kind == "inbound" {
                "outbound"
            } else {
                "inbound"
            })
            .bind(movement.quantity)
            .bind(movement.unit_cost)
            .bind((movement.quantity * movement.unit_cost).round_dp(2))
            .bind(invoice_id)
            .bind(business_date)
            .bind(voided_by)
            .execute(&mut *tx)
            .await?;
        }

        // Reverse the journal entry line by line.
        #[derive(sqlx::FromRow)]
        struct JournalRow {
            account_code: String,
            debit: Decimal,
            credit: Decimal,
            party_id: Option<Uuid>,
        }
        let journal_lines = sqlx::query_as::<_, JournalRow>(
            "SELECT l.account_code, l.debit, l.credit, l.party_id
               FROM journal_lines l
               JOIN journal_entries e ON e.company_id = l.company_id AND e.id = l.entry_id
              WHERE l.company_id = $1 AND e.document_id = $2
                AND e.document_type IN ('sale','purchase','sale_return','purchase_return','invoice')",
        )
        .bind(company_id)
        .bind(invoice_id)
        .fetch_all(&mut *tx)
        .await?;
        if !journal_lines.is_empty() {
            let entry_id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO journal_entries (id, company_id, business_date, memo,
                    document_type, document_id, created_by)
                 VALUES ($1,$2,$3,$4,'invoice_void',$5,$6)",
            )
            .bind(entry_id)
            .bind(company_id)
            .bind(business_date)
            .bind(format!(
                "إلغاء فاتورة {}: {}",
                invoice.document_number,
                reason.trim()
            ))
            .bind(invoice_id)
            .bind(voided_by)
            .execute(&mut *tx)
            .await?;
            for line in &journal_lines {
                sqlx::query(
                    "INSERT INTO journal_lines (id, company_id, entry_id, account_code,
                        debit, credit, party_id)
                     VALUES ($1,$2,$3,$4,$5,$6,$7)",
                )
                .bind(Uuid::now_v7())
                .bind(company_id)
                .bind(entry_id)
                .bind(&line.account_code)
                .bind(line.credit)
                .bind(line.debit)
                .bind(line.party_id)
                .execute(&mut *tx)
                .await?;
            }
        }

        let updated = sqlx::query_as::<_, Invoice>(
            "UPDATE invoices SET status = 'void', remaining_amount = 0,
                    void_reason = $3, voided_at = now(), voided_by = $4
              WHERE company_id = $1 AND id = $2 RETURNING *",
        )
        .bind(company_id)
        .bind(invoice_id)
        .bind(reason.trim())
        .bind(voided_by)
        .fetch_one(&mut *tx)
        .await?;
        audit(
            &mut tx,
            company_id,
            voided_by,
            "invoice.voided",
            "invoice",
            invoice_id,
            serde_json::json!({ "reason": reason.trim(), "total": invoice.total.to_string() }),
        )
        .await?;
        tx.commit().await?;
        Ok(updated)
    }

    pub async fn get_invoice(&self, company_id: Uuid, invoice_id: Uuid) -> DbResult<InvoiceDetail> {
        let invoice = sqlx::query_as::<_, Invoice>(
            "SELECT * FROM invoices WHERE company_id = $1 AND id = $2",
        )
        .bind(company_id)
        .bind(invoice_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound("الفاتورة"))?;
        let lines = sqlx::query_as::<_, InvoiceLineRow>(
            "SELECT * FROM invoice_lines WHERE company_id = $1 AND invoice_id = $2 ORDER BY line_no",
        )
        .bind(company_id)
        .bind(invoice_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(InvoiceDetail { invoice, lines })
    }

    pub async fn lock_period(&self, company_id: Uuid, locked_through: NaiveDate) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO period_locks (company_id, locked_through_date) VALUES ($1, $2)
             ON CONFLICT (company_id) DO UPDATE
               SET locked_through_date = GREATEST(period_locks.locked_through_date, EXCLUDED.locked_through_date)",
        )
        .bind(company_id)
        .bind(locked_through)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
