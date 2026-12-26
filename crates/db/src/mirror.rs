//! Local-master mirror sync: the shop PC is the source of truth, the
//! cloud copy is refreshed from it periodically for phone viewing.
//! A full snapshot of the company's tables is upserted by primary key;
//! shop data is small, and full snapshots cannot drift the way
//! incremental change feeds can. Deletes do not exist in the domain
//! (deactivation/void are flags), so upsert-only is complete.

use crate::{Db, DbError, DbResult};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// (table, primary-key columns) in foreign-key-safe order.
const TABLES: &[(&str, &[&str])] = &[
    ("companies", &["id"]),
    ("branches", &["id"]),
    ("warehouses", &["id"]),
    ("users", &["id"]),
    ("parties", &["id"]),
    ("items", &["id"]),
    ("item_units", &["id"]),
    ("item_prices", &["company_id", "item_id", "list_type"]),
    ("customer_prices", &["company_id", "item_id", "party_id"]),
    (
        "stock_positions",
        &["company_id", "warehouse_id", "item_id"],
    ),
    ("invoices", &["id"]),
    ("invoice_lines", &["id"]),
    ("stock_movements", &["id"]),
    ("journal_entries", &["id"]),
    ("journal_lines", &["id"]),
    (
        "document_series",
        &["company_id", "branch_id", "device_id", "document_type"],
    ),
    ("period_locks", &["company_id"]),
    ("payments", &["id"]),
    (
        "payment_allocations",
        &["company_id", "payment_id", "invoice_id"],
    ),
    ("document_allocations", &["id"]),
    ("expenses", &["id"]),
    ("cheques", &["id"]),
    ("shifts", &["id"]),
    ("drawer_movements", &["id"]),
    ("installment_plans", &["id"]),
    ("installments", &["id"]),
    ("audit_log", &["id"]),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MirrorSnapshot {
    pub company_id: Uuid,
    pub generated_at: chrono::DateTime<chrono::Utc>,
    pub tables: serde_json::Map<String, serde_json::Value>,
}

impl Db {
    pub async fn company_name(&self, company_id: Uuid) -> DbResult<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT name FROM companies WHERE id = $1")
                .bind(company_id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn rename_company(&self, company_id: Uuid, name: &str) -> DbResult<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(crate::DbError::Validation("اسم المحل لا يجوز أن يكون فارغًا".into()));
        }
        sqlx::query("UPDATE companies SET name = $2 WHERE id = $1")
            .bind(company_id)
            .bind(name)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn first_company_id(&self) -> DbResult<Option<Uuid>> {
        let id: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM companies ORDER BY created_at LIMIT 1")
                .fetch_optional(&self.pool)
                .await?;
        Ok(id)
    }

    pub async fn export_mirror(&self, company_id: Uuid) -> DbResult<MirrorSnapshot> {
        // One REPEATABLE READ snapshot for all tables: a sale landing
        // mid-export must not produce an invoice without its lines
        // (or lines without their invoice) on the cloud mirror.
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        let mut tables = serde_json::Map::new();
        for (table, _) in TABLES {
            let filter = if *table == "companies" {
                "id = $1"
            } else {
                "company_id = $1"
            };
            let sql = format!(
                "SELECT COALESCE(jsonb_agg(to_jsonb(t)), '[]'::jsonb) FROM {table} t WHERE {filter}"
            );
            let rows: serde_json::Value = sqlx::query_scalar(&sql)
                .bind(company_id)
                .fetch_one(&mut *tx)
                .await?;
            tables.insert((*table).to_string(), rows);
        }
        tx.commit().await?;
        Ok(MirrorSnapshot {
            company_id,
            generated_at: chrono::Utc::now(),
            tables,
        })
    }

    /// Upsert a snapshot from the local master. Refuses to mix two
    /// different companies into one cloud database.
    pub async fn import_mirror(&self, snapshot: &MirrorSnapshot) -> DbResult<usize> {
        let existing: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM companies")
            .fetch_all(&self.pool)
            .await?;
        // A delayed older snapshot must never overwrite newer data.
        let last: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
            "SELECT last_generated_at FROM mirror_state WHERE company_id = $1",
        )
        .bind(snapshot.company_id)
        .fetch_optional(&self.pool)
        .await
        .unwrap_or(None);
        if let Some(last) = last {
            if snapshot.generated_at <= last {
                return Ok(0);
            }
        }
        if existing.iter().any(|id| *id != snapshot.company_id) {
            return Err(DbError::Validation(
                "توجد على الخادم عبر الإنترنت شركة مختلفة، ورُفضت المزامنة حتى لا تختلط البيانات"
                    .to_string(),
            ));
        }
        let mut tx = self.pool.begin().await?;
        let mut total = 0usize;
        for (table, pk) in TABLES {
            let Some(rows) = snapshot.tables.get(*table) else {
                continue;
            };
            let count = rows.as_array().map(|a| a.len()).unwrap_or(0);
            if count == 0 {
                continue;
            }
            let columns: Vec<String> = sqlx::query_scalar(
                "SELECT column_name FROM information_schema.columns
                  WHERE table_schema = 'public' AND table_name = $1
                  ORDER BY ordinal_position",
            )
            .bind(table)
            .fetch_all(&mut *tx)
            .await?;
            let col_list = columns
                .iter()
                .map(|c| format!("\"{c}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let updates: Vec<String> = columns
                .iter()
                .filter(|c| !pk.contains(&c.as_str()))
                .map(|c| format!("\"{c}\" = EXCLUDED.\"{c}\""))
                .collect();
            let conflict = if updates.is_empty() {
                "DO NOTHING".to_string()
            } else {
                format!("DO UPDATE SET {}", updates.join(", "))
            };
            let sql = format!(
                "INSERT INTO {table} ({col_list})
                 SELECT {col_list} FROM jsonb_populate_recordset(NULL::{table}, $1)
                 ON CONFLICT ({}) {conflict}",
                pk.join(", ")
            );
            sqlx::query(&sql).bind(rows).execute(&mut *tx).await?;
            total += count;
        }
        sqlx::query(
            "INSERT INTO mirror_state (company_id, last_generated_at) VALUES ($1,$2)
             ON CONFLICT (company_id) DO UPDATE SET last_generated_at = EXCLUDED.last_generated_at",
        )
        .bind(snapshot.company_id)
        .bind(snapshot.generated_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(total)
    }
}
