//! Append-only stock ledger with moving-average cost.
//!
//! A position is never edited directly: it is the result of replaying
//! movements in chronological order. Corrections are a reversal movement
//! plus a new movement, never an edit of history.
//!
//! Note: replay is deterministic for a given order, but order matters —
//! buying then selling does not give the same average as selling then
//! buying. Backdated movements therefore need an explicit policy at the
//! application layer (recompute from that date, or period lock).

use crate::money::{round_cost, round_money};
use rust_decimal::Decimal;
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
// u128 so a UUID fits directly (UUID v7 in the database layer).
pub struct ItemId(pub u128);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NegativeStockPolicy {
    /// Reject an outbound movement larger than the available quantity.
    Reject,
    /// Allow the quantity to go negative (costed at the current average).
    Allow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovementKind {
    Inbound,
    Outbound,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StockMovement {
    pub item_id: ItemId,
    pub kind: MovementKind,
    /// Always positive; direction comes from `kind`.
    pub quantity: Decimal,
    /// Required for inbound (purchase / return / opening), ignored for
    /// outbound where the current average is the issue cost.
    pub unit_cost: Option<Decimal>,
}

impl StockMovement {
    pub fn inbound(item_id: ItemId, quantity: Decimal, unit_cost: Decimal) -> Self {
        Self {
            item_id,
            kind: MovementKind::Inbound,
            quantity,
            unit_cost: Some(unit_cost),
        }
    }

    pub fn outbound(item_id: ItemId, quantity: Decimal) -> Self {
        Self {
            item_id,
            kind: MovementKind::Outbound,
            quantity,
            unit_cost: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StockPosition {
    pub quantity: Decimal,
    pub average_cost: Decimal,
}

impl StockPosition {
    pub fn empty() -> Self {
        Self {
            quantity: Decimal::ZERO,
            average_cost: Decimal::ZERO,
        }
    }

    /// Inventory value of this position, rounded to piastres.
    pub fn value(&self) -> Decimal {
        round_money(self.quantity * self.average_cost)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MovementOutcome {
    pub position: StockPosition,
    /// Unit cost applied to this movement (inbound cost, or the average
    /// cost at issue time for outbound).
    pub unit_cost_applied: Decimal,
    /// `quantity * unit_cost_applied`, rounded to piastres. For a sale
    /// this is the COGS amount.
    pub total_cost: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StockError {
    NonPositiveQuantity {
        quantity: Decimal,
    },
    MissingUnitCost,
    NegativeUnitCost {
        unit_cost: Decimal,
    },
    InsufficientStock {
        item_id: ItemId,
        available: Decimal,
        requested: Decimal,
    },
    SameWarehouseTransfer,
}

impl fmt::Display for StockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StockError::NonPositiveQuantity { quantity } => {
                write!(f, "يجب أن تكون كمية الحركة موجبة، والقيمة {quantity}")
            }
            StockError::MissingUnitCost => write!(f, "حركة الدخول تحتاج إلى تكلفة وحدة"),
            StockError::NegativeUnitCost { unit_cost } => {
                write!(f, "لا يجوز أن تكون تكلفة الوحدة سالبة، والقيمة {unit_cost}")
            }
            StockError::InsufficientStock {
                item_id,
                available,
                requested,
            } => write!(
                f,
                "المتاح من الصنف {} هو {available}، ولا يجوز صرف {requested}",
                item_id.0
            ),
            StockError::SameWarehouseTransfer => {
                write!(f, "لا يجوز التحويل إلى المخزن نفسه، اختر مخزنًا آخر")
            }
        }
    }
}

impl std::error::Error for StockError {}

#[derive(Debug, Clone)]
pub struct StockLedger {
    policy: NegativeStockPolicy,
    positions: HashMap<ItemId, StockPosition>,
    movements: Vec<StockMovement>,
}

impl StockLedger {
    pub fn new(policy: NegativeStockPolicy) -> Self {
        Self {
            policy,
            positions: HashMap::new(),
            movements: Vec::new(),
        }
    }

    pub fn position(&self, item_id: ItemId) -> StockPosition {
        self.positions
            .get(&item_id)
            .copied()
            .unwrap_or_else(StockPosition::empty)
    }

    pub fn positions(&self) -> &HashMap<ItemId, StockPosition> {
        &self.positions
    }

    /// Start from persisted positions instead of replaying all history.
    /// The persistence layer loads current positions, seeds the ledger,
    /// applies new movements through the same code path as replay, and
    /// saves the resulting positions — average-cost logic lives only here.
    pub fn seeded(
        policy: NegativeStockPolicy,
        positions: impl IntoIterator<Item = (ItemId, StockPosition)>,
    ) -> Self {
        Self {
            policy,
            positions: positions.into_iter().collect(),
            movements: Vec::new(),
        }
    }

    pub fn movements(&self) -> &[StockMovement] {
        &self.movements
    }

    /// Total inventory value across all items, rounded to piastres.
    pub fn total_value(&self) -> Decimal {
        round_money(self.positions.values().map(|p| p.value()).sum())
    }

    pub fn apply(&mut self, movement: StockMovement) -> Result<MovementOutcome, StockError> {
        if movement.quantity <= Decimal::ZERO {
            return Err(StockError::NonPositiveQuantity {
                quantity: movement.quantity,
            });
        }
        let current = self.position(movement.item_id);

        let outcome = match movement.kind {
            MovementKind::Inbound => {
                let unit_cost = movement.unit_cost.ok_or(StockError::MissingUnitCost)?;
                if unit_cost < Decimal::ZERO {
                    return Err(StockError::NegativeUnitCost { unit_cost });
                }
                let new_quantity = current.quantity + movement.quantity;
                // Covering a negative position (offline oversell) with a
                // cheaper purchase must not produce a negative average:
                // once quantity is back above zero the covering cost is
                // the fresh average. While still negative/zero, keep the
                // previous average for the eventual COGS.
                let new_value =
                    current.quantity * current.average_cost + movement.quantity * unit_cost;
                let average_cost = if new_quantity > Decimal::ZERO {
                    if new_value < Decimal::ZERO {
                        // Cheap cover of a negative position: value math
                        // would go negative, so restart from cover cost.
                        round_cost(unit_cost)
                    } else {
                        round_cost(new_value / new_quantity)
                    }
                } else if current.average_cost > Decimal::ZERO {
                    current.average_cost
                } else {
                    round_cost(unit_cost)
                };
                MovementOutcome {
                    position: StockPosition {
                        quantity: new_quantity,
                        average_cost,
                    },
                    unit_cost_applied: unit_cost,
                    total_cost: round_money(movement.quantity * unit_cost),
                }
            }
            MovementKind::Outbound => {
                if self.policy == NegativeStockPolicy::Reject
                    && movement.quantity > current.quantity
                {
                    return Err(StockError::InsufficientStock {
                        item_id: movement.item_id,
                        available: current.quantity,
                        requested: movement.quantity,
                    });
                }
                let new_quantity = current.quantity - movement.quantity;
                let average_cost = if new_quantity == Decimal::ZERO {
                    Decimal::ZERO
                } else {
                    current.average_cost
                };
                MovementOutcome {
                    position: StockPosition {
                        quantity: new_quantity,
                        average_cost,
                    },
                    unit_cost_applied: current.average_cost,
                    total_cost: round_money(movement.quantity * current.average_cost),
                }
            }
        };

        self.positions.insert(movement.item_id, outcome.position);
        self.movements.push(movement);
        Ok(outcome)
    }

    /// Rebuild a ledger by replaying movements in the given (chronological)
    /// order. This is how a position is recovered from stored history.
    pub fn replay(
        policy: NegativeStockPolicy,
        movements: impl IntoIterator<Item = StockMovement>,
    ) -> Result<Self, StockError> {
        let mut ledger = Self::new(policy);
        for movement in movements {
            ledger.apply(movement)?;
        }
        Ok(ledger)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WarehouseId(pub u128);

/// Stock across warehouses: one ledger per warehouse, so each warehouse
/// keeps its own moving average. A transfer issues from the source at its
/// average and receives into the destination at that same cost — total
/// quantity and total value across warehouses do not change, and no
/// journal entry is needed while both warehouses share one inventory
/// account (per-warehouse inventory sub-accounts are an accountant call).
#[derive(Debug, Clone)]
pub struct WarehouseStock {
    policy: NegativeStockPolicy,
    ledgers: HashMap<WarehouseId, StockLedger>,
}

impl WarehouseStock {
    pub fn new(policy: NegativeStockPolicy) -> Self {
        Self {
            policy,
            ledgers: HashMap::new(),
        }
    }

    fn ledger_mut(&mut self, warehouse_id: WarehouseId) -> &mut StockLedger {
        let policy = self.policy;
        self.ledgers
            .entry(warehouse_id)
            .or_insert_with(|| StockLedger::new(policy))
    }

    pub fn apply(
        &mut self,
        warehouse_id: WarehouseId,
        movement: StockMovement,
    ) -> Result<MovementOutcome, StockError> {
        self.ledger_mut(warehouse_id).apply(movement)
    }

    pub fn position(&self, warehouse_id: WarehouseId, item_id: ItemId) -> StockPosition {
        self.ledgers
            .get(&warehouse_id)
            .map(|l| l.position(item_id))
            .unwrap_or_else(StockPosition::empty)
    }

    pub fn total_value(&self) -> Decimal {
        round_money(self.ledgers.values().map(|l| l.total_value()).sum())
    }

    /// Move quantity between warehouses at the source average cost.
    /// Fails without changing anything when the source cannot issue
    /// (under the Reject policy) or the warehouses are the same.
    pub fn transfer(
        &mut self,
        item_id: ItemId,
        from: WarehouseId,
        to: WarehouseId,
        quantity: Decimal,
    ) -> Result<MovementOutcome, StockError> {
        if from == to {
            return Err(StockError::SameWarehouseTransfer);
        }
        // Issue first: under Reject this errors before any state changes.
        // The matching receipt cannot fail for a positive quantity at a
        // non-negative average cost, so the pair is effectively atomic.
        let issued = self.apply(from, StockMovement::outbound(item_id, quantity))?;
        self.apply(
            to,
            StockMovement::inbound(item_id, quantity, issued.unit_cost_applied),
        )?;
        Ok(issued)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    const ITEM: ItemId = ItemId(1);

    #[test]
    fn moving_average_across_purchases() {
        let mut ledger = StockLedger::new(NegativeStockPolicy::Reject);
        ledger
            .apply(StockMovement::inbound(ITEM, d("10"), d("100")))
            .unwrap();
        let out = ledger
            .apply(StockMovement::inbound(ITEM, d("10"), d("120")))
            .unwrap();
        assert_eq!(out.position.quantity, d("20"));
        assert_eq!(out.position.average_cost, d("110"));
        assert_eq!(out.position.value(), d("2200.00"));
    }

    #[test]
    fn sale_issues_at_average_and_keeps_average() {
        let mut ledger = StockLedger::new(NegativeStockPolicy::Reject);
        ledger
            .apply(StockMovement::inbound(ITEM, d("10"), d("100")))
            .unwrap();
        ledger
            .apply(StockMovement::inbound(ITEM, d("10"), d("120")))
            .unwrap();
        let sale = ledger.apply(StockMovement::outbound(ITEM, d("5"))).unwrap();
        assert_eq!(sale.unit_cost_applied, d("110"));
        assert_eq!(sale.total_cost, d("550.00")); // COGS
        assert_eq!(sale.position.quantity, d("15"));
        assert_eq!(sale.position.average_cost, d("110"));
        assert_eq!(sale.position.value(), d("1650.00"));
    }

    #[test]
    fn selling_everything_zeroes_average() {
        let mut ledger = StockLedger::new(NegativeStockPolicy::Reject);
        ledger
            .apply(StockMovement::inbound(ITEM, d("3"), d("33.3333")))
            .unwrap();
        let sale = ledger.apply(StockMovement::outbound(ITEM, d("3"))).unwrap();
        assert_eq!(sale.position.quantity, Decimal::ZERO);
        assert_eq!(sale.position.average_cost, Decimal::ZERO);
        assert_eq!(sale.position.value(), d("0.00"));
    }

    #[test]
    fn covering_negative_stock_never_makes_negative_average() {
        // Offline oversell: 5 on hand @100, sell 8, cover with 10 @10.
        // Value math would give -28.57 average and the next sale's COGS
        // would be negative; the covering cost becomes the average.
        let mut ledger = StockLedger::new(NegativeStockPolicy::Allow);
        ledger
            .apply(StockMovement::inbound(ITEM, d("5"), d("100")))
            .unwrap();
        ledger.apply(StockMovement::outbound(ITEM, d("8"))).unwrap();
        let cover = ledger
            .apply(StockMovement::inbound(ITEM, d("10"), d("10")))
            .unwrap();
        assert_eq!(cover.position.quantity, d("7"));
        assert_eq!(cover.position.average_cost, d("10"));
    }

    #[test]
    fn reject_policy_blocks_overselling() {
        let mut ledger = StockLedger::new(NegativeStockPolicy::Reject);
        ledger
            .apply(StockMovement::inbound(ITEM, d("2"), d("50")))
            .unwrap();
        let err = ledger.apply(StockMovement::outbound(ITEM, d("3")));
        assert!(matches!(err, Err(StockError::InsufficientStock { .. })));
        // Failed movement is not recorded and position is untouched.
        assert_eq!(ledger.movements().len(), 1);
        assert_eq!(ledger.position(ITEM).quantity, d("2"));
    }

    #[test]
    fn allow_policy_goes_negative_then_cover_preserves_value() {
        let mut ledger = StockLedger::new(NegativeStockPolicy::Allow);
        ledger
            .apply(StockMovement::inbound(ITEM, d("5"), d("100")))
            .unwrap();
        let sale = ledger.apply(StockMovement::outbound(ITEM, d("8"))).unwrap();
        assert_eq!(sale.position.quantity, d("-3"));
        assert_eq!(sale.total_cost, d("800.00"));
        // Cover with a purchase at 120: value was -300, add 10*120=1200,
        // remaining 7 units carry 900 => average 128.5714.
        let cover = ledger
            .apply(StockMovement::inbound(ITEM, d("10"), d("120")))
            .unwrap();
        assert_eq!(cover.position.quantity, d("7"));
        assert_eq!(cover.position.average_cost, d("128.5714"));
    }

    #[test]
    fn fractional_quantities_work() {
        let mut ledger = StockLedger::new(NegativeStockPolicy::Reject);
        ledger
            .apply(StockMovement::inbound(ITEM, d("2.5"), d("40")))
            .unwrap();
        let sale = ledger
            .apply(StockMovement::outbound(ITEM, d("0.75")))
            .unwrap();
        assert_eq!(sale.position.quantity, d("1.75"));
        assert_eq!(sale.total_cost, d("30.00"));
    }

    #[test]
    fn invalid_movements_are_rejected() {
        let mut ledger = StockLedger::new(NegativeStockPolicy::Allow);
        assert!(matches!(
            ledger.apply(StockMovement::inbound(ITEM, d("0"), d("10"))),
            Err(StockError::NonPositiveQuantity { .. })
        ));
        assert!(matches!(
            ledger.apply(StockMovement::inbound(ITEM, d("1"), d("-5"))),
            Err(StockError::NegativeUnitCost { .. })
        ));
        let no_cost = StockMovement {
            item_id: ITEM,
            kind: MovementKind::Inbound,
            quantity: d("1"),
            unit_cost: None,
        };
        assert!(matches!(
            ledger.apply(no_cost),
            Err(StockError::MissingUnitCost)
        ));
        assert!(ledger.movements().is_empty());
    }

    #[test]
    fn free_goods_at_zero_cost_are_allowed() {
        let mut ledger = StockLedger::new(NegativeStockPolicy::Reject);
        ledger
            .apply(StockMovement::inbound(ITEM, d("10"), d("100")))
            .unwrap();
        let bonus = ledger
            .apply(StockMovement::inbound(ITEM, d("2"), d("0")))
            .unwrap();
        // 1000 spread over 12 units.
        assert_eq!(bonus.position.average_cost, d("83.3333"));
    }

    #[test]
    fn replay_rebuilds_same_position() {
        let movements = vec![
            StockMovement::inbound(ITEM, d("10"), d("100")),
            StockMovement::inbound(ItemId(2), d("4"), d("25")),
            StockMovement::outbound(ITEM, d("3")),
            StockMovement::inbound(ITEM, d("5"), d("130")),
        ];
        let mut live = StockLedger::new(NegativeStockPolicy::Reject);
        for m in &movements {
            live.apply(m.clone()).unwrap();
        }
        let replayed = StockLedger::replay(NegativeStockPolicy::Reject, movements).unwrap();
        assert_eq!(live.position(ITEM), replayed.position(ITEM));
        assert_eq!(live.position(ItemId(2)), replayed.position(ItemId(2)));
        assert_eq!(live.total_value(), replayed.total_value());
    }

    #[test]
    fn reversal_restores_quantity() {
        // Correction pattern: outbound then an equal inbound at the issue
        // cost returns quantity and value to where they were.
        let mut ledger = StockLedger::new(NegativeStockPolicy::Reject);
        ledger
            .apply(StockMovement::inbound(ITEM, d("10"), d("100")))
            .unwrap();
        let sale = ledger.apply(StockMovement::outbound(ITEM, d("4"))).unwrap();
        let back = ledger
            .apply(StockMovement::inbound(ITEM, d("4"), sale.unit_cost_applied))
            .unwrap();
        assert_eq!(back.position.quantity, d("10"));
        assert_eq!(back.position.value(), d("1000.00"));
    }

    #[test]
    fn warehouse_transfer_preserves_total_value() {
        let main = WarehouseId(1);
        let branch = WarehouseId(2);
        let mut stock = WarehouseStock::new(NegativeStockPolicy::Reject);
        stock
            .apply(main, StockMovement::inbound(ITEM, d("10"), d("100")))
            .unwrap();
        stock
            .apply(branch, StockMovement::inbound(ITEM, d("10"), d("140")))
            .unwrap();
        assert_eq!(stock.total_value(), d("2400.00"));

        // Move 4 from main (avg 100) to branch: branch average becomes
        // (1400 + 400) / 14 = 128.5714, totals unchanged.
        let moved = stock.transfer(ITEM, main, branch, d("4")).unwrap();
        assert_eq!(moved.unit_cost_applied, d("100"));
        assert_eq!(stock.position(main, ITEM).quantity, d("6"));
        assert_eq!(stock.position(branch, ITEM).quantity, d("14"));
        assert_eq!(stock.position(branch, ITEM).average_cost, d("128.5714"));
        assert_eq!(stock.total_value(), d("2400.00"));

        // Over-transfer and same-warehouse transfer change nothing.
        assert!(stock.transfer(ITEM, main, branch, d("99")).is_err());
        assert!(matches!(
            stock.transfer(ITEM, main, main, d("1")),
            Err(StockError::SameWarehouseTransfer)
        ));
        assert_eq!(stock.position(main, ITEM).quantity, d("6"));
        assert_eq!(stock.total_value(), d("2400.00"));
    }
}
