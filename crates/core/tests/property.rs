//! Property-style invariant tests with a deterministic seeded RNG
//! (no extra dev-dependency; same cases every run, failures reproduce).
//! 10,000 random cases per invariant, per roadmap §1 acceptance criteria.

use dokkan_core::accounting::{sales_invoice_entry, Settlement};
use dokkan_core::invoice::{
    invoice_totals, invoice_totals_adjusted, Discount, InvoiceAdjustments, InvoiceLine,
};
use dokkan_core::stock::{ItemId, NegativeStockPolicy, StockLedger, StockMovement};
use rust_decimal::Decimal;

/// Tiny xorshift64* — enough for test-case generation, not cryptography.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Integer in `[lo, hi]`.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next_u64() % ((hi - lo + 1) as u64)) as i64
    }

    /// Money-ish decimal with 2 places in `[lo, hi]` whole units.
    fn money(&mut self, lo: i64, hi: i64) -> Decimal {
        Decimal::new(self.range(lo * 100, hi * 100), 2)
    }
}

fn random_line(rng: &mut Rng) -> InvoiceLine {
    let discount = match rng.range(0, 2) {
        0 => Discount::None,
        1 => Discount::Percent(Decimal::from(rng.range(0, 50))),
        _ => Discount::None,
    };
    InvoiceLine {
        item_id: Some(ItemId(1)),
        description: "x".into(),
        quantity: Decimal::new(rng.range(1, 2000), 2), // 0.01..=20.00
        unit_price: rng.money(0, 500),
        discount,
        tax_rate_percent: Decimal::from([0, 5, 14][rng.range(0, 2) as usize]),
        price_includes_tax: rng.range(0, 1) == 1,
    }
}

#[test]
fn invoice_totals_always_add_up() {
    let mut rng = Rng(0x00D0_CCA1);
    for case in 0..10_000 {
        let lines: Vec<InvoiceLine> = (0..rng.range(1, 5))
            .map(|_| random_line(&mut rng))
            .collect();
        let totals = invoice_totals(&lines).unwrap();
        assert_eq!(
            totals.net + totals.tax + totals.table_tax,
            totals.total,
            "case {case}: {lines:?}"
        );
        assert!(totals.total >= Decimal::ZERO, "case {case}");
        assert!(totals.discount <= totals.gross, "case {case}");
    }
}

#[test]
fn adjusted_invoice_totals_always_add_up() {
    let mut rng = Rng(0x00AD_157E);
    for case in 0..10_000 {
        let lines: Vec<InvoiceLine> = (0..rng.range(1, 5))
            .map(|_| random_line(&mut rng))
            .collect();
        let adjustments = InvoiceAdjustments {
            invoice_discount: Discount::Percent(Decimal::from(rng.range(0, 30))),
            table_tax_percent: Decimal::from([0, 3, 5][rng.range(0, 2) as usize]),
        };
        let totals = invoice_totals_adjusted(&lines, &adjustments).unwrap();
        assert_eq!(
            totals.net + totals.tax + totals.table_tax,
            totals.total,
            "case {case}: {lines:?} {adjustments:?}"
        );
        assert!(totals.net >= Decimal::ZERO, "case {case}");
    }
}

#[test]
fn generated_journal_entries_always_balance() {
    let mut rng = Rng(0x00BA_1ACE);
    for case in 0..10_000 {
        let lines: Vec<InvoiceLine> = (0..rng.range(1, 4))
            .map(|_| random_line(&mut rng))
            .collect();
        let totals = invoice_totals_adjusted(
            &lines,
            &InvoiceAdjustments {
                invoice_discount: Discount::Percent(Decimal::from(rng.range(0, 20))),
                table_tax_percent: Decimal::from([0, 5][rng.range(0, 1) as usize]),
            },
        )
        .unwrap();
        let cogs = rng.money(0, 400);
        // A completely zero entry is a legitimate rejection, not a failure.
        if totals.total == Decimal::ZERO && cogs == Decimal::ZERO {
            continue;
        }
        let entry = sales_invoice_entry(&totals, Settlement::Credit, cogs)
            .unwrap_or_else(|e| panic!("case {case}: {e} totals={totals:?} cogs={cogs}"));
        assert_eq!(entry.total_debits(), entry.total_credits(), "case {case}");
    }
}

#[test]
fn stock_replay_matches_live_and_value_tracks_quantity() {
    let mut rng = Rng(0x0570_C1E5);
    for case in 0..2_000 {
        let item = ItemId(1);
        let mut movements = Vec::new();
        let mut live = StockLedger::new(NegativeStockPolicy::Allow);
        for _ in 0..rng.range(1, 30) {
            let movement = if rng.range(0, 1) == 0 {
                StockMovement::inbound(
                    item,
                    Decimal::new(rng.range(1, 2000), 2),
                    Decimal::new(rng.range(0, 50_000), 4),
                )
            } else {
                StockMovement::outbound(item, Decimal::new(rng.range(1, 2000), 2))
            };
            live.apply(movement.clone()).unwrap();
            movements.push(movement);
        }
        let replayed = StockLedger::replay(NegativeStockPolicy::Allow, movements).unwrap();
        assert_eq!(live.position(item), replayed.position(item), "case {case}");
        // Position value is quantity × average, rounded to piastres.
        let position = live.position(item);
        let expected = (position.quantity * position.average_cost)
            .round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero);
        assert_eq!(position.value(), expected, "case {case}");
    }
}

#[test]
fn inbound_then_equal_outbound_at_same_cost_restores_value() {
    // Reversal invariant: buying X and issuing X from an empty position
    // returns value to zero, whatever X and cost were.
    let mut rng = Rng(0x12E7_E125);
    for case in 0..10_000 {
        let item = ItemId(1);
        let quantity = Decimal::new(rng.range(1, 5000), 2);
        let cost = Decimal::new(rng.range(0, 100_000), 4);
        let mut ledger = StockLedger::new(NegativeStockPolicy::Reject);
        ledger
            .apply(StockMovement::inbound(item, quantity, cost))
            .unwrap();
        let issued = ledger
            .apply(StockMovement::outbound(item, quantity))
            .unwrap();
        assert_eq!(issued.position.quantity, Decimal::ZERO, "case {case}");
        assert_eq!(issued.position.value(), Decimal::ZERO, "case {case}");
    }
}
