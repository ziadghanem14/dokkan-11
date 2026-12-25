//! Phase 7 subset: expenses, cheques, cashier shifts.
//! All journal shapes come from dokkan-core (expense_entry, cheque state
//! machines); this module persists documents + journal atomically.

use crate::posting::{
    audit, check_period_lock, insert_journal, DiscountInput, InvoiceKind, JournalInsert,
    PostInvoice, PostInvoiceLine,
};
use crate::{Db, DbError, DbResult};
use chrono::{DateTime, NaiveDate, Utc};
use dokkan_core::accounting::{expense_entry, JournalEntry, Settlement};
use dokkan_core::cheques::{
    IncomingCheque, IncomingChequeState, OutgoingCheque, OutgoingChequeState,
};
use dokkan_core::parties::PartyId;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Expenses
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Expense {
    pub id: Uuid,
    pub company_id: Uuid,
    pub branch_id: Uuid,
    pub category: String,
    pub amount: Decimal,
    pub settlement: String,
    pub party_id: Option<Uuid>,
    pub party_name: Option<String>,
    pub business_date: NaiveDate,
    pub note: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewExpense {
    pub branch_id: Uuid,
    pub category: String,
    pub amount: Decimal,
    /// "cash" or "credit" (credit needs a supplier party_id).
    pub settlement: String,
    pub party_id: Option<Uuid>,
    pub business_date: NaiveDate,
    #[serde(default)]
    pub note: String,
}

// ---------------------------------------------------------------------------
// Cheques
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Cheque {
    pub id: Uuid,
    pub company_id: Uuid,
    pub direction: String,
    pub party_id: Uuid,
    pub party_name: String,
    pub cheque_number: String,
    pub bank: String,
    pub amount: Decimal,
    pub due_date: NaiveDate,
    pub state: String,
    pub note: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewCheque {
    /// "in" from a customer, "out" to a supplier.
    pub direction: String,
    pub party_id: Uuid,
    #[serde(default)]
    pub cheque_number: String,
    #[serde(default)]
    pub bank: String,
    pub amount: Decimal,
    pub due_date: NaiveDate,
    pub business_date: NaiveDate,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChequeTransition {
    /// deposit | postpone | clear | bounce | pay
    pub action: String,
    pub due_date: Option<NaiveDate>,
    pub business_date: NaiveDate,
}

fn incoming_state(state: &str) -> DbResult<IncomingChequeState> {
    Ok(match state {
        "received" => IncomingChequeState::Received,
        "deposited" => IncomingChequeState::Deposited,
        "cleared" => IncomingChequeState::Cleared,
        "bounced" => IncomingChequeState::Bounced,
        "postponed" => IncomingChequeState::Postponed,
        other => return Err(DbError::Validation(format!("حالة شيك غير معروفة: {other}"))),
    })
}

fn incoming_state_str(state: IncomingChequeState) -> &'static str {
    match state {
        IncomingChequeState::Received => "received",
        IncomingChequeState::Deposited => "deposited",
        IncomingChequeState::Cleared => "cleared",
        IncomingChequeState::Bounced => "bounced",
        IncomingChequeState::Postponed => "postponed",
    }
}

fn outgoing_state(state: &str) -> DbResult<OutgoingChequeState> {
    Ok(match state {
        "issued" => OutgoingChequeState::Issued,
        "paid" => OutgoingChequeState::Paid,
        "bounced" => OutgoingChequeState::Bounced,
        other => return Err(DbError::Validation(format!("حالة شيك غير معروفة: {other}"))),
    })
}

fn outgoing_state_str(state: OutgoingChequeState) -> &'static str {
    match state {
        OutgoingChequeState::Issued => "issued",
        OutgoingChequeState::Paid => "paid",
        OutgoingChequeState::Bounced => "bounced",
    }
}

// ---------------------------------------------------------------------------
// Shifts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Shift {
    pub id: Uuid,
    pub company_id: Uuid,
    pub branch_id: Uuid,
    pub status: String,
    pub opening_cash: Decimal,
    pub opened_at: DateTime<Utc>,
    pub counted_cash: Option<Decimal>,
    pub expected_cash: Option<Decimal>,
    pub difference: Option<Decimal>,
    pub note: String,
    pub closed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CashMovement {
    pub document_type: String,
    pub amount: Decimal,
}

#[derive(Debug, Clone, Serialize)]
pub struct CurrentShift {
    pub shift: Shift,
    pub expected_cash: Decimal,
    pub movements: Vec<CashMovement>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OpenShift {
    pub branch_id: Uuid,
    pub opening_cash: Decimal,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CloseShift {
    pub counted_cash: Decimal,
    #[serde(default)]
    pub note: String,
}

impl Db {
    // -- expenses -----------------------------------------------------------

    pub async fn create_expense(
        &self,
        company_id: Uuid,
        created_by: Option<Uuid>,
        new: &NewExpense,
    ) -> DbResult<Expense> {
        if new.category.trim().is_empty() {
            return Err(DbError::Validation("اختر بند المصروف".into()));
        }
        if new.amount <= Decimal::ZERO {
            return Err(DbError::Validation(
                "يجب أن يكون مبلغ المصروف أكبر من صفر".into(),
            ));
        }
        let settlement = match new.settlement.as_str() {
            "cash" => Settlement::Cash,
            "credit" => Settlement::Credit,
            other => {
                return Err(DbError::Validation(format!(
                    "يجب أن يكون السداد نقديًا أو آجلًا، والقيمة {other}"
                )))
            }
        };
        if settlement == Settlement::Credit && new.party_id.is_none() {
            return Err(DbError::Validation("يجب ربط المصروف الآجل بمورد".into()));
        }

        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, new.business_date).await?;
        if let Some(party_id) = new.party_id {
            let kind: Option<String> =
                sqlx::query_scalar("SELECT kind FROM parties WHERE company_id = $1 AND id = $2")
                    .bind(company_id)
                    .bind(party_id)
                    .fetch_optional(&mut *tx)
                    .await?;
            match kind.as_deref() {
                Some("supplier") => {}
                Some(_) => {
                    return Err(DbError::Validation(
                        "يُربط المصروف الآجل بمورد لا بعميل".into(),
                    ))
                }
                None => return Err(DbError::NotFound("الطرف")),
            }
        }

        let expense_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO expenses (id, company_id, branch_id, category, amount, settlement,
                party_id, business_date, note, created_by)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        )
        .bind(expense_id)
        .bind(company_id)
        .bind(new.branch_id)
        .bind(new.category.trim())
        .bind(new.amount)
        .bind(&new.settlement)
        .bind(new.party_id)
        .bind(new.business_date)
        .bind(&new.note)
        .bind(created_by)
        .execute(&mut *tx)
        .await
        .map_err(DbError::map_conflict)?;

        let entry = expense_entry(new.amount, settlement)
            .map_err(|e| DbError::Validation(e.to_string()))?;
        insert_journal(
            &mut tx,
            JournalInsert {
                company_id,
                business_date: new.business_date,
                memo: &format!("مصروف {}", new.category.trim()),
                document_type: "expense",
                document_id: expense_id,
                created_by,
                entry: &entry,
                party_id: new.party_id,
            },
        )
        .await?;
        audit(
            &mut tx,
            company_id,
            created_by,
            "expense.created",
            "expense",
            expense_id,
            serde_json::json!({ "category": new.category, "amount": new.amount.to_string() }),
        )
        .await?;
        tx.commit().await?;
        self.get_expense(company_id, expense_id).await
    }

    pub async fn get_expense(&self, company_id: Uuid, expense_id: Uuid) -> DbResult<Expense> {
        sqlx::query_as::<_, Expense>(
            "SELECT e.*, p.name AS party_name FROM expenses e
               LEFT JOIN parties p ON p.company_id = e.company_id AND p.id = e.party_id
              WHERE e.company_id = $1 AND e.id = $2",
        )
        .bind(company_id)
        .bind(expense_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound("المصروف"))
    }

    pub async fn list_expenses(
        &self,
        company_id: Uuid,
        from: Option<NaiveDate>,
        to: Option<NaiveDate>,
    ) -> DbResult<Vec<Expense>> {
        Ok(sqlx::query_as::<_, Expense>(
            "SELECT e.*, p.name AS party_name FROM expenses e
               LEFT JOIN parties p ON p.company_id = e.company_id AND p.id = e.party_id
              WHERE e.company_id = $1
                AND ($2::date IS NULL OR e.business_date >= $2)
                AND ($3::date IS NULL OR e.business_date <= $3)
              ORDER BY e.business_date DESC, e.created_at DESC
              LIMIT 300",
        )
        .bind(company_id)
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await?)
    }

    // -- cheques ------------------------------------------------------------

    pub async fn create_cheque(
        &self,
        company_id: Uuid,
        created_by: Option<Uuid>,
        new: &NewCheque,
    ) -> DbResult<Cheque> {
        if new.amount <= Decimal::ZERO {
            return Err(DbError::Validation(
                "يجب أن يكون مبلغ الشيك أكبر من صفر".into(),
            ));
        }
        let expected_kind = match new.direction.as_str() {
            "in" => "customer",
            "out" => "supplier",
            other => {
                return Err(DbError::Validation(format!(
                    "يجب أن يكون الاتجاه واردًا أو صادرًا، والقيمة {other}"
                )))
            }
        };

        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, new.business_date).await?;
        let kind: Option<String> =
            sqlx::query_scalar("SELECT kind FROM parties WHERE company_id = $1 AND id = $2")
                .bind(company_id)
                .bind(new.party_id)
                .fetch_optional(&mut *tx)
                .await?;
        match kind.as_deref() {
            Some(kind) if kind == expected_kind => {}
            Some(_) => {
                return Err(DbError::Validation(if new.direction == "in" {
                    "الشيك الوارد يكون من عميل".into()
                } else {
                    "الشيك الصادر يكون لمورد".into()
                }))
            }
            None => return Err(DbError::NotFound("الطرف")),
        }

        let party = PartyId(new.party_id.as_u128());
        let due_day = new
            .due_date
            .signed_duration_since(NaiveDate::default())
            .num_days();
        let (state, entry) = if new.direction == "in" {
            let (cheque, entry) = IncomingCheque::receive(party, new.amount, due_day)
                .map_err(|e| DbError::Validation(e.to_string()))?;
            (incoming_state_str(cheque.state), entry)
        } else {
            let (cheque, entry) = OutgoingCheque::issue(party, new.amount, due_day)
                .map_err(|e| DbError::Validation(e.to_string()))?;
            (outgoing_state_str(cheque.state), entry)
        };

        let cheque_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO cheques (id, company_id, direction, party_id, cheque_number, bank,
                amount, due_date, state, note, created_by)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
        )
        .bind(cheque_id)
        .bind(company_id)
        .bind(&new.direction)
        .bind(new.party_id)
        .bind(&new.cheque_number)
        .bind(&new.bank)
        .bind(new.amount)
        .bind(new.due_date)
        .bind(state)
        .bind(&new.note)
        .bind(created_by)
        .execute(&mut *tx)
        .await
        .map_err(DbError::map_conflict)?;

        insert_journal(
            &mut tx,
            JournalInsert {
                company_id,
                business_date: new.business_date,
                memo: if new.direction == "in" {
                    "شيك وارد"
                } else {
                    "شيك صادر"
                },
                document_type: "cheque",
                document_id: cheque_id,
                created_by,
                entry: &entry,
                party_id: Some(new.party_id),
            },
        )
        .await?;
        audit(
            &mut tx,
            company_id,
            created_by,
            "cheque.created",
            "cheque",
            cheque_id,
            serde_json::json!({ "direction": new.direction, "amount": new.amount.to_string() }),
        )
        .await?;
        tx.commit().await?;
        self.get_cheque(company_id, cheque_id).await
    }

    pub async fn get_cheque(&self, company_id: Uuid, cheque_id: Uuid) -> DbResult<Cheque> {
        sqlx::query_as::<_, Cheque>(
            "SELECT c.*, p.name AS party_name FROM cheques c
               JOIN parties p ON p.company_id = c.company_id AND p.id = c.party_id
              WHERE c.company_id = $1 AND c.id = $2",
        )
        .bind(company_id)
        .bind(cheque_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound("الشيك"))
    }

    pub async fn list_cheques(
        &self,
        company_id: Uuid,
        direction: Option<&str>,
    ) -> DbResult<Vec<Cheque>> {
        Ok(sqlx::query_as::<_, Cheque>(
            "SELECT c.*, p.name AS party_name FROM cheques c
               JOIN parties p ON p.company_id = c.company_id AND p.id = c.party_id
              WHERE c.company_id = $1 AND ($2::text IS NULL OR c.direction = $2)
              ORDER BY c.due_date, c.created_at
              LIMIT 300",
        )
        .bind(company_id)
        .bind(direction)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn transition_cheque(
        &self,
        company_id: Uuid,
        cheque_id: Uuid,
        created_by: Option<Uuid>,
        transition: &ChequeTransition,
    ) -> DbResult<Cheque> {
        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, transition.business_date).await?;
        #[derive(FromRow)]
        struct Row {
            direction: String,
            party_id: Uuid,
            amount: Decimal,
            due_date: NaiveDate,
            state: String,
        }
        let row = sqlx::query_as::<_, Row>(
            "SELECT direction, party_id, amount, due_date, state FROM cheques
              WHERE company_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(company_id)
        .bind(cheque_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound("الشيك"))?;

        let party = PartyId(row.party_id.as_u128());
        let due_day = row
            .due_date
            .signed_duration_since(NaiveDate::default())
            .num_days();
        let mut new_due_date = row.due_date;
        let (new_state, entry): (&str, Option<JournalEntry>) = if row.direction == "in" {
            let mut cheque = IncomingCheque {
                party_id: party,
                amount: row.amount,
                due_day,
                state: incoming_state(&row.state)?,
            };
            let entry = match transition.action.as_str() {
                "deposit" => {
                    cheque
                        .deposit()
                        .map_err(|e| DbError::Validation(e.to_string()))?;
                    None
                }
                "postpone" => {
                    let due = transition
                        .due_date
                        .ok_or_else(|| DbError::Validation("اختر تاريخ الاستحقاق الجديد".into()))?;
                    cheque
                        .postpone(due.signed_duration_since(NaiveDate::default()).num_days())
                        .map_err(|e| DbError::Validation(e.to_string()))?;
                    new_due_date = due;
                    None
                }
                "clear" => Some(
                    cheque
                        .clear()
                        .map_err(|e| DbError::Validation(e.to_string()))?,
                ),
                "bounce" => Some(
                    cheque
                        .bounce()
                        .map_err(|e| DbError::Validation(e.to_string()))?,
                ),
                other => {
                    return Err(DbError::Validation(format!(
                        "الإجراء {other} غير صالح لشيك وارد"
                    )))
                }
            };
            (incoming_state_str(cheque.state), entry)
        } else {
            let mut cheque = OutgoingCheque {
                party_id: party,
                amount: row.amount,
                due_day,
                state: outgoing_state(&row.state)?,
            };
            let entry = match transition.action.as_str() {
                "pay" => Some(
                    cheque
                        .pay()
                        .map_err(|e| DbError::Validation(e.to_string()))?,
                ),
                "bounce" => Some(
                    cheque
                        .bounce()
                        .map_err(|e| DbError::Validation(e.to_string()))?,
                ),
                other => {
                    return Err(DbError::Validation(format!(
                        "الإجراء {other} غير صالح لشيك صادر"
                    )))
                }
            };
            (outgoing_state_str(cheque.state), entry)
        };

        sqlx::query(
            "UPDATE cheques SET state = $3, due_date = $4, updated_at = now()
              WHERE company_id = $1 AND id = $2",
        )
        .bind(company_id)
        .bind(cheque_id)
        .bind(new_state)
        .bind(new_due_date)
        .execute(&mut *tx)
        .await?;

        if let Some(entry) = &entry {
            insert_journal(
                &mut tx,
                JournalInsert {
                    company_id,
                    business_date: transition.business_date,
                    memo: &format!("شيك: {}", transition.action),
                    document_type: "cheque",
                    document_id: cheque_id,
                    created_by,
                    entry,
                    party_id: Some(row.party_id),
                },
            )
            .await?;
        }
        audit(
            &mut tx,
            company_id,
            created_by,
            "cheque.transition",
            "cheque",
            cheque_id,
            serde_json::json!({ "action": transition.action, "state": new_state }),
        )
        .await?;
        tx.commit().await?;
        self.get_cheque(company_id, cheque_id).await
    }

    // -- shifts -------------------------------------------------------------

    pub async fn open_shift(
        &self,
        company_id: Uuid,
        opened_by: Option<Uuid>,
        open: &OpenShift,
    ) -> DbResult<Shift> {
        if open.opening_cash < Decimal::ZERO {
            return Err(DbError::Validation(
                "لا يجوز أن يكون رصيد بداية الوردية سالبًا".into(),
            ));
        }
        sqlx::query_as::<_, Shift>(
            "INSERT INTO shifts (id, company_id, branch_id, opening_cash, opened_by)
             VALUES ($1,$2,$3,$4,$5) RETURNING *",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(open.branch_id)
        .bind(open.opening_cash)
        .bind(opened_by)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| match DbError::map_conflict(e) {
            DbError::Conflict(_) => {
                DbError::Validation("توجد وردية مفتوحة أصلًا في هذا الفرع، أغلقها أولًا".into())
            }
            other => other,
        })
    }

    async fn cash_movements(
        &self,
        company_id: Uuid,
        since: DateTime<Utc>,
        until: Option<DateTime<Utc>>,
    ) -> DbResult<Vec<CashMovement>> {
        let rows: Vec<(String, Decimal)> = sqlx::query_as(
            "SELECT COALESCE(e.document_type, 'other'),
                    COALESCE(SUM(l.debit - l.credit), 0)
               FROM journal_lines l
               JOIN journal_entries e
                 ON e.company_id = l.company_id AND e.id = l.entry_id
              WHERE l.company_id = $1 AND l.account_code = '101'
                AND e.created_at > $2
                AND ($3::timestamptz IS NULL OR e.created_at <= $3)
              GROUP BY e.document_type
              ORDER BY 2 DESC",
        )
        .bind(company_id)
        .bind(since)
        .bind(until)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(document_type, amount)| CashMovement {
                document_type,
                amount,
            })
            .collect())
    }

    pub async fn current_shift(
        &self,
        company_id: Uuid,
        branch_id: Uuid,
    ) -> DbResult<Option<CurrentShift>> {
        let shift = sqlx::query_as::<_, Shift>(
            "SELECT * FROM shifts
              WHERE company_id = $1 AND branch_id = $2 AND status = 'open'",
        )
        .bind(company_id)
        .bind(branch_id)
        .fetch_optional(&self.pool)
        .await?;
        match shift {
            None => Ok(None),
            Some(shift) => {
                let movements = self
                    .cash_movements(company_id, shift.opened_at, None)
                    .await?;
                let expected_cash =
                    shift.opening_cash + movements.iter().map(|m| m.amount).sum::<Decimal>();
                Ok(Some(CurrentShift {
                    shift,
                    expected_cash,
                    movements,
                }))
            }
        }
    }

    pub async fn close_shift(
        &self,
        company_id: Uuid,
        shift_id: Uuid,
        closed_by: Option<Uuid>,
        close: &CloseShift,
    ) -> DbResult<Shift> {
        if close.counted_cash < Decimal::ZERO {
            return Err(DbError::Validation(
                "لا يجوز أن يكون المبلغ المعدود سالبًا".into(),
            ));
        }
        let shift = sqlx::query_as::<_, Shift>(
            "SELECT * FROM shifts WHERE company_id = $1 AND id = $2 AND status = 'open'",
        )
        .bind(company_id)
        .bind(shift_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound("وردية مفتوحة"))?;
        let closed_at = Utc::now();
        let movements = self
            .cash_movements(company_id, shift.opened_at, Some(closed_at))
            .await?;
        let expected_cash =
            shift.opening_cash + movements.iter().map(|m| m.amount).sum::<Decimal>();
        let difference = close.counted_cash - expected_cash;
        sqlx::query_as::<_, Shift>(
            "UPDATE shifts SET status = 'closed', counted_cash = $3, expected_cash = $4,
                    difference = $5, note = $6, closed_by = $7, closed_at = $8
              WHERE company_id = $1 AND id = $2 AND status = 'open'
              RETURNING *",
        )
        .bind(company_id)
        .bind(shift_id)
        .bind(close.counted_cash)
        .bind(expected_cash)
        .bind(difference)
        .bind(&close.note)
        .bind(closed_by)
        .bind(closed_at)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound("وردية مفتوحة"))
    }

    pub async fn list_shifts(&self, company_id: Uuid, branch_id: Uuid) -> DbResult<Vec<Shift>> {
        Ok(sqlx::query_as::<_, Shift>(
            "SELECT * FROM shifts WHERE company_id = $1 AND branch_id = $2
              ORDER BY opened_at DESC LIMIT 60",
        )
        .bind(company_id)
        .bind(branch_id)
        .fetch_all(&self.pool)
        .await?)
    }
}

// ---------------------------------------------------------------------------
// Installment plans (تقسيط حساب عميل)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct InstallmentPlan {
    pub id: Uuid,
    pub company_id: Uuid,
    pub party_id: Uuid,
    pub party_name: String,
    pub total: Decimal,
    pub down_payment: Decimal,
    pub interest_percent: Decimal,
    pub interest_amount: Decimal,
    pub note: String,
    pub business_date: NaiveDate,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct InstallmentRow {
    pub id: Uuid,
    pub plan_id: Uuid,
    pub sequence: i32,
    pub due_date: NaiveDate,
    pub amount: Decimal,
    pub paid_amount: Decimal,
    pub paid_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanWithInstallments {
    pub plan: InstallmentPlan,
    pub installments: Vec<InstallmentRow>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewInstallmentPlan {
    pub party_id: Uuid,
    /// Amount the customer owes that is being scheduled.
    pub total: Decimal,
    pub down_payment: Decimal,
    pub count: u32,
    pub interest_percent: Decimal,
    pub first_due_date: NaiveDate,
    pub business_date: NaiveDate,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PayInstallment {
    /// Defaults to the remaining amount of the installment.
    pub amount: Option<Decimal>,
    pub business_date: NaiveDate,
}

impl Db {
    pub async fn create_installment_plan(
        &self,
        company_id: Uuid,
        created_by: Option<Uuid>,
        new: &NewInstallmentPlan,
    ) -> DbResult<PlanWithInstallments> {
        use dokkan_core::accounting::{Account, JournalLine};
        use dokkan_core::cheques::installment_schedule;

        if new.count == 0 || new.count > 120 {
            return Err(DbError::Validation(
                "يجب أن يكون عدد الأقساط من 1 إلى 120".into(),
            ));
        }
        let first_due_day = new
            .first_due_date
            .signed_duration_since(NaiveDate::default())
            .num_days();
        let schedule = installment_schedule(
            new.total,
            new.down_payment,
            new.count,
            new.interest_percent,
            first_due_day,
            30,
        )
        .map_err(|e| DbError::Validation(e.to_string()))?;
        let payable: Decimal = schedule.iter().map(|i| i.amount).sum();
        let interest_amount = payable - (new.total - new.down_payment);

        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, new.business_date).await?;
        let kind: Option<String> =
            sqlx::query_scalar("SELECT kind FROM parties WHERE company_id = $1 AND id = $2")
                .bind(company_id)
                .bind(new.party_id)
                .fetch_optional(&mut *tx)
                .await?;
        match kind.as_deref() {
            Some("customer") => {}
            Some(_) => return Err(DbError::Validation("التقسيط للعملاء فقط".into())),
            None => return Err(DbError::NotFound("الطرف")),
        }

        let plan_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO installment_plans (id, company_id, party_id, total, down_payment,
                interest_percent, interest_amount, note, business_date, created_by)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
        )
        .bind(plan_id)
        .bind(company_id)
        .bind(new.party_id)
        .bind(new.total)
        .bind(new.down_payment)
        .bind(new.interest_percent)
        .bind(interest_amount)
        .bind(&new.note)
        .bind(new.business_date)
        .bind(created_by)
        .execute(&mut *tx)
        .await
        .map_err(DbError::map_conflict)?;
        for installment in &schedule {
            let due_date = NaiveDate::default() + chrono::Duration::days(installment.due_day);
            sqlx::query(
                "INSERT INTO installments (id, company_id, plan_id, sequence, due_date, amount)
                 VALUES ($1,$2,$3,$4,$5,$6)",
            )
            .bind(Uuid::now_v7())
            .bind(company_id)
            .bind(plan_id)
            .bind(installment.sequence as i32)
            .bind(due_date)
            .bind(installment.amount)
            .execute(&mut *tx)
            .await?;
        }

        // Interest is added to what the customer owes (income), the down
        // payment is cash received against the receivable now.
        let mut lines = Vec::new();
        if interest_amount > Decimal::ZERO {
            lines.push(JournalLine::debit(Account::Receivables, interest_amount));
            lines.push(JournalLine::credit(Account::OtherIncome, interest_amount));
        }
        if new.down_payment > Decimal::ZERO {
            lines.push(JournalLine::debit(Account::Cash, new.down_payment));
            lines.push(JournalLine::credit(Account::Receivables, new.down_payment));
        }
        if !lines.is_empty() {
            let entry = JournalEntry::new(lines).map_err(|e| DbError::Validation(e.to_string()))?;
            insert_journal(
                &mut tx,
                JournalInsert {
                    company_id,
                    business_date: new.business_date,
                    memo: "خطة تقسيط",
                    document_type: "installment_plan",
                    document_id: plan_id,
                    created_by,
                    entry: &entry,
                    party_id: Some(new.party_id),
                },
            )
            .await?;
        }
        audit(
            &mut tx,
            company_id,
            created_by,
            "installment_plan.created",
            "installment_plan",
            plan_id,
            serde_json::json!({ "total": new.total.to_string(), "count": new.count }),
        )
        .await?;
        tx.commit().await?;
        self.get_installment_plan(company_id, plan_id).await
    }

    pub async fn get_installment_plan(
        &self,
        company_id: Uuid,
        plan_id: Uuid,
    ) -> DbResult<PlanWithInstallments> {
        let plan = sqlx::query_as::<_, InstallmentPlan>(
            "SELECT p.*, pa.name AS party_name FROM installment_plans p
               JOIN parties pa ON pa.company_id = p.company_id AND pa.id = p.party_id
              WHERE p.company_id = $1 AND p.id = $2",
        )
        .bind(company_id)
        .bind(plan_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound("خطة التقسيط"))?;
        let installments = sqlx::query_as::<_, InstallmentRow>(
            "SELECT id, plan_id, sequence, due_date, amount, paid_amount, paid_at
               FROM installments WHERE company_id = $1 AND plan_id = $2 ORDER BY sequence",
        )
        .bind(company_id)
        .bind(plan_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(PlanWithInstallments { plan, installments })
    }

    pub async fn list_installment_plans(
        &self,
        company_id: Uuid,
    ) -> DbResult<Vec<PlanWithInstallments>> {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT id FROM installment_plans WHERE company_id = $1 ORDER BY created_at DESC LIMIT 100",
        )
        .bind(company_id)
        .fetch_all(&self.pool)
        .await?;
        let mut plans = Vec::with_capacity(ids.len());
        for id in ids {
            plans.push(self.get_installment_plan(company_id, id).await?);
        }
        Ok(plans)
    }

    pub async fn pay_installment(
        &self,
        company_id: Uuid,
        installment_id: Uuid,
        created_by: Option<Uuid>,
        pay: &PayInstallment,
    ) -> DbResult<InstallmentRow> {
        use dokkan_core::accounting::{Account, JournalLine};
        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, pay.business_date).await?;
        #[derive(FromRow)]
        struct Row {
            plan_id: Uuid,
            party_id: Uuid,
            amount: Decimal,
            paid_amount: Decimal,
        }
        let row = sqlx::query_as::<_, Row>(
            "SELECT i.plan_id, p.party_id, i.amount, i.paid_amount
               FROM installments i
               JOIN installment_plans p ON p.company_id = i.company_id AND p.id = i.plan_id
              WHERE i.company_id = $1 AND i.id = $2 FOR UPDATE OF i",
        )
        .bind(company_id)
        .bind(installment_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound("القسط"))?;
        let remaining = row.amount - row.paid_amount;
        if remaining <= Decimal::ZERO {
            return Err(DbError::Validation("هذا القسط مدفوع بالكامل أصلًا".into()));
        }
        let amount = pay.amount.unwrap_or(remaining);
        if amount <= Decimal::ZERO || amount > remaining {
            return Err(DbError::Validation(format!(
                "يجب أن يكون المبلغ أكبر من صفر وألا يزيد على المتبقي {remaining}"
            )));
        }
        let fully_paid = row.paid_amount + amount >= row.amount;
        let updated = sqlx::query_as::<_, InstallmentRow>(
            "UPDATE installments
                SET paid_amount = paid_amount + $3,
                    paid_at = CASE WHEN $4 THEN now() ELSE paid_at END
              WHERE company_id = $1 AND id = $2
              RETURNING id, plan_id, sequence, due_date, amount, paid_amount, paid_at",
        )
        .bind(company_id)
        .bind(installment_id)
        .bind(amount)
        .bind(fully_paid)
        .fetch_one(&mut *tx)
        .await?;

        let entry = JournalEntry::new(vec![
            JournalLine::debit(Account::Cash, amount),
            JournalLine::credit(Account::Receivables, amount),
        ])
        .map_err(|e| DbError::Validation(e.to_string()))?;
        insert_journal(
            &mut tx,
            JournalInsert {
                company_id,
                business_date: pay.business_date,
                memo: "سداد قسط",
                document_type: "installment_payment",
                document_id: row.plan_id,
                created_by,
                entry: &entry,
                party_id: Some(row.party_id),
            },
        )
        .await?;
        audit(
            &mut tx,
            company_id,
            created_by,
            "installment.paid",
            "installment",
            installment_id,
            serde_json::json!({ "amount": amount.to_string() }),
        )
        .await?;
        tx.commit().await?;
        Ok(updated)
    }
}

// ---------------------------------------------------------------------------
// Drawer cash in/out (سحب وإيداع خزنة) — owner drawings, not expenses
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct DrawerMovement {
    pub id: Uuid,
    pub company_id: Uuid,
    pub branch_id: Uuid,
    pub direction: String,
    pub amount: Decimal,
    pub reason: String,
    pub note: String,
    pub business_date: NaiveDate,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewDrawerMovement {
    pub branch_id: Uuid,
    /// "out" money leaves the drawer to the owner, "in" owner deposits.
    pub direction: String,
    pub amount: Decimal,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub note: String,
    pub business_date: NaiveDate,
}

// ---------------------------------------------------------------------------
// Stock count adjustment + warehouse transfer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct StockAdjustment {
    pub warehouse_id: Uuid,
    pub item_id: Uuid,
    pub counted_quantity: Decimal,
    pub business_date: NaiveDate,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdjustmentResult {
    pub item_id: Uuid,
    pub before: Decimal,
    pub counted: Decimal,
    pub difference: Decimal,
    pub value: Decimal,
    /// Shortage counts are invoiced automatically as a cash sale at the
    /// selling price; these carry that invoice back to the UI.
    pub invoice_id: Option<Uuid>,
    pub invoice_number: Option<String>,
    pub unit_price: Option<Decimal>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StockTransfer {
    pub from_warehouse_id: Uuid,
    pub to_warehouse_id: Uuid,
    pub item_id: Uuid,
    pub quantity: Decimal,
    pub business_date: NaiveDate,
}

impl Db {
    pub async fn create_drawer_movement(
        &self,
        company_id: Uuid,
        created_by: Option<Uuid>,
        new: &NewDrawerMovement,
    ) -> DbResult<DrawerMovement> {
        use dokkan_core::accounting::{Account, JournalLine};
        if new.amount <= Decimal::ZERO {
            return Err(DbError::Validation("يجب أن يكون المبلغ أكبر من صفر".into()));
        }
        if !matches!(new.direction.as_str(), "in" | "out") {
            return Err(DbError::Validation("يجب أن يكون الاتجاه واردًا أو صادرًا".into()));
        }
        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, new.business_date).await?;
        let movement_id = Uuid::now_v7();
        let movement = sqlx::query_as::<_, DrawerMovement>(
            "INSERT INTO drawer_movements (id, company_id, branch_id, direction, amount,
                reason, note, business_date, created_by)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING *",
        )
        .bind(movement_id)
        .bind(company_id)
        .bind(new.branch_id)
        .bind(&new.direction)
        .bind(new.amount)
        .bind(new.reason.trim())
        .bind(&new.note)
        .bind(new.business_date)
        .bind(created_by)
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::map_conflict)?;

        let entry = if new.direction == "out" {
            JournalEntry::new(vec![
                JournalLine::debit(Account::OwnerDrawings, new.amount),
                JournalLine::credit(Account::Cash, new.amount),
            ])
        } else {
            JournalEntry::new(vec![
                JournalLine::debit(Account::Cash, new.amount),
                JournalLine::credit(Account::OwnerDrawings, new.amount),
            ])
        }
        .map_err(|e| DbError::Validation(e.to_string()))?;
        insert_journal(
            &mut tx,
            JournalInsert {
                company_id,
                business_date: new.business_date,
                memo: if new.direction == "out" {
                    "سحب من الخزنة"
                } else {
                    "إيداع في الخزنة"
                },
                document_type: "drawer_movement",
                document_id: movement_id,
                created_by,
                entry: &entry,
                party_id: None,
            },
        )
        .await?;
        audit(
            &mut tx,
            company_id,
            created_by,
            "drawer_movement.created",
            "drawer_movement",
            movement_id,
            serde_json::json!({
                "direction": new.direction,
                "amount": new.amount.to_string(),
                "reason": new.reason,
            }),
        )
        .await?;
        tx.commit().await?;
        Ok(movement)
    }

    pub async fn list_drawer_movements(
        &self,
        company_id: Uuid,
        branch_id: Uuid,
    ) -> DbResult<Vec<DrawerMovement>> {
        Ok(sqlx::query_as::<_, DrawerMovement>(
            "SELECT * FROM drawer_movements
              WHERE company_id = $1 AND branch_id = $2
              ORDER BY business_date DESC, created_at DESC LIMIT 100",
        )
        .bind(company_id)
        .bind(branch_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Physical count: set the position to the counted quantity and book
    /// the difference to the inventory-adjustment account at average cost.
    pub async fn adjust_stock(
        &self,
        company_id: Uuid,
        created_by: Option<Uuid>,
        adjustment: &StockAdjustment,
    ) -> DbResult<AdjustmentResult> {
        use dokkan_core::accounting::{Account, JournalLine};
        use dokkan_core::stock::ItemId;
        use dokkan_core::stock::{NegativeStockPolicy, StockLedger, StockMovement, StockPosition};

        if adjustment.counted_quantity < Decimal::ZERO {
            return Err(DbError::Validation(
                "لا يجوز أن تكون الكمية المعدودة سالبة".into(),
            ));
        }
        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, adjustment.business_date).await?;
        let item_name: Option<String> = sqlx::query_scalar(
            "SELECT name FROM items WHERE company_id = $1 AND id = $2 AND track_stock",
        )
        .bind(company_id)
        .bind(adjustment.item_id)
        .fetch_optional(&mut *tx)
        .await?;
        let item_name = item_name.ok_or(DbError::NotFound("صنف متتبع المخزون"))?;

        sqlx::query(
            "INSERT INTO stock_positions (company_id, warehouse_id, item_id)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(company_id)
        .bind(adjustment.warehouse_id)
        .bind(adjustment.item_id)
        .execute(&mut *tx)
        .await?;
        let (before, average_cost): (Decimal, Decimal) = sqlx::query_as(
            "SELECT quantity, average_cost FROM stock_positions
              WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3 FOR UPDATE",
        )
        .bind(company_id)
        .bind(adjustment.warehouse_id)
        .bind(adjustment.item_id)
        .fetch_one(&mut *tx)
        .await?;
        let difference = adjustment.counted_quantity - before;
        if difference == Decimal::ZERO {
            return Err(DbError::Validation(format!(
                "العدّ مطابق للرصيد ({before})، ولا توجد تسوية تُجرى"
            )));
        }

        if difference < Decimal::ZERO {
            // A shortage is treated as sold: invoice it automatically as
            // a cash sale at the system selling price, so the drawer is
            // expected to hold its value and revenue/COGS book normally
            // instead of a silent inventory write-off at cost.
            let shortage = -difference;
            let branch_id: Uuid = sqlx::query_scalar(
                "SELECT branch_id FROM warehouses WHERE company_id = $1 AND id = $2",
            )
            .bind(company_id)
            .bind(adjustment.warehouse_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(DbError::NotFound("المخزن"))?;
            let base_unit: Option<(String, Option<Decimal>)> = sqlx::query_as(
                "SELECT name, selling_price FROM item_units
                  WHERE company_id = $1 AND item_id = $2 AND is_base",
            )
            .bind(company_id)
            .bind(adjustment.item_id)
            .fetch_optional(&mut *tx)
            .await?;
            let (unit_name, selling_price) = base_unit.ok_or(DbError::NotFound("وحدة الصنف"))?;
            let unit_price = selling_price.filter(|price| *price > Decimal::ZERO).ok_or_else(|| {
                DbError::Validation(format!(
                    "لا يوجد سعر بيع مسجل للصنف {item_name}، حدّد سعر بيع أولًا حتى يُفوتر عجز الجرد تلقائيًا"
                ))
            })?;
            // Release the position lock; post_invoice runs its own
            // transaction and re-reads stock there.
            drop(tx);
            let invoice = self
                .post_invoice(&PostInvoice {
                    company_id,
                    branch_id,
                    warehouse_id: adjustment.warehouse_id,
                    party_id: None,
                    invoice_type: InvoiceKind::Sale,
                    device_id: "stock-count".into(),
                    business_date: adjustment.business_date,
                    due_date: None,
                    settlement: "cash".into(),
                    invoice_discount: DiscountInput::none(),
                    table_tax_percent: Decimal::ZERO,
                    lines: vec![PostInvoiceLine {
                        item_id: Some(adjustment.item_id),
                        description: Some(format!("عجز جرد {item_name}")),
                        unit_name,
                        quantity_in_unit: shortage,
                        unit_price,
                        discount: DiscountInput::none(),
                        tax_rate_percent: Some(Decimal::ZERO),
                        price_includes_tax: Some(false),
                    }],
                    created_by,
                    sales_rep: None,
                    allow_below_cost: true,
                    allow_price_override: true,
                    allow_negative_stock: false,
                    client_uuid: None,
                })
                .await?;
            let mut audit_tx = self.pool.begin().await?;
            audit(
                &mut audit_tx,
                company_id,
                created_by,
                "stock.adjusted",
                "item",
                adjustment.item_id,
                serde_json::json!({
                    "before": before.to_string(),
                    "counted": adjustment.counted_quantity.to_string(),
                    "shortage_invoiced": shortage.to_string(),
                    "unit_price": unit_price.to_string(),
                    "invoice_id": invoice.invoice_id,
                    "invoice_number": invoice.document_number,
                    "note": adjustment.note,
                }),
            )
            .await?;
            audit_tx.commit().await?;
            return Ok(AdjustmentResult {
                item_id: adjustment.item_id,
                before,
                counted: adjustment.counted_quantity,
                difference,
                value: invoice.total,
                invoice_id: Some(invoice.invoice_id),
                invoice_number: Some(invoice.document_number),
                unit_price: Some(unit_price),
            });
        }

        let mut ledger = StockLedger::seeded(
            NegativeStockPolicy::Allow,
            [(
                ItemId(adjustment.item_id.as_u128()),
                StockPosition {
                    quantity: before,
                    average_cost,
                },
            )],
        );
        let movement = if difference > Decimal::ZERO {
            StockMovement::inbound(
                ItemId(adjustment.item_id.as_u128()),
                difference,
                average_cost,
            )
        } else {
            StockMovement::outbound(ItemId(adjustment.item_id.as_u128()), -difference)
        };
        ledger.apply(movement)?;
        let position = ledger.position(ItemId(adjustment.item_id.as_u128()));
        sqlx::query(
            "UPDATE stock_positions SET quantity = $4, average_cost = $5, updated_at = now()
              WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3",
        )
        .bind(company_id)
        .bind(adjustment.warehouse_id)
        .bind(adjustment.item_id)
        .bind(position.quantity)
        .bind(position.average_cost)
        .execute(&mut *tx)
        .await?;

        let document_id = Uuid::now_v7();
        let value = (difference.abs() * average_cost).round_dp(2);
        sqlx::query(
            "INSERT INTO stock_movements (id, company_id, warehouse_id, item_id, kind,
                quantity, unit_cost, total_cost, document_type, document_id,
                business_date, created_by)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'stock_adjustment',$9,$10,$11)",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(adjustment.warehouse_id)
        .bind(adjustment.item_id)
        .bind(if difference > Decimal::ZERO {
            "inbound"
        } else {
            "outbound"
        })
        .bind(difference.abs())
        .bind(average_cost)
        .bind(value)
        .bind(document_id)
        .bind(adjustment.business_date)
        .bind(created_by)
        .execute(&mut *tx)
        .await?;

        if value > Decimal::ZERO {
            let entry = if difference > Decimal::ZERO {
                JournalEntry::new(vec![
                    JournalLine::debit(Account::Inventory, value),
                    JournalLine::credit(Account::InventoryAdjustment, value),
                ])
            } else {
                JournalEntry::new(vec![
                    JournalLine::debit(Account::InventoryAdjustment, value),
                    JournalLine::credit(Account::Inventory, value),
                ])
            }
            .map_err(|e| DbError::Validation(e.to_string()))?;
            insert_journal(
                &mut tx,
                JournalInsert {
                    company_id,
                    business_date: adjustment.business_date,
                    memo: &format!("تسوية جرد {item_name}"),
                    document_type: "stock_adjustment",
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
            "stock.adjusted",
            "item",
            adjustment.item_id,
            serde_json::json!({
                "before": before.to_string(),
                "counted": adjustment.counted_quantity.to_string(),
                "note": adjustment.note,
            }),
        )
        .await?;
        tx.commit().await?;
        Ok(AdjustmentResult {
            item_id: adjustment.item_id,
            before,
            counted: adjustment.counted_quantity,
            difference,
            value,
            invoice_id: None,
            invoice_number: None,
            unit_price: None,
        })
    }

    /// Move stock between warehouses at the source average cost; no
    /// journal (same inventory account), movements on both sides.
    pub async fn transfer_stock(
        &self,
        company_id: Uuid,
        created_by: Option<Uuid>,
        transfer: &StockTransfer,
    ) -> DbResult<AdjustmentResult> {
        use dokkan_core::stock::ItemId;
        use dokkan_core::stock::{NegativeStockPolicy, StockLedger, StockMovement, StockPosition};

        if transfer.quantity <= Decimal::ZERO {
            return Err(DbError::Validation(
                "يجب أن تكون كمية التحويل أكبر من صفر".into(),
            ));
        }
        if transfer.from_warehouse_id == transfer.to_warehouse_id {
            return Err(DbError::Validation("اختر مخزنًا آخر للتحويل إليه".into()));
        }
        let mut tx = self.pool.begin().await?;
        check_period_lock(&mut tx, company_id, transfer.business_date).await?;
        for warehouse_id in [transfer.from_warehouse_id, transfer.to_warehouse_id] {
            sqlx::query(
                "INSERT INTO stock_positions (company_id, warehouse_id, item_id)
                 VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            )
            .bind(company_id)
            .bind(warehouse_id)
            .bind(transfer.item_id)
            .execute(&mut *tx)
            .await?;
        }
        // Lock in deterministic warehouse order.
        let mut warehouses = [transfer.from_warehouse_id, transfer.to_warehouse_id];
        warehouses.sort();
        let mut positions = std::collections::HashMap::new();
        for warehouse_id in warehouses {
            let position: (Decimal, Decimal) = sqlx::query_as(
                "SELECT quantity, average_cost FROM stock_positions
                  WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3 FOR UPDATE",
            )
            .bind(company_id)
            .bind(warehouse_id)
            .bind(transfer.item_id)
            .fetch_one(&mut *tx)
            .await?;
            positions.insert(warehouse_id, position);
        }
        let (from_quantity, from_cost) = positions[&transfer.from_warehouse_id];
        if from_quantity < transfer.quantity {
            return Err(DbError::Validation(format!(
                "المتاح في المخزن {from_quantity} فقط، ولا يجوز تحويل {}",
                transfer.quantity
            )));
        }
        let document_id = Uuid::now_v7();
        for (warehouse_id, inbound) in [
            (transfer.from_warehouse_id, false),
            (transfer.to_warehouse_id, true),
        ] {
            let (quantity, average_cost) = positions[&warehouse_id];
            let mut ledger = StockLedger::seeded(
                NegativeStockPolicy::Reject,
                [(
                    ItemId(transfer.item_id.as_u128()),
                    StockPosition {
                        quantity,
                        average_cost,
                    },
                )],
            );
            let movement = if inbound {
                StockMovement::inbound(
                    ItemId(transfer.item_id.as_u128()),
                    transfer.quantity,
                    from_cost,
                )
            } else {
                StockMovement::outbound(ItemId(transfer.item_id.as_u128()), transfer.quantity)
            };
            ledger.apply(movement)?;
            let position = ledger.position(ItemId(transfer.item_id.as_u128()));
            sqlx::query(
                "UPDATE stock_positions SET quantity = $4, average_cost = $5, updated_at = now()
                  WHERE company_id = $1 AND warehouse_id = $2 AND item_id = $3",
            )
            .bind(company_id)
            .bind(warehouse_id)
            .bind(transfer.item_id)
            .bind(position.quantity)
            .bind(position.average_cost)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO stock_movements (id, company_id, warehouse_id, item_id, kind,
                    quantity, unit_cost, total_cost, document_type, document_id,
                    business_date, created_by)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'stock_transfer',$9,$10,$11)",
            )
            .bind(Uuid::now_v7())
            .bind(company_id)
            .bind(warehouse_id)
            .bind(transfer.item_id)
            .bind(if inbound { "inbound" } else { "outbound" })
            .bind(transfer.quantity)
            .bind(from_cost)
            .bind((transfer.quantity * from_cost).round_dp(2))
            .bind(document_id)
            .bind(transfer.business_date)
            .bind(created_by)
            .execute(&mut *tx)
            .await?;
        }
        audit(
            &mut tx,
            company_id,
            created_by,
            "stock.transferred",
            "item",
            transfer.item_id,
            serde_json::json!({ "quantity": transfer.quantity.to_string() }),
        )
        .await?;
        tx.commit().await?;
        Ok(AdjustmentResult {
            item_id: transfer.item_id,
            before: from_quantity,
            counted: from_quantity - transfer.quantity,
            difference: -transfer.quantity,
            value: (transfer.quantity * from_cost).round_dp(2),
            invoice_id: None,
            invoice_number: None,
            unit_price: None,
        })
    }
}
