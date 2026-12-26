//! Cheques (state machines + journal per transition) and installment
//! schedules. Logic only; screens come in Phase 3/7.

use crate::accounting::{Account, AccountingError, JournalEntry, JournalLine};
use crate::money::round_money;
use crate::parties::PartyId;
use rust_decimal::Decimal;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncomingChequeState {
    Received,  // مستلم
    Deposited, // مودع بالبنك
    Cleared,   // محصّل
    Bounced,   // مرتد
    Postponed, // مؤجل
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutgoingChequeState {
    Issued,  // محرر
    Paid,    // مصروف
    Bounced, // مرتد
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChequeError {
    NonPositiveAmount { amount: Decimal },
    InvalidTransition { from: String, to: String },
    Accounting(AccountingError),
}

impl fmt::Display for ChequeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChequeError::NonPositiveAmount { amount } => {
                write!(f, "يجب أن يكون مبلغ الشيك موجبًا، والقيمة {amount}")
            }
            ChequeError::InvalidTransition { from, to } => {
                write!(f, "لا يجوز انتقال الشيك من {from} إلى {to}")
            }
            ChequeError::Accounting(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ChequeError {}

impl From<AccountingError> for ChequeError {
    fn from(e: AccountingError) -> Self {
        ChequeError::Accounting(e)
    }
}

fn check_amount(amount: Decimal) -> Result<(), ChequeError> {
    if amount <= Decimal::ZERO {
        return Err(ChequeError::NonPositiveAmount { amount });
    }
    Ok(())
}

/// A cheque received from a customer. Receiving it settles receivables
/// into notes receivable; it is not cash until it clears.
#[derive(Debug, Clone, PartialEq)]
pub struct IncomingCheque {
    pub party_id: PartyId,
    pub amount: Decimal,
    pub due_day: i64,
    pub state: IncomingChequeState,
}

impl IncomingCheque {
    /// Create in `Received` state plus its journal entry:
    /// Dr NotesReceivable, Cr Receivables.
    pub fn receive(
        party_id: PartyId,
        amount: Decimal,
        due_day: i64,
    ) -> Result<(Self, JournalEntry), ChequeError> {
        check_amount(amount)?;
        let entry = JournalEntry::new(vec![
            JournalLine::debit(Account::NotesReceivable, amount),
            JournalLine::credit(Account::Receivables, amount),
        ])?;
        Ok((
            Self {
                party_id,
                amount,
                due_day,
                state: IncomingChequeState::Received,
            },
            entry,
        ))
    }

    fn transition(
        &mut self,
        allowed_from: &[IncomingChequeState],
        to: IncomingChequeState,
    ) -> Result<(), ChequeError> {
        if !allowed_from.contains(&self.state) {
            return Err(ChequeError::InvalidTransition {
                from: format!("{:?}", self.state),
                to: format!("{to:?}"),
            });
        }
        self.state = to;
        Ok(())
    }

    /// Deposit at the bank. No journal movement (still notes receivable
    /// until cleared); a separate cheques-under-collection account is an
    /// accountant preference, not a correctness issue.
    pub fn deposit(&mut self) -> Result<(), ChequeError> {
        self.transition(
            &[
                IncomingChequeState::Received,
                IncomingChequeState::Postponed,
            ],
            IncomingChequeState::Deposited,
        )
    }

    /// Postpone the due date (customer asked for more time).
    pub fn postpone(&mut self, new_due_day: i64) -> Result<(), ChequeError> {
        self.transition(
            &[
                IncomingChequeState::Received,
                IncomingChequeState::Deposited,
            ],
            IncomingChequeState::Postponed,
        )?;
        self.due_day = new_due_day;
        Ok(())
    }

    /// Cleared: Dr Cash, Cr NotesReceivable.
    pub fn clear(&mut self) -> Result<JournalEntry, ChequeError> {
        self.transition(
            &[IncomingChequeState::Deposited],
            IncomingChequeState::Cleared,
        )?;
        Ok(JournalEntry::new(vec![
            JournalLine::debit(Account::Bank, self.amount),
            JournalLine::credit(Account::NotesReceivable, self.amount),
        ])?)
    }

    /// Bounced: the debt comes back. Dr Receivables, Cr NotesReceivable.
    pub fn bounce(&mut self) -> Result<JournalEntry, ChequeError> {
        self.transition(
            &[IncomingChequeState::Deposited],
            IncomingChequeState::Bounced,
        )?;
        Ok(JournalEntry::new(vec![
            JournalLine::debit(Account::Receivables, self.amount),
            JournalLine::credit(Account::NotesReceivable, self.amount),
        ])?)
    }
}

/// A cheque issued to a supplier.
#[derive(Debug, Clone, PartialEq)]
pub struct OutgoingCheque {
    pub party_id: PartyId,
    pub amount: Decimal,
    pub due_day: i64,
    pub state: OutgoingChequeState,
}

impl OutgoingCheque {
    /// Issue: Dr Payables, Cr NotesPayable.
    pub fn issue(
        party_id: PartyId,
        amount: Decimal,
        due_day: i64,
    ) -> Result<(Self, JournalEntry), ChequeError> {
        check_amount(amount)?;
        let entry = JournalEntry::new(vec![
            JournalLine::debit(Account::Payables, amount),
            JournalLine::credit(Account::NotesPayable, amount),
        ])?;
        Ok((
            Self {
                party_id,
                amount,
                due_day,
                state: OutgoingChequeState::Issued,
            },
            entry,
        ))
    }

    fn transition(&mut self, to: OutgoingChequeState) -> Result<(), ChequeError> {
        if self.state != OutgoingChequeState::Issued {
            return Err(ChequeError::InvalidTransition {
                from: format!("{:?}", self.state),
                to: format!("{to:?}"),
            });
        }
        self.state = to;
        Ok(())
    }

    /// Paid by the bank: Dr NotesPayable, Cr Cash.
    pub fn pay(&mut self) -> Result<JournalEntry, ChequeError> {
        self.transition(OutgoingChequeState::Paid)?;
        Ok(JournalEntry::new(vec![
            JournalLine::debit(Account::NotesPayable, self.amount),
            JournalLine::credit(Account::Bank, self.amount),
        ])?)
    }

    /// Bounced: the payable comes back. Dr NotesPayable, Cr Payables.
    pub fn bounce(&mut self) -> Result<JournalEntry, ChequeError> {
        self.transition(OutgoingChequeState::Bounced)?;
        Ok(JournalEntry::new(vec![
            JournalLine::debit(Account::NotesPayable, self.amount),
            JournalLine::credit(Account::Payables, self.amount),
        ])?)
    }
}

// ---------------------------------------------------------------------------
// Installments
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Installment {
    pub sequence: u32,
    pub due_day: i64,
    pub amount: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InstallmentError {
    NonPositiveTotal {
        total: Decimal,
    },
    DownPaymentExceedsTotal {
        down_payment: Decimal,
        total: Decimal,
    },
    ZeroCount,
    NegativeInterest {
        percent: Decimal,
    },
    NonPositiveInterval {
        interval_days: i64,
    },
}

impl fmt::Display for InstallmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstallmentError::NonPositiveTotal { total } => {
                write!(f, "يجب أن يكون إجمالي التقسيط موجبًا، والقيمة {total}")
            }
            InstallmentError::DownPaymentExceedsTotal {
                down_payment,
                total,
            } => write!(f, "الدفعة المقدمة {down_payment} تتجاوز الإجمالي {total}"),
            InstallmentError::ZeroCount => write!(f, "لا يجوز أن يكون عدد الأقساط صفرًا"),
            InstallmentError::NegativeInterest { percent } => {
                write!(f, "لا يجوز أن تكون نسبة الفائدة سالبة، والقيمة {percent}")
            }
            InstallmentError::NonPositiveInterval { interval_days } => {
                write!(f, "يجب أن يكون الفاصل بين الأقساط عددًا موجبًا من الأيام، والقيمة {interval_days}")
            }
        }
    }
}

impl std::error::Error for InstallmentError {}

/// Build an installment schedule. `interest_percent` is a flat percent on
/// the financed amount (total − down payment) over the whole term — the
/// common shop practice; reducing-balance interest is a different product
/// and not silently substituted. The last installment absorbs rounding so
/// the schedule sums exactly to financed + interest.
pub fn installment_schedule(
    total: Decimal,
    down_payment: Decimal,
    count: u32,
    interest_percent: Decimal,
    first_due_day: i64,
    interval_days: i64,
) -> Result<Vec<Installment>, InstallmentError> {
    if total <= Decimal::ZERO {
        return Err(InstallmentError::NonPositiveTotal { total });
    }
    if down_payment < Decimal::ZERO || down_payment > total {
        return Err(InstallmentError::DownPaymentExceedsTotal {
            down_payment,
            total,
        });
    }
    if count == 0 {
        return Err(InstallmentError::ZeroCount);
    }
    if interest_percent < Decimal::ZERO {
        return Err(InstallmentError::NegativeInterest {
            percent: interest_percent,
        });
    }
    if interval_days <= 0 {
        return Err(InstallmentError::NonPositiveInterval { interval_days });
    }

    let financed = total - down_payment;
    let interest = round_money(financed * interest_percent / Decimal::from(100));
    let payable = financed + interest;
    let regular = round_money(payable / Decimal::from(count));

    let mut schedule = Vec::with_capacity(count as usize);
    let mut allocated = Decimal::ZERO;
    for i in 0..count {
        let amount = if i + 1 == count {
            payable - allocated
        } else {
            allocated += regular;
            regular
        };
        schedule.push(Installment {
            sequence: i + 1,
            due_day: first_due_day + i64::from(i) * interval_days,
            amount,
        });
    }
    Ok(schedule)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn incoming_cheque_happy_path_nets_to_cash() {
        let (mut cheque, receive) = IncomingCheque::receive(PartyId(1), d("5000"), 100).unwrap();
        assert_eq!(receive.net_for(Account::NotesReceivable), d("5000"));
        assert_eq!(receive.net_for(Account::Receivables), d("-5000"));

        cheque.deposit().unwrap();
        let cleared = cheque.clear().unwrap();
        assert_eq!(cheque.state, IncomingChequeState::Cleared);
        // Notes receivable fully unwound, cash in.
        assert_eq!(
            receive.net_for(Account::NotesReceivable) + cleared.net_for(Account::NotesReceivable),
            Decimal::ZERO
        );
        assert_eq!(cleared.net_for(Account::Bank), d("5000"));
    }

    #[test]
    fn incoming_cheque_bounce_restores_debt() {
        let (mut cheque, receive) = IncomingCheque::receive(PartyId(1), d("2000"), 100).unwrap();
        cheque.deposit().unwrap();
        let bounced = cheque.bounce().unwrap();
        assert_eq!(
            receive.net_for(Account::Receivables) + bounced.net_for(Account::Receivables),
            Decimal::ZERO
        );
        // Terminal state: nothing further allowed.
        assert!(cheque.deposit().is_err());
        assert!(cheque.clear().is_err());
    }

    #[test]
    fn incoming_cheque_postpone_then_deposit() {
        let (mut cheque, _) = IncomingCheque::receive(PartyId(1), d("2000"), 100).unwrap();
        // Cannot clear before deposit.
        assert!(cheque.clear().is_err());
        cheque.postpone(130).unwrap();
        assert_eq!(cheque.due_day, 130);
        cheque.deposit().unwrap();
        cheque.clear().unwrap();
    }

    #[test]
    fn outgoing_cheque_pay_and_bounce() {
        let (mut cheque, issue) = OutgoingCheque::issue(PartyId(9), d("3000"), 100).unwrap();
        assert_eq!(issue.net_for(Account::Payables), d("3000"));
        assert_eq!(issue.net_for(Account::NotesPayable), d("-3000"));
        let paid = cheque.pay().unwrap();
        assert_eq!(paid.net_for(Account::Bank), d("-3000"));
        assert!(cheque.bounce().is_err());

        let (mut cheque2, issue2) = OutgoingCheque::issue(PartyId(9), d("3000"), 100).unwrap();
        let bounced = cheque2.bounce().unwrap();
        assert_eq!(
            issue2.net_for(Account::Payables) + bounced.net_for(Account::Payables),
            Decimal::ZERO
        );
    }

    #[test]
    fn installment_schedule_sums_exactly() {
        // 10,000 total, 2,000 down, 6 installments, 10% flat on 8,000.
        let schedule = installment_schedule(d("10000"), d("2000"), 6, d("10"), 100, 30).unwrap();
        assert_eq!(schedule.len(), 6);
        let sum: Decimal = schedule.iter().map(|i| i.amount).sum();
        assert_eq!(sum, d("8800.00"));
        assert_eq!(schedule[0].due_day, 100);
        assert_eq!(schedule[5].due_day, 250);
        // 8800/6 = 1466.67 regular, last absorbs the difference.
        assert_eq!(schedule[0].amount, d("1466.67"));
        assert_eq!(schedule[5].amount, d("1466.65"));
    }

    #[test]
    fn installment_no_interest_and_validation() {
        let schedule = installment_schedule(d("1200"), d("0"), 12, d("0"), 0, 30).unwrap();
        assert!(schedule.iter().all(|i| i.amount == d("100.00")));

        assert!(installment_schedule(d("0"), d("0"), 6, d("0"), 0, 30).is_err());
        assert!(installment_schedule(d("100"), d("101"), 6, d("0"), 0, 30).is_err());
        assert!(installment_schedule(d("100"), d("0"), 0, d("0"), 0, 30).is_err());
        assert!(installment_schedule(d("100"), d("0"), 6, d("-1"), 0, 30).is_err());
        assert!(installment_schedule(d("100"), d("0"), 6, d("0"), 0, 0).is_err());
    }
}
