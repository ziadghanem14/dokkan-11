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
        allow_negative_stock: false,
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
