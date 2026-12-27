//! Pending purchases: entered on the cloud mirror, posted by the
//! shop PC. See migration 202612270001.

use serde::Serialize;
use uuid::Uuid;

use crate::{Db, DbResult};

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct PendingPurchase {
    pub id: Uuid,
    pub company_id: Uuid,
    pub payload: serde_json::Value,
    pub created_by: Option<Uuid>,
    pub status: String,
    pub error: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl Db {
    pub async fn add_pending_purchase(
        &self,
        company_id: Uuid,
        created_by: Uuid,
        payload: &serde_json::Value,
    ) -> DbResult<Uuid> {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO pending_purchases (id, company_id, payload, created_by)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(id)
        .bind(company_id)
        .bind(payload)
        .bind(created_by)
        .execute(&self.pool)
        .await?;
        Ok(id)
    }

    /// All pending rows: the sync key identifies the one shop, and
    /// each row carries its company for the shop to verify.
    pub async fn list_pending_purchases(&self) -> DbResult<Vec<PendingPurchase>> {
        let rows = sqlx::query_as::<_, PendingPurchase>(
            "SELECT id, company_id, payload, created_by, status, error, created_at
               FROM pending_purchases
              WHERE status = 'pending'
              ORDER BY created_at
              LIMIT 100",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn ack_pending_purchase(
        &self,
        id: Uuid,
        ok: bool,
        error: Option<&str>,
    ) -> DbResult<()> {
        sqlx::query(
            "UPDATE pending_purchases
                SET status = $2, error = $3, processed_at = now()
              WHERE id = $1 AND status = 'pending'",
        )
        .bind(id)
        .bind(if ok { "done" } else { "failed" })
        .bind(error)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
