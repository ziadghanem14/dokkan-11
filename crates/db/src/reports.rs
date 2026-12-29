//! Party statement and debt aging, derived from the journal and open
//! invoices, calculated by dokkan-core.

use crate::{day_number, Db, DbError, DbResult};
use chrono::{DateTime, NaiveDate, Utc};
use dokkan_core::parties::{
    aging, statement, AgingBuckets, OpenItem, PartyId, PartyMovement, Statement,
};
use rust_decimal::Decimal;
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
pub struct StatementReport {
    pub party_id: Uuid,
    pub opening_balance: Decimal,
    pub closing_balance: Decimal,
    pub lines: Vec<StatementLineReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatementLineReport {
    pub business_date: NaiveDate,
    pub description: String,
    pub amount: Decimal,
    pub running_balance: Decimal,
}

#[derive(Debug, Clone, Serialize)]
pub struct AgingReport {
    pub current: Decimal,
    pub days_1_30: Decimal,
    pub days_31_60: Decimal,
    pub days_61_90: Decimal,
    pub over_90: Decimal,
    pub total: Decimal,
    pub overdue: Decimal,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemProfit {
    pub item_id: Uuid,
    pub name: String,
    pub quantity: Decimal,
    pub revenue: Decimal,
    pub cost: Decimal,
    pub profit: Decimal,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfitLoss {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub sales_revenue: Decimal,
    pub sales_returns: Decimal,
    pub other_income: Decimal,
    pub cogs: Decimal,
    pub gross_profit: Decimal,
    pub operating_expenses: Decimal,
    pub inventory_adjustment: Decimal,
    pub rounding: Decimal,
    pub net_profit: Decimal,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnalysisRow {
    pub label: String,
    pub invoices: i64,
    pub quantity: Decimal,
    pub net: Decimal,
    pub tax: Decimal,
    pub total: Decimal,
}

#[derive(Debug, Clone, Serialize)]
pub struct VatReport {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub sales_net: Decimal,
    pub output_tax: Decimal,
    pub sales_invoices: i64,
    pub purchases_net: Decimal,
    pub input_tax: Decimal,
    pub purchase_invoices: i64,
    pub table_tax: Decimal,
    /// Positive: payable to the tax authority. Negative: carried forward.
    pub net_payable: Decimal,
    pub returns_included: bool,
}

impl From<AgingBuckets> for AgingReport {
    fn from(b: AgingBuckets) -> Self {
        Self {
            current: b.current,
            days_1_30: b.days_1_30,
            days_31_60: b.days_31_60,
            days_61_90: b.days_61_90,
            over_90: b.over_90,
            total: b.total(),
            overdue: b.overdue(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BestSeller {
    pub item_id: Uuid,
    pub quantity: Decimal,
    pub invoices: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HourlySales {
    pub hour: i32,
    pub invoices: i64,
    pub total: Decimal,
}

impl Db {
    /// Best-selling items over the last `days`, so the POS grid can put
    /// the everyday items under the cashier's hand first.
    pub async fn best_sellers(&self, company_id: Uuid, days: i64) -> DbResult<Vec<BestSeller>> {
        let rows: Vec<(Uuid, Decimal, i64)> = sqlx::query_as(
            "SELECT l.item_id, SUM(CASE WHEN i.invoice_type='sale_return' THEN -l.quantity_base ELSE l.quantity_base END) AS quantity, COUNT(DISTINCT i.id) FILTER (WHERE i.invoice_type='sale') AS invoices
               FROM invoices i
               JOIN invoice_lines l ON l.company_id = i.company_id AND l.invoice_id = i.id
              WHERE i.company_id = $1 AND i.invoice_type IN ('sale','sale_return') AND i.status = 'posted'
                AND l.item_id IS NOT NULL
                AND i.business_date >= CURRENT_DATE - ($2::int)
              GROUP BY l.item_id
              ORDER BY quantity DESC
              LIMIT 50",
        )
        .bind(company_id)
        .bind(days.clamp(1, 365) as i32)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(item_id, quantity, invoices)| BestSeller { item_id, quantity, invoices })
            .collect())
    }

    /// Per-item profit: signed line net minus applied cost, returns
    /// netted. This is gross profit per item before expenses.
    pub async fn item_profit(
        &self,
        company_id: Uuid,
        from: NaiveDate,
        to: NaiveDate,
    ) -> DbResult<Vec<ItemProfit>> {
        let rows: Vec<(Uuid, String, Decimal, Decimal, Decimal)> = sqlx::query_as(
            "SELECT l.item_id, it.name,
                    SUM(CASE WHEN i.invoice_type='sale_return' THEN -l.quantity_base ELSE l.quantity_base END),
                    SUM(CASE WHEN i.invoice_type='sale_return' THEN -l.net ELSE l.net END),
                    SUM(CASE WHEN i.invoice_type='sale_return' THEN -1 ELSE 1 END
                        * COALESCE(l.unit_cost_applied,0) * l.quantity_base)
               FROM invoices i
               JOIN invoice_lines l ON l.company_id = i.company_id AND l.invoice_id = i.id
               JOIN items it ON it.company_id = i.company_id AND it.id = l.item_id
              WHERE i.company_id = $1 AND i.invoice_type IN ('sale','sale_return')
                AND i.status = 'posted' AND l.item_id IS NOT NULL
                AND i.business_date BETWEEN $2 AND $3
              GROUP BY l.item_id, it.name
              ORDER BY 5 DESC",
        )
        .bind(company_id)
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(item_id, name, quantity, revenue, cost)| ItemProfit {
                item_id,
                name,
                quantity,
                revenue,
                cost,
                profit: revenue - cost,
            })
            .collect())
    }

    /// Today's sales by hour (shop timezone) for the dashboard peak chart.
    pub async fn sales_by_hour(
        &self,
        company_id: Uuid,
        date: NaiveDate,
    ) -> DbResult<Vec<HourlySales>> {
        let rows: Vec<(i32, i64, Decimal)> = sqlx::query_as(
            "SELECT EXTRACT(HOUR FROM created_at AT TIME ZONE 'Africa/Cairo')::int AS hour,
                    COUNT(*) FILTER (WHERE invoice_type='sale') AS invoices, COALESCE(SUM(CASE WHEN invoice_type='sale_return' THEN -total ELSE total END),0) AS total
               FROM invoices
              WHERE company_id = $1 AND invoice_type IN ('sale','sale_return') AND status = 'posted'
                AND business_date = $2
              GROUP BY hour ORDER BY hour",
        )
        .bind(company_id)
        .bind(date)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(hour, invoices, total)| HourlySales { hour, invoices, total })
            .collect())
    }

    /// Statement from journal lines carrying this party. Sign convention
    /// matches core: positive increases what a customer owes us; for a
    /// supplier the journal sign is mirrored so positive means we owe them.
    pub async fn party_statement(
        &self,
        company_id: Uuid,
        party_id: Uuid,
        from_date: NaiveDate,
        to_date: NaiveDate,
    ) -> DbResult<StatementReport> {
        let party = self.get_party(company_id, party_id).await?;
        let rows: Vec<(NaiveDate, String, Decimal, Decimal)> = sqlx::query_as(
            "SELECT e.business_date, e.memo, l.debit, l.credit
               FROM journal_lines l
               JOIN journal_entries e
                 ON e.company_id = l.company_id AND e.id = l.entry_id
              WHERE l.company_id = $1 AND l.party_id = $2
              ORDER BY e.business_date, e.created_at",
        )
        .bind(company_id)
        .bind(party_id)
        .fetch_all(&self.pool)
        .await?;

        let sign = if party.kind == "customer" {
            Decimal::ONE
        } else {
            -Decimal::ONE
        };
        // Keep the real date beside each movement for the report; core
        // works in day numbers.
        let mut dates: Vec<NaiveDate> = Vec::with_capacity(rows.len());
        let movements: Vec<PartyMovement> = rows
            .into_iter()
            .map(|(date, memo, debit, credit)| {
                dates.push(date);
                PartyMovement {
                    party_id: PartyId(party_id.as_u128()),
                    day: day_number(date),
                    description: memo,
                    amount: sign * (debit - credit),
                }
            })
            .collect();

        let st: Statement = statement(
            &movements,
            PartyId(party_id.as_u128()),
            day_number(from_date),
            day_number(to_date),
        );

        // Statement lines are in day order; recover their dates by matching
        // the in-range movements in the same order core sorted them.
        let mut in_range: Vec<(&PartyMovement, NaiveDate)> = movements
            .iter()
            .zip(dates.iter().copied())
            .filter(|(m, _)| m.day >= day_number(from_date) && m.day <= day_number(to_date))
            .collect();
        in_range.sort_by_key(|(m, _)| m.day);

        let lines = st
            .lines
            .iter()
            .zip(in_range.iter())
            .map(|(line, (_, date))| StatementLineReport {
                business_date: *date,
                description: line.description.clone(),
                amount: line.amount,
                running_balance: line.running_balance,
            })
            .collect();

        Ok(StatementReport {
            party_id,
            opening_balance: st.opening_balance,
            closing_balance: st.closing_balance,
            lines,
        })
    }

    pub async fn party_balance(&self, company_id: Uuid, party_id: Uuid) -> DbResult<Decimal> {
        let party = self.get_party(company_id, party_id).await?;
        let account_code = if party.kind == "customer" {
            "102"
        } else {
            "201"
        };
        let balance: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(SUM(debit - credit), 0) FROM journal_lines
              WHERE company_id = $1 AND party_id = $2 AND account_code = $3",
        )
        .bind(company_id)
        .bind(party_id)
        .bind(account_code)
        .fetch_one(&self.pool)
        .await?;
        // Customers: debit balance = they owe us. Suppliers: credit
        // balance = we owe them, reported positive.
        Ok(if party.kind == "customer" {
            balance
        } else {
            -balance
        })
    }

    pub async fn aging(
        &self,
        company_id: Uuid,
        party_id: Option<Uuid>,
        as_of: NaiveDate,
    ) -> DbResult<AgingReport> {
        if let Some(party_id) = party_id {
            // Surface a clean not-found instead of an empty report.
            self.get_party(company_id, party_id).await?;
        }
        // Company-wide aging is customer receivables (sale invoices only);
        // a supplier's aging is what we owe them (purchase invoices).
        // Mixing both would report supplier payables as customer debt.
        let rows: Vec<(Uuid, NaiveDate, Decimal)> = sqlx::query_as(
            "SELECT i.party_id, COALESCE(i.due_date, i.business_date), i.remaining_amount
               FROM invoices i
               JOIN parties p ON p.company_id = i.company_id AND p.id = i.party_id
              WHERE i.company_id = $1 AND i.remaining_amount > 0 AND i.status = 'posted'
                AND i.party_id IS NOT NULL
                AND (($2::uuid IS NULL AND p.kind = 'customer'
                      AND i.invoice_type IN ('sale', 'opening_balance'))
                     OR (i.party_id = $2
                         AND ((p.kind = 'customer'
                               AND i.invoice_type IN ('sale', 'opening_balance'))
                              OR (p.kind = 'supplier'
                                  AND i.invoice_type IN ('purchase', 'opening_balance', 'expense')))))",
        )
        .bind(company_id)
        .bind(party_id)
        .fetch_all(&self.pool)
        .await?;
        // Reconcile with the journal: unallocated vouchers, credit
        // returns and cheque/installment allocations move the party
        // balance without touching remaining_amount. Any excess of
        // open items over the real balance is an advance, applied to
        // the oldest items first so aging totals match party balances.
        let mut rows = rows;
        rows.sort_by_key(|(_, due, _)| *due);
        let mut parties: Vec<Uuid> = rows.iter().map(|(party, _, _)| *party).collect();
        parties.sort();
        parties.dedup();
        for party in parties {
            let balance = self.party_balance(company_id, party).await?;
            let open_total: Decimal = rows
                .iter()
                .filter(|(p, _, _)| *p == party)
                .map(|(_, _, remaining)| *remaining)
                .sum();
            let mut advance = open_total - balance.max(Decimal::ZERO);
            if advance > Decimal::ZERO {
                for row in rows.iter_mut().filter(|(p, _, _)| *p == party) {
                    if advance <= Decimal::ZERO {
                        break;
                    }
                    let applied = advance.min(row.2);
                    row.2 -= applied;
                    advance -= applied;
                }
            }
        }
        let open_items: Vec<OpenItem> = rows
            .into_iter()
            .filter(|(_, _, remaining)| *remaining > Decimal::ZERO)
            .map(|(party, due, remaining)| OpenItem {
                party_id: PartyId(party.as_u128()),
                due_day: day_number(due),
                remaining,
            })
            .collect();
        let buckets = aging(
            &open_items,
            party_id.map(|p| PartyId(p.as_u128())),
            day_number(as_of),
        );
        Ok(buckets.into())
    }

    /// Profit & loss for a period, straight from journal lines.
    /// Revenue accounts are credit-normal, expense accounts debit-normal;
    /// returns and adjustments keep their natural sign in the result.
    pub async fn profit_loss(
        &self,
        company_id: Uuid,
        from: NaiveDate,
        to: NaiveDate,
    ) -> DbResult<ProfitLoss> {
        let rows: Vec<(String, Decimal, Decimal)> = sqlx::query_as(
            "SELECT l.account_code, COALESCE(SUM(l.debit),0), COALESCE(SUM(l.credit),0)
               FROM journal_lines l
               JOIN journal_entries e ON e.company_id = l.company_id AND e.id = l.entry_id
              WHERE l.company_id = $1 AND e.business_date BETWEEN $2 AND $3
              GROUP BY l.account_code",
        )
        .bind(company_id)
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await?;
        let balance = |code: &str| -> (Decimal, Decimal) {
            rows.iter()
                .find(|(c, _, _)| c == code)
                .map(|(_, d, cr)| (*d, *cr))
                .unwrap_or((Decimal::ZERO, Decimal::ZERO))
        };
        let credit_normal = |code: &str| {
            let (d, cr) = balance(code);
            cr - d
        };
        let debit_normal = |code: &str| {
            let (d, cr) = balance(code);
            d - cr
        };
        let sales_revenue = credit_normal("401");
        let sales_returns = debit_normal("402");
        let other_income = credit_normal("403");
        let cogs = debit_normal("501");
        let operating_expenses = debit_normal("503");
        let inventory_adjustment = debit_normal("504");
        let rounding = debit_normal("502");
        let gross_profit = sales_revenue - sales_returns + other_income - cogs;
        let net_profit = gross_profit - operating_expenses - inventory_adjustment - rounding;
        Ok(ProfitLoss {
            from,
            to,
            sales_revenue,
            sales_returns,
            other_income,
            cogs,
            gross_profit,
            operating_expenses,
            inventory_adjustment,
            rounding,
            net_profit,
        })
    }

    /// Sales or purchases analysis grouped by day, item, or party.
    /// Amounts come from invoice lines; opening-balance documents and
    /// returns are not sales/purchases and stay out.
    pub async fn invoice_analysis(
        &self,
        company_id: Uuid,
        invoice_type: &str,
        group_by: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> DbResult<Vec<AnalysisRow>> {
        if !matches!(invoice_type, "sale" | "purchase") {
            return Err(DbError::Validation(
                "يجب أن يكون نوع الفاتورة بيعًا أو شراءً".into(),
            ));
        }
        let group_expr = match group_by {
            "day" => "i.business_date::text",
            "item" => "COALESCE(it.name, l.description)",
            "party" => "COALESCE(p.name, 'نقدي دون عميل أو مورد')",
            "rep" => "COALESCE(i.sales_rep, 'دون مندوب')",
            _ => {
                return Err(DbError::Validation(
                    "يجب أن يكون التجميع حسب اليوم أو الصنف أو الطرف أو المندوب".into(),
                ))
            }
        };
        let sql = format!(
            "SELECT {group_expr} AS label,
                    COUNT(DISTINCT i.id) FILTER (WHERE i.invoice_type = $2) AS invoices,
                    COALESCE(SUM(CASE WHEN i.invoice_type LIKE '%_return' THEN -l.quantity_base ELSE l.quantity_base END),0) AS quantity,
                    COALESCE(SUM(CASE WHEN i.invoice_type LIKE '%_return' THEN -l.net ELSE l.net END),0) AS net,
                    COALESCE(SUM(CASE WHEN i.invoice_type LIKE '%_return' THEN -l.tax ELSE l.tax END),0) AS tax,
                    COALESCE(SUM(CASE WHEN i.invoice_type LIKE '%_return' THEN -l.total ELSE l.total END),0) AS total
               FROM invoices i
               JOIN invoice_lines l ON l.company_id = i.company_id AND l.invoice_id = i.id
               LEFT JOIN items it ON it.company_id = l.company_id AND it.id = l.item_id
               LEFT JOIN parties p ON p.company_id = i.company_id AND p.id = i.party_id
              WHERE i.company_id = $1 AND i.invoice_type IN ($2, $2 || '_return') AND i.status = 'posted'
                AND i.business_date BETWEEN $3 AND $4
              GROUP BY label
              ORDER BY total DESC"
        );
        let rows: Vec<(String, i64, Decimal, Decimal, Decimal, Decimal)> = sqlx::query_as(&sql)
            .bind(company_id)
            .bind(invoice_type)
            .bind(from)
            .bind(to)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(|(label, invoices, quantity, net, tax, total)| AnalysisRow {
                label,
                invoices,
                quantity,
                net,
                tax,
                total,
            })
            .collect())
    }

    /// VAT position for a period from posted sale/purchase invoices.
    /// Returns are not postable via the API yet, so they are excluded
    /// and the report says so instead of silently understating.
    pub async fn vat_report(
        &self,
        company_id: Uuid,
        from: NaiveDate,
        to: NaiveDate,
    ) -> DbResult<VatReport> {
        let rows: Vec<(String, Decimal, Decimal, Decimal, i64)> = sqlx::query_as(
            "SELECT invoice_type,
                    COALESCE(SUM(net),0), COALESCE(SUM(tax),0),
                    COALESCE(SUM(table_tax),0), COUNT(*)
               FROM invoices
              WHERE company_id = $1 AND status = 'posted'
                AND invoice_type IN ('sale', 'purchase', 'sale_return', 'purchase_return')
                AND business_date BETWEEN $2 AND $3
              GROUP BY invoice_type",
        )
        .bind(company_id)
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await?;
        let pick = |kind: &str| {
            rows.iter()
                .find(|(t, _, _, _, _)| t == kind)
                .map(|(_, net, tax, table, count)| (*net, *tax, *table, *count))
                .unwrap_or((Decimal::ZERO, Decimal::ZERO, Decimal::ZERO, 0))
        };
        let (sale_net, sale_tax, sale_table, sales_count) = pick("sale");
        let (sret_net, sret_tax, sret_table, _) = pick("sale_return");
        let (pur_net, pur_tax, pur_table, purchases_count) = pick("purchase");
        let (pret_net, pret_tax, pret_table, _) = pick("purchase_return");
        let sales_net = sale_net - sret_net;
        let output_tax = sale_tax - sret_tax;
        let purchases_net = pur_net - pret_net;
        let input_tax = pur_tax - pret_tax;
        let table_tax = (sale_table - sret_table) + (pur_table - pret_table);
        Ok(VatReport {
            from,
            to,
            sales_net,
            output_tax,
            sales_invoices: sales_count,
            purchases_net,
            input_tax,
            purchase_invoices: purchases_count,
            table_tax,
            net_payable: output_tax - input_tax + table_tax,
            returns_included: true,
        })
    }

    pub async fn trial_balance(
        &self,
        company_id: Uuid,
    ) -> DbResult<Vec<(String, Decimal, Decimal)>> {
        let rows: Vec<(String, Decimal, Decimal)> = sqlx::query_as(
            "SELECT account_code, COALESCE(SUM(debit),0), COALESCE(SUM(credit),0)
               FROM journal_lines WHERE company_id = $1
              GROUP BY account_code ORDER BY account_code",
        )
        .bind(company_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| match e {
            sqlx::Error::RowNotFound => DbError::NotFound("القيد"),
            other => DbError::Sqlx(other),
        })?;
        Ok(rows)
    }
}

impl Db {
    /// Cash account (101) balance: everything that entered the drawer
    /// minus everything recorded as leaving it.
    pub async fn cash_balance(&self, company_id: Uuid) -> DbResult<Decimal> {
        let balance: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(SUM(debit - credit), 0) FROM journal_lines
              WHERE company_id = $1 AND account_code = '101'",
        )
        .bind(company_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(balance)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemMovementRow {
    pub business_date: NaiveDate,
    pub created_at: DateTime<Utc>,
    pub kind: String,
    pub document_type: String,
    pub sequence: Option<i64>,
    pub party_name: Option<String>,
    pub user_name: Option<String>,
    /// Signed: inbound positive, outbound negative (base units).
    pub quantity: Decimal,
    pub unit_cost: Decimal,
    pub total_cost: Decimal,
    pub balance_after: Decimal,
}

#[derive(Debug, Clone, Serialize)]
pub struct ItemMovement {
    pub opening: Decimal,
    pub total_in: Decimal,
    pub total_out: Decimal,
    pub closing: Decimal,
    pub rows: Vec<ItemMovementRow>,
}

impl Db {
    /// Full ledger for one item in one warehouse: opening balance,
    /// every movement in the period with a running balance, closing.
    pub async fn item_movement(
        &self,
        company_id: Uuid,
        warehouse_id: Uuid,
        item_id: Uuid,
        from: NaiveDate,
        to: NaiveDate,
    ) -> DbResult<ItemMovement> {
        let opening: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(SUM(CASE WHEN kind = 'inbound' THEN quantity ELSE -quantity END), 0)
               FROM stock_movements
              WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3
                AND business_date < $4",
        )
        .bind(company_id)
        .bind(warehouse_id)
        .bind(item_id)
        .bind(from)
        .fetch_one(&self.pool)
        .await?;
        #[derive(sqlx::FromRow)]
        struct Raw {
            business_date: NaiveDate,
            created_at: DateTime<Utc>,
            kind: String,
            document_type: String,
            sequence: Option<i64>,
            party_name: Option<String>,
            user_name: Option<String>,
            quantity: Decimal,
            unit_cost: Decimal,
            total_cost: Decimal,
        }
        let raw = sqlx::query_as::<_, Raw>(
            "SELECT m.business_date, m.created_at, m.kind, m.document_type,
                    i.sequence, p.name AS party_name,
                    COALESCE(NULLIF(u.name, ''), u.email) AS user_name,
                    m.quantity, m.unit_cost, m.total_cost
               FROM stock_movements m
               LEFT JOIN invoices i
                 ON i.company_id = m.company_id AND i.id = m.document_id
               LEFT JOIN parties p
                 ON p.company_id = m.company_id AND p.id = i.party_id
               LEFT JOIN users u
                 ON u.company_id = m.company_id AND u.id = m.created_by
              WHERE m.company_id = $1 AND m.warehouse_id = $2 AND m.item_id = $3
                AND m.business_date BETWEEN $4 AND $5
              ORDER BY m.business_date, m.created_at, m.id",
        )
        .bind(company_id)
        .bind(warehouse_id)
        .bind(item_id)
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await?;
        let mut balance = opening;
        let mut total_in = Decimal::ZERO;
        let mut total_out = Decimal::ZERO;
        let mut rows = Vec::with_capacity(raw.len());
        for row in raw {
            let signed = if row.kind == "inbound" {
                total_in += row.quantity;
                row.quantity
            } else {
                total_out += row.quantity;
                -row.quantity
            };
            balance += signed;
            rows.push(ItemMovementRow {
                business_date: row.business_date,
                created_at: row.created_at,
                kind: row.kind,
                document_type: row.document_type,
                sequence: row.sequence,
                party_name: row.party_name,
                user_name: row.user_name,
                quantity: signed,
                unit_cost: row.unit_cost,
                total_cost: row.total_cost,
                balance_after: balance,
            });
        }
        Ok(ItemMovement {
            opening,
            total_in,
            total_out,
            closing: balance,
            rows,
        })
    }
}

// ---------------------------------------------------------------------------
// Sales comparison (two periods) + stock value at a past date
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct ComparisonRow {
    pub label: String,
    pub quantity_a: Decimal,
    pub quantity_b: Decimal,
    pub sales_a: Decimal,
    pub sales_b: Decimal,
    pub sales_diff: Decimal,
    /// Percent change of sales vs period B; null when B is zero.
    pub sales_pct: Option<Decimal>,
    pub profit_a: Decimal,
    pub profit_b: Decimal,
    pub profit_diff: Decimal,
    pub profit_pct: Option<Decimal>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SalesComparison {
    pub group_by: String,
    pub rows: Vec<ComparisonRow>,
    pub total: ComparisonRow,
}

fn pct_change(a: Decimal, b: Decimal) -> Option<Decimal> {
    if b.is_zero() {
        None
    } else {
        Some(((a - b) / b.abs() * Decimal::from(100)).round_dp(1))
    }
}

fn comparison_row(
    label: String,
    a: (Decimal, Decimal, Decimal),
    b: (Decimal, Decimal, Decimal),
) -> ComparisonRow {
    let (sales_a, sales_b) = (a.1.round_dp(2), b.1.round_dp(2));
    let (profit_a, profit_b) = (a.2.round_dp(2), b.2.round_dp(2));
    ComparisonRow {
        label,
        quantity_a: a.0,
        quantity_b: b.0,
        sales_a,
        sales_b,
        sales_diff: sales_a - sales_b,
        sales_pct: pct_change(sales_a, sales_b),
        profit_a,
        profit_b,
        profit_diff: profit_a - profit_b,
        profit_pct: pct_change(profit_a, profit_b),
    }
}

/// Merge per-period aggregates (label, quantity, sales, profit) into
/// comparison rows. Pure so the money math is unit-testable.
pub fn merge_comparison(
    period_a: Vec<(String, Decimal, Decimal, Decimal)>,
    period_b: Vec<(String, Decimal, Decimal, Decimal)>,
) -> (Vec<ComparisonRow>, ComparisonRow) {
    use std::collections::BTreeMap;
    let mut map: BTreeMap<String, [(Decimal, Decimal, Decimal); 2]> = BTreeMap::new();
    for (label, q, s, p) in period_a {
        map.entry(label).or_default()[0] = (q, s, p);
    }
    for (label, q, s, p) in period_b {
        map.entry(label).or_default()[1] = (q, s, p);
    }
    let mut rows: Vec<ComparisonRow> = map
        .into_iter()
        .map(|(label, [a, b])| comparison_row(label, a, b))
        .collect();
    rows.sort_by(|x, y| y.sales_a.cmp(&x.sales_a).then(y.sales_b.cmp(&x.sales_b)));
    let sum = |pick: fn(&ComparisonRow) -> Decimal| rows.iter().map(pick).sum::<Decimal>();
    let total = comparison_row(
        "الإجمالي".into(),
        (sum(|r| r.quantity_a), sum(|r| r.sales_a), sum(|r| r.profit_a)),
        (sum(|r| r.quantity_b), sum(|r| r.sales_b), sum(|r| r.profit_b)),
    );
    (rows, total)
}

const MONTH_NAMES: [&str; 12] = [
    "يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو", "يوليو", "أغسطس", "سبتمبر",
    "أكتوبر", "نوفمبر", "ديسمبر",
];

impl Db {
    /// Sales and gross profit grouped by item / customer / rep /
    /// warehouse / month-of-year / day-of-month, for two periods side
    /// by side. Returns are netted; profit uses the actual applied
    /// unit cost recorded on each sale line.
    pub async fn sales_comparison(
        &self,
        company_id: Uuid,
        group_by: &str,
        from_a: NaiveDate,
        to_a: NaiveDate,
        from_b: NaiveDate,
        to_b: NaiveDate,
    ) -> DbResult<SalesComparison> {
        let group_expr = match group_by {
            "item" => "COALESCE(it.name, l.description)",
            "party" => "COALESCE(p.name, 'نقدي دون عميل')",
            "rep" => "COALESCE(NULLIF(i.sales_rep, ''), 'دون مندوب')",
            "warehouse" => "w.name",
            // Month/day buckets align the two periods (December vs
            // November by day number, 2026 vs 2025 by month).
            "month" => "EXTRACT(MONTH FROM i.business_date)::int::text",
            "day" => "EXTRACT(DAY FROM i.business_date)::int::text",
            _ => {
                return Err(DbError::Validation(
                    "يجب أن يكون التجميع حسب الصنف أو العميل أو المندوب أو المخزن أو الشهر أو اليوم"
                        .into(),
                ))
            }
        };
        let sql = format!(
            "SELECT {group_expr} AS label,
                    COALESCE(SUM(CASE WHEN i.invoice_type='sale_return' THEN -l.quantity_base ELSE l.quantity_base END),0),
                    COALESCE(SUM(CASE WHEN i.invoice_type='sale_return' THEN -l.net ELSE l.net END),0),
                    COALESCE(SUM(CASE WHEN i.invoice_type='sale_return' THEN -l.net ELSE l.net END)
                      - SUM(CASE WHEN i.invoice_type='sale_return' THEN -1 ELSE 1 END
                            * COALESCE(l.unit_cost_applied,0) * l.quantity_base),0)
               FROM invoices i
               JOIN invoice_lines l ON l.company_id = i.company_id AND l.invoice_id = i.id
               LEFT JOIN items it ON it.company_id = l.company_id AND it.id = l.item_id
               LEFT JOIN parties p ON p.company_id = i.company_id AND p.id = i.party_id
               JOIN warehouses w ON w.company_id = i.company_id AND w.id = i.warehouse_id
              WHERE i.company_id = $1 AND i.invoice_type IN ('sale','sale_return')
                AND i.status = 'posted' AND i.business_date BETWEEN $2 AND $3
              GROUP BY label"
        );
        let fetch = |from: NaiveDate, to: NaiveDate| {
            let sql = sql.clone();
            async move {
                sqlx::query_as::<_, (String, Decimal, Decimal, Decimal)>(&sql)
                    .bind(company_id)
                    .bind(from)
                    .bind(to)
                    .fetch_all(&self.pool)
                    .await
            }
        };
        let relabel = |rows: Vec<(String, Decimal, Decimal, Decimal)>| {
            rows.into_iter()
                .map(|(label, q, s, p)| {
                    let label = match group_by {
                        "month" => label
                            .parse::<usize>()
                            .ok()
                            .and_then(|m| MONTH_NAMES.get(m.wrapping_sub(1)))
                            .map(|name| name.to_string())
                            .unwrap_or(label),
                        "day" => format!("يوم {label}"),
                        _ => label,
                    };
                    (label, q, s, p)
                })
                .collect::<Vec<_>>()
        };
        let a = relabel(fetch(from_a, to_a).await?);
        let b = relabel(fetch(from_b, to_b).await?);
        let (rows, total) = merge_comparison(a, b);
        Ok(SalesComparison {
            group_by: group_by.to_string(),
            rows,
            total,
        })
    }

    /// Stock quantity and value per item as of the end of `date`,
    /// from historical movements at their recorded costs (signed
    /// total_cost), never today's average. For today this equals the
    /// current stock value up to rounding residuals.
    pub async fn stock_value_at(
        &self,
        company_id: Uuid,
        warehouse_id: Option<Uuid>,
        date: NaiveDate,
    ) -> DbResult<StockValueReport> {
        let rows: Vec<(String, String, String, String, Decimal, Decimal)> = sqlx::query_as(
            "SELECT w.name, it.name, it.sku, it.base_unit_name,
                    SUM(CASE WHEN m.kind='inbound' THEN m.quantity ELSE -m.quantity END),
                    SUM(CASE WHEN m.kind='inbound' THEN m.total_cost ELSE -m.total_cost END)
               FROM stock_movements m
               JOIN items it ON it.company_id = m.company_id AND it.id = m.item_id
               JOIN warehouses w ON w.company_id = m.company_id AND w.id = m.warehouse_id
              WHERE m.company_id = $1 AND m.business_date <= $2
                AND ($3::uuid IS NULL OR m.warehouse_id = $3)
              GROUP BY w.name, it.name, it.sku, it.base_unit_name
             HAVING SUM(CASE WHEN m.kind='inbound' THEN m.quantity ELSE -m.quantity END) <> 0
                 OR SUM(CASE WHEN m.kind='inbound' THEN m.total_cost ELSE -m.total_cost END) <> 0
              ORDER BY w.name, it.name",
        )
        .bind(company_id)
        .bind(date)
        .bind(warehouse_id)
        .fetch_all(&self.pool)
        .await?;
        let current_value: Decimal = sqlx::query_scalar(
            "SELECT COALESCE(SUM(quantity * average_cost), 0) FROM stock_positions
              WHERE company_id = $1 AND ($2::uuid IS NULL OR warehouse_id = $2)",
        )
        .bind(company_id)
        .bind(warehouse_id)
        .fetch_one(&self.pool)
        .await?;
        let items: Vec<StockValueRow> = rows
            .into_iter()
            .map(|(warehouse, name, sku, unit, quantity, value)| StockValueRow {
                warehouse,
                name,
                sku,
                unit,
                quantity,
                average_cost: if quantity.is_zero() {
                    Decimal::ZERO
                } else {
                    (value / quantity).round_dp(4)
                },
                value,
            })
            .collect();
        let total_value = items.iter().map(|r| r.value).sum();
        Ok(StockValueReport {
            date,
            total_value,
            current_value: current_value.round_dp(2),
            items,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StockValueRow {
    pub warehouse: String,
    pub name: String,
    pub sku: String,
    pub unit: String,
    pub quantity: Decimal,
    pub average_cost: Decimal,
    pub value: Decimal,
}

#[derive(Debug, Clone, Serialize)]
pub struct StockValueReport {
    pub date: NaiveDate,
    pub total_value: Decimal,
    /// Today's stock value for the same warehouse filter, so the
    /// caller can cross-check when date is today.
    pub current_value: Decimal,
    pub items: Vec<StockValueRow>,
}

#[cfg(test)]
mod comparison_tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn merge_computes_diff_and_percent() {
        let a = vec![
            ("ريد بول".into(), d("10"), d("650"), d("200")),
            ("جديد".into(), d("2"), d("100"), d("40")),
        ];
        let b = vec![
            ("ريد بول".into(), d("8"), d("520"), d("160")),
            ("قديم".into(), d("1"), d("50"), d("10")),
        ];
        let (rows, total) = merge_comparison(a, b);
        assert_eq!(rows.len(), 3);
        let red = rows.iter().find(|r| r.label == "ريد بول").unwrap();
        assert_eq!(red.sales_diff, d("130"));
        assert_eq!(red.sales_pct, Some(d("25.0")));
        assert_eq!(red.profit_pct, Some(d("25.0")));
        let new = rows.iter().find(|r| r.label == "جديد").unwrap();
        assert_eq!(new.sales_pct, None);
        let old = rows.iter().find(|r| r.label == "قديم").unwrap();
        assert_eq!(old.sales_pct, Some(d("-100.0")));
        assert_eq!(total.sales_a, d("750"));
        assert_eq!(total.sales_b, d("570"));
        assert_eq!(total.profit_a, d("240"));
    }
}
