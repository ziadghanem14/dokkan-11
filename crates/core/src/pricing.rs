//! Price lists (retail / wholesale / half-wholesale), per-customer special
//! prices, and quantity discount rules.
//!
//! Resolution order: customer special price, then the chosen price list,
//! then retail as fallback. No price found is `None`, never an invented 0 —
//! the UI must ask instead of selling at a made-up price.

use crate::parties::PartyId;
use crate::stock::ItemId;
use rust_decimal::Decimal;
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PriceList {
    Retail,
    Wholesale,
    HalfWholesale,
}

#[derive(Debug, Clone, Default)]
pub struct PriceBook {
    list_prices: HashMap<(ItemId, PriceList), Decimal>,
    customer_prices: HashMap<(ItemId, PartyId), Decimal>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PricingError {
    NegativePrice { price: Decimal },
    InvalidDiscountPercent { percent: Decimal },
    NonPositiveMinQuantity { min_quantity: Decimal },
}

impl fmt::Display for PricingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PricingError::NegativePrice { price } => {
                write!(f, "لا يجوز أن يكون السعر سالبًا، والقيمة {price}")
            }
            PricingError::InvalidDiscountPercent { percent } => {
                write!(f, "يجب أن تكون نسبة الخصم من 0 إلى 100، والقيمة {percent}")
            }
            PricingError::NonPositiveMinQuantity { min_quantity } => {
                write!(
                    f,
                    "يجب أن تكون الكمية الدنيا للخصم موجبة، والقيمة {min_quantity}"
                )
            }
        }
    }
}

impl std::error::Error for PricingError {}

fn check_price(price: Decimal) -> Result<(), PricingError> {
    if price < Decimal::ZERO {
        return Err(PricingError::NegativePrice { price });
    }
    Ok(())
}

impl PriceBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_list_price(
        &mut self,
        item_id: ItemId,
        list: PriceList,
        price: Decimal,
    ) -> Result<(), PricingError> {
        check_price(price)?;
        self.list_prices.insert((item_id, list), price);
        Ok(())
    }

    pub fn set_customer_price(
        &mut self,
        item_id: ItemId,
        party_id: PartyId,
        price: Decimal,
    ) -> Result<(), PricingError> {
        check_price(price)?;
        self.customer_prices.insert((item_id, party_id), price);
        Ok(())
    }

    pub fn price_for(
        &self,
        item_id: ItemId,
        list: PriceList,
        customer: Option<PartyId>,
    ) -> Option<Decimal> {
        if let Some(party_id) = customer {
            if let Some(price) = self.customer_prices.get(&(item_id, party_id)) {
                return Some(*price);
            }
        }
        self.list_prices
            .get(&(item_id, list))
            .copied()
            .or_else(|| self.list_prices.get(&(item_id, PriceList::Retail)).copied())
    }
}

/// Quantity break: buy at least `min_quantity`, get `percent` off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuantityDiscount {
    pub min_quantity: Decimal,
    pub percent: Decimal,
}

#[derive(Debug, Clone, Default)]
pub struct DiscountRules {
    rules: Vec<QuantityDiscount>,
}

impl DiscountRules {
    pub fn new(rules: Vec<QuantityDiscount>) -> Result<Self, PricingError> {
        for rule in &rules {
            if rule.min_quantity <= Decimal::ZERO {
                return Err(PricingError::NonPositiveMinQuantity {
                    min_quantity: rule.min_quantity,
                });
            }
            if rule.percent < Decimal::ZERO || rule.percent > Decimal::from(100) {
                return Err(PricingError::InvalidDiscountPercent {
                    percent: rule.percent,
                });
            }
        }
        Ok(Self { rules })
    }

    /// Best applicable percent for this quantity: among rules whose minimum
    /// is met, the largest percent wins (not merely the largest minimum,
    /// so a badly configured table cannot punish buying more).
    pub fn percent_for(&self, quantity: Decimal) -> Decimal {
        self.rules
            .iter()
            .filter(|r| quantity >= r.min_quantity)
            .map(|r| r.percent)
            .max()
            .unwrap_or(Decimal::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn price_resolution_order() {
        let mut book = PriceBook::new();
        let item = ItemId(1);
        book.set_list_price(item, PriceList::Retail, d("100"))
            .unwrap();
        book.set_list_price(item, PriceList::Wholesale, d("85"))
            .unwrap();
        book.set_customer_price(item, PartyId(7), d("80")).unwrap();

        // Special customer price beats wholesale.
        assert_eq!(
            book.price_for(item, PriceList::Wholesale, Some(PartyId(7))),
            Some(d("80"))
        );
        // Other customer gets wholesale.
        assert_eq!(
            book.price_for(item, PriceList::Wholesale, Some(PartyId(8))),
            Some(d("85"))
        );
        // Half-wholesale not set: falls back to retail.
        assert_eq!(
            book.price_for(item, PriceList::HalfWholesale, None),
            Some(d("100"))
        );
        // Unknown item: no invented price.
        assert_eq!(book.price_for(ItemId(99), PriceList::Retail, None), None);
        assert!(book
            .set_list_price(item, PriceList::Retail, d("-1"))
            .is_err());
    }

    #[test]
    fn quantity_discount_picks_best_applicable() {
        let rules = DiscountRules::new(vec![
            QuantityDiscount {
                min_quantity: d("10"),
                percent: d("5"),
            },
            QuantityDiscount {
                min_quantity: d("50"),
                percent: d("10"),
            },
            QuantityDiscount {
                min_quantity: d("100"),
                percent: d("15"),
            },
        ])
        .unwrap();
        assert_eq!(rules.percent_for(d("9")), d("0"));
        assert_eq!(rules.percent_for(d("10")), d("5"));
        assert_eq!(rules.percent_for(d("75")), d("10"));
        assert_eq!(rules.percent_for(d("500")), d("15"));

        assert!(DiscountRules::new(vec![QuantityDiscount {
            min_quantity: d("0"),
            percent: d("5"),
        }])
        .is_err());
        assert!(DiscountRules::new(vec![QuantityDiscount {
            min_quantity: d("10"),
            percent: d("101"),
        }])
        .is_err());
    }
}
