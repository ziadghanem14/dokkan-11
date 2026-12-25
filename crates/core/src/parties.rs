//! Customers and suppliers: statement of account, debt aging, credit limit.
//!
//! Dates are day numbers (days since Unix epoch) so the core stays free of
//! calendar/timezone concerns; the application layer converts real dates.

use rust_decimal::Decimal;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
// u128 so a UUID fits directly (UUID v7 in the database layer).
pub struct PartyId(pub u128);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartyKind {
    Customer,
    Supplier,
}

/// One movement on a party's account. Sign convention, from the shop's
/// point of view for a customer: positive increases what the customer owes
/// (credit sale), negative decreases it (payment, return). For a supplier
/// the application layer mirrors the sign so positive means "we owe them".
#[derive(Debug, Clone, PartialEq)]
pub struct PartyMovement {
    pub party_id: PartyId,
    pub day: i64,
    pub description: String,
    pub amount: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StatementLine {
    pub day: i64,
    pub description: String,
    pub amount: Decimal,
    pub running_balance: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub opening_balance: Decimal,
    pub lines: Vec<StatementLine>,
    pub closing_balance: Decimal,
}

/// Build a statement for one party over `[from_day, to_day]`, with the
/// balance carried in from everything before `from_day`.
pub fn statement(
    movements: &[PartyMovement],
    party_id: PartyId,
    from_day: i64,
    to_day: i64,
) -> Statement {
    let mut mine: Vec<&PartyMovement> = movements
        .iter()
        .filter(|m| m.party_id == party_id)
        .collect();
    mine.sort_by_key(|m| m.day);

    let opening_balance: Decimal = mine
        .iter()
        .filter(|m| m.day < from_day)
        .map(|m| m.amount)
        .sum();

    let mut running = opening_balance;
    let mut lines = Vec::new();
    for movement in mine.iter().filter(|m| m.day >= from_day && m.day <= to_day) {
        running += movement.amount;
        lines.push(StatementLine {
            day: movement.day,
            description: movement.description.clone(),
            amount: movement.amount,
            running_balance: running,
        });
    }

    Statement {
        opening_balance,
        lines,
        closing_balance: running,
    }
}

/// Current balance of one party across all movements.
pub fn balance(movements: &[PartyMovement], party_id: PartyId) -> Decimal {
    movements
        .iter()
        .filter(|m| m.party_id == party_id)
        .map(|m| m.amount)
        .sum()
}

/// An unpaid (or partly paid) invoice amount with its due day.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpenItem {
    pub party_id: PartyId,
    pub due_day: i64,
    pub remaining: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AgingBuckets {
    /// Not due yet.
    pub current: Decimal,
    pub days_1_30: Decimal,
    pub days_31_60: Decimal,
    pub days_61_90: Decimal,
    pub over_90: Decimal,
}

impl AgingBuckets {
    pub fn total(&self) -> Decimal {
        self.current + self.days_1_30 + self.days_31_60 + self.days_61_90 + self.over_90
    }

    pub fn overdue(&self) -> Decimal {
        self.total() - self.current
    }
}

/// Age open items as of `as_of_day`, optionally for one party only.
/// Items with non-positive remaining (settled/overpaid) are ignored.
pub fn aging(open_items: &[OpenItem], party_id: Option<PartyId>, as_of_day: i64) -> AgingBuckets {
    let mut buckets = AgingBuckets::default();
    for item in open_items {
        if item.remaining <= Decimal::ZERO {
            continue;
        }
        if party_id.is_some_and(|p| p != item.party_id) {
            continue;
        }
        let overdue_days = as_of_day - item.due_day;
        match overdue_days {
            i64::MIN..=0 => buckets.current += item.remaining,
            1..=30 => buckets.days_1_30 += item.remaining,
            31..=60 => buckets.days_31_60 += item.remaining,
            61..=90 => buckets.days_61_90 += item.remaining,
            _ => buckets.over_90 += item.remaining,
        }
    }
    buckets
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreditPolicy {
    /// Sale goes through, UI shows a warning.
    Warn,
    /// Sale is refused.
    Block,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CreditCheck {
    WithinLimit,
    ExceedsLimit {
        limit: Decimal,
        balance_after: Decimal,
        policy: CreditPolicy,
    },
}

impl CreditCheck {
    pub fn is_blocked(&self) -> bool {
        matches!(
            self,
            CreditCheck::ExceedsLimit {
                policy: CreditPolicy::Block,
                ..
            }
        )
    }
}

/// Check a new credit sale against the party's limit. `limit = None` means
/// no limit set. A balance already over the limit also fails the check
/// even for a zero sale, so the UI can surface it.
pub fn check_credit(
    current_balance: Decimal,
    limit: Option<Decimal>,
    new_amount: Decimal,
    policy: CreditPolicy,
) -> CreditCheck {
    let Some(limit) = limit else {
        return CreditCheck::WithinLimit;
    };
    let balance_after = current_balance + new_amount;
    if balance_after > limit {
        CreditCheck::ExceedsLimit {
            limit,
            balance_after,
            policy,
        }
    } else {
        CreditCheck::WithinLimit
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PartyError {
    NegativeCreditLimit { limit: Decimal },
}

impl fmt::Display for PartyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PartyError::NegativeCreditLimit { limit } => {
                write!(f, "لا يجوز أن يكون حد الائتمان سالبًا، والقيمة {limit}")
            }
        }
    }
}

impl std::error::Error for PartyError {}

pub fn validate_credit_limit(limit: Option<Decimal>) -> Result<(), PartyError> {
    match limit {
        Some(limit) if limit < Decimal::ZERO => Err(PartyError::NegativeCreditLimit { limit }),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn movement(party: u128, day: i64, amount: &str) -> PartyMovement {
        PartyMovement {
            party_id: PartyId(party),
            day,
            description: format!("day {day}"),
            amount: d(amount),
        }
    }

    #[test]
    fn statement_carries_opening_balance() {
        let movements = vec![
            movement(1, 10, "1000"), // credit sale before period
            movement(1, 15, "-400"), // payment
            movement(1, 20, "250"),  // credit sale
            movement(2, 16, "9999"), // other party, ignored
            movement(1, 40, "500"),  // after period
        ];
        let st = statement(&movements, PartyId(1), 15, 31);
        assert_eq!(st.opening_balance, d("1000"));
        assert_eq!(st.lines.len(), 2);
        assert_eq!(st.lines[0].running_balance, d("600"));
        assert_eq!(st.lines[1].running_balance, d("850"));
        assert_eq!(st.closing_balance, d("850"));
        assert_eq!(balance(&movements, PartyId(1)), d("1350"));
    }

    #[test]
    fn aging_buckets_by_overdue_days() {
        let as_of = 200;
        let items = vec![
            OpenItem {
                party_id: PartyId(1),
                due_day: 210,
                remaining: d("100"),
            }, // current
            OpenItem {
                party_id: PartyId(1),
                due_day: 200,
                remaining: d("50"),
            }, // due today
            OpenItem {
                party_id: PartyId(1),
                due_day: 185,
                remaining: d("200"),
            }, // 15d
            OpenItem {
                party_id: PartyId(1),
                due_day: 155,
                remaining: d("300"),
            }, // 45d
            OpenItem {
                party_id: PartyId(1),
                due_day: 125,
                remaining: d("400"),
            }, // 75d
            OpenItem {
                party_id: PartyId(1),
                due_day: 50,
                remaining: d("500"),
            }, // 150d
            OpenItem {
                party_id: PartyId(1),
                due_day: 50,
                remaining: d("0"),
            }, // settled
            OpenItem {
                party_id: PartyId(2),
                due_day: 50,
                remaining: d("777"),
            }, // other
        ];
        let buckets = aging(&items, Some(PartyId(1)), as_of);
        assert_eq!(buckets.current, d("150"));
        assert_eq!(buckets.days_1_30, d("200"));
        assert_eq!(buckets.days_31_60, d("300"));
        assert_eq!(buckets.days_61_90, d("400"));
        assert_eq!(buckets.over_90, d("500"));
        assert_eq!(buckets.total(), d("1550"));
        assert_eq!(buckets.overdue(), d("1400"));

        let all = aging(&items, None, as_of);
        assert_eq!(all.over_90, d("1277"));
    }

    #[test]
    fn credit_limit_warn_and_block() {
        assert_eq!(
            check_credit(d("800"), Some(d("1000")), d("200"), CreditPolicy::Block),
            CreditCheck::WithinLimit
        );
        let blocked = check_credit(d("800"), Some(d("1000")), d("201"), CreditPolicy::Block);
        assert!(blocked.is_blocked());

        let warned = check_credit(d("800"), Some(d("1000")), d("201"), CreditPolicy::Warn);
        assert!(!warned.is_blocked());
        assert!(matches!(warned, CreditCheck::ExceedsLimit { .. }));

        // No limit set: always within.
        assert_eq!(
            check_credit(d("999999"), None, d("999999"), CreditPolicy::Block),
            CreditCheck::WithinLimit
        );
        assert!(validate_credit_limit(Some(d("-1"))).is_err());
        assert!(validate_credit_limit(None).is_ok());
    }
}
