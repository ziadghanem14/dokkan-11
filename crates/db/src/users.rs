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
        // Single-shop install: registration is only for the very first
        // company. Without this, anyone who can reach the local API
        // (shop LAN) could register their own company, become its owner,
        // and use owner-only endpoints (cloud config, updates) against
        // the whole device. The advisory lock makes the check atomic
        // against two concurrent first registrations.
        sqlx::query("SELECT pg_advisory_xact_lock(727272)")
            .execute(&mut *tx)
            .await?;
        let existing: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM companies LIMIT 1")
                .fetch_optional(&mut *tx)
                .await?;
        if existing.is_some() {
            return Err(DbError::Forbidden(
                "إنشاء شركة جديدة مغلق، سجّل الدخول بحسابك".to_string(),
            ));
        }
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
            return Err(DbError::Validation(format!("دور غير معروف: {role}")));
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

    pub async fn set_user_pin(&self, user_id: Uuid, pin_hash: Option<&str>) -> DbResult<()> {
        sqlx::query(
            "UPDATE users SET pin_hash = $2, pin_attempts = 0, pin_locked_until = NULL
              WHERE id = $1",
        )
        .bind(user_id)
        .bind(pin_hash)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Record a PIN attempt. Five failures lock PIN sign-in for
    /// 15 minutes; a success resets the counter.
    pub async fn record_pin_attempt(&self, user_id: Uuid, success: bool) -> DbResult<()> {
        if success {
            sqlx::query(
                "UPDATE users SET pin_attempts = 0, pin_locked_until = NULL WHERE id = $1",
            )
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        } else {
            sqlx::query(
                "UPDATE users
                    SET pin_attempts = pin_attempts + 1,
                        pin_locked_until = CASE WHEN pin_attempts + 1 >= 5
                            THEN now() + interval '15 minutes' ELSE pin_locked_until END
                  WHERE id = $1",
            )
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    /// Atomically revoke a refresh token and return its user. One
    /// UPDATE ... RETURNING, so two concurrent refreshes with the same
    /// token cannot both succeed (the loser sees revoked_at already set).
    pub async fn rotate_refresh_token(&self, token_hash: &str) -> DbResult<Option<User>> {
        let user_id: Option<Uuid> = sqlx::query_scalar(
            "UPDATE refresh_tokens SET revoked_at = now()
              WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > now()
              RETURNING user_id",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?;
        match user_id {
            Some(id) => Ok(self.get_user(id).await?.filter(|u| u.is_active)),
            None => Ok(None),
        }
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

#[derive(Debug, Clone, serde::Deserialize)]
pub struct UpdateUser {
    pub name: Option<String>,
    pub role: Option<String>,
    pub is_active: Option<bool>,
    /// Full overrides object (replaces the stored one).
    pub permissions: Option<serde_json::Value>,
}

impl Db {
    pub async fn list_users(&self, company_id: Uuid) -> DbResult<Vec<User>> {
        Ok(sqlx::query_as::<_, User>(
            "SELECT * FROM users WHERE company_id = $1
              ORDER BY CASE role WHEN 'owner' THEN 0 WHEN 'admin' THEN 1
                                  WHEN 'cashier' THEN 2 ELSE 3 END, created_at",
        )
        .bind(company_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Active users' display names for the sales-rep picker (any role may
    /// read names; managing users stays owner-only).
    pub async fn list_rep_names(&self, company_id: Uuid) -> DbResult<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT CASE WHEN name = '' THEN email ELSE name END FROM users
              WHERE company_id = $1 AND is_active ORDER BY name, email",
        )
        .bind(company_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn create_user_full(
        &self,
        company_id: Uuid,
        name: &str,
        email: &str,
        password_hash: &str,
        role: &str,
        permissions: &serde_json::Value,
    ) -> DbResult<User> {
        if !["owner", "admin", "cashier", "accountant"].contains(&role) {
            return Err(DbError::Validation(format!("دور غير معروف: {role}")));
        }
        let clean =
            crate::permissions::sanitize_overrides(permissions).map_err(DbError::Validation)?;
        sqlx::query_as::<_, User>(
            "INSERT INTO users (id, company_id, email, name, permissions, password_hash, role)
             VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING *",
        )
        .bind(Uuid::now_v7())
        .bind(company_id)
        .bind(email.to_lowercase())
        .bind(name.trim())
        .bind(clean)
        .bind(password_hash)
        .bind(role)
        .fetch_one(&self.pool)
        .await
        .map_err(DbError::map_conflict)
    }

    /// Owner edits another user. Guards: the last active owner cannot be
    /// demoted/deactivated, owners' permissions cannot be restricted,
    /// and nobody deactivates themselves through here.
    pub async fn update_user(
        &self,
        company_id: Uuid,
        actor_id: Uuid,
        user_id: Uuid,
        update: &UpdateUser,
    ) -> DbResult<User> {
        let target =
            sqlx::query_as::<_, User>("SELECT * FROM users WHERE company_id = $1 AND id = $2")
                .bind(company_id)
                .bind(user_id)
                .fetch_optional(&self.pool)
                .await?
                .ok_or(DbError::NotFound("المستخدم"))?;

        if let Some(role) = &update.role {
            if !["owner", "admin", "cashier", "accountant"].contains(&role.as_str()) {
                return Err(DbError::Validation(format!("دور غير معروف: {role}")));
            }
        }
        let demoting_owner =
            target.role == "owner" && update.role.as_deref().is_some_and(|r| r != "owner");
        let deactivating = update.is_active == Some(false);
        if deactivating && user_id == actor_id {
            return Err(DbError::Validation("لا يجوز أن تعطّل حسابك بنفسك".into()));
        }
        if target.role == "owner" && (demoting_owner || deactivating) {
            let owners: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM users
                  WHERE company_id = $1 AND role = 'owner' AND is_active",
            )
            .bind(company_id)
            .fetch_one(&self.pool)
            .await?;
            if owners <= 1 {
                return Err(DbError::Validation(
                    "هذا آخر مالك نشط، ولا يجوز تعطيله أو تخفيض صلاحياته".into(),
                ));
            }
        }
        let permissions = match &update.permissions {
            Some(value) => {
                Some(crate::permissions::sanitize_overrides(value).map_err(DbError::Validation)?)
            }
            None => None,
        };
        if target.role == "owner" && permissions.is_some() {
            return Err(DbError::Validation(
                "صلاحيات المالك كاملة دائمًا ولا تُقيَّد".into(),
            ));
        }

        let user = sqlx::query_as::<_, User>(
            "UPDATE users SET
                name = COALESCE($3, name),
                role = COALESCE($4, role),
                is_active = COALESCE($5, is_active),
                permissions = COALESCE($6, permissions)
              WHERE company_id = $1 AND id = $2 RETURNING *",
        )
        .bind(company_id)
        .bind(user_id)
        .bind(update.name.as_deref().map(str::trim))
        .bind(&update.role)
        .bind(update.is_active)
        .bind(&permissions)
        .fetch_one(&self.pool)
        .await?;
        if deactivating {
            // Kill live sessions of the deactivated user.
            sqlx::query(
                "UPDATE refresh_tokens SET revoked_at = now()
                  WHERE user_id = $1 AND revoked_at IS NULL",
            )
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        }
        Ok(user)
    }

    pub async fn reset_user_password(
        &self,
        company_id: Uuid,
        user_id: Uuid,
        password_hash: &str,
    ) -> DbResult<()> {
        let result =
            sqlx::query("UPDATE users SET password_hash = $3 WHERE company_id = $1 AND id = $2")
                .bind(company_id)
                .bind(user_id)
                .bind(password_hash)
                .execute(&self.pool)
                .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound("المستخدم"));
        }
        sqlx::query(
            "UPDATE refresh_tokens SET revoked_at = now()
              WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(user_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
