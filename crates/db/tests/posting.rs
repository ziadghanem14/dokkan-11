//! Integration tests against real PostgreSQL.
//! Requires TEST_DATABASE_URL pointing at a maintenance database whose
//! user can CREATE DATABASE, e.g.
//!   TEST_DATABASE_URL=postgres://dokkan:dokkan@localhost:5432/postgres
//! Each test gets its own throwaway database. Without the env var the
//! tests print a notice and pass vacuously — CI must set it.

use chrono::NaiveDate;
use dokkan_db::models::{NewItem, NewItemUnit, NewParty};
use dokkan_db::payments::{AllocationInput, PostPayment};
use dokkan_db::posting::{DiscountInput, InvoiceKind, PostInvoice, PostInvoiceLine};
use dokkan_db::{Db, DbError};
use rust_decimal::Decimal;
use std::str::FromStr;
use uuid::Uuid;

fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

fn date(s: &str) -> NaiveDate {
    NaiveDate::from_str(s).unwrap()
}

struct TestDb {
    db: Db,
    maintenance_url: String,
    db_name: String,
}

async fn setup() -> Option<TestDb> {
    let maintenance_url = std::env::var("TEST_DATABASE_URL").ok()?;
    let db_name = format!("dokkan_test_{}", Uuid::now_v7().simple());
    let admin = sqlx::PgPool::connect(&maintenance_url).await.unwrap();
    sqlx::query(&format!("CREATE DATABASE \"{db_name}\""))
        .execute(&admin)
        .await
        .unwrap();
    admin.close().await;

    let base = maintenance_url
        .rsplit_once('/')
        .map(|(prefix, _)| prefix.to_string())
        .unwrap();
    let db = Db::connect(&format!("{base}/{db_name}")).await.unwrap();
    db.migrate().await.unwrap();
    Some(TestDb {
        db,
        maintenance_url,
        db_name,
    })
}

impl TestDb {
    async fn cleanup(self) {
        self.db.pool().close().await;
        let admin = sqlx::PgPool::connect(&self.maintenance_url).await.unwrap();
        let _ = sqlx::query(&format!(
            "DROP DATABASE IF EXISTS \"{}\" WITH (FORCE)",
            self.db_name
        ))
        .execute(&admin)
        .await;
        admin.close().await;
    }
}

struct Fixture {
    company_id: Uuid,
    branch_id: Uuid,
    warehouse_id: Uuid,
    customer_id: Uuid,
    supplier_id: Uuid,
    item_id: Uuid,
}

async fn fixture(db: &Db) -> Fixture {
    let company = db.create_company("محل الاختبار").await.unwrap();
    let branch = db.create_branch(company.id, "الرئيسي").await.unwrap();
    let warehouse = db
        .create_warehouse(company.id, branch.id, "المخزن الرئيسي")
        .await
        .unwrap();
    let customer = db
        .create_party(
            company.id,
            &NewParty {
                kind: "customer".into(),
                name: "عميل آجل".into(),
                phone: None,
                tax_id: None,
                credit_limit: None,
                credit_policy: None,
            },
        )
        .await
        .unwrap();
    let supplier = db
        .create_party(
            company.id,
            &NewParty {
                kind: "supplier".into(),
                name: "مورد".into(),
                phone: None,
                tax_id: None,
                credit_limit: None,
                credit_policy: None,
            },
        )
        .await
        .unwrap();
    let item = db
        .create_item(
            company.id,
            &NewItem {
                sku: "ITEM-1".into(),
                name: "صنف اختبار".into(),
                base_unit_name: Some("قطعة".into()),
                tax_rate_percent: Some(d("14")),
                price_includes_tax: Some(false),
                track_stock: Some(true),
                min_stock: None,
                category: String::new(),
                units: vec![
                    NewItemUnit {
                        name: "قطعة".into(),
                        factor_to_base: d("1"),
                        barcode: Some("111".into()),
                        selling_price: Some(d("300")),
                        is_base: true,
                    },
                    NewItemUnit {
                        name: "كرتونة".into(),
                        factor_to_base: d("12"),
                        barcode: Some("222".into()),
                        selling_price: None,
                        is_base: false,
                    },
                ],
            },
        )
        .await
        .unwrap();
    Fixture {
        company_id: company.id,
        branch_id: branch.id,
        warehouse_id: warehouse.id,
        customer_id: customer.id,
        supplier_id: supplier.id,
        item_id: item.item.id,
    }
}

fn invoice(
    fx: &Fixture,
    kind: InvoiceKind,
    party_id: Option<Uuid>,
    settlement: &str,
    unit: &str,
    quantity: &str,
    unit_price: &str,
) -> PostInvoice {
    PostInvoice {
        company_id: fx.company_id,
        branch_id: fx.branch_id,
        warehouse_id: fx.warehouse_id,
        party_id,
        invoice_type: kind,
        device_id: "dev1".into(),
        business_date: date("2026-12-24"),
        due_date: Some(date("2027-01-23")),
        settlement: settlement.into(),
        payment_method: "cash".into(),
        invoice_discount: DiscountInput::none(),
        table_tax_percent: Decimal::ZERO,
        lines: vec![PostInvoiceLine {
            item_id: Some(fx.item_id),
            description: None,
            unit_name: unit.into(),
            quantity_in_unit: d(quantity),
            unit_price: d(unit_price),
            discount: DiscountInput::none(),
            tax_rate_percent: None,
            price_includes_tax: None,
        }],
        created_by: None,
        sales_rep: None,
        note: None,
        allow_below_cost: false,
        allow_price_override: true,
        allow_negative_stock: false,
        client_uuid: None,
        original_invoice_id: None,
    }
}

#[tokio::test]
async fn purchase_then_sale_is_atomic_and_consistent() {
    let Some(test) = setup().await else {
        eprintln!("TEST_DATABASE_URL not set, skipping");
        return;
    };
    let db = &test.db;
    let fx = fixture(db).await;

    // Buy 2 cartons (24 pieces) @ 2400/carton on credit.
    let purchase = db
        .post_invoice(&invoice(
            &fx,
            InvoiceKind::Purchase,
            Some(fx.supplier_id),
            "credit",
            "كرتونة",
            "2",
            "2400",
        ))
        .await
        .unwrap();
    assert_eq!(purchase.net, d("4800.00"));
    assert_eq!(purchase.tax, d("672.00"));
    assert_eq!(purchase.total, d("5472.00"));
    assert!(purchase.document_number.starts_with("PINV-"));

    let positions = db.stock_positions(fx.company_id, None).await.unwrap();
    assert_eq!(positions.len(), 1);
    assert_eq!(positions[0].quantity, d("24"));
    assert_eq!(positions[0].average_cost, d("200"));

    // Sell 5 pieces @ 300 on credit: COGS 5*200=1000.
    let sale = db
        .post_invoice(&invoice(
            &fx,
            InvoiceKind::Sale,
            Some(fx.customer_id),
            "credit",
            "قطعة",
            "5",
            "300",
        ))
        .await
        .unwrap();
    assert_eq!(sale.net, d("1500.00"));
    assert_eq!(sale.tax, d("210.00"));
    assert_eq!(sale.total, d("1710.00"));
    assert_eq!(sale.cogs_total, d("1000.00"));

    let positions = db.stock_positions(fx.company_id, None).await.unwrap();
    assert_eq!(positions[0].quantity, d("19"));
    assert_eq!(positions[0].average_cost, d("200"));

    // Balances derive from the journal.
    assert_eq!(
        db.party_balance(fx.company_id, fx.customer_id)
            .await
            .unwrap(),
        d("1710.00")
    );
    assert_eq!(
        db.party_balance(fx.company_id, fx.supplier_id)
            .await
            .unwrap(),
        d("5472.00")
    );

    // Trial balance balances overall.
    let trial = db.trial_balance(fx.company_id).await.unwrap();
    let debits: Decimal = trial.iter().map(|(_, dr, _)| *dr).sum();
    let credits: Decimal = trial.iter().map(|(_, _, cr)| *cr).sum();
    assert_eq!(debits, credits);

    // Overselling fails and leaves everything untouched.
    let invoices_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM invoices WHERE company_id = $1")
            .bind(fx.company_id)
            .fetch_one(db.pool())
            .await
            .unwrap();
    let journal_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM journal_entries WHERE company_id = $1")
            .bind(fx.company_id)
            .fetch_one(db.pool())
            .await
            .unwrap();
    let oversell = db
        .post_invoice(&invoice(
            &fx,
            InvoiceKind::Sale,
            Some(fx.customer_id),
            "credit",
            "قطعة",
            "100",
            "300",
        ))
        .await;
    assert!(matches!(oversell, Err(DbError::Stock(_))), "{oversell:?}");
    let invoices_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM invoices WHERE company_id = $1")
            .bind(fx.company_id)
            .fetch_one(db.pool())
            .await
            .unwrap();
    let journal_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM journal_entries WHERE company_id = $1")
            .bind(fx.company_id)
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(invoices_before, invoices_after);
    assert_eq!(journal_before, journal_after);
    let positions = db.stock_positions(fx.company_id, None).await.unwrap();
    assert_eq!(positions[0].quantity, d("19"));

    test.cleanup().await;
}

#[tokio::test]
async fn payment_allocation_statement_and_aging() {
    let Some(test) = setup().await else {
        eprintln!("TEST_DATABASE_URL not set, skipping");
        return;
    };
    let db = &test.db;
    let fx = fixture(db).await;

    db.post_invoice(&invoice(
        &fx,
        InvoiceKind::Purchase,
        Some(fx.supplier_id),
        "credit",
        "كرتونة",
        "2",
        "2400",
    ))
    .await
    .unwrap();
    let sale = db
        .post_invoice(&invoice(
            &fx,
            InvoiceKind::Sale,
            Some(fx.customer_id),
            "credit",
            "قطعة",
            "5",
            "300",
        ))
        .await
        .unwrap();

    // Partial receipt 710 allocated to the sale; remaining 1000.
    let payment = db
        .post_payment(&PostPayment {
            company_id: fx.company_id,
            branch_id: fx.branch_id,
            party_id: fx.customer_id,
            kind: "receipt".into(),
            amount: d("710"),
            business_date: date("2026-12-26"),
            method: "cash".into(),
            device_id: "dev1".into(),
            allocations: vec![AllocationInput {
                invoice_id: sale.invoice_id,
                amount: d("710"),
            }],
            created_by: None,
            client_uuid: None,
        })
        .await
        .unwrap();
    assert_eq!(payment.allocated, d("710"));
    assert_eq!(payment.unallocated, Decimal::ZERO);

    let detail = db
        .get_invoice(fx.company_id, sale.invoice_id)
        .await
        .unwrap();
    assert_eq!(detail.invoice.remaining_amount, d("1000.00"));
    assert_eq!(
        db.party_balance(fx.company_id, fx.customer_id)
            .await
            .unwrap(),
        d("1000.00")
    );

    // Over-allocation is rejected.
    let over = db
        .post_payment(&PostPayment {
            company_id: fx.company_id,
            branch_id: fx.branch_id,
            party_id: fx.customer_id,
            kind: "receipt".into(),
            amount: d("2000"),
            business_date: date("2026-12-27"),
            method: "cash".into(),
            device_id: "dev1".into(),
            allocations: vec![AllocationInput {
                invoice_id: sale.invoice_id,
                amount: d("2000"),
            }],
            created_by: None,
            client_uuid: None,
        })
        .await;
    assert!(matches!(over, Err(DbError::Validation(_))), "{over:?}");

    // Statement: +1710 sale, -710 receipt, closing 1000.
    let statement = db
        .party_statement(
            fx.company_id,
            fx.customer_id,
            date("2026-12-01"),
            date("2026-12-31"),
        )
        .await
        .unwrap();
    assert_eq!(statement.opening_balance, Decimal::ZERO);
    assert_eq!(statement.lines.len(), 2);
    assert_eq!(statement.closing_balance, d("1000.00"));

    // Aging as of 2027-03-01: due 2027-01-23 is 37 days overdue.
    let aging = db
        .aging(fx.company_id, Some(fx.customer_id), date("2027-03-01"))
        .await
        .unwrap();
    assert_eq!(aging.days_31_60, d("1000.00"));
    assert_eq!(aging.total, d("1000.00"));

    // Company-wide aging is customer receivables only: the open purchase
    // invoice (5472 owed to the supplier) must not inflate it, while the
    // supplier's own aging shows what we owe.
    let company_aging = db
        .aging(fx.company_id, None, date("2027-03-01"))
        .await
        .unwrap();
    assert_eq!(company_aging.total, d("1000.00"));
    let supplier_aging = db
        .aging(fx.company_id, Some(fx.supplier_id), date("2027-03-01"))
        .await
        .unwrap();
    assert_eq!(supplier_aging.total, d("5472.00"));

    test.cleanup().await;
}

#[tokio::test]
async fn credit_limit_block_period_lock_and_company_isolation() {
    let Some(test) = setup().await else {
        eprintln!("TEST_DATABASE_URL not set, skipping");
        return;
    };
    let db = &test.db;
    let fx = fixture(db).await;

    db.post_invoice(&invoice(
        &fx,
        InvoiceKind::Purchase,
        Some(fx.supplier_id),
        "credit",
        "كرتونة",
        "2",
        "2400",
    ))
    .await
    .unwrap();

    // Customer with a hard 500 limit cannot take a 1710 credit sale.
    let limited = db
        .create_party(
            fx.company_id,
            &NewParty {
                kind: "customer".into(),
                name: "عميل محدود".into(),
                phone: None,
                tax_id: None,
                credit_limit: Some(d("500")),
                credit_policy: Some("block".into()),
            },
        )
        .await
        .unwrap();
    let blocked = db
        .post_invoice(&invoice(
            &fx,
            InvoiceKind::Sale,
            Some(limited.id),
            "credit",
            "قطعة",
            "5",
            "300",
        ))
        .await;
    assert!(
        matches!(blocked, Err(DbError::CreditLimitExceeded { .. })),
        "{blocked:?}"
    );

    // Period lock rejects backdated posting.
    db.lock_period(fx.company_id, date("2026-12-31"))
        .await
        .unwrap();
    let backdated = db
        .post_invoice(&invoice(
            &fx,
            InvoiceKind::Sale,
            Some(fx.customer_id),
            "cash",
            "قطعة",
            "1",
            "300",
        ))
        .await;
    assert!(
        matches!(backdated, Err(DbError::PeriodLocked { .. })),
        "{backdated:?}"
    );

    // Another company cannot see or use this company's item/party.
    let other = db.create_company("شركة تانية").await.unwrap();
    assert!(matches!(
        db.get_item(other.id, fx.item_id).await,
        Err(DbError::NotFound(_))
    ));
    assert!(matches!(
        db.get_party(other.id, fx.customer_id).await,
        Err(DbError::NotFound(_))
    ));

    test.cleanup().await;
}

#[tokio::test]
async fn database_refuses_unbalanced_journal() {
    let Some(test) = setup().await else {
        eprintln!("TEST_DATABASE_URL not set, skipping");
        return;
    };
    let db = &test.db;
    let company = db.create_company("شركة").await.unwrap();
    let entry_id = Uuid::now_v7();

    let mut tx = db.pool().begin().await.unwrap();
    sqlx::query(
        "INSERT INTO journal_entries (id, company_id, business_date, memo)
         VALUES ($1, $2, $3, 'bad')",
    )
    .bind(entry_id)
    .bind(company.id)
    .bind(date("2026-12-24"))
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO journal_lines (id, company_id, entry_id, account_code, debit, credit)
         VALUES ($1, $2, $3, '101', 100, 0)",
    )
    .bind(Uuid::now_v7())
    .bind(company.id)
    .bind(entry_id)
    .execute(&mut *tx)
    .await
    .unwrap();
    // Deferred constraint trigger fires at commit.
    assert!(tx.commit().await.is_err());

    test.cleanup().await;
}

#[tokio::test]
async fn reports_profit_loss_vat_and_analysis() {
    let Some(test) = setup().await else {
        eprintln!("TEST_DATABASE_URL not set, skipping");
        return;
    };
    let db = &test.db;
    let fx = fixture(db).await;
    db.post_invoice(&invoice(
        &fx,
        InvoiceKind::Purchase,
        Some(fx.supplier_id),
        "credit",
        "كرتونة",
        "2",
        "2400",
    ))
    .await
    .unwrap();
    db.post_invoice(&invoice(
        &fx,
        InvoiceKind::Sale,
        Some(fx.customer_id),
        "credit",
        "قطعة",
        "5",
        "300",
    ))
    .await
    .unwrap();

    // Revenue 1500, COGS 5*200=1000, gross = net = 500.
    let pl = db
        .profit_loss(fx.company_id, date("2026-12-01"), date("2026-12-31"))
        .await
        .unwrap();
    assert_eq!(pl.sales_revenue, d("1500.00"));
    assert_eq!(pl.cogs, d("1000.00"));
    assert_eq!(pl.gross_profit, d("500.00"));
    assert_eq!(pl.net_profit, d("500.00"));

    // Output VAT 210, input VAT 672, net carried forward -462.
    let vat = db
        .vat_report(fx.company_id, date("2026-12-01"), date("2026-12-31"))
        .await
        .unwrap();
    assert_eq!(vat.output_tax, d("210.00"));
    assert_eq!(vat.input_tax, d("672.00"));
    assert_eq!(vat.net_payable, d("-462.00"));
    assert!(vat.returns_included);

    let by_item = db
        .invoice_analysis(
            fx.company_id,
            "sale",
            "item",
            date("2026-12-01"),
            date("2026-12-31"),
        )
        .await
        .unwrap();
    assert_eq!(by_item.len(), 1);
    assert_eq!(by_item[0].label, "صنف اختبار");
    assert_eq!(by_item[0].quantity, d("5"));
    assert_eq!(by_item[0].net, d("1500.00"));

    let purchases_by_party = db
        .invoice_analysis(
            fx.company_id,
            "purchase",
            "party",
            date("2026-12-01"),
            date("2026-12-31"),
        )
        .await
        .unwrap();
    assert_eq!(purchases_by_party[0].label, "مورد");
    assert_eq!(purchases_by_party[0].net, d("4800.00"));

    test.cleanup().await;
}

#[tokio::test]
async fn import_and_opening_balances_migrate_cleanly() {
    use dokkan_db::import::{ImportItemRow, ImportPartyRow, OpeningBalanceRow, OpeningStockRow};
    let Some(test) = setup().await else {
        eprintln!("TEST_DATABASE_URL not set, skipping");
        return;
    };
    let db = &test.db;
    let fx = fixture(db).await;

    let item_row = |sku: &str, name: &str| ImportItemRow {
        sku: sku.into(),
        name: name.into(),
        base_unit: "قطعة".into(),
        selling_price: Some(d("80")),
        barcode: None,
        tax_rate_percent: Some(d("14")),
        price_includes_tax: Some(false),
        big_unit: Some("كرتونة".into()),
        big_factor: Some(d("12")),
        big_price: Some(d("900")),
        big_barcode: None,
    };
    let items = db
        .import_items(
            fx.company_id,
            vec![
                item_row("ITEM-2", "صنف مستورد"),
                item_row("ITEM-1", "مكرر"),
                item_row("ITEM-3", ""),
            ],
        )
        .await
        .unwrap();
    assert_eq!(items.created, 1);
    assert_eq!(items.skipped, 1);
    assert_eq!(items.errors.len(), 1);
    assert_eq!(items.errors[0].row, 3);

    let parties = db
        .import_parties(
            fx.company_id,
            vec![
                ImportPartyRow {
                    kind: "customer".into(),
                    name: "أحمد محمود".into(),
                    phone: Some("0100".into()),
                    tax_id: None,
                    credit_limit: None,
                },
                ImportPartyRow {
                    kind: "customer".into(),
                    name: "عميل آجل".into(),
                    phone: None,
                    tax_id: None,
                    credit_limit: None,
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(parties.created, 1);
    assert_eq!(parties.skipped, 1);

    // Opening stock merges into the position and posts a balanced entry.
    let stock = db
        .import_opening_stock(
            fx.company_id,
            fx.warehouse_id,
            date("2026-12-24"),
            None,
            vec![
                OpeningStockRow {
                    sku: "ITEM-2".into(),
                    quantity: d("10"),
                    unit_cost: d("50"),
                },
                OpeningStockRow {
                    sku: "NOPE".into(),
                    quantity: d("1"),
                    unit_cost: d("1"),
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(stock.created, 1);
    assert_eq!(stock.errors.len(), 1);
    let positions = db
        .stock_positions(fx.company_id, Some(fx.warehouse_id))
        .await
        .unwrap();
    let imported = positions
        .iter()
        .find(|p| p.quantity == d("10"))
        .expect("opening position");
    assert_eq!(imported.average_cost, d("50"));

    // Opening balances: customer owes 700, we owe supplier 900.
    let balances = db
        .import_opening_balances(
            fx.company_id,
            fx.branch_id,
            fx.warehouse_id,
            date("2026-12-24"),
            None,
            vec![
                OpeningBalanceRow {
                    party_name: "أحمد محمود".into(),
                    kind: "customer".into(),
                    amount: d("700"),
                    due_date: Some(date("2026-12-01")),
                },
                OpeningBalanceRow {
                    party_name: "مورد".into(),
                    kind: "supplier".into(),
                    amount: d("900"),
                    due_date: Some(date("2027-01-15")),
                },
                OpeningBalanceRow {
                    party_name: "مش موجود".into(),
                    kind: "customer".into(),
                    amount: d("5"),
                    due_date: None,
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(balances.created, 2);
    assert_eq!(balances.errors.len(), 1);

    // Aged and in balance, but not sales and not VAT.
    let aging = db
        .aging(fx.company_id, None, date("2026-12-24"))
        .await
        .unwrap();
    assert_eq!(aging.total, d("700.00"));
    assert_eq!(aging.days_1_30, d("700.00"));
    let sales = db
        .invoice_analysis(
            fx.company_id,
            "sale",
            "day",
            date("2026-12-01"),
            date("2026-12-31"),
        )
        .await
        .unwrap();
    assert!(sales.is_empty());
    let vat = db
        .vat_report(fx.company_id, date("2026-12-01"), date("2026-12-31"))
        .await
        .unwrap();
    assert_eq!(vat.net_payable, Decimal::ZERO);

    // The opening document is allocatable in a receipt voucher.
    let customers = db
        .list_parties(fx.company_id, Some("customer"))
        .await
        .unwrap();
    let ahmed = customers.iter().find(|p| p.name == "أحمد محمود").unwrap();
    assert_eq!(
        db.party_balance(fx.company_id, ahmed.id).await.unwrap(),
        d("700.00")
    );
    let open = db
        .list_invoices(fx.company_id, Some(ahmed.id), true)
        .await
        .unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].invoice_type, "opening_balance");
    db.post_payment(&PostPayment {
        company_id: fx.company_id,
        branch_id: fx.branch_id,
        party_id: ahmed.id,
        kind: "receipt".into(),
        amount: d("700"),
        business_date: date("2026-12-26"),
        method: "cash".into(),
        device_id: "dev1".into(),
        allocations: vec![AllocationInput {
            invoice_id: open[0].id,
            amount: d("700"),
        }],
        created_by: None,
        client_uuid: None,
    })
    .await
    .unwrap();
    assert_eq!(
        db.party_balance(fx.company_id, ahmed.id).await.unwrap(),
        Decimal::ZERO
    );

    // Trial balance still closes, including the 301 equity account.
    let trial = db.trial_balance(fx.company_id).await.unwrap();
    let debits: Decimal = trial.iter().map(|(_, debit, _)| *debit).sum();
    let credits: Decimal = trial.iter().map(|(_, _, credit)| *credit).sum();
    assert_eq!(debits, credits);
    assert!(trial.iter().any(|(code, _, _)| code == "301"));

    test.cleanup().await;
}

#[tokio::test]
async fn offline_sync_is_idempotent_and_warns_on_negative_stock() {
    use dokkan_db::import::OpeningStockRow;
    use dokkan_db::sync::SyncOperation;
    let Some(test) = setup().await else {
        eprintln!("TEST_DATABASE_URL not set, skipping");
        return;
    };
    let db = &test.db;
    let fx = fixture(db).await;
    // Only 3 pieces on hand; the offline sale below sells 5.
    db.import_opening_stock(
        fx.company_id,
        fx.warehouse_id,
        date("2026-12-24"),
        None,
        vec![OpeningStockRow {
            sku: "ITEM-1".into(),
            quantity: d("3"),
            unit_cost: d("100"),
        }],
    )
    .await
    .unwrap();

    let owner_perms: std::collections::BTreeSet<String> =
        ["sell", "price_override", "below_cost"]
            .iter()
            .map(|p| p.to_string())
            .collect();
    let cashier_perms: std::collections::BTreeSet<String> =
        ["sell"].iter().map(|p| p.to_string()).collect();
    let client_uuid = Uuid::now_v7();
    let operation = |uuid: Uuid| SyncOperation {
        client_uuid: uuid,
        operation_type: "sale_invoice".into(),
        payload: invoice(&fx, InvoiceKind::Sale, None, "cash", "قطعة", "5", "300"),
    };
    let results = db
        .sync_push(fx.company_id, Uuid::now_v7(), &owner_perms, vec![operation(client_uuid)])
        .await;
    assert_eq!(results[0].status, "posted");
    assert_eq!(
        results[0].negative_stock_items,
        vec!["صنف اختبار".to_string()]
    );
    let document_number = results[0].document_number.clone().unwrap();

    // Re-pushing the same outbox (connection dropped mid-sync) must not
    // post twice: same document, stock moved once.
    let results = db
        .sync_push(fx.company_id, Uuid::now_v7(), &owner_perms, vec![operation(client_uuid)])
        .await;
    assert_eq!(results[0].status, "duplicate");
    assert_eq!(
        results[0].document_number.as_deref(),
        Some(document_number.as_str())
    );
    let positions = db
        .stock_positions(fx.company_id, Some(fx.warehouse_id))
        .await
        .unwrap();
    assert_eq!(positions[0].quantity, d("-2"));

    // Purchases are not syncable offline; the operation errors and the
    // client keeps it in the outbox instead of losing it silently.
    let mut purchase = operation(Uuid::now_v7());
    purchase.payload.invoice_type = InvoiceKind::Purchase;
    purchase.payload.party_id = Some(fx.supplier_id);
    purchase.payload.settlement = "credit".into();
    let results = db
        .sync_push(fx.company_id, Uuid::now_v7(), &owner_perms, vec![purchase])
        .await;
    assert_eq!(results[0].status, "error");

    // A cashier must not bypass the price lock through sync: selling
    // at 1 instead of the system price 300 errors and stays queued,
    // while the owner (price_override) can sync the same operation.
    let cheap = SyncOperation {
        client_uuid: Uuid::now_v7(),
        operation_type: "sale_invoice".into(),
        payload: invoice(&fx, InvoiceKind::Sale, None, "cash", "قطعة", "1", "1"),
    };
    let results = db
        .sync_push(
            fx.company_id,
            Uuid::now_v7(),
            &cashier_perms,
            vec![cheap.clone()],
        )
        .await;
    assert_eq!(results[0].status, "error", "{:?}", results[0].error);
    let results = db
        .sync_push(fx.company_id, Uuid::now_v7(), &owner_perms, vec![cheap])
        .await;
    assert_eq!(results[0].status, "posted");

    // Snapshot carries everything the offline cache needs.
    let snapshot = db.sync_snapshot(fx.company_id).await.unwrap();
    assert_eq!(snapshot.items.len(), 1);
    assert_eq!(snapshot.items[0].units.len(), 2);
    assert_eq!(snapshot.parties.len(), 2);
    assert_eq!(snapshot.positions.len(), 1);

    test.cleanup().await;
}

#[tokio::test]
async fn update_item_edits_price_and_adds_unit_but_locks_factors() {
    let Some(test) = setup().await else { return };
    let f = fixture(&test.db).await;
    let before = test.db.get_item(f.company_id, f.item_id).await.unwrap();
    let mut units: Vec<NewItemUnit> = before
        .units
        .iter()
        .map(|u| NewItemUnit {
            name: u.name.clone(),
            factor_to_base: u.factor_to_base,
            barcode: u.barcode.clone(),
            selling_price: Some(d("55")),
            is_base: u.is_base,
        })
        .collect();
    units.push(NewItemUnit {
        name: "باليتة".into(),
        factor_to_base: d("144"),
        barcode: Some("622999".into()),
        selling_price: Some(d("600")),
        is_base: false,
    });
    let updated = test
        .db
        .update_item(
            f.company_id,
            f.item_id,
            &dokkan_db::models::UpdateItem {
                name: "سكر أبيض فاخر 1 كجم".into(),
                tax_rate_percent: d("14"),
                price_includes_tax: true,
                track_stock: true,
                is_active: true,
                min_stock: d("0"),
                category: String::new(),
                units: units.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.item.name, "سكر أبيض فاخر 1 كجم");
    assert!(updated.item.price_includes_tax);
    assert_eq!(updated.units.len(), before.units.len() + 1);
    assert!(updated
        .units
        .iter()
        .any(|u| u.selling_price == Some(d("600"))));

    // Changing an existing unit's factor must be rejected.
    let mut bad = units;
    bad[0].factor_to_base = d("2");
    bad[0].is_base = false;
    let err = test
        .db
        .update_item(
            f.company_id,
            f.item_id,
            &dokkan_db::models::UpdateItem {
                name: "x".into(),
                tax_rate_percent: d("14"),
                price_includes_tax: false,
                track_stock: true,
                is_active: true,
                min_stock: d("0"),
                category: String::new(),
                units: bad,
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, DbError::Validation(_)), "{err:?}");
    test.cleanup().await;
}

#[tokio::test]
async fn returns_party_edit_disable_and_shortages() {
    let Some(test) = setup().await else { return };
    let f = fixture(&test.db).await;

    // Buy 10 @ 200 (net), sell 4 @ 300 credit, then return 1 from customer
    // on credit and 2 to supplier for cash.
    test.db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Purchase,
            Some(f.supplier_id),
            "credit",
            "قطعة",
            "10",
            "200",
        ))
        .await
        .unwrap();
    test.db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Sale,
            Some(f.customer_id),
            "credit",
            "قطعة",
            "4",
            "300",
        ))
        .await
        .unwrap();
    let sret = test
        .db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::SaleReturn,
            Some(f.customer_id),
            "credit",
            "قطعة",
            "1",
            "300",
        ))
        .await
        .unwrap();
    assert!(
        sret.document_number.starts_with("SRET-"),
        "{}",
        sret.document_number
    );
    assert_eq!(sret.total, d("342.00"));
    let pret = test
        .db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::PurchaseReturn,
            Some(f.supplier_id),
            "cash",
            "قطعة",
            "2",
            "200",
        ))
        .await
        .unwrap();
    assert!(pret.document_number.starts_with("PRET-"));

    // Stock: 10 - 4 + 1 - 2 = 5 @ avg 200.
    let positions = test
        .db
        .stock_positions(f.company_id, Some(f.warehouse_id))
        .await
        .unwrap();
    assert_eq!(positions[0].quantity, d("5"));
    assert_eq!(positions[0].average_cost, d("200"));

    // Customer owed 4*342 - 342 = 1026; supplier owed 10*228 = 2280
    // (cash purchase return does not touch payables).
    let customer_balance = test
        .db
        .party_balance(f.company_id, f.customer_id)
        .await
        .unwrap();
    assert_eq!(customer_balance, d("1026.00"));
    let supplier_balance = test
        .db
        .party_balance(f.company_id, f.supplier_id)
        .await
        .unwrap();
    assert_eq!(supplier_balance, d("2280.00"));

    // VAT net of returns: output 168-42=126, input 280-56=224.
    let vat = test
        .db
        .vat_report(f.company_id, date("2026-12-01"), date("2026-12-31"))
        .await
        .unwrap();
    assert!(vat.returns_included);
    assert_eq!(vat.output_tax, d("126.00"));
    assert_eq!(vat.input_tax, d("224.00"));

    // Party edit: rename + credit limit; kind stays customer.
    let edited = test
        .db
        .update_party(
            f.company_id,
            f.customer_id,
            &dokkan_db::models::UpdateParty {
                name: "عميل معدل".into(),
                phone: Some("0100".into()),
                tax_id: None,
                credit_limit: Some(d("5000")),
                credit_policy: Some("block".into()),
                is_active: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(edited.name, "عميل معدل");
    assert_eq!(edited.kind, "customer");

    // Disable item + set min stock above quantity: sale rejected,
    // return still accepted, shortage listed.
    let detail = test.db.get_item(f.company_id, f.item_id).await.unwrap();
    let units: Vec<NewItemUnit> = detail
        .units
        .iter()
        .map(|u| NewItemUnit {
            name: u.name.clone(),
            factor_to_base: u.factor_to_base,
            barcode: u.barcode.clone(),
            selling_price: u.selling_price,
            is_base: u.is_base,
        })
        .collect();
    test.db
        .update_item(
            f.company_id,
            f.item_id,
            &dokkan_db::models::UpdateItem {
                name: detail.item.name.clone(),
                tax_rate_percent: d("14"),
                price_includes_tax: false,
                track_stock: true,
                is_active: true,
                min_stock: d("10"),
                category: String::new(),
                units: units.clone(),
            },
        )
        .await
        .unwrap();
    // Quantity 5 <= min 10 while active: shortage listed.
    let shortages = test
        .db
        .shortages(f.company_id, f.warehouse_id)
        .await
        .unwrap();
    assert_eq!(shortages.len(), 1);
    assert_eq!(shortages[0].quantity, d("5"));

    // Now disable it.
    test.db
        .update_item(
            f.company_id,
            f.item_id,
            &dokkan_db::models::UpdateItem {
                name: detail.item.name.clone(),
                tax_rate_percent: d("14"),
                price_includes_tax: false,
                track_stock: true,
                is_active: false,
                min_stock: d("10"),
                category: String::new(),
                units,
            },
        )
        .await
        .unwrap();
    let sale_err = test
        .db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Sale,
            None,
            "cash",
            "قطعة",
            "1",
            "300",
        ))
        .await
        .unwrap_err();
    assert!(matches!(sale_err, DbError::Validation(_)), "{sale_err:?}");
    test.db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::SaleReturn,
            None,
            "cash",
            "قطعة",
            "1",
            "300",
        ))
        .await
        .unwrap();
    // Disabled items do not appear in shortages even below min stock.
    let shortages = test
        .db
        .shortages(f.company_id, f.warehouse_id)
        .await
        .unwrap();
    assert!(shortages.is_empty());

    test.cleanup().await;
}

#[tokio::test]
async fn zero_price_invoice_is_validation_not_server_error() {
    let Some(test) = setup().await else { return };
    let f = fixture(&test.db).await;
    let err = test
        .db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Purchase,
            None,
            "cash",
            "قطعة",
            "222",
            "0",
        ))
        .await
        .unwrap_err();
    assert!(matches!(err, DbError::Validation(_)), "{err:?}");
    test.cleanup().await;
}

#[tokio::test]
async fn phase7_expenses_cheques_and_shift_close() {
    use dokkan_db::phase7::{ChequeTransition, CloseShift, NewCheque, NewExpense, OpenShift};
    let Some(test) = setup().await else { return };
    let f = fixture(&test.db).await;

    // Stock in on credit before the shift: must not count as shift cash.
    test.db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Purchase,
            Some(f.supplier_id),
            "credit",
            "قطعة",
            "10",
            "200",
        ))
        .await
        .unwrap();

    let shift = test
        .db
        .open_shift(
            f.company_id,
            None,
            &OpenShift {
                branch_id: f.branch_id,
                opening_cash: d("100"),
            },
        )
        .await
        .unwrap();
    // Second open shift on same branch is rejected.
    assert!(test
        .db
        .open_shift(
            f.company_id,
            None,
            &OpenShift {
                branch_id: f.branch_id,
                opening_cash: d("0")
            }
        )
        .await
        .is_err());

    // Cash sale 2 @ 300 + 14% tax = 684 into the drawer.
    test.db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Sale,
            None,
            "cash",
            "قطعة",
            "2",
            "300",
        ))
        .await
        .unwrap();

    // Cash expense 50, credit expense 300 to supplier.
    test.db
        .create_expense(
            f.company_id,
            None,
            &NewExpense {
                branch_id: f.branch_id,
                category: "كهرباء".into(),
                amount: d("50"),
                settlement: "cash".into(),
                party_id: None,
                business_date: date("2026-12-24"),
                note: String::new(),
                client_uuid: None,
            },
        )
        .await
        .unwrap();
    test.db
        .create_expense(
            f.company_id,
            None,
            &NewExpense {
                branch_id: f.branch_id,
                category: "إيجار".into(),
                amount: d("300"),
                settlement: "credit".into(),
                party_id: Some(f.supplier_id),
                business_date: date("2026-12-24"),
                note: String::new(),
                client_uuid: None,
            },
        )
        .await
        .unwrap();

    // Incoming cheque 200: receive -> deposit -> clear (+200 cash).
    let cheque_in = test
        .db
        .create_cheque(
            f.company_id,
            None,
            &NewCheque {
                direction: "in".into(),
                party_id: f.customer_id,
                cheque_number: "1001".into(),
                bank: "الأهلي".into(),
                amount: d("200"),
                due_date: date("2027-01-15"),
                business_date: date("2026-12-24"),
                note: String::new(),
                client_uuid: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(cheque_in.state, "received");
    // Clearing before deposit is an invalid transition.
    assert!(test
        .db
        .transition_cheque(
            f.company_id,
            cheque_in.id,
            None,
            &ChequeTransition {
                action: "clear".into(),
                due_date: None,
                business_date: date("2026-12-24"),
            }
        )
        .await
        .is_err());
    for action in ["deposit", "clear"] {
        test.db
            .transition_cheque(
                f.company_id,
                cheque_in.id,
                None,
                &ChequeTransition {
                    action: action.into(),
                    due_date: None,
                    business_date: date("2026-12-24"),
                },
            )
            .await
            .unwrap();
    }

    // Outgoing cheque 150 to supplier: issue -> pay (-150 cash).
    let cheque_out = test
        .db
        .create_cheque(
            f.company_id,
            None,
            &NewCheque {
                direction: "out".into(),
                party_id: f.supplier_id,
                cheque_number: "55".into(),
                bank: "مصر".into(),
                amount: d("150"),
                due_date: date("2027-01-20"),
                business_date: date("2026-12-24"),
                note: String::new(),
                client_uuid: None,
            },
        )
        .await
        .unwrap();
    test.db
        .transition_cheque(
            f.company_id,
            cheque_out.id,
            None,
            &ChequeTransition {
                action: "pay".into(),
                due_date: None,
                business_date: date("2026-12-24"),
            },
        )
        .await
        .unwrap();

    // Supplier owed: purchase 2280 + rent 300 - cheque issued 150 = 2430.
    assert_eq!(
        test.db
            .party_balance(f.company_id, f.supplier_id)
            .await
            .unwrap(),
        d("2430.00")
    );
    // P&L carries both expenses.
    let pl = test
        .db
        .profit_loss(f.company_id, date("2026-12-01"), date("2026-12-31"))
        .await
        .unwrap();
    assert_eq!(pl.operating_expenses, d("350.00"));

    // Expected drawer: 100 opening + 684 sale - 50 expense = 734.
    // Cleared/paid cheques move through the bank account, never the
    // drawer. Counted 780 -> surplus 46.
    let current = test
        .db
        .current_shift(f.company_id, f.branch_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        current.expected_cash,
        Some(d("734.00")),
        "movements: {:?}",
        current.movements
    );
    let closed = test
        .db
        .close_shift(
            f.company_id,
            shift.id,
            None,
            &CloseShift {
                counted_cash: d("780"),
                note: String::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(closed.expected_cash, Some(d("734.00")));
    assert_eq!(closed.difference, Some(d("46.00")));
    assert!(test
        .db
        .current_shift(f.company_id, f.branch_id)
        .await
        .unwrap()
        .is_none());

    test.cleanup().await;
}

#[tokio::test]
async fn installments_and_user_permissions() {
    use dokkan_db::phase7::{NewInstallmentPlan, PayInstallment};
    use dokkan_db::users::UpdateUser;
    let Some(test) = setup().await else { return };
    let f = fixture(&test.db).await;

    // Customer owes 1000 from a credit sale of stock bought first.
    test.db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Purchase,
            Some(f.supplier_id),
            "credit",
            "قطعة",
            "10",
            "50",
        ))
        .await
        .unwrap();
    // Sell 4 @ 219.30 +14% = 1000.01 approx; simpler: assert from balance.
    test.db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Sale,
            Some(f.customer_id),
            "credit",
            "قطعة",
            "4",
            "219.30",
        ))
        .await
        .unwrap();
    let owed = test
        .db
        .party_balance(f.company_id, f.customer_id)
        .await
        .unwrap();
    assert_eq!(owed, d("1000.01"));

    // Plan: total 1000, down 200 cash, 4 monthly, 10% flat on 800 = 80.
    let plan = test
        .db
        .create_installment_plan(
            f.company_id,
            None,
            &NewInstallmentPlan {
                party_id: f.customer_id,
                total: d("1000"),
                down_payment: d("200"),
                count: 4,
                interest_percent: d("10"),
                first_due_date: date("2027-01-24"),
                business_date: date("2026-12-24"),
                note: String::new(),
                client_uuid: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(plan.plan.interest_amount, d("80.00"));
    assert_eq!(plan.installments.len(), 4);
    assert!(plan.installments.iter().all(|i| i.amount == d("220.00")));
    // Balance: 1000.01 + 80 interest - 200 down = 880.01
    assert_eq!(
        test.db
            .party_balance(f.company_id, f.customer_id)
            .await
            .unwrap(),
        d("880.01")
    );
    // Pay first installment fully, second partially.
    let first = plan.installments[0].id;
    let paid = test
        .db
        .pay_installment(
            f.company_id,
            first,
            None,
            &PayInstallment {
                amount: None,
                business_date: date("2027-01-24"),
                client_uuid: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(paid.paid_amount, d("220.00"));
    assert!(paid.paid_at.is_some());
    // Paying again is rejected.
    assert!(test
        .db
        .pay_installment(
            f.company_id,
            first,
            None,
            &PayInstallment {
                amount: None,
                business_date: date("2027-01-25"),
                client_uuid: None,
            }
        )
        .await
        .is_err());
    assert_eq!(
        test.db
            .party_balance(f.company_id, f.customer_id)
            .await
            .unwrap(),
        d("660.01")
    );

    // Users: owner creates cashier with reports granted, expenses revoked.
    let owner = test
        .db
        .create_user_full(
            f.company_id,
            "المالك",
            "owner@example.com",
            "hash",
            "owner",
            &serde_json::json!({}),
        )
        .await
        .unwrap();
    let cashier = test
        .db
        .create_user_full(
            f.company_id,
            "كاشير أحمد",
            "cashier@example.com",
            "hash",
            "cashier",
            &serde_json::json!({"reports": true, "expenses": false}),
        )
        .await
        .unwrap();
    let effective =
        dokkan_db::permissions::effective_permissions(&cashier.role, &cashier.permissions);
    assert!(effective.contains("sell") && effective.contains("reports"));
    assert!(!effective.contains("expenses") && !effective.contains("users"));

    // Granting the users permission is refused.
    assert!(test
        .db
        .update_user(
            f.company_id,
            owner.id,
            cashier.id,
            &UpdateUser {
                name: None,
                role: None,
                is_active: None,
                permissions: Some(serde_json::json!({"users": true})),
            }
        )
        .await
        .is_err());
    // Last owner cannot be demoted or deactivated; owner cannot self-deactivate.
    for update in [
        UpdateUser {
            name: None,
            role: Some("admin".into()),
            is_active: None,
            permissions: None,
        },
        UpdateUser {
            name: None,
            role: None,
            is_active: Some(false),
            permissions: None,
        },
    ] {
        assert!(test
            .db
            .update_user(f.company_id, owner.id, owner.id, &update)
            .await
            .is_err());
    }
    // Deactivate cashier works.
    let updated = test
        .db
        .update_user(
            f.company_id,
            owner.id,
            cashier.id,
            &UpdateUser {
                name: None,
                role: None,
                is_active: Some(false),
                permissions: None,
            },
        )
        .await
        .unwrap();
    assert!(!updated.is_active);

    test.cleanup().await;
}

#[tokio::test]
async fn void_below_cost_drawer_adjustment_transfer() {
    use dokkan_db::phase7::{NewDrawerMovement, StockAdjustment, StockTransfer};
    let Some(test) = setup().await else { return };
    let f = fixture(&test.db).await;

    // Buy 10 @ 200 (tax 14%): stock 10 @ avg 200.
    test.db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Purchase,
            Some(f.supplier_id),
            "credit",
            "قطعة",
            "10",
            "200",
        ))
        .await
        .unwrap();

    // Below cost: sell @ 150 net < 200 cost is rejected...
    let err = test
        .db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Sale,
            None,
            "cash",
            "قطعة",
            "1",
            "150",
        ))
        .await
        .unwrap_err();
    assert!(matches!(err, DbError::Validation(_)), "{err:?}");
    // ...unless allowed.
    let mut allowed = invoice(&f, InvoiceKind::Sale, None, "cash", "قطعة", "1", "150");
    allowed.allow_below_cost = true;
    let cheap_sale = test.db.post_invoice(&allowed).await.unwrap();

    // Normal cash sale 2 @ 300.
    let sale = test
        .db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Sale,
            None,
            "cash",
            "قطعة",
            "2",
            "300",
        ))
        .await
        .unwrap();
    let position = test
        .db
        .stock_positions(f.company_id, Some(f.warehouse_id))
        .await
        .unwrap();
    assert_eq!(position[0].quantity, d("7"));

    // Void the normal sale: stock and cash journal come back.
    let voided = test
        .db
        .void_invoice(
            f.company_id,
            sale.invoice_id,
            None,
            "اتسجلت غلط",
            date("2026-12-24"),
        )
        .await
        .unwrap();
    assert_eq!(voided.status, "void");
    let position = test
        .db
        .stock_positions(f.company_id, Some(f.warehouse_id))
        .await
        .unwrap();
    assert_eq!(position[0].quantity, d("9"));
    // Double void rejected.
    assert!(test
        .db
        .void_invoice(
            f.company_id,
            sale.invoice_id,
            None,
            "تاني",
            date("2026-12-24")
        )
        .await
        .is_err());
    let _ = cheap_sale;

    // Drawer: owner takes 500 out, deposits 200 back.
    for (direction, amount) in [("out", "500"), ("in", "200")] {
        test.db
            .create_drawer_movement(
                f.company_id,
                None,
                &NewDrawerMovement {
                    branch_id: f.branch_id,
                    direction: direction.into(),
                    amount: d(amount),
                    reason: "توريد للمالك".into(),
                    note: String::new(),
                    business_date: date("2026-12-24"),
                    client_uuid: None,
                },
            )
            .await
            .unwrap();
    }
    let trial = test.db.trial_balance(f.company_id).await.unwrap();
    let drawings = trial.iter().find(|row| row.0 == "302").unwrap();
    assert_eq!(drawings.1 - drawings.2, d("300.00"));

    // Stock count: counted 8 vs system 9 -> shortage 1, booked as a
    // cash sale at the selling price 300 (owner's rule, build .4).
    let adjustment = test
        .db
        .adjust_stock(
            f.company_id,
            None,
            &StockAdjustment {
                warehouse_id: f.warehouse_id,
                item_id: f.item_id,
                counted_quantity: d("8"),
                business_date: date("2026-12-24"),
                note: "جرد آخر اليوم".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(adjustment.difference, d("-1"));
    assert_eq!(adjustment.value, d("300.00"));

    // Transfer 3 to a second warehouse.
    let warehouse2 = test
        .db
        .create_warehouse(f.company_id, f.branch_id, "مخزن تاني")
        .await
        .unwrap();
    test.db
        .transfer_stock(
            f.company_id,
            None,
            &StockTransfer {
                from_warehouse_id: f.warehouse_id,
                to_warehouse_id: warehouse2.id,
                item_id: f.item_id,
                quantity: d("3"),
                business_date: date("2026-12-24"),
            },
        )
        .await
        .unwrap();
    let positions = test.db.stock_positions(f.company_id, None).await.unwrap();
    let main = positions
        .iter()
        .find(|p| p.warehouse_id == f.warehouse_id)
        .unwrap();
    let second = positions
        .iter()
        .find(|p| p.warehouse_id == warehouse2.id)
        .unwrap();
    assert_eq!(main.quantity, d("5"));
    assert_eq!(second.quantity, d("3"));
    assert_eq!(second.average_cost, d("200.0000"));
    // Transfer more than available rejected.
    assert!(test
        .db
        .transfer_stock(
            f.company_id,
            None,
            &StockTransfer {
                from_warehouse_id: f.warehouse_id,
                to_warehouse_id: warehouse2.id,
                item_id: f.item_id,
                quantity: d("99"),
                business_date: date("2026-12-24"),
            }
        )
        .await
        .is_err());

    test.cleanup().await;
}

#[tokio::test]
async fn price_override_guard_locks_cashier_to_system_price() {
    let Some(test) = setup().await else { return };
    let f = fixture(&test.db).await;
    // Fixture item system price is 300. Stock it first.
    test.db
        .post_invoice(&invoice(
            &f,
            InvoiceKind::Purchase,
            Some(f.supplier_id),
            "credit",
            "قطعة",
            "10",
            "200",
        ))
        .await
        .unwrap();

    // Cashier (no override) changing the price is rejected...
    let mut changed = invoice(&f, InvoiceKind::Sale, None, "cash", "قطعة", "1", "250");
    changed.allow_price_override = false;
    let err = test.db.post_invoice(&changed).await.unwrap_err();
    assert!(matches!(err, DbError::Validation(_)), "{err:?}");

    // ...and so is a discount at the system price.
    let mut discounted = invoice(&f, InvoiceKind::Sale, None, "cash", "قطعة", "1", "300");
    discounted.allow_price_override = false;
    discounted.lines[0].discount = DiscountInput {
        kind: "percent".into(),
        value: d("10"),
    };
    let err = test.db.post_invoice(&discounted).await.unwrap_err();
    assert!(matches!(err, DbError::Validation(_)), "{err:?}");

    // System price with no discount passes.
    let mut normal = invoice(&f, InvoiceKind::Sale, None, "cash", "قطعة", "1", "300");
    normal.allow_price_override = false;
    test.db.post_invoice(&normal).await.unwrap();
}

#[tokio::test]
async fn comparison_stock_value_note_search_and_profit_drawer() {
    let Some(test) = setup().await else {
        eprintln!("TEST_DATABASE_URL not set, skipping");
        return;
    };
    let db = &test.db;
    let fx = fixture(db).await;

    let mut buy1 = invoice(&fx, InvoiceKind::Purchase, Some(fx.supplier_id), "cash", "قطعة", "10", "40");
    buy1.business_date = date("2026-12-01");
    db.post_invoice(&buy1).await.unwrap();

    let mut sale1 = invoice(&fx, InvoiceKind::Sale, None, "cash", "قطعة", "4", "65");
    sale1.business_date = date("2026-12-02");
    sale1.note = Some("طلب خاص للعميل".into());
    db.post_invoice(&sale1).await.unwrap();

    let mut buy2 = invoice(&fx, InvoiceKind::Purchase, Some(fx.supplier_id), "cash", "قطعة", "10", "50");
    buy2.business_date = date("2026-12-10");
    db.post_invoice(&buy2).await.unwrap();

    let mut sale2 = invoice(&fx, InvoiceKind::Sale, None, "cash", "قطعة", "2", "65");
    sale2.business_date = date("2026-12-11");
    db.post_invoice(&sale2).await.unwrap();

    // Comparison: period A Dec 10-31 vs period B Dec 1-9, by item.
    // A: sales 130, cost 2 * 46.25 = 92.50, profit 37.50.
    // B: sales 260, cost 4 * 40 = 160, profit 100.
    let cmp = db
        .sales_comparison(
            fx.company_id,
            "item",
            date("2026-12-10"),
            date("2026-12-31"),
            date("2026-12-01"),
            date("2026-12-09"),
        )
        .await
        .unwrap();
    assert_eq!(cmp.rows.len(), 1);
    assert_eq!(cmp.total.sales_a, d("130.00"));
    assert_eq!(cmp.total.sales_b, d("260.00"));
    assert_eq!(cmp.total.sales_pct, Some(d("-50.0")));
    assert_eq!(cmp.total.profit_a, d("37.50"));
    assert_eq!(cmp.total.profit_b, d("100.00"));

    // Stock value at a past date uses historical movement costs.
    let at_dec2 = db
        .stock_value_at(fx.company_id, None, date("2026-12-02"))
        .await
        .unwrap();
    assert_eq!(at_dec2.items.len(), 1);
    assert_eq!(at_dec2.items[0].quantity, d("6"));
    assert_eq!(at_dec2.total_value, d("240.00"));

    // At/after the last movement it equals today's stock value.
    let at_end = db
        .stock_value_at(fx.company_id, None, date("2026-12-31"))
        .await
        .unwrap();
    assert_eq!(at_end.total_value, d("647.50"));
    assert_eq!(at_end.total_value, at_end.current_value);

    // Invoice search finds the note (and the party name).
    let found = db
        .list_invoices_filtered(
            fx.company_id,
            &dokkan_db::posting::InvoiceFilter {
                search: Some("طلب خاص".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].invoice.note, "طلب خاص للعميل");

    // Drawer withdrawal with a PROFIT comment is flagged, and the
    // cash balance still drops by exactly the amount.
    let before = db.cash_balance(fx.company_id).await.unwrap();
    let movement = db
        .create_drawer_movement(
            fx.company_id,
            None,
            &dokkan_db::phase7::NewDrawerMovement {
                branch_id: fx.branch_id,
                direction: "out".into(),
                amount: d("100"),
                reason: "تسليم للمالك".into(),
                note: "PROFIT".into(),
                business_date: date("2026-12-12"),
                client_uuid: None,
            },
        )
        .await
        .unwrap();
    assert!(movement.is_profit);
    let listed = db.list_drawer_movements(fx.company_id, fx.branch_id).await.unwrap();
    assert!(listed[0].is_profit);
    assert_eq!(listed[0].note, "PROFIT");
    let after = db.cash_balance(fx.company_id).await.unwrap();
    assert_eq!(before - after, d("100.00"));

    test.cleanup().await;
}
