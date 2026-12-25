//! Multiple units per item (piece / dozen / carton).
//!
//! Stock is always stored in the base unit. Every other unit carries a
//! conversion factor to base, its own barcode and its own selling price —
//! a carton price is a business decision, not always 12 × piece price.

use crate::money::round_money;
use rust_decimal::Decimal;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub name: String,
    /// How many base units one of this unit contains. Base unit = 1.
    pub factor_to_base: Decimal,
    pub barcode: Option<String>,
    pub selling_price: Option<Decimal>,
}

impl Unit {
    pub fn base(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            factor_to_base: Decimal::ONE,
            barcode: None,
            selling_price: None,
        }
    }

    pub fn new(name: impl Into<String>, factor_to_base: Decimal) -> Self {
        Self {
            name: name.into(),
            factor_to_base,
            barcode: None,
            selling_price: None,
        }
    }

    pub fn with_barcode(mut self, barcode: impl Into<String>) -> Self {
        self.barcode = Some(barcode.into());
        self
    }

    pub fn with_price(mut self, price: Decimal) -> Self {
        self.selling_price = Some(price);
        self
    }

    pub fn is_base(&self) -> bool {
        self.factor_to_base == Decimal::ONE
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum UnitError {
    EmptyUnitSet,
    NoBaseUnit,
    MultipleBaseUnits,
    NonPositiveFactor { unit: String, factor: Decimal },
    DuplicateUnitName { name: String },
    DuplicateBarcode { barcode: String },
    UnknownUnit { name: String },
    NegativePrice { unit: String },
}

impl fmt::Display for UnitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnitError::EmptyUnitSet => write!(f, "الصنف دون وحدات"),
            UnitError::NoBaseUnit => write!(f, "يحتاج الصنف إلى وحدة أساسية واحدة بالضبط (عاملها 1)"),
            UnitError::MultipleBaseUnits => write!(f, "للصنف أكثر من وحدة أساسية"),
            UnitError::NonPositiveFactor { unit, factor } => {
                write!(f, "يجب أن يكون عامل الوحدة {unit} موجبًا، والقيمة {factor}")
            }
            UnitError::DuplicateUnitName { name } => write!(f, "اسم وحدة مكرر: {name}"),
            UnitError::DuplicateBarcode { barcode } => {
                write!(f, "رمز شريطي مكرر: {barcode}")
            }
            UnitError::UnknownUnit { name } => write!(f, "وحدة غير معروفة: {name}"),
            UnitError::NegativePrice { unit } => {
                write!(f, "لا يجوز أن يكون سعر بيع الوحدة {unit} سالبًا")
            }
        }
    }
}

impl std::error::Error for UnitError {}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemUnits {
    units: Vec<Unit>,
}

impl ItemUnits {
    pub fn new(units: Vec<Unit>) -> Result<Self, UnitError> {
        if units.is_empty() {
            return Err(UnitError::EmptyUnitSet);
        }
        let base_count = units.iter().filter(|u| u.is_base()).count();
        if base_count == 0 {
            return Err(UnitError::NoBaseUnit);
        }
        if base_count > 1 {
            return Err(UnitError::MultipleBaseUnits);
        }
        for (i, unit) in units.iter().enumerate() {
            if unit.factor_to_base <= Decimal::ZERO {
                return Err(UnitError::NonPositiveFactor {
                    unit: unit.name.clone(),
                    factor: unit.factor_to_base,
                });
            }
            if unit.selling_price.is_some_and(|p| p < Decimal::ZERO) {
                return Err(UnitError::NegativePrice {
                    unit: unit.name.clone(),
                });
            }
            for other in &units[i + 1..] {
                if unit.name == other.name {
                    return Err(UnitError::DuplicateUnitName {
                        name: unit.name.clone(),
                    });
                }
                if let (Some(a), Some(b)) = (&unit.barcode, &other.barcode) {
                    if a == b {
                        return Err(UnitError::DuplicateBarcode { barcode: a.clone() });
                    }
                }
            }
        }
        Ok(Self { units })
    }

    pub fn units(&self) -> &[Unit] {
        &self.units
    }

    pub fn base_unit(&self) -> &Unit {
        self.units.iter().find(|u| u.is_base()).expect("validated")
    }

    pub fn get(&self, name: &str) -> Result<&Unit, UnitError> {
        self.units
            .iter()
            .find(|u| u.name == name)
            .ok_or_else(|| UnitError::UnknownUnit {
                name: name.to_string(),
            })
    }

    pub fn by_barcode(&self, barcode: &str) -> Option<&Unit> {
        self.units
            .iter()
            .find(|u| u.barcode.as_deref() == Some(barcode))
    }

    /// Convert a quantity expressed in `unit_name` to base units, which is
    /// what the stock ledger stores. 2 cartons of 12 = 24 pieces.
    pub fn to_base(&self, quantity: Decimal, unit_name: &str) -> Result<Decimal, UnitError> {
        Ok(quantity * self.get(unit_name)?.factor_to_base)
    }

    /// Convert a base-unit quantity back for display in `unit_name`.
    /// May be fractional (30 pieces = 2.5 dozen); display rounding is UI.
    pub fn from_base(&self, base_quantity: Decimal, unit_name: &str) -> Result<Decimal, UnitError> {
        Ok(base_quantity / self.get(unit_name)?.factor_to_base)
    }

    /// Selling price for one `unit_name`: the unit's own price when set,
    /// otherwise base price × factor, rounded to piastres.
    pub fn price_for(&self, unit_name: &str) -> Result<Option<Decimal>, UnitError> {
        let unit = self.get(unit_name)?;
        if let Some(price) = unit.selling_price {
            return Ok(Some(price));
        }
        Ok(self
            .base_unit()
            .selling_price
            .map(|base_price| round_money(base_price * unit.factor_to_base)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn sample() -> ItemUnits {
        ItemUnits::new(vec![
            Unit::base("قطعة")
                .with_barcode("6221001")
                .with_price(d("10")),
            Unit::new("دستة", d("12")).with_barcode("6221002"),
            Unit::new("كرتونة", d("24"))
                .with_barcode("6221003")
                .with_price(d("220")),
        ])
        .unwrap()
    }

    #[test]
    fn conversions_to_and_from_base() {
        let units = sample();
        assert_eq!(units.to_base(d("2"), "كرتونة").unwrap(), d("48"));
        assert_eq!(units.to_base(d("1.5"), "دستة").unwrap(), d("18.0"));
        assert_eq!(units.from_base(d("30"), "دستة").unwrap(), d("2.5"));
        assert_eq!(units.base_unit().name, "قطعة");
    }

    #[test]
    fn barcode_lookup_finds_unit() {
        let units = sample();
        assert_eq!(units.by_barcode("6221003").unwrap().name, "كرتونة");
        assert!(units.by_barcode("0000000").is_none());
    }

    #[test]
    fn unit_price_overrides_derived_price() {
        let units = sample();
        // Dozen has no own price: 12 × 10 derived. Carton has its own 220
        // (bulk discount vs 24 × 10 = 240).
        assert_eq!(units.price_for("دستة").unwrap(), Some(d("120.00")));
        assert_eq!(units.price_for("كرتونة").unwrap(), Some(d("220")));
        assert_eq!(units.price_for("قطعة").unwrap(), Some(d("10")));
    }

    #[test]
    fn invalid_unit_sets_are_rejected() {
        assert!(matches!(
            ItemUnits::new(vec![]),
            Err(UnitError::EmptyUnitSet)
        ));
        assert!(matches!(
            ItemUnits::new(vec![Unit::new("دستة", d("12"))]),
            Err(UnitError::NoBaseUnit)
        ));
        assert!(matches!(
            ItemUnits::new(vec![Unit::base("قطعة"), Unit::base("حبة")]),
            Err(UnitError::MultipleBaseUnits)
        ));
        assert!(matches!(
            ItemUnits::new(vec![Unit::base("قطعة"), Unit::new("كرتونة", d("0"))]),
            Err(UnitError::NonPositiveFactor { .. })
        ));
        assert!(matches!(
            ItemUnits::new(vec![
                Unit::base("قطعة").with_barcode("111"),
                Unit::new("دستة", d("12")).with_barcode("111"),
            ]),
            Err(UnitError::DuplicateBarcode { .. })
        ));
        assert!(matches!(
            sample().to_base(d("1"), "شوال"),
            Err(UnitError::UnknownUnit { .. })
        ));
    }
}
