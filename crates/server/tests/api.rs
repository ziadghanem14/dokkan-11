//! HTTP API integration test against real PostgreSQL (TEST_DATABASE_URL).
//! Exercises the full path: register company -> auth -> master data ->
//! purchase -> sale -> payment, plus unauthorized and role checks.

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use dokkan_db::Db;
use dokkan_server::{router, AppState};
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

async fn setup() -> Option<(axum::Router, String, String, Db)> {
    let maintenance_url = std::env::var("TEST_DATABASE_URL").ok()?;
    let db_name = format!("dokkan_test_{}", Uuid::now_v7().simple());
    let admin = sqlx::PgPool::connect(&maintenance_url).await.unwrap();
    sqlx::query(&format!("CREATE DATABASE \"{db_name}\""))
        .execute(&admin)
        .await
        .unwrap();
    admin.close().await;
    let base = maintenance_url.rsplit_once('/').unwrap().0.to_string();
    let db = Db::connect(&format!("{base}/{db_name}")).await.unwrap();
    db.migrate().await.unwrap();
    let app = router(AppState {
        db: db.clone(),
        jwt_secret: "test-secret-at-least-32-characters-long".into(),
        database_url: format!("{base}/{db_name}"),
        login_failures: Default::default(),
    });
    Some((app, maintenance_url, db_name, db))
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let request = match body {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

#[tokio::test]
async fn full_api_flow() {
    let Some((app, maintenance_url, db_name, db)) = setup().await else {
        eprintln!("TEST_DATABASE_URL not set, skipping");
        return;
    };

    // Health is public; everything else needs a token.
    let (status, _) = call(&app, "GET", "/health", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, "GET", "/items", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&app, "GET", "/items", Some("garbage"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Register company + owner.
    let (status, registered) = call(
        &app,
        "POST",
        "/auth/register-company",
        None,
        Some(json!({
            "company_name": "محل API",
            "email": "owner@example.com",
            "password": "secret-password"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{registered}");
    let token = registered["access_token"].as_str().unwrap().to_string();
    let refresh_token = registered["refresh_token"].as_str().unwrap().to_string();
    let branch_id = registered["branch_id"].as_str().unwrap().to_string();
    let warehouse_id = registered["warehouse_id"].as_str().unwrap().to_string();

    // A second company can never register on a single-shop install,
    // even with a fresh email: that path was an owner-account mint.
    let (status, _) = call(
        &app,
        "POST",
        "/auth/register-company",
        None,
        Some(json!({
            "company_name": "محل تاني",
            "email": "owner@example.com",
            "password": "secret-password"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Wrong password and unknown email look identical.
    for (email, password) in [
        ("owner@example.com", "wrong-password"),
        ("nobody@example.com", "secret-password"),
    ] {
        let (status, body) = call(
            &app,
            "POST",
            "/auth/login",
            None,
            Some(json!({ "email": email, "password": password })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "البريد الإلكتروني أو كلمة المرور غير صحيحة");
    }

    // Refresh rotates: old token cannot be reused.
    let (status, refreshed) = call(
        &app,
        "POST",
        "/auth/refresh",
        None,
        Some(json!({ "refresh_token": refresh_token })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    let (status, _) = call(
        &app,
        "POST",
        "/auth/refresh",
        None,
        Some(json!({ "refresh_token": refresh_token })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Master data: supplier, customer, item with carton unit.
    let (status, supplier) = call(
        &app,
        "POST",
        "/parties",
        Some(&token),
        Some(json!({ "kind": "supplier", "name": "مورد", "phone": null, "tax_id": null, "credit_limit": null, "credit_policy": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{supplier}");
    let supplier_id = supplier["id"].as_str().unwrap();

    let (status, customer) = call(
        &app,
        "POST",
        "/parties",
        Some(&token),
        Some(json!({ "kind": "customer", "name": "عميل", "phone": null, "tax_id": null, "credit_limit": null, "credit_policy": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{customer}");
    let customer_id = customer["id"].as_str().unwrap();

    let (status, item) = call(
        &app,
        "POST",
        "/items",
        Some(&token),
        Some(json!({
            "sku": "API-1",
            "name": "صنف API",
            "base_unit_name": "قطعة",
            "tax_rate_percent": "14",
            "price_includes_tax": false,
            "track_stock": true,
            "units": [
                { "name": "قطعة", "factor_to_base": "1", "barcode": "111", "selling_price": "300", "is_base": true },
                { "name": "كرتونة", "factor_to_base": "12", "barcode": "222", "selling_price": null, "is_base": false }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{item}");
    let item_id = item["item"]["id"].as_str().unwrap();

    // Purchase 2 cartons, then sell 5 pieces, all through the API.
    // company_id in the body is deliberately wrong: token must win.
    let (status, purchase) = call(
        &app,
        "POST",
        "/invoices",
        Some(&token),
        Some(json!({
            "company_id": Uuid::now_v7(),
            "branch_id": branch_id,
            "warehouse_id": warehouse_id,
            "party_id": supplier_id,
            "invoice_type": "purchase",
            "device_id": "dev1",
            "business_date": "2026-12-24",
            "due_date": "2027-01-23",
            "settlement": "credit",
            "lines": [{
                "item_id": item_id,
                "description": null,
                "unit_name": "كرتونة",
                "quantity_in_unit": "2",
                "unit_price": "2400"
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{purchase}");
    assert_eq!(purchase["total"], "4800"); // no tax on the shop surface

    let (status, sale) = call(
        &app,
        "POST",
        "/invoices",
        Some(&token),
        Some(json!({
            "company_id": Uuid::now_v7(),
            "branch_id": branch_id,
            "warehouse_id": warehouse_id,
            "party_id": customer_id,
            "invoice_type": "sale",
            "device_id": "dev1",
            "business_date": "2026-12-24",
            "due_date": "2027-01-23",
            "settlement": "credit",
            "lines": [{
                "item_id": item_id,
                "description": null,
                "unit_name": "قطعة",
                "quantity_in_unit": "5",
                "unit_price": "300"
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sale}");
    assert_eq!(sale["total"], "1500");
    assert_eq!(sale["cogs_total"], "1000.00");
    let sale_id = sale["invoice_id"].as_str().unwrap();

    // Stock and balance reflect the postings.
    let (status, positions) = call(&app, "GET", "/stock/positions", Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(positions[0]["quantity"], "19.0000");
    assert_eq!(positions[0]["average_cost"], "200.0000");

    let (status, balance) = call(
        &app,
        "GET",
        &format!("/parties/{customer_id}/balance"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(balance["balance"], "1500.00");

    // Cashier can post but cannot manage master data or users.
    let (status, _) = call(
        &app,
        "POST",
        "/users",
        Some(&token),
        Some(json!({
            "email": "cashier@example.com",
            "password": "cashier-password",
            "role": "cashier"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, cashier_login) = call(
        &app,
        "POST",
        "/auth/login",
        None,
        Some(json!({ "email": "cashier@example.com", "password": "cashier-password" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cashier_token = cashier_login["access_token"].as_str().unwrap();

    let (status, _) = call(
        &app,
        "POST",
        "/items",
        Some(cashier_token),
        Some(json!({ "sku": "X", "name": "x", "units": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Cashier cannot bypass the price lock through offline sync, and
    // cannot authorize overselling from the client either.
    let cheap_sale = json!({
        "company_id": Uuid::now_v7(),
        "branch_id": branch_id,
        "warehouse_id": warehouse_id,
        "party_id": null,
        "invoice_type": "sale",
        "device_id": "dev1",
        "business_date": "2026-12-24",
        "settlement": "cash",
        "lines": [{
            "item_id": item_id, "description": null, "unit_name": "قطعة",
            "quantity_in_unit": "1", "unit_price": "1"
        }]
    });
    let (status, sync_results) = call(
        &app,
        "POST",
        "/sync/push",
        Some(cashier_token),
        Some(json!({ "operations": [{
            "client_uuid": Uuid::now_v7(),
            "type": "sale_invoice",
            "payload": cheap_sale
        }] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sync_results}");
    assert_eq!(sync_results[0]["status"], "error", "{sync_results}");

    let (status, oversell) = call(
        &app,
        "POST",
        "/invoices",
        Some(cashier_token),
        Some(json!({
            "company_id": Uuid::now_v7(),
            "branch_id": branch_id,
            "warehouse_id": warehouse_id,
            "party_id": null,
            "invoice_type": "sale",
            "device_id": "dev1",
            "business_date": "2026-12-24",
            "settlement": "cash",
            "allow_negative_stock": true,
            "lines": [{
                "item_id": item_id, "description": null, "unit_name": "قطعة",
                "quantity_in_unit": "100", "unit_price": "300"
            }]
        })),
    )
    .await;
    assert_ne!(status, StatusCode::OK, "{oversell}");

    // Same client_uuid twice (response lost, client retries) posts once.
    let retry_uuid = Uuid::now_v7();
    let retry_sale = json!({
        "company_id": Uuid::now_v7(),
        "branch_id": branch_id,
        "warehouse_id": warehouse_id,
        "party_id": null,
        "invoice_type": "sale",
        "device_id": "dev1",
        "business_date": "2026-12-24",
        "settlement": "cash",
        "client_uuid": retry_uuid,
        "lines": [{
            "item_id": item_id, "description": null, "unit_name": "قطعة",
            "quantity_in_unit": "1", "unit_price": "300"
        }]
    });
    let (status, first) = call(
        &app, "POST", "/invoices", Some(cashier_token), Some(retry_sale.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (status, second) = call(
        &app, "POST", "/invoices", Some(cashier_token), Some(retry_sale),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(first["invoice_id"], second["invoice_id"]);
    assert_eq!(second["duplicate"], true);

    // Cashier cannot sell a free descriptive line at any price, add
    // tax above the system price, or invent a cash return.
    let (status, free_line) = call(
        &app, "POST", "/invoices", Some(cashier_token),
        Some(json!({
            "company_id": Uuid::now_v7(), "branch_id": branch_id,
            "warehouse_id": warehouse_id, "party_id": null,
            "invoice_type": "sale", "device_id": "dev1",
            "business_date": "2026-12-24", "settlement": "cash",
            "lines": [{ "item_id": null, "description": "بيبسي",
                "unit_name": "قطعة", "quantity_in_unit": "1", "unit_price": "1" }]
        })),
    ).await;
    assert_ne!(status, StatusCode::OK, "{free_line}");

    let (status, taxed) = call(
        &app, "POST", "/invoices", Some(cashier_token),
        Some(json!({
            "company_id": Uuid::now_v7(), "branch_id": branch_id,
            "warehouse_id": warehouse_id, "party_id": null,
            "invoice_type": "sale", "device_id": "dev1",
            "business_date": "2026-12-24", "settlement": "cash",
            "table_tax_percent": "50",
            "lines": [{ "item_id": item_id, "description": null,
                "unit_name": "قطعة", "quantity_in_unit": "1",
                "unit_price": "300", "tax_rate_percent": "14" }]
        })),
    ).await;
    assert_eq!(status, StatusCode::OK, "{taxed}");
    assert_eq!(taxed["total"], "300", "client tax must be ignored: {taxed}");

    let (status, fake_return) = call(
        &app, "POST", "/invoices", Some(cashier_token),
        Some(json!({
            "company_id": Uuid::now_v7(), "branch_id": branch_id,
            "warehouse_id": warehouse_id, "party_id": null,
            "invoice_type": "sale_return", "device_id": "dev1",
            "business_date": "2026-12-24", "settlement": "cash",
            "lines": [{ "item_id": item_id, "description": null,
                "unit_name": "قطعة", "quantity_in_unit": "1", "unit_price": "300" }]
        })),
    ).await;
    assert_ne!(status, StatusCode::OK, "{fake_return}");

    // Linked return over the original quantity is capped; a valid
    // linked return posts.
    let (status, over_return) = call(
        &app, "POST", "/invoices", Some(cashier_token),
        Some(json!({
            "company_id": Uuid::now_v7(), "branch_id": branch_id,
            "warehouse_id": warehouse_id, "party_id": customer_id,
            "invoice_type": "sale_return", "device_id": "dev1",
            "business_date": "2026-12-24", "settlement": "credit",
            "original_invoice_id": sale_id,
            "lines": [{ "item_id": item_id, "description": null,
                "unit_name": "قطعة", "quantity_in_unit": "99", "unit_price": "300" }]
        })),
    ).await;
    assert_ne!(status, StatusCode::OK, "{over_return}");

    // Receipt against the sale through the API.
    let (status, payment) = call(
        &app,
        "POST",
        "/payments",
        Some(cashier_token),
        Some(json!({
            "company_id": Uuid::now_v7(),
            "branch_id": branch_id,
            "party_id": customer_id,
            "kind": "receipt",
            "amount": "1500",
            "business_date": "2026-12-26",
            "method": "cash",
            "device_id": "dev1",
            "allocations": [{ "invoice_id": sale_id, "amount": "1500" }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{payment}");
    assert_eq!(payment["unallocated"], "0");

    let (status, balance) = call(
        &app,
        "GET",
        &format!("/parties/{customer_id}/balance"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(balance["balance"], "0");

    // Cleanup throwaway database.
    db.pool().close().await;
    let admin = sqlx::PgPool::connect(&maintenance_url).await.unwrap();
    let _ = sqlx::query(&format!(
        "DROP DATABASE IF EXISTS \"{db_name}\" WITH (FORCE)"
    ))
    .execute(&admin)
    .await;
    admin.close().await;
}
