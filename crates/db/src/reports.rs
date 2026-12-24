//! Party statement and debt aging, derived from the journal and open
//! invoices, calculated by dokkan-core.

use crate::{day_number, Db, DbError, DbResult};
use chrono::NaiveDate;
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

impl Db {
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
                AND (($2::uuid IS NULL AND p.kind = 'customer' AND i.invoice_type = 'sale')
                     OR (i.party_id = $2
                         AND ((p.kind = 'customer' AND i.invoice_type = 'sale')
                              OR (p.kind = 'supplier' AND i.invoice_type = 'purchase'))))",
        )
        .bind(company_id)
        .bind(party_id)
        .fetch_all(&self.pool)
        .await?;
        let open_items: Vec<OpenItem> = rows
            .into_iter()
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
            sqlx::Error::RowNotFound => DbError::NotFound("journal"),
            other => DbError::Sqlx(other),
        })?;
        Ok(rows)
    }
}
