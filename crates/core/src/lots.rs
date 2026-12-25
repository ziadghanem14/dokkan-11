//! Batch/expiry tracking with FEFO allocation, and serial/IMEI registry.
//!
//! Lots sit beside the moving-average ledger: the ledger answers "how
//! many and at what average cost", lots answer "which physical batch
//! leaves first". Allocation is a pure plan; applying it to stored lots
//! is the persistence layer's job in Phase 2.

use crate::stock::ItemId;
use rust_decimal::Decimal;
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct Lot {
    pub lot_id: u64,
    pub item_id: ItemId,
    pub quantity: Decimal,
    /// Expiry day number; `None` for non-perishable stock.
    pub expiry_day: Option<i64>,
    pub unit_cost: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LotAllocation {
    pub lot_id: u64,
    pub quantity: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LotError {
    NonPositiveQuantity {
        quantity: Decimal,
    },
    InsufficientLots {
        item_id: ItemId,
        available: Decimal,
        requested: Decimal,
    },
    DuplicateSerial {
        serial: String,
    },
    UnknownSerial {
        serial: String,
    },
    SerialAlreadySold {
        serial: String,
    },
}

impl fmt::Display for LotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LotError::NonPositiveQuantity { quantity } => {
                write!(f, "يجب أن تكون الكمية موجبة، والقيمة {quantity}")
            }
            LotError::InsufficientLots {
                item_id,
                available,
                requested,
            } => write!(
                f,
                "دفعات الصنف {} فيها {available}، ولا يجوز تخصيص {requested}",
                item_id.0
            ),
            LotError::DuplicateSerial { serial } => {
                write!(f, "الرقم التسلسلي {serial} مسجل أصلًا")
            }
            LotError::UnknownSerial { serial } => write!(f, "الرقم التسلسلي {serial} غير مسجل"),
            LotError::SerialAlreadySold { serial } => {
                write!(f, "الرقم التسلسلي {serial} بيع أصلًا")
            }
        }
    }
}

impl std::error::Error for LotError {}

/// Plan a FEFO (first-expiry-first-out) allocation: earliest expiry first,
/// lots without expiry last, ties broken by lot id for determinism.
/// Expired lots are still allocated first — selling expired goods is a
/// business/legal decision the UI must flag; silently skipping them here
/// would hide the problem and corrupt quantities.
pub fn allocate_fefo(
    lots: &[Lot],
    item_id: ItemId,
    quantity: Decimal,
) -> Result<Vec<LotAllocation>, LotError> {
    if quantity <= Decimal::ZERO {
        return Err(LotError::NonPositiveQuantity { quantity });
    }
    let mut candidates: Vec<&Lot> = lots
        .iter()
        .filter(|l| l.item_id == item_id && l.quantity > Decimal::ZERO)
        .collect();
    candidates.sort_by(|a, b| {
        match (a.expiry_day, b.expiry_day) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then(a.lot_id.cmp(&b.lot_id))
    });

    let available: Decimal = candidates.iter().map(|l| l.quantity).sum();
    if quantity > available {
        return Err(LotError::InsufficientLots {
            item_id,
            available,
            requested: quantity,
        });
    }

    let mut remaining = quantity;
    let mut allocations = Vec::new();
    for lot in candidates {
        if remaining == Decimal::ZERO {
            break;
        }
        let take = remaining.min(lot.quantity);
        allocations.push(LotAllocation {
            lot_id: lot.lot_id,
            quantity: take,
        });
        remaining -= take;
    }
    Ok(allocations)
}

/// Lots expiring within `within_days` of `as_of_day` (already-expired
/// included), earliest first — the "sell this first / write off" report.
pub fn expiring_lots(lots: &[Lot], as_of_day: i64, within_days: i64) -> Vec<&Lot> {
    let mut result: Vec<&Lot> = lots
        .iter()
        .filter(|l| {
            l.quantity > Decimal::ZERO
                && l.expiry_day
                    .is_some_and(|expiry| expiry <= as_of_day + within_days)
        })
        .collect();
    result.sort_by_key(|l| (l.expiry_day, l.lot_id));
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerialState {
    InStock,
    Sold,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SerialRecord {
    pub item_id: ItemId,
    pub state: SerialState,
}

/// Registry for serial numbers / IMEI: one physical unit, one record,
/// sold at most once. Returns re-register through `mark_returned`.
#[derive(Debug, Clone, Default)]
pub struct SerialRegistry {
    records: HashMap<String, SerialRecord>,
}

impl SerialRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, serial: impl Into<String>, item_id: ItemId) -> Result<(), LotError> {
        let serial = serial.into();
        if self.records.contains_key(&serial) {
            return Err(LotError::DuplicateSerial { serial });
        }
        self.records.insert(
            serial,
            SerialRecord {
                item_id,
                state: SerialState::InStock,
            },
        );
        Ok(())
    }

    pub fn get(&self, serial: &str) -> Option<&SerialRecord> {
        self.records.get(serial)
    }

    pub fn mark_sold(&mut self, serial: &str) -> Result<(), LotError> {
        let record = self
            .records
            .get_mut(serial)
            .ok_or_else(|| LotError::UnknownSerial {
                serial: serial.to_string(),
            })?;
        if record.state == SerialState::Sold {
            return Err(LotError::SerialAlreadySold {
                serial: serial.to_string(),
            });
        }
        record.state = SerialState::Sold;
        Ok(())
    }

    pub fn mark_returned(&mut self, serial: &str) -> Result<(), LotError> {
        let record = self
            .records
            .get_mut(serial)
            .ok_or_else(|| LotError::UnknownSerial {
                serial: serial.to_string(),
            })?;
        record.state = SerialState::InStock;
        Ok(())
    }

    pub fn in_stock_count(&self, item_id: ItemId) -> usize {
        self.records
            .values()
            .filter(|r| r.item_id == item_id && r.state == SerialState::InStock)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn lot(id: u64, qty: &str, expiry: Option<i64>) -> Lot {
        Lot {
            lot_id: id,
            item_id: ItemId(1),
            quantity: d(qty),
            expiry_day: expiry,
            unit_cost: d("10"),
        }
    }

    #[test]
    fn fefo_allocates_earliest_expiry_first() {
        let lots = vec![
            lot(1, "10", Some(300)),
            lot(2, "5", Some(200)),
            lot(3, "10", None),
            lot(4, "3", Some(200)),
        ];
        let allocations = allocate_fefo(&lots, ItemId(1), d("9")).unwrap();
        // Expiry 200 lots first (id order), then expiry 300.
        assert_eq!(
            allocations,
            vec![
                LotAllocation {
                    lot_id: 2,
                    quantity: d("5")
                },
                LotAllocation {
                    lot_id: 4,
                    quantity: d("3")
                },
                LotAllocation {
                    lot_id: 1,
                    quantity: d("1")
                },
            ]
        );
        // Non-perishable lot is touched only after dated lots run out.
        let allocations = allocate_fefo(&lots, ItemId(1), d("20")).unwrap();
        assert_eq!(allocations.last().unwrap().lot_id, 3);
        assert_eq!(allocations.last().unwrap().quantity, d("2"));
    }

    #[test]
    fn fefo_rejects_over_allocation() {
        let lots = vec![lot(1, "5", Some(200))];
        assert!(matches!(
            allocate_fefo(&lots, ItemId(1), d("6")),
            Err(LotError::InsufficientLots { .. })
        ));
        assert!(allocate_fefo(&lots, ItemId(1), d("0")).is_err());
        assert!(allocate_fefo(&lots, ItemId(99), d("1")).is_err());
    }

    #[test]
    fn expiring_report_includes_expired_and_soon() {
        let lots = vec![
            lot(1, "5", Some(90)),  // expired as of day 100
            lot(2, "5", Some(120)), // within 30 days
            lot(3, "5", Some(500)), // far future
            lot(4, "0", Some(95)),  // empty, ignored
            lot(5, "5", None),
        ];
        let expiring = expiring_lots(&lots, 100, 30);
        let ids: Vec<u64> = expiring.iter().map(|l| l.lot_id).collect();
        assert_eq!(ids, vec![1, 2]);
    }

    #[test]
    fn serial_lifecycle() {
        let mut registry = SerialRegistry::new();
        registry.register("IMEI-001", ItemId(5)).unwrap();
        registry.register("IMEI-002", ItemId(5)).unwrap();
        assert!(matches!(
            registry.register("IMEI-001", ItemId(5)),
            Err(LotError::DuplicateSerial { .. })
        ));
        assert_eq!(registry.in_stock_count(ItemId(5)), 2);

        registry.mark_sold("IMEI-001").unwrap();
        assert_eq!(registry.in_stock_count(ItemId(5)), 1);
        assert!(matches!(
            registry.mark_sold("IMEI-001"),
            Err(LotError::SerialAlreadySold { .. })
        ));
        assert!(matches!(
            registry.mark_sold("IMEI-999"),
            Err(LotError::UnknownSerial { .. })
        ));

        registry.mark_returned("IMEI-001").unwrap();
        assert_eq!(registry.in_stock_count(ItemId(5)), 2);
    }
}
