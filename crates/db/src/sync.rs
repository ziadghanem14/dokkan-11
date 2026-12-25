//! Phase 5 offline sync. The outbox pushes sale invoices created while
//! offline; each operation is idempotent by client_uuid and reported
//! individually. Policy (docs/phase5-spec.md): a sale that physically
//! happened is never rejected for stock — it posts, stock may go
//! negative, and the result carries a warning for later settlement.

use crate::models::{Branch, ItemDetail, ItemPrice, ItemUnit, Party, StockPositionRow, Warehouse};
use std::collections::{BTreeSet, HashMap};
use crate::posting::{InvoiceKind, PostInvoice};
use crate::{Db, DbResult};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Deserialize)]
pub struct SyncOperation {
    pub client_uuid: Uuid,
    /// Only "sale_invoice" is syncable in Phase 5.
    #[serde(rename = "type")]
    pub operation_type: String,
    pub payload: PostInvoice,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncOperationResult {
    pub client_uuid: Uuid,
    /// "posted" | "duplicate" | "error"
    pub status: String,
    pub document_number: Option<String>,
    pub total: Option<Decimal>,
    pub credit_warning: bool,
    /// Items whose stock went negative because of this sale.
    pub negative_stock_items: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncSnapshot {
    pub server_time: chrono::DateTime<chrono::Utc>,
    pub branches: Vec<Branch>,
    pub warehouses: Vec<Warehouse>,
    pub parties: Vec<Party>,
    pub items: Vec<ItemDetail>,
    pub positions: Vec<StockPositionRow>,
}

impl Db {
    pub async fn sync_push(
        &self,
        company_id: Uuid,
        user_id: Uuid,
        permissions: &BTreeSet<String>,
        operations: Vec<SyncOperation>,
    ) -> Vec<SyncOperationResult> {
        let mut results = Vec::with_capacity(operations.len());
        for operation in operations {
            results.push(
                self.sync_one(company_id, user_id, permissions, operation)
                    .await,
            );
        }
        results
    }

    async fn sync_one(
        &self,
        company_id: Uuid,
        user_id: Uuid,
        permissions: &BTreeSet<String>,
        operation: SyncOperation,
    ) -> SyncOperationResult {
        let client_uuid = operation.client_uuid;
        let fail = |error: String| SyncOperationResult {
            client_uuid,
            status: "error".into(),
            document_number: None,
            total: None,
            credit_warning: false,
            negative_stock_items: Vec::new(),
            error: Some(error),
        };
        if operation.operation_type != "sale_invoice" {
            return fail(format!(
                "نوع عملية غير مدعوم في المزامنة: {}",
                operation.operation_type
            ));
        }
        let mut payload = operation.payload;
        if !matches!(payload.invoice_type, InvoiceKind::Sale) {
            return fail("المزامنة دون اتصال لفواتير البيع فقط".into());
        }
        // Company and creator always come from the token, never the payload.
        payload.company_id = company_id;
        payload.created_by = Some(user_id);
        payload.client_uuid = Some(client_uuid);
        // The goods already left the shop; post and warn instead of
        // rejecting for stock. Price/cost guards are different: they
        // follow the syncing user's permissions exactly like an online
        // sale. Auto-allowing them here let any cashier sell at any
        // price through a hand-made /sync/push request. A genuine
        // offline sale that trips a guard (price changed while offline)
        // stays in the outbox with its error until the owner, who holds
        // the permissions, signs in and syncs it.
        payload.allow_negative_stock = true;
        // Same no-tax shop surface as the online invoice path.
        payload.table_tax_percent = Decimal::ZERO;
        for line in &mut payload.lines {
            line.tax_rate_percent = Some(Decimal::ZERO);
            line.price_includes_tax = Some(false);
        }
        payload.allow_below_cost = permissions.contains("below_cost");
        payload.allow_price_override = permissions.contains("price_override");

        match self.post_invoice(&payload).await {
            Ok(posted) => {
                let negative_stock_items = if posted.duplicate {
                    Vec::new()
                } else {
                    self.negative_items(company_id, payload.warehouse_id, &payload)
                        .await
                        .unwrap_or_default()
                };
                SyncOperationResult {
                    client_uuid,
                    status: if posted.duplicate {
                        "duplicate".into()
                    } else {
                        "posted".into()
                    },
                    document_number: Some(posted.document_number),
                    total: Some(posted.total),
                    credit_warning: posted.credit_warning,
                    negative_stock_items,
                    error: None,
                }
            }
            Err(error) => fail(error.to_string()),
        }
    }

    async fn negative_items(
        &self,
        company_id: Uuid,
        warehouse_id: Uuid,
        payload: &PostInvoice,
    ) -> DbResult<Vec<String>> {
        let item_ids: Vec<Uuid> = payload.lines.iter().filter_map(|l| l.item_id).collect();
        if item_ids.is_empty() {
            return Ok(Vec::new());
        }
        let names: Vec<String> = sqlx::query_scalar(
            "SELECT i.name FROM stock_positions sp
               JOIN items i ON i.company_id = sp.company_id AND i.id = sp.item_id
              WHERE sp.company_id = $1 AND sp.warehouse_id = $2
                AND sp.item_id = ANY($3) AND sp.quantity < 0",
        )
        .bind(company_id)
        .bind(warehouse_id)
        .bind(&item_ids)
        .fetch_all(&self.pool)
        .await?;
        Ok(names)
    }

    /// Full master-data snapshot for the offline cache. At single-shop
    /// scale this is simpler and safer than delta sync.
    pub async fn sync_snapshot(&self, company_id: Uuid) -> DbResult<SyncSnapshot> {
        let branches = self.list_branches(company_id).await?;
        let warehouses = self.list_warehouses(company_id).await?;
        let parties = self.list_parties(company_id, None).await?;
        let item_rows = self.list_items(company_id).await?;
        // Batch units+prices for all items: three queries total instead
        // of two per item, so the snapshot stays fast as the catalog
        // grows into the thousands.
        let item_ids: Vec<Uuid> = item_rows.iter().map(|i| i.id).collect();
        let units: Vec<ItemUnit> = sqlx::query_as(
            "SELECT * FROM item_units
              WHERE company_id = $1 AND item_id = ANY($2)
              ORDER BY factor_to_base",
        )
        .bind(company_id)
        .bind(&item_ids)
        .fetch_all(&self.pool)
        .await?;
        #[derive(sqlx::FromRow)]
        struct PriceRow {
            item_id: Uuid,
            list_type: String,
            price: Decimal,
        }
        let price_rows: Vec<PriceRow> = sqlx::query_as(
            "SELECT item_id, list_type, price FROM item_prices
              WHERE company_id = $1 AND item_id = ANY($2)",
        )
        .bind(company_id)
        .bind(&item_ids)
        .fetch_all(&self.pool)
        .await?;
        let mut units_by_item: HashMap<Uuid, Vec<ItemUnit>> = HashMap::new();
        for unit in units {
            units_by_item.entry(unit.item_id).or_default().push(unit);
        }
        let mut prices_by_item: HashMap<Uuid, Vec<ItemPrice>> = HashMap::new();
        for row in price_rows {
            prices_by_item.entry(row.item_id).or_default().push(ItemPrice {
                list_type: row.list_type,
                price: row.price,
            });
        }
        let items = item_rows
            .into_iter()
            .map(|item| {
                let units = units_by_item.remove(&item.id).unwrap_or_default();
                let prices = prices_by_item.remove(&item.id).unwrap_or_default();
                ItemDetail {
                    item,
                    units,
                    prices,
                }
            })
            .collect();
        let positions = self.stock_positions(company_id, None).await?;
        Ok(SyncSnapshot {
            server_time: chrono::Utc::now(),
            branches,
            warehouses,
            parties,
            items,
            positions,
        })
    }
}
