//! End-to-end core scenario: buy stock, sell part of it, and check that
//! stock, invoice, journal and profit all agree with each other.

use dokkan_core::accounting::{purchase_invoice_entry, sales_invoice_entry, Account, Settlement};
use dokkan_core::invoice::{invoice_totals, Discount, InvoiceLine};
use dokkan_core::stock::{ItemId, NegativeStockPolicy, StockLedger, StockMovement};
use rust_decimal::Decimal;
use std::str::FromStr;

fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

#[test]
fn buy_then_sell_keeps_stock_and_books_in_agreement() {
    let item = ItemId(1);
    let mut ledger = StockLedger::new(NegativeStockPolicy::Reject);

    // Buy 10 @ 100 + 14% VAT on credit.
    let purchase = invoice_totals(&[InvoiceLine {
        item_id: Some(item),
        description: "item".into(),
        quantity: d("10"),
        unit_price: d("100"),
        discount: Discount::None,
        tax_rate_percent: d("14"),
        price_includes_tax: false,
    }])
    .unwrap();
    let purchase_entry = purchase_invoice_entry(&purchase, Settlement::Credit).unwrap();
    ledger
        .apply(StockMovement::inbound(item, d("10"), d("100")))
        .unwrap();

    // Sell 4 @ 150 + 14% VAT for cash.
    let sale = invoice_totals(&[InvoiceLine {
        item_id: Some(item),
        description: "item".into(),
        quantity: d("4"),
        unit_price: d("150"),
        discount: Discount::None,
        tax_rate_percent: d("14"),
        price_includes_tax: false,
    }])
    .unwrap();
    let issued = ledger.apply(StockMovement::outbound(item, d("4"))).unwrap();
    let sale_entry = sales_invoice_entry(&sale, Settlement::Cash, issued.total_cost).unwrap();

    // Stock: 6 left @ 100 = 600.
    assert_eq!(ledger.position(item).quantity, d("6"));
    assert_eq!(ledger.total_value(), d("600.00"));

    // Inventory account: +1000 purchase, -400 COGS = 600, matching stock.
    let inventory_account =
        purchase_entry.net_for(Account::Inventory) + sale_entry.net_for(Account::Inventory);
    assert_eq!(inventory_account, ledger.total_value());

    // Profit on the sale: revenue 600 - COGS 400 = 200 (VAT is not profit).
    let profit = -sale_entry.net_for(Account::SalesRevenue) - sale_entry.net_for(Account::Cogs);
    assert_eq!(profit, d("200.00"));

    // Net VAT owed so far: output 84 - input 140 = -56 (credit carried).
    let net_vat =
        -sale_entry.net_for(Account::VatOutput) - purchase_entry.net_for(Account::VatInput);
    assert_eq!(net_vat, d("-56.00"));

    // Cash in: 684. Payables still owed: 1140.
    assert_eq!(sale_entry.net_for(Account::Cash), d("684.00"));
    assert_eq!(purchase_entry.net_for(Account::Payables), d("-1140.00"));
}
