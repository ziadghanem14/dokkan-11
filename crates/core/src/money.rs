//! Money and cost rounding policy.
//!
//! Amounts that appear on documents and in journal entries are rounded to
//! 2 decimal places (piastres). Unit costs keep 4 decimal places so the
//! moving average does not drift on cheap items. Rounding is half away
//! from zero, applied explicitly at document boundaries — intermediate
//! calculations stay unrounded.

use rust_decimal::{Decimal, RoundingStrategy};

pub const MONEY_SCALE: u32 = 2;
pub const COST_SCALE: u32 = 4;

/// Round a document/journal amount to piastres.
pub fn round_money(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(MONEY_SCALE, RoundingStrategy::MidpointAwayFromZero)
}

/// Round a unit cost to 4 decimal places.
pub fn round_cost(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(COST_SCALE, RoundingStrategy::MidpointAwayFromZero)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn money_rounds_half_away_from_zero() {
        assert_eq!(round_money(d("10.005")), d("10.01"));
        assert_eq!(round_money(d("10.004")), d("10.00"));
        assert_eq!(round_money(d("-10.005")), d("-10.01"));
    }

    #[test]
    fn cost_keeps_four_places() {
        assert_eq!(round_cost(d("3.33335")), d("3.3334"));
        assert_eq!(round_cost(d("3.33334")), d("3.3333"));
    }
}
