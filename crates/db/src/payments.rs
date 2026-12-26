//! Receipt/payment vouchers with allocation to open invoices.
//! Unallocated remainder stays as a party advance: the journal moves the
//! full amount, allocations only reduce invoice remaining amounts.

use crate::models::Payment;
use crate::posting::{
    audit, check_period_lock, insert_journal, next_document_number, JournalInsert,
};
use crate::{Db, DbError, DbResult};
use chrono::NaiveDate;
use dokkan_core::accounting::{customer_receipt_entry, supplier_payment_entry, MoneyAccount};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AllocationInput {
    pub invoice_id: Uuid,
    pub amount: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostPayment {
    pub company_id: Uuid,
    pub branch_id: Uuid,
    pub party_id: Uuid,
    /// "receipt" (from customer) or "payment" (to supplier)
    pub kind: String,
    pub amount: Decimal,
    pub business_date: NaiveDate,
    /// "cash" | "bank" | "cheque" — cheque state machines are Phase 7 UI;
    /// the voucher records the method now.
    pub method: String,
    pub device_id: String,
    pub allocations: Vec<AllocationInput>,
    pub created_by: Option<Uuid>,
    #[serde(default)]
    pub client_uuid: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PostedPayment {
    pub payment_id: Uuid,
    pub document_number: String,
    pub amount: Decimal,
    pub allocated: Decimal,
    pub unallocated: Decimal,
}

impl Db {
    pub async fn post_payment(&self, input: &PostPayment) -> DbResult<PostedPayment> {
        if let Some(client_uuid) = input.client_uuid {
            let existing: Option<(Uuid, String, Decimal)> = sqlx::query_as(
                "SELECT id, document_number, amount FROM payments
                  WHERE company_id = $1 AND client_uuid = $2",
            )
            .bind(input.company_id)
            .bind(client_uuid)
            .fetch_optional(&self.pool)
            .await?;
            if let Some((payment_id, document_number, amount)) = existing {
                return Ok(PostedPayment {
                    payment_id,
                    document_number,
                    amount,
                    allocated: amount,
                    unallocated: Decimal::ZERO,
                });
            }
        }
        if input.amount <= Decimal::ZERO {
            return Err(DbError::Validation(
                "يجب أن يكون مبلغ السند موجبًا".into(),
            ));
        }
        let (expected_party_kind, expected_invoice_type, prefix) = match input.kind.as_str() {
            "receipt" => ("customer", "sale", "RCPT"),
            "payment" => ("supplier", "purchase", "PAY"),
            other => {
                return Err(DbError::Validation(format!(
                    "يجب أن يكون نوع السند قبضًا أو صرفًا، والقيمة {other}"
                )))
            }
        };
        if !["cash", "bank", "cheque"].contains(&input.method.as_str()) {
            return Err(DbError::Validation(format!(
                "يجب أن تكون الطريقة نقدية أو بنكية أو شيكًا، والقيمة {}",
                input.method
            )));
        }
        let allocated_total: Decimal = input.allocations.iter().map(|a| a.amount).sum();
        if allocated_total > input.amount {
            return Err(DbError::Validation(format!(
                "التخصيصات {allocated_total} تتجاوز مبلغ السند {}",
                input.amount
            )));
        }
        for allocation in &input.allocations {
            if allocation.amount <= Decimal::ZERO {
                return Err(DbError::Validation(
                    "يجب أن يكون مبلغ التخصيص موجبًا".into(),
                ));
            }
        }

        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, input.company_id, input.business_date).await?;

        let party_kind: String =
            sqlx::query_scalar("SELECT kind FROM parties WHERE company_id = $1 AND id = $2")
                .bind(input.company_id)
                .bind(input.party_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(DbError::NotFound("الطرف"))?;
        if party_kind != expected_party_kind {
            return Err(DbError::Validation(format!(
                "{} party must be a {expected_party_kind}, got {party_kind}",
                input.kind
            )));
        }

        // Lock allocated invoices in deterministic order and validate.
        let mut allocations = input.allocations.clone();
        allocations.sort_by_key(|a| a.invoice_id);
        for allocation in &allocations {
            let row: Option<(String, Option<Uuid>, Decimal, String)> = sqlx::query_as(
                "SELECT invoice_type, party_id, remaining_amount, status FROM invoices
                  WHERE company_id = $1 AND id = $2 FOR UPDATE",
            )
            .bind(input.company_id)
            .bind(allocation.invoice_id)
            .fetch_optional(&mut *tx)
            .await?;
            let (invoice_type, invoice_party, remaining, status) =
                row.ok_or(DbError::NotFound("الفاتورة"))?;
            // Opening-balance documents are open items for both sides.
            if invoice_type != expected_invoice_type
                && invoice_type != "opening_balance"
                && !(input.kind == "payment" && invoice_type == "expense")
            {
                return Err(DbError::Validation(format!(
                    "{} can only allocate to {expected_invoice_type} or opening_balance invoices, got {invoice_type}",
                    input.kind
                )));
            }
            if invoice_party != Some(input.party_id) {
                return Err(DbError::Validation(
                    "الفاتورة تخص طرفًا آخر".into(),
                ));
            }
            if status != "posted" {
                return Err(DbError::Validation("الفاتورة غير مسجلة".into()));
            }
            if allocation.amount > remaining {
                return Err(DbError::Validation(format!(
                    "التخصيص {} يتجاوز المتبقي من الفاتورة {remaining}",
                    allocation.amount
                )));
            }
        }

        let (sequence, document_number) = next_document_number(
            &mut tx,
            input.company_id,
            input.branch_id,
            &input.device_id,
            &input.kind,
            prefix,
        )
        .await?;

        let payment_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO payments (id, company_id, branch_id, party_id, kind, amount, business_date,
                method, device_id, sequence, document_number, created_by, client_uuid)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)",
        )
        .bind(payment_id)
        .bind(input.company_id)
        .bind(input.branch_id)
        .bind(input.party_id)
        .bind(&input.kind)
        .bind(input.amount)
        .bind(input.business_date)
        .bind(&input.method)
        .bind(&input.device_id)
        .bind(sequence)
        .bind(&document_number)
        .bind(input.created_by)
        .bind(input.client_uuid)
        .execute(&mut *tx)
        .await
        .map_err(DbError::map_conflict)?;

        for allocation in &allocations {
            sqlx::query(
                "INSERT INTO payment_allocations (company_id, payment_id, invoice_id, amount)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(input.company_id)
            .bind(payment_id)
            .bind(allocation.invoice_id)
            .bind(allocation.amount)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE invoices SET remaining_amount = remaining_amount - $3
                  WHERE company_id = $1 AND id = $2",
            )
            .bind(input.company_id)
            .bind(allocation.invoice_id)
            .bind(allocation.amount)
            .execute(&mut *tx)
            .await?;
        }

        // Bank/cheque vouchers never touch the physical drawer.
        let money = if input.method == "cash" {
            MoneyAccount::Cash
        } else {
            MoneyAccount::Bank
        };
        let entry = if input.kind == "receipt" {
            customer_receipt_entry(input.amount, money)?
        } else {
            supplier_payment_entry(input.amount, money)?
        };
        insert_journal(
            &mut tx,
            JournalInsert {
                company_id: input.company_id,
                business_date: input.business_date,
                memo: &format!("{} {}", input.kind, document_number),
                document_type: &input.kind,
                document_id: payment_id,
                created_by: input.created_by,
                entry: &entry,
                party_id: Some(input.party_id),
            },
        )
        .await?;

        audit(
            &mut tx,
            input.company_id,
            input.created_by,
            "payment.posted",
            "payment",
            payment_id,
            serde_json::json!({
                "document_number": document_number,
                "kind": input.kind,
                "amount": input.amount.to_string(),
            }),
        )
        .await?;

        tx.commit().await?;
        Ok(PostedPayment {
            payment_id,
            document_number,
            amount: input.amount,
            allocated: allocated_total,
            unallocated: input.amount - allocated_total,
        })
    }

    pub async fn list_payments(
        &self,
        company_id: Uuid,
        party_id: Option<Uuid>,
    ) -> DbResult<Vec<Payment>> {
        Ok(sqlx::query_as::<_, Payment>(
            "SELECT * FROM payments
              WHERE company_id = $1 AND ($2::uuid IS NULL OR party_id = $2)
              ORDER BY business_date DESC, created_at DESC",
        )
        .bind(company_id)
        .bind(party_id)
        .fetch_all(&self.pool)
        .await?)
    }
}
