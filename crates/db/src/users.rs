use crate::models::User;
use crate::{Db, DbError, DbResult};
use chrono::{DateTime, Utc};
use uuid::Uuid;

#[derive(Debug, Clone, serde::Serialize)]
pub struct CompanyBootstrap {
    pub company_id: Uuid,
    pub branch_id: Uuid,
    pub warehouse_id: Uuid,
    pub owner_id: Uuid,
}

impl Db {
    /// Create company + first branch + first warehouse + owner user in one
    /// transaction, so a failed registration leaves nothing behind.
    pub async fn bootstrap_company(
        &self,
        company_name: &str,
        branch_name: &str,
        warehouse_name: &str,
        owner_email: &str,
        owner_password_hash: &str,
    ) -> DbResult<CompanyBootstrap> {
        let mut tx = self.pool.begin().await?;
        let company_id = Uuid::now_v7();
        let branch_id = Uuid::now_v7();
        let warehouse_id = Uuid::now_v7();
        let owner_id = Uuid::now_v7();
        sqlx::query("INSERT INTO companies (id, name) VALUES ($1, $2)")
            .bind(company_id)
            .bind(company_name)
            .execute(&mut *tx)
            .await
            .map_err(DbError::map_conflict)?;
        sqlx::query("INSERT INTO branches (id, company_id, name) VALUES ($1, $2, $3)")
            .bind(branch_id)
            .bind(company_id)
            .bind(branch_name)
            .execute(&mut *tx)
            .await
            .map_err(DbError::map_conflict)?;
        sqlx::query(
            "INSERT INTO warehouses (id, company_id, branch_id, name) VALUES ($1, $2, $3, $4)",
        )
        .bind(warehouse_id)
        .bind(company_id)
        .bind(branch_id)
        .bind(warehouse_name)
        .execute(&mut *tx)
        .await
        .map_err(DbError::map_conflict)?;
        sqlx::query(
            "INSERT INTO users (id, company_id, email, password_hash, role)
             VALUES ($1, $2, $3, $4, 'owner')",
        )
        .bind(owner_id)
        .bind(company_id)
        .bind(owner_email.to_lowercase())
        .bind(owner_password_hash)
        .execute(&mut *tx)
        .await
        .map_err(DbError::map_conflict)?;
        tx.commit().await?;
        Ok(CompanyBootstrap {
            company_id,
            branch_id,
            warehouse_id,
            owner_id,
        })
    }

    /// Password hashing happens in the server crate; the DB stores hashes.
    pub async fn create_user(
        &self,
        company_id: Uuid,
        email: &str,
        password_hash: &str,
        role: &str,
    ) -> DbResult<User> {
        if !["owner", "admin", "cashier", "accountant"].contains(&role) {
            return Err(DbError::Validation(format!("unknown role {role}")));
        }
        let user = sqlx::query_as::<_, User>(
            "INSERT INTO users (id, company_id, email, password_hash, role)
             VALUES ($1, $2, $3, $4, $5) RETURNING *",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(email.to_lowercase())
        .bind(password_hash)
        .bind(role)
        .fetch_one(&self.pool)
        .await
        .map_err(DbError::map_conflict)?;
        Ok(user)
    }

    pub async fn get_user_by_email(&self, email: &str) -> DbResult<Option<User>> {
        Ok(
            sqlx::query_as::<_, User>("SELECT * FROM users WHERE lower(email) = lower($1)")
                .bind(email)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn get_user(&self, user_id: Uuid) -> DbResult<Option<User>> {
        Ok(
            sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn store_refresh_token(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO refresh_tokens (id, user_id, token_hash, expires_at)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(Uuid::now_v7())
        .bind(user_id)
        .bind(token_hash)
        .bind(expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Look up a live refresh token and return its user. Expired or
    /// revoked tokens return None.
    pub async fn user_for_refresh_token(&self, token_hash: &str) -> DbResult<Option<User>> {
        Ok(sqlx::query_as::<_, User>(
            "SELECT u.* FROM refresh_tokens t
               JOIN users u ON u.id = t.user_id
              WHERE t.token_hash = $1 AND t.revoked_at IS NULL AND t.expires_at > now()
                AND u.is_active",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn revoke_refresh_token(&self, token_hash: &str) -> DbResult<()> {
        sqlx::query(
            "UPDATE refresh_tokens SET revoked_at = now()
              WHERE token_hash = $1 AND revoked_at IS NULL",
        )
        .bind(token_hash)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
