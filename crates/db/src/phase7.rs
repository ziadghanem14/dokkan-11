//! Phase 7 subset: expenses, cheques, cashier shifts.
//! All journal shapes come from dokkan-core (expense_entry, cheque state
//! machines); this module persists documents + journal atomically.

use crate::posting::{audit, check_period_lock, insert_journal, JournalInsert};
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
        other => return Err(DbError::Validation(format!("unknown cheque state {other}"))),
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
        other => return Err(DbError::Validation(format!("unknown cheque state {other}"))),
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
                "مبلغ المصروف لازم يكون أكبر من صفر".into(),
            ));
        }
        let settlement = match new.settlement.as_str() {
            "cash" => Settlement::Cash,
            "credit" => Settlement::Credit,
            other => {
                return Err(DbError::Validation(format!(
                    "settlement must be cash or credit, got {other}"
                )))
            }
        };
        if settlement == Settlement::Credit && new.party_id.is_none() {
            return Err(DbError::Validation("المصروف الآجل لازم يتربط بمورد".into()));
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
                        "المصروف الآجل يتربط بمورد مش عميل".into(),
                    ))
                }
                None => return Err(DbError::NotFound("party")),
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
        .ok_or(DbError::NotFound("expense"))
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
                "مبلغ الشيك لازم يكون أكبر من صفر".into(),
            ));
        }
        let expected_kind = match new.direction.as_str() {
            "in" => "customer",
            "out" => "supplier",
            other => {
                return Err(DbError::Validation(format!(
                    "direction must be in or out, got {other}"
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
            None => return Err(DbError::NotFound("party")),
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
        .ok_or(DbError::NotFound("cheque"))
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
        .ok_or(DbError::NotFound("cheque"))?;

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
                        .ok_or_else(|| DbError::Validation("اختار تاريخ الاستحقاق الجديد".into()))?;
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
                        "action {other} not valid for an incoming cheque"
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
                        "action {other} not valid for an outgoing cheque"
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
                "رصيد بداية الوردية ماينفعش يكون سالب".into(),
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
                DbError::Validation("في وردية مفتوحة أصلًا على الفرع ده، اقفلها الأول".into())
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
                "المبلغ المعدود ماينفعش يكون سالب".into(),
            ));
        }
        let shift = sqlx::query_as::<_, Shift>(
            "SELECT * FROM shifts WHERE company_id = $1 AND id = $2 AND status = 'open'",
        )
        .bind(company_id)
        .bind(shift_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DbError::NotFound("open shift"))?;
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
        .ok_or(DbError::NotFound("open shift"))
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
