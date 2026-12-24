//! Owner audit log: who did what, when. Writes happen inside the
//! business transaction where one exists (posting::audit); this module
//! adds a pool-level writer for handler-level actions (user management,
//! item/party edits, backup, shift) and the read query for the screen.

use crate::{Db, DbResult};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct AuditEntry {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub user_name: Option<String>,
    pub user_email: Option<String>,
    pub action: String,
    pub entity_type: String,
    pub entity_id: Option<Uuid>,
    pub details: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

impl Db {
    /// Best-effort audit write outside a business transaction. A failed
    /// audit insert must not fail the action the owner already took.
    pub async fn log_audit(
        &self,
        company_id: Uuid,
        user_id: Option<Uuid>,
        action: &str,
        entity_type: &str,
        entity_id: Option<Uuid>,
        details: serde_json::Value,
    ) {
        let _ = sqlx::query(
            "INSERT INTO audit_log (id, company_id, user_id, action, entity_type, entity_id, details)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(user_id)
        .bind(action)
        .bind(entity_type)
        .bind(entity_id)
        .bind(details)
        .execute(&self.pool)
        .await;
    }

    pub async fn list_audit_log(
        &self,
        company_id: Uuid,
        from: Option<NaiveDate>,
        to: Option<NaiveDate>,
        user_id: Option<Uuid>,
        action_prefix: Option<&str>,
        limit: i64,
    ) -> DbResult<Vec<AuditEntry>> {
        let rows = sqlx::query_as::<_, AuditEntry>(
            "SELECT a.id, a.user_id, u.name AS user_name, u.email AS user_email,
                    a.action, a.entity_type, a.entity_id, a.details, a.created_at
               FROM audit_log a
               LEFT JOIN users u ON u.id = a.user_id AND u.company_id = a.company_id
              WHERE a.company_id = $1
                AND ($2::date IS NULL OR a.created_at >= $2::date)
                AND ($3::date IS NULL OR a.created_at < ($3::date + INTERVAL '1 day'))
                AND ($4::uuid IS NULL OR a.user_id = $4)
                AND ($5::text IS NULL OR a.action LIKE $5 || '%')
              ORDER BY a.created_at DESC, a.id DESC
              LIMIT $6",
        )
        .bind(company_id)
        .bind(from)
        .bind(to)
        .bind(user_id)
        .bind(action_prefix)
        .bind(limit.clamp(1, 500))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }
}
