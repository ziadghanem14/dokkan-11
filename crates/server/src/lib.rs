//! Dokkan HTTP API (Axum).
//!
//! Auth: argon2id password hashes, 15-minute JWT access tokens, rotating
//! refresh tokens stored hashed. Company and role come from the token —
//! request bodies can never nominate another company.
//!
//! Roles: owner/admin manage master data and users; cashier posts
//! invoices/payments; accountant reads and locks periods.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::{NaiveDate, Utc};
use dokkan_db::models::{NewItem, NewParty, UpdateItem, UpdateParty};
use dokkan_db::payments::PostPayment;
use dokkan_db::phase7::{
    ChequeTransition, CloseShift, NewCheque, NewDrawerMovement, NewExpense, NewInstallmentPlan,
    OpenShift, PayInstallment, StockAdjustment, StockTransfer,
};
use dokkan_db::posting::PostInvoice;
use dokkan_db::{Db, DbError};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rand::RngCore;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use uuid::Uuid;

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    /// Failed password logins per email: (count, window start).
    /// In-memory is fine: a restart resetting it only costs an
    /// attacker a fresh window on a shop PC, and the cloud mirror
    /// restarts rarely.
    pub login_failures:
        std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, (u32, std::time::Instant)>>>,
    pub jwt_secret: String,
    /// Kept for pg_dump/pg_restore backup endpoints; never exposed.
    pub database_url: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Claims {
    sub: String,
    company_id: String,
    role: String,
    exp: i64,
    iat: i64,
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user_id: Uuid,
    pub company_id: Uuid,
    pub role: String,
    pub name: String,
    pub email: String,
    pub permissions: std::collections::BTreeSet<String>,
    pub has_pin: bool,
}

impl AuthUser {
    /// Permission check against the owner's live configuration: role
    /// defaults plus per-user overrides, loaded fresh on every request
    /// so revoking a permission takes effect immediately.
    fn require_any(&self, permissions: &[&str]) -> Result<(), ApiError> {
        if permissions.iter().any(|p| self.permissions.contains(*p)) {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "ليست لديك صلاحية لتنفيذ هذه العملية، تواصل مع المالك ليفعّلها لك",
            ))
        }
    }

    fn require_permission(&self, permission: &str) -> Result<(), ApiError> {
        if self.permissions.contains(permission) {
            Ok(())
        } else {
            Err(ApiError::forbidden(
                "ليست لديك صلاحية لتنفيذ هذه العملية، تواصل مع المالك ليفعّلها لك",
            ))
        }
    }
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| ApiError::unauthorized("يلزم تسجيل الدخول"))?;
        let token = header
            .strip_prefix("Bearer ")
            .ok_or_else(|| ApiError::unauthorized("expected Bearer token"))?;
        let data = decode::<Claims>(
            token,
            &DecodingKey::from_secret(state.jwt_secret.as_bytes()),
            &Validation::default(),
        )
        .map_err(|_| ApiError::unauthorized("انتهت الجلسة، سجّل الدخول من جديد"))?;
        let user_id = Uuid::parse_str(&data.claims.sub)
            .map_err(|_| ApiError::unauthorized("انتهت الجلسة، سجّل الدخول من جديد"))?;
        let company_id = Uuid::parse_str(&data.claims.company_id)
            .map_err(|_| ApiError::unauthorized("انتهت الجلسة، سجّل الدخول من جديد"))?;
        let record = state
            .db
            .get_user(user_id)
            .await
            .map_err(|_| ApiError::unauthorized("تعذّر تحميل بيانات المستخدم"))?
            .filter(|u| u.is_active && u.company_id == company_id)
            .ok_or_else(|| ApiError::unauthorized("المستخدم غير نشط أو غير معروف"))?;
        Ok(AuthUser {
            user_id,
            company_id,
            permissions: dokkan_db::permissions::effective_permissions(
                &record.role,
                &record.permissions,
            ),
            has_pin: record.pin_hash.is_some(),
            role: record.role,
            name: record.name,
            email: record.email,
        })
    }
}

pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
    fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, message)
    }
    fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, message)
    }
    fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(serde_json::json!({ "error": self.message })),
        )
            .into_response()
    }
}

impl From<DbError> for ApiError {
    fn from(err: DbError) -> Self {
        let status = match &err {
            DbError::NotFound(_) => StatusCode::NOT_FOUND,
            DbError::Validation(_) | DbError::Units(_) => StatusCode::BAD_REQUEST,
            DbError::Forbidden(_) => StatusCode::FORBIDDEN,
            DbError::Conflict(_) => StatusCode::CONFLICT,
            DbError::CreditLimitExceeded { .. }
            | DbError::PeriodLocked { .. }
            | DbError::Stock(_)
            | DbError::Invoice(_) => StatusCode::UNPROCESSABLE_ENTITY,
            DbError::Accounting(_) | DbError::Sqlx(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            tracing::error!("internal error: {err}");
            ApiError::new(status, "حدث خطأ داخلي في الخادم")
        } else {
            ApiError::new(status, err.to_string())
        }
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

fn hash_secret(secret: &str) -> Result<String, ApiError> {
    let salt = SaltString::generate(&mut argon2::password_hash::rand_core::OsRng);
    Argon2::default()
        .hash_password(secret.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

fn hash_password(password: &str) -> Result<String, ApiError> {
    if password.chars().count() < 8 {
        return Err(ApiError::bad_request(
            "كلمة المرور يجب أن تكون 8 أحرف على الأقل",
        ));
    }
    hash_secret(password)
}

/// Valid-format argon2id hash of a random string, verified against
/// when the email is unknown so login timing does not enumerate users.
const DUMMY_PASSWORD_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRmb3JkdW1teQ$RdescudvJCsgt3ub+b+dWRWJTmaaJObG";

fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|parsed| {
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok()
        })
        .unwrap_or(false)
}

fn sha256_hex(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

#[derive(Serialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    token_type: &'static str,
    expires_in_seconds: i64,
}

async fn issue_tokens(
    state: &AppState,
    user_id: Uuid,
    company_id: Uuid,
    role: &str,
) -> Result<TokenResponse, ApiError> {
    let now = Utc::now().timestamp();
    let claims = Claims {
        sub: user_id.to_string(),
        company_id: company_id.to_string(),
        role: role.to_string(),
        iat: now,
        exp: now + 15 * 60,
    };
    let access_token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(state.jwt_secret.as_bytes()),
    )
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut raw = [0u8; 32];
    rand::rng().fill_bytes(&mut raw);
    let refresh_token = hex::encode(raw);
    state
        .db
        .store_refresh_token(
            user_id,
            &sha256_hex(&refresh_token),
            Utc::now() + chrono::Duration::days(30),
        )
        .await?;
    Ok(TokenResponse {
        access_token,
        refresh_token,
        token_type: "Bearer",
        expires_in_seconds: 15 * 60,
    })
}

// ---------------------------------------------------------------------------
// Auth endpoints
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct RegisterCompany {
    company_name: String,
    branch_name: Option<String>,
    warehouse_name: Option<String>,
    email: String,
    password: String,
}

async fn register_company(
    State(state): State<AppState>,
    Json(body): Json<RegisterCompany>,
) -> ApiResult<serde_json::Value> {
    // On a public cloud server, anyone could otherwise create their own
    // company. The owner registers once, then sets
    // DOKKAN_DISABLE_REGISTRATION=1 and restarts.
    if std::env::var("DOKKAN_DISABLE_REGISTRATION").is_ok_and(|v| v == "1") {
        return Err(ApiError::forbidden(
            "إنشاء حسابات جديدة مغلق على هذا الخادم، سجّل الدخول بحسابك",
        ));
    }
    let password_hash = hash_password(&body.password)?;
    let bootstrap = state
        .db
        .bootstrap_company(
            &body.company_name,
            body.branch_name.as_deref().unwrap_or("الرئيسي"),
            body.warehouse_name.as_deref().unwrap_or("المخزن الرئيسي"),
            &body.email,
            &password_hash,
        )
        .await?;
    let tokens = issue_tokens(&state, bootstrap.owner_id, bootstrap.company_id, "owner").await?;
    Ok(Json(serde_json::json!({
        "company_id": bootstrap.company_id,
        "branch_id": bootstrap.branch_id,
        "warehouse_id": bootstrap.warehouse_id,
        "owner_id": bootstrap.owner_id,
        "access_token": tokens.access_token,
        "refresh_token": tokens.refresh_token,
        "token_type": tokens.token_type,
        "expires_in_seconds": tokens.expires_in_seconds,
    })))
}

#[derive(Deserialize)]
struct Login {
    email: String,
    password: String,
}

async fn login(State(state): State<AppState>, Json(body): Json<Login>) -> ApiResult<TokenResponse> {
    // Throttle guessing: 10 failures per email per 15 minutes.
    let key = body.email.trim().to_lowercase();
    {
        let failures = state.login_failures.lock().unwrap();
        if let Some((count, started)) = failures.get(&key) {
            if started.elapsed() < std::time::Duration::from_secs(15 * 60) && *count >= 10 {
                return Err(ApiError::unauthorized(
                    "محاولات دخول خاطئة كثيرة، انتظر 15 دقيقة ثم حاول مجددًا",
                ));
            }
        }
    }
    let record_failure = |state: &AppState, key: &str| {
        let mut failures = state.login_failures.lock().unwrap();
        let entry = failures
            .entry(key.to_string())
            .or_insert((0, std::time::Instant::now()));
        if entry.1.elapsed() >= std::time::Duration::from_secs(15 * 60) {
            *entry = (0, std::time::Instant::now());
        }
        entry.0 += 1;
    };
    let user = state.db.get_user_by_email(&body.email).await?;
    // Same error (and same argon2 cost) for unknown email and wrong
    // password, so accounts cannot be enumerated by timing.
    let Some(user) = user.filter(|u| u.is_active) else {
        let _ = verify_password(&body.password, DUMMY_PASSWORD_HASH);
        record_failure(&state, &key);
        return Err(ApiError::unauthorized("البريد الإلكتروني أو كلمة المرور غير صحيحة"));
    };
    if !verify_password(&body.password, &user.password_hash) {
        record_failure(&state, &key);
        return Err(ApiError::unauthorized("البريد الإلكتروني أو كلمة المرور غير صحيحة"));
    }
    state.login_failures.lock().unwrap().remove(&key);
    Ok(Json(
        issue_tokens(&state, user.id, user.company_id, &user.role).await?,
    ))
}


/// Arabic-Indic (٠١٢٣) and Persian (۰۱۲۳) digits from an Arabic
/// keyboard mean the same PIN as western digits.
fn normalize_pin(pin: &str) -> String {
    pin.trim()
        .chars()
        .map(|c| match c {
            '٠'..='٩' => char::from_digit(c as u32 - '٠' as u32, 10).unwrap_or(c),
            '۰'..='۹' => char::from_digit(c as u32 - '۰' as u32, 10).unwrap_or(c),
            other => other,
        })
        .collect()
}

#[derive(Deserialize)]
struct PinLogin {
    email: String,
    pin: String,
}

/// Quick PIN sign-in for the shop PC. Disabled on the online mirror:
/// a 4-digit PIN is only acceptable on the shop's own machine/network,
/// and five wrong tries lock it for 15 minutes.
async fn pin_login(State(state): State<AppState>, Json(body): Json<PinLogin>) -> ApiResult<TokenResponse> {
    if std::env::var("DOKKAN_MIRROR_READONLY").is_ok_and(|v| v == "1") {
        return Err(ApiError::forbidden(
            "الدخول بالرقم السري متاح على جهاز المحل فقط، سجّل الدخول هنا بالبريد وكلمة المرور",
        ));
    }
    let user = state.db.get_user_by_email(&body.email).await?;
    let Some(user) = user.filter(|u| u.is_active) else {
        return Err(ApiError::unauthorized("الرقم السري غير صحيح"));
    };
    if let Some(until) = user.pin_locked_until {
        if until > Utc::now() {
            return Err(ApiError::unauthorized(
                "الدخول بالرقم السري مقفل مؤقتًا بعد محاولات خاطئة، انتظر 15 دقيقة أو سجّل الدخول بكلمة المرور",
            ));
        }
    }
    let Some(pin_hash) = user.pin_hash.clone() else {
        return Err(ApiError::unauthorized(
            "لم يُفعَّل الرقم السري لهذا الحساب بعد، سجّل الدخول بكلمة المرور ثم فعّله من الإعدادات",
        ));
    };
    if !verify_password(&normalize_pin(&body.pin), &pin_hash) {
        let _ = state.db.record_pin_attempt(user.id, false).await;
        return Err(ApiError::unauthorized("الرقم السري غير صحيح"));
    }
    let _ = state.db.record_pin_attempt(user.id, true).await;
    Ok(Json(
        issue_tokens(&state, user.id, user.company_id, &user.role).await?,
    ))
}

#[derive(Deserialize)]
struct SetPin {
    pin: String,
    /// Current password: a stolen session must not mint a permanent
    /// PIN login.
    password: String,
}

async fn set_my_pin(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<SetPin>,
) -> ApiResult<serde_json::Value> {
    let me = state
        .db
        .get_user_by_email(&user.email)
        .await?
        .ok_or_else(|| ApiError::unauthorized("الحساب غير موجود"))?;
    if !verify_password(&body.password, &me.password_hash) {
        return Err(ApiError::unauthorized("كلمة المرور الحالية غير صحيحة"));
    }
    let pin = normalize_pin(&body.pin);
    if !(4..=6).contains(&pin.len()) || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::bad_request(
            "الرقم السري يجب أن يكون من 4 إلى 6 أرقام",
        ));
    }
    state
        .db
        .set_user_pin(user.user_id, Some(&hash_secret(&pin)?))
        .await?;
    Ok(Json(serde_json::json!({ "ok": true, "has_pin": true })))
}

#[derive(Deserialize)]
struct ChangePassword {
    current_password: String,
    new_password: String,
}

/// Change your own password. Every role can do this; before, only
/// the owner could reset someone else's, so a cashier whose
/// password leaked had no way to change it himself.
async fn change_my_password(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<ChangePassword>,
) -> ApiResult<serde_json::Value> {
    let me = state
        .db
        .get_user_by_email(&user.email)
        .await?
        .ok_or_else(|| ApiError::unauthorized("الحساب غير موجود"))?;
    if !verify_password(&body.current_password, &me.password_hash) {
        return Err(ApiError::unauthorized("كلمة المرور الحالية غير صحيحة"));
    }
    if body.new_password.len() < 8 {
        return Err(ApiError::bad_request(
            "كلمة المرور الجديدة يجب أن تكون 8 أحرف على الأقل",
        ));
    }
    state
        .db
        .reset_user_password(user.company_id, user.user_id, &hash_secret(&body.new_password)?)
        .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn remove_my_pin(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<serde_json::Value> {
    state.db.set_user_pin(user.user_id, None).await?;
    Ok(Json(serde_json::json!({ "ok": true, "has_pin": false })))
}

#[derive(Deserialize)]
struct Refresh {
    refresh_token: String,
}

async fn refresh(
    State(state): State<AppState>,
    Json(body): Json<Refresh>,
) -> ApiResult<TokenResponse> {
    let hash = sha256_hex(&body.refresh_token);
    // Atomic rotate: old token dies in the same statement that
    // validates it, so it can never be replayed concurrently.
    let user = state
        .db
        .rotate_refresh_token(&hash)
        .await?
        .ok_or_else(|| ApiError::unauthorized("انتهت الجلسة، سجّل الدخول من جديد"))?;
    Ok(Json(
        issue_tokens(&state, user.id, user.company_id, &user.role).await?,
    ))
}

async fn logout(
    State(state): State<AppState>,
    Json(body): Json<Refresh>,
) -> ApiResult<serde_json::Value> {
    state
        .db
        .revoke_refresh_token(&sha256_hex(&body.refresh_token))
        .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn me(State(state): State<AppState>, user: AuthUser) -> ApiResult<serde_json::Value> {
    let company_name = state.db.company_name(user.company_id).await.ok().flatten();
    Ok(Json(serde_json::json!({
        "company_name": company_name,
        "user_id": user.user_id,
        "company_id": user.company_id,
        "role": user.role,
        "name": user.name,
        "email": user.email,
        "permissions": user.permissions.iter().collect::<Vec<_>>(),
        "has_pin": user.has_pin,
        "is_mirror": std::env::var("DOKKAN_MIRROR_READONLY").is_ok_and(|v| v == "1"),
        // Single source of truth for role defaults: the UI must not
        // keep its own copy (drift silently broke permission saves).
        "role_defaults": {
            "admin": dokkan_db::permissions::role_defaults("admin").into_iter().collect::<Vec<_>>(),
            "cashier": dokkan_db::permissions::role_defaults("cashier").into_iter().collect::<Vec<_>>(),
            "accountant": dokkan_db::permissions::role_defaults("accountant").into_iter().collect::<Vec<_>>(),
        },
    })))
}

#[derive(Deserialize)]
struct RenameCompany {
    name: String,
}

async fn rename_company(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<RenameCompany>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("users")?;
    state.db.rename_company(user.company_id, &body.name).await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
struct CreateUser {
    #[serde(default)]
    name: String,
    email: String,
    password: String,
    role: String,
    #[serde(default)]
    permissions: serde_json::Value,
}

fn user_json(user: &dokkan_db::models::User) -> serde_json::Value {
    serde_json::json!({
        "id": user.id,
        "name": user.name,
        "email": user.email,
        "role": user.role,
        "is_active": user.is_active,
        "permissions": user.permissions,
        "effective_permissions": dokkan_db::permissions::effective_permissions(
            &user.role,
            &user.permissions,
        )
        .into_iter()
        .collect::<Vec<_>>(),
        "created_at": user.created_at,
    })
}

async fn create_user(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CreateUser>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("users")?;
    if body.password.chars().count() < 8 {
        return Err(ApiError::bad_request("يجب أن تكون كلمة المرور 8 أحرف على الأقل"));
    }
    let password_hash = hash_password(&body.password)?;
    let created = state
        .db
        .create_user_full(
            user.company_id,
            &body.name,
            &body.email,
            &password_hash,
            &body.role,
            &body.permissions,
        )
        .await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "user.created",
            "user",
            Some(created.id),
            serde_json::json!({ "name": created.name, "email": created.email, "role": created.role }),
        )
        .await;
    Ok(Json(user_json(&created)))
}

async fn list_users(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<serde_json::Value>> {
    user.require_permission("users")?;
    let users = state.db.list_users(user.company_id).await?;
    Ok(Json(users.iter().map(user_json).collect()))
}

async fn update_user(
    State(state): State<AppState>,
    user: AuthUser,
    Path(target_id): Path<Uuid>,
    Json(body): Json<dokkan_db::users::UpdateUser>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("users")?;
    let updated = state
        .db
        .update_user(user.company_id, user.user_id, target_id, &body)
        .await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "user.updated",
            "user",
            Some(updated.id),
            serde_json::json!({
                "name": updated.name,
                "email": updated.email,
                "role": updated.role,
                "is_active": updated.is_active,
                "permissions": updated.permissions,
            }),
        )
        .await;
    Ok(Json(user_json(&updated)))
}

#[derive(Deserialize)]
struct ResetPassword {
    password: String,
}

async fn reset_user_password(
    State(state): State<AppState>,
    user: AuthUser,
    Path(target_id): Path<Uuid>,
    Json(body): Json<ResetPassword>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("users")?;
    if body.password.chars().count() < 8 {
        return Err(ApiError::bad_request("يجب أن تكون كلمة المرور 8 أحرف على الأقل"));
    }
    let password_hash = hash_password(&body.password)?;
    state
        .db
        .reset_user_password(user.company_id, target_id, &password_hash)
        .await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "user.password_reset",
            "user",
            Some(target_id),
            serde_json::json!({}),
        )
        .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AuditQuery {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    user_id: Option<Uuid>,
    action: Option<String>,
}

async fn list_audit_log(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<AuditQuery>,
) -> ApiResult<Vec<dokkan_db::audit::AuditEntry>> {
    // The users permission is owner-only and never grantable, which
    // makes this screen owner-only by construction.
    user.require_permission("users")?;
    Ok(Json(
        state
            .db
            .list_audit_log(
                user.company_id,
                query.from,
                query.to,
                query.user_id,
                query.action.as_deref().filter(|a| !a.is_empty()),
                300,
            )
            .await?,
    ))
}

async fn list_reps(State(state): State<AppState>, user: AuthUser) -> ApiResult<Vec<String>> {
    user.require_any(&["sell", "reports"])?;
    Ok(Json(state.db.list_rep_names(user.company_id).await?))
}

// ---------------------------------------------------------------------------
// Master data
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct Named {
    name: String,
}

async fn create_branch(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<Named>,
) -> ApiResult<dokkan_db::models::Branch> {
    user.require_permission("settings")?;
    Ok(Json(
        state.db.create_branch(user.company_id, &body.name).await?,
    ))
}

async fn list_branches(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<dokkan_db::models::Branch>> {
    Ok(Json(state.db.list_branches(user.company_id).await?))
}

#[derive(Deserialize)]
struct NewWarehouse {
    branch_id: Uuid,
    name: String,
}

async fn create_warehouse(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NewWarehouse>,
) -> ApiResult<dokkan_db::models::Warehouse> {
    user.require_permission("settings")?;
    Ok(Json(
        state
            .db
            .create_warehouse(user.company_id, body.branch_id, &body.name)
            .await?,
    ))
}

async fn list_warehouses(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<dokkan_db::models::Warehouse>> {
    Ok(Json(state.db.list_warehouses(user.company_id).await?))
}

async fn create_party(
    State(state): State<AppState>,
    user: AuthUser,
    Json(mut body): Json<NewParty>,
) -> ApiResult<dokkan_db::models::Party> {
    user.require_permission("parties")?;
    if !user.permissions.contains("party_credit") {
        body.credit_limit = None;
        body.credit_policy = None;
    }
    let party = state.db.create_party(user.company_id, &body).await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "party.created",
            "party",
            Some(party.id),
            serde_json::json!({ "name": party.name, "kind": party.kind }),
        )
        .await;
    Ok(Json(party))
}

#[derive(Deserialize)]
struct PartyQuery {
    kind: Option<String>,
}

async fn list_parties(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<PartyQuery>,
) -> ApiResult<Vec<dokkan_db::models::Party>> {
    user.require_any(&["parties", "sell", "purchase", "payments", "returns"])?;
    Ok(Json(
        state
            .db
            .list_parties(user.company_id, query.kind.as_deref())
            .await?,
    ))
}

async fn get_party(
    State(state): State<AppState>,
    user: AuthUser,
    Path(party_id): Path<Uuid>,
) -> ApiResult<dokkan_db::models::Party> {
    user.require_any(&["parties", "sell", "purchase", "payments", "returns"])?;
    Ok(Json(state.db.get_party(user.company_id, party_id).await?))
}

async fn update_party(
    State(state): State<AppState>,
    user: AuthUser,
    Path(party_id): Path<Uuid>,
    Json(mut body): Json<UpdateParty>,
) -> ApiResult<dokkan_db::models::Party> {
    user.require_permission("parties")?;
    if !user.permissions.contains("party_credit") {
        // Keep the stored credit terms; a cashier editing a name must
        // not raise a limit or weaken block to warn.
        let existing = state.db.get_party(user.company_id, party_id).await?;
        body.credit_limit = existing.credit_limit;
        body.credit_policy = Some(existing.credit_policy);
        body.is_active = existing.is_active;
    }
    let party = state
        .db
        .update_party(user.company_id, party_id, &body)
        .await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "party.updated",
            "party",
            Some(party.id),
            serde_json::json!({ "name": party.name, "kind": party.kind, "is_active": party.is_active }),
        )
        .await;
    Ok(Json(party))
}

async fn create_item(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NewItem>,
) -> ApiResult<dokkan_db::models::ItemDetail> {
    user.require_permission("items")?;
    let detail = state.db.create_item(user.company_id, &body).await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "item.created",
            "item",
            Some(detail.item.id),
            serde_json::json!({
                "name": detail.item.name,
                "sku": detail.item.sku,
                "prices": detail.units.iter().map(|u| serde_json::json!({
                    "unit": u.name,
                    "price": u.selling_price.map(|p| p.to_string()),
                })).collect::<Vec<_>>(),
            }),
        )
        .await;
    Ok(Json(detail))
}

async fn update_item(
    State(state): State<AppState>,
    user: AuthUser,
    Path(item_id): Path<Uuid>,
    Json(body): Json<UpdateItem>,
) -> ApiResult<dokkan_db::models::ItemDetail> {
    user.require_permission("items")?;
    let detail = state
        .db
        .update_item(user.company_id, item_id, &body)
        .await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "item.updated",
            "item",
            Some(detail.item.id),
            serde_json::json!({
                "name": detail.item.name,
                "sku": detail.item.sku,
                "is_active": detail.item.is_active,
                "prices": detail.units.iter().map(|u| serde_json::json!({
                    "unit": u.name,
                    "price": u.selling_price.map(|p| p.to_string()),
                })).collect::<Vec<_>>(),
            }),
        )
        .await;
    Ok(Json(detail))
}

async fn list_items(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<dokkan_db::models::Item>> {
    user.require_any(&["sell", "purchase", "returns", "items", "stock"])?;
    Ok(Json(state.db.list_items(user.company_id).await?))
}

async fn list_item_details(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<dokkan_db::models::ItemDetail>> {
    user.require_any(&["sell", "purchase", "returns", "items", "stock"])?;
    Ok(Json(state.db.list_item_details(user.company_id).await?))
}

async fn get_item(
    State(state): State<AppState>,
    user: AuthUser,
    Path(item_id): Path<Uuid>,
) -> ApiResult<dokkan_db::models::ItemDetail> {
    user.require_any(&["sell", "purchase", "returns", "items", "stock"])?;
    Ok(Json(state.db.get_item(user.company_id, item_id).await?))
}

#[derive(Deserialize)]
struct SetPrice {
    list_type: String,
    price: Decimal,
}

async fn set_item_price(
    State(state): State<AppState>,
    user: AuthUser,
    Path(item_id): Path<Uuid>,
    Json(body): Json<SetPrice>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("items")?;
    state
        .db
        .set_item_price(user.company_id, item_id, &body.list_type, body.price)
        .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

#[derive(Deserialize)]
struct SetCustomerPrice {
    party_id: Uuid,
    price: Decimal,
}

async fn set_customer_price(
    State(state): State<AppState>,
    user: AuthUser,
    Path(item_id): Path<Uuid>,
    Json(body): Json<SetCustomerPrice>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("items")?;
    state
        .db
        .set_customer_price(user.company_id, item_id, body.party_id, body.price)
        .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---------------------------------------------------------------------------
// Posting and reports
// ---------------------------------------------------------------------------

async fn post_invoice(
    State(state): State<AppState>,
    user: AuthUser,
    Json(mut body): Json<PostInvoice>,
) -> ApiResult<dokkan_db::posting::PostedInvoice> {
    user.require_permission(match body.invoice_type {
        dokkan_db::posting::InvoiceKind::Sale => "sell",
        dokkan_db::posting::InvoiceKind::Purchase => "purchase",
        dokkan_db::posting::InvoiceKind::SaleReturn
        | dokkan_db::posting::InvoiceKind::PurchaseReturn => "returns",
    })?;
    // Company and creator always come from the token, never the body.
    body.company_id = user.company_id;
    body.created_by = Some(user.user_id);
    body.allow_below_cost = user.permissions.contains("below_cost");
    body.allow_price_override = user.permissions.contains("price_override");
    // Overselling is never a client choice on the online path; only
    // offline sync (goods already gone) and stock-count postings set
    // this internally.
    body.allow_negative_stock = false;
    // The shop surface has no tax; client-sent tax fields would let a
    // cashier add a margin above the system price.
    body.table_tax_percent = rust_decimal::Decimal::ZERO;
    for line in &mut body.lines {
        line.tax_rate_percent = Some(rust_decimal::Decimal::ZERO);
        line.price_includes_tax = Some(false);
    }
    Ok(Json(state.db.post_invoice(&body).await?))
}

#[derive(Deserialize)]
struct InvoiceQuery {
    party_id: Option<Uuid>,
    open: Option<bool>,
    #[serde(rename = "type")]
    invoice_type: Option<String>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    search: Option<String>,
}

async fn list_invoices(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<InvoiceQuery>,
) -> ApiResult<Vec<dokkan_db::posting::InvoiceListRow>> {
    // Open-invoice lookup for payment allocation stays available to
    // anyone who can take payments; full history needs its permission.
    if !(query.open.unwrap_or(false) && user.permissions.contains("payments")) {
        user.require_permission("sales_history")?;
    }
    Ok(Json(
        state
            .db
            .list_invoices_filtered(
                user.company_id,
                &dokkan_db::posting::InvoiceFilter {
                    party_id: query.party_id,
                    open_only: query.open.unwrap_or(false),
                    invoice_type: query.invoice_type,
                    from: query.from,
                    to: query.to,
                    search: query.search.filter(|value| !value.trim().is_empty()),
                },
            )
            .await?,
    ))
}

#[derive(Deserialize)]
struct VoidInvoice {
    reason: String,
    business_date: NaiveDate,
}

async fn void_invoice(
    State(state): State<AppState>,
    user: AuthUser,
    Path(invoice_id): Path<Uuid>,
    Json(body): Json<VoidInvoice>,
) -> ApiResult<dokkan_db::models::Invoice> {
    user.require_permission("void_invoice")?;
    Ok(Json(
        state
            .db
            .void_invoice(
                user.company_id,
                invoice_id,
                Some(user.user_id),
                &body.reason,
                body.business_date,
            )
            .await?,
    ))
}

async fn get_invoice(
    State(state): State<AppState>,
    user: AuthUser,
    Path(invoice_id): Path<Uuid>,
) -> ApiResult<dokkan_db::models::InvoiceDetail> {
    user.require_any(&["sales_history", "payments", "returns", "void_invoice"])?;
    Ok(Json(
        state.db.get_invoice(user.company_id, invoice_id).await?,
    ))
}

async fn post_payment(
    State(state): State<AppState>,
    user: AuthUser,
    Json(mut body): Json<PostPayment>,
) -> ApiResult<dokkan_db::payments::PostedPayment> {
    user.require_permission("payments")?;
    body.company_id = user.company_id;
    body.created_by = Some(user.user_id);
    Ok(Json(state.db.post_payment(&body).await?))
}

#[derive(Deserialize)]
struct PaymentQuery {
    party_id: Option<Uuid>,
}

async fn list_payments(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<PaymentQuery>,
) -> ApiResult<Vec<dokkan_db::models::Payment>> {
    user.require_permission("payments")?;
    Ok(Json(
        state
            .db
            .list_payments(user.company_id, query.party_id)
            .await?,
    ))
}

#[derive(Deserialize)]
struct StockQuery {
    warehouse_id: Option<Uuid>,
}

async fn stock_positions(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<StockQuery>,
) -> ApiResult<Vec<dokkan_db::models::StockPositionRow>> {
    user.require_any(&["sell", "purchase", "returns", "stock", "reports"])?;
    let mut positions = state
        .db
        .stock_positions(user.company_id, query.warehouse_id)
        .await?;
    // Cost is owner/accountant information; the till only needs qty.
    if !user.permissions.contains("stock") && !user.permissions.contains("reports") {
        for position in &mut positions {
            position.average_cost = rust_decimal::Decimal::ZERO;
        }
    }
    Ok(Json(positions))
}

#[derive(Deserialize)]
struct ShortagesQuery {
    warehouse_id: Uuid,
}

async fn stock_shortages(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ShortagesQuery>,
) -> ApiResult<Vec<dokkan_db::models::Shortage>> {
    user.require_any(&["stock", "sell", "reports"])?;
    Ok(Json(
        state
            .db
            .shortages(user.company_id, query.warehouse_id)
            .await?,
    ))
}

// ---------------------------------------------------------------------------
// Backup / restore (standalone: bundled pg_dump/pg_restore)
// ---------------------------------------------------------------------------

fn backup_dir() -> std::path::PathBuf {
    match std::env::var("DOKKAN_HOME") {
        Ok(home) if !home.is_empty() => std::path::PathBuf::from(home).join("backups"),
        _ => std::path::PathBuf::from("cashier-backups"),
    }
}

fn pg_tool(name: &str) -> std::path::PathBuf {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    match std::env::var("DOKKAN_PG_BIN") {
        Ok(dir) if !dir.is_empty() => std::path::PathBuf::from(dir).join(exe),
        _ => std::path::PathBuf::from(exe),
    }
}

#[derive(Serialize)]
struct BackupInfo {
    filename: String,
    size_bytes: u64,
    created_at: String,
}

fn backup_info(path: &std::path::Path) -> Option<BackupInfo> {
    let meta = std::fs::metadata(path).ok()?;
    let created: chrono::DateTime<Utc> = meta.modified().ok()?.into();
    Some(BackupInfo {
        filename: path.file_name()?.to_string_lossy().into_owned(),
        size_bytes: meta.len(),
        created_at: created.to_rfc3339(),
    })
}

async fn run_pg_tool(tool: &str, args: Vec<String>) -> Result<(), ApiError> {
    let output = tokio::process::Command::new(pg_tool(tool))
        .args(&args)
        .output()
        .await
        .map_err(|e| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("{tool} not available: {e}"),
            )
        })?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let tail: String = stderr.lines().rev().take(3).collect::<Vec<_>>().join(" | ");
    Err(ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("{tool} failed: {tail}"),
    ))
}

/// Daily automatic backup: called hourly from main; creates a dump
/// when the newest is older than a day and prunes beyond 14 files.
/// A shop that never presses the backup button still has yesterday.
pub async fn auto_backup(database_url: &str) {
    let dir = backup_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().ends_with(".dump"))
                .collect()
        })
        .unwrap_or_default();
    files.sort_by_key(|e| e.file_name());
    let newest_age = files
        .last()
        .and_then(|e| e.metadata().ok())
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok());
    if newest_age.map(|age| age.as_secs() < 24 * 3600).unwrap_or(false) {
        if let Some(newest) = files.last() {
            upload_backup_to_cloud(&newest.path()).await;
        }
        return;
    }
    let filename = format!("cashier-auto-{}.dump", Utc::now().format("%Y%m%d-%H%M%S"));
    let path = dir.join(&filename);
    if run_pg_tool(
        "pg_dump",
        vec![
            "--format=custom".into(),
            "--no-owner".into(),
            "--file".into(),
            path.to_string_lossy().into_owned(),
            database_url.to_string(),
        ],
    )
    .await
    .is_ok()
    {
        let mut all: Vec<_> = std::fs::read_dir(&dir)
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_name().to_string_lossy().ends_with(".dump"))
                    .collect()
            })
            .unwrap_or_default();
        all.sort_by_key(|e| e.file_name());
        while all.len() > 14 {
            let old = all.remove(0);
            let _ = std::fs::remove_file(old.path());
        }
        upload_backup_to_cloud(&path).await;
    }
}

/// Send the daily dump to the cloud host (same config as mirror
/// sync) so a copy exists off this device. Best-effort: a failed
/// upload retries on the next hourly run; the marker file prevents
/// re-uploading the same dump every hour.
async fn upload_backup_to_cloud(path: &std::path::Path) {
    let Some(config) = load_cloud_sync_config() else {
        return;
    };
    let Some(filename) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return;
    };
    let marker = cloud_sync_dir().join("backup-uploaded.txt");
    if std::fs::read_to_string(&marker)
        .map(|text| text.trim() == filename)
        .unwrap_or(false)
    {
        return;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let url = format!("{}/sync/backup", config.url.trim().trim_end_matches('/'));
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()
    else {
        return;
    };
    if let Ok(response) = client
        .post(&url)
        .header("x-sync-key", &config.key)
        .header("x-filename", &filename)
        .body(bytes)
        .send()
        .await
    {
        if response.status().is_success() {
            let _ = std::fs::write(&marker, &filename);
        }
    }
}

async fn create_backup(State(state): State<AppState>, user: AuthUser) -> ApiResult<BackupInfo> {
    user.require_permission("backup")?;
    let dir = backup_dir();
    std::fs::create_dir_all(&dir).map_err(|e| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("مجلد النسخ الاحتياطي: {e}"),
        )
    })?;
    let filename = format!("cashier-{}.dump", Utc::now().format("%Y%m%d-%H%M%S"));
    let path = dir.join(&filename);
    run_pg_tool(
        "pg_dump",
        vec![
            "--format=custom".into(),
            "--no-owner".into(),
            "--file".into(),
            path.to_string_lossy().into_owned(),
            state.database_url.clone(),
        ],
    )
    .await?;
    let info = backup_info(&path)
        .ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "ملف النسخة الاحتياطية مفقود"))?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "backup.created",
            "backup",
            None,
            serde_json::json!({ "filename": info.filename }),
        )
        .await;
    Ok(Json(info))
}

async fn list_backups(
    State(_state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<BackupInfo>> {
    user.require_permission("backup")?;
    let dir = backup_dir();
    let mut backups: Vec<BackupInfo> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "dump"))
                .filter_map(|p| backup_info(&p))
                .collect()
        })
        .unwrap_or_default();
    backups.sort_by(|a, b| b.filename.cmp(&a.filename));
    Ok(Json(backups))
}

#[derive(Deserialize)]
struct RestoreBackup {
    filename: String,
}

async fn restore_backup(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<RestoreBackup>,
) -> ApiResult<serde_json::Value> {
    // Restoring replaces the whole database: owner only (the users
    // permission is never grantable), not every backup holder.
    user.require_permission("users")?;
    // Only a plain file name inside the backup folder is ever restored.
    let name = std::path::Path::new(&body.filename)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".dump"))
        .ok_or_else(|| ApiError::bad_request("اسم ملف النسخة الاحتياطية غير صالح"))?;
    let path = backup_dir().join(&name);
    if !path.is_file() {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "النسخة الاحتياطية غير موجودة"));
    }
    run_pg_tool(
        "pg_restore",
        vec![
            "--clean".into(),
            "--if-exists".into(),
            "--no-owner".into(),
            "--dbname".into(),
            state.database_url.clone(),
            path.to_string_lossy().into_owned(),
        ],
    )
    .await?;
    // An older backup may predate newer migrations.
    state.db.migrate().await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "backup.restored",
            "backup",
            None,
            serde_json::json!({ "filename": name }),
        )
        .await;
    Ok(Json(serde_json::json!({ "restored": name })))
}

#[derive(Deserialize)]
struct StatementQuery {
    from: NaiveDate,
    to: NaiveDate,
}

async fn party_statement(
    State(state): State<AppState>,
    user: AuthUser,
    Path(party_id): Path<Uuid>,
    Query(query): Query<StatementQuery>,
) -> ApiResult<dokkan_db::reports::StatementReport> {
    user.require_permission("parties")?;
    Ok(Json(
        state
            .db
            .party_statement(user.company_id, party_id, query.from, query.to)
            .await?,
    ))
}

async fn party_balance(
    State(state): State<AppState>,
    user: AuthUser,
    Path(party_id): Path<Uuid>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("parties")?;
    let balance = state.db.party_balance(user.company_id, party_id).await?;
    Ok(Json(serde_json::json!({
        "party_id": party_id,
        "balance": balance.to_string(),
    })))
}

#[derive(Deserialize)]
struct AgingQuery {
    party_id: Option<Uuid>,
    as_of: NaiveDate,
}

async fn aging(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<AgingQuery>,
) -> ApiResult<dokkan_db::reports::AgingReport> {
    user.require_permission("reports")?;
    Ok(Json(
        state
            .db
            .aging(user.company_id, query.party_id, query.as_of)
            .await?,
    ))
}

async fn cash_balance(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<serde_json::Value> {
    // Staff dashboard shows the drawer total: shift or sell is enough.
    if !user.permissions.contains("shift") && !user.permissions.contains("sell") {
        return Err(ApiError::forbidden(
            "ليست لديك صلاحية لتنفيذ هذه العملية، تواصل مع المالك ليفعّلها لك",
        ));
    }
    let balance = state.db.cash_balance(user.company_id).await?;
    Ok(Json(serde_json::json!({ "balance": balance.to_string() })))
}

async fn trial_balance(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<serde_json::Value> {
    user.require_permission("reports")?;
    let rows = state.db.trial_balance(user.company_id).await?;
    let accounts: Vec<_> = rows
        .into_iter()
        .map(|(code, debit, credit)| {
            serde_json::json!({
                "account_code": code,
                "debit": debit.to_string(),
                "credit": credit.to_string(),
                "balance": (debit - credit).to_string(),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "accounts": accounts })))
}

#[derive(Deserialize)]
struct LockPeriod {
    locked_through: NaiveDate,
}

async fn lock_period(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<LockPeriod>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("period_lock")?;
    state
        .db
        .lock_period(user.company_id, body.locked_through)
        .await?;
    Ok(Json(serde_json::json!({
        "locked_through": body.locked_through,
    })))
}

#[derive(Deserialize)]
struct PeriodQuery {
    from: NaiveDate,
    to: NaiveDate,
}

async fn profit_loss(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<PeriodQuery>,
) -> ApiResult<dokkan_db::reports::ProfitLoss> {
    user.require_permission("reports")?;
    Ok(Json(
        state
            .db
            .profit_loss(user.company_id, query.from, query.to)
            .await?,
    ))
}

async fn item_profit(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<PeriodQuery>,
) -> ApiResult<Vec<dokkan_db::reports::ItemProfit>> {
    user.require_permission("reports")?;
    Ok(Json(
        state
            .db
            .item_profit(user.company_id, query.from, query.to)
            .await?,
    ))
}

#[derive(Deserialize)]
struct BulkPrice {
    percent: Decimal,
    category: Option<String>,
}

async fn bulk_adjust_prices(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<BulkPrice>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("items")?;
    let changed = state
        .db
        .bulk_adjust_prices(
            user.company_id,
            body.percent,
            body.category.as_deref().filter(|c| !c.is_empty()),
        )
        .await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "items.bulk_price",
            "item",
            None,
            serde_json::json!({ "percent": body.percent.to_string(), "changed": changed }),
        )
        .await;
    Ok(Json(serde_json::json!({ "changed": changed })))
}

#[derive(Deserialize)]
struct AnalysisQuery {
    #[serde(rename = "type")]
    invoice_type: String,
    group_by: String,
    from: NaiveDate,
    to: NaiveDate,
}

async fn invoice_analysis(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<AnalysisQuery>,
) -> ApiResult<Vec<dokkan_db::reports::AnalysisRow>> {
    user.require_permission("reports")?;
    Ok(Json(
        state
            .db
            .invoice_analysis(
                user.company_id,
                &query.invoice_type,
                &query.group_by,
                query.from,
                query.to,
            )
            .await?,
    ))
}


#[derive(Deserialize)]
struct BestSellersQuery {
    #[serde(default = "default_best_seller_days")]
    days: i64,
}
fn default_best_seller_days() -> i64 { 30 }

async fn best_sellers(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<BestSellersQuery>,
) -> ApiResult<Vec<dokkan_db::reports::BestSeller>> {
    if !user.permissions.contains("sell") && !user.permissions.contains("reports") {
        return Err(ApiError::forbidden("ليست لديك صلاحية لعرض الأكثر مبيعًا"));
    }
    Ok(Json(state.db.best_sellers(user.company_id, query.days).await?))
}

#[derive(Deserialize)]
struct HourlyQuery {
    date: chrono::NaiveDate,
}

async fn sales_by_hour(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<HourlyQuery>,
) -> ApiResult<Vec<dokkan_db::reports::HourlySales>> {
    if !user.permissions.contains("reports") && !user.permissions.contains("sell") {
        return Err(ApiError::forbidden("ليست لديك صلاحية لعرض مبيعات اليوم"));
    }
    Ok(Json(state.db.sales_by_hour(user.company_id, query.date).await?))
}

#[derive(Deserialize)]
struct ItemMovementQuery {
    item_id: Uuid,
    warehouse_id: Uuid,
    from: NaiveDate,
    to: NaiveDate,
}

async fn item_movement(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ItemMovementQuery>,
) -> ApiResult<dokkan_db::reports::ItemMovement> {
    if !user.permissions.contains("reports") && !user.permissions.contains("stock") {
        return Err(ApiError::forbidden(
            "ليست لديك صلاحية لتنفيذ هذه العملية، تواصل مع المالك ليفعّلها لك",
        ));
    }
    Ok(Json(
        state
            .db
            .item_movement(
                user.company_id,
                query.warehouse_id,
                query.item_id,
                query.from,
                query.to,
            )
            .await?,
    ))
}

async fn vat_report(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<PeriodQuery>,
) -> ApiResult<dokkan_db::reports::VatReport> {
    user.require_permission("reports")?;
    Ok(Json(
        state
            .db
            .vat_report(user.company_id, query.from, query.to)
            .await?,
    ))
}

#[derive(Deserialize)]
struct ComparisonQuery {
    group_by: String,
    from_a: NaiveDate,
    to_a: NaiveDate,
    from_b: NaiveDate,
    to_b: NaiveDate,
}

async fn sales_comparison(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ComparisonQuery>,
) -> ApiResult<dokkan_db::reports::SalesComparison> {
    user.require_permission("reports")?;
    Ok(Json(
        state
            .db
            .sales_comparison(
                user.company_id,
                &query.group_by,
                query.from_a,
                query.to_a,
                query.from_b,
                query.to_b,
            )
            .await?,
    ))
}

#[derive(Deserialize)]
struct StockValueQuery {
    date: NaiveDate,
    warehouse_id: Option<Uuid>,
}

async fn stock_value(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<StockValueQuery>,
) -> ApiResult<dokkan_db::reports::StockValueReport> {
    user.require_permission("reports")?;
    Ok(Json(
        state
            .db
            .stock_value_at(user.company_id, query.warehouse_id, query.date)
            .await?,
    ))
}

#[derive(Deserialize)]
struct ImportItems {
    rows: Vec<dokkan_db::import::ImportItemRow>,
}

async fn import_items(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<ImportItems>,
) -> ApiResult<dokkan_db::import::ImportResult> {
    user.require_permission("import")?;
    Ok(Json(
        state.db.import_items(user.company_id, body.rows).await?,
    ))
}

#[derive(Deserialize)]
struct ImportParties {
    rows: Vec<dokkan_db::import::ImportPartyRow>,
}

async fn import_parties(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<ImportParties>,
) -> ApiResult<dokkan_db::import::ImportResult> {
    user.require_permission("import")?;
    Ok(Json(
        state.db.import_parties(user.company_id, body.rows).await?,
    ))
}

#[derive(Deserialize)]
struct ImportOpeningStock {
    warehouse_id: Uuid,
    business_date: NaiveDate,
    rows: Vec<dokkan_db::import::OpeningStockRow>,
}

async fn import_opening_stock(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<ImportOpeningStock>,
) -> ApiResult<dokkan_db::import::ImportResult> {
    user.require_permission("import")?;
    Ok(Json(
        state
            .db
            .import_opening_stock(
                user.company_id,
                body.warehouse_id,
                body.business_date,
                Some(user.user_id),
                body.rows,
            )
            .await?,
    ))
}

#[derive(Deserialize)]
struct ImportOpeningBalances {
    branch_id: Uuid,
    warehouse_id: Uuid,
    business_date: NaiveDate,
    rows: Vec<dokkan_db::import::OpeningBalanceRow>,
}

async fn import_opening_balances(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<ImportOpeningBalances>,
) -> ApiResult<dokkan_db::import::ImportResult> {
    user.require_permission("import")?;
    Ok(Json(
        state
            .db
            .import_opening_balances(
                user.company_id,
                body.branch_id,
                body.warehouse_id,
                body.business_date,
                Some(user.user_id),
                body.rows,
            )
            .await?,
    ))
}

#[derive(Deserialize)]
struct SyncPush {
    operations: Vec<dokkan_db::sync::SyncOperation>,
}

async fn sync_push(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<SyncPush>,
) -> ApiResult<Vec<dokkan_db::sync::SyncOperationResult>> {
    user.require_permission("sell")?;
    Ok(Json(
        state
            .db
            .sync_push(
                user.company_id,
                user.user_id,
                &user.permissions,
                body.operations,
            )
            .await,
    ))
}

async fn sync_snapshot(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<dokkan_db::sync::SyncSnapshot> {
    user.require_permission("sell")?;
    let mut snapshot = state.db.sync_snapshot(user.company_id).await?;
    if !user.permissions.contains("stock") && !user.permissions.contains("reports") {
        for position in &mut snapshot.positions {
            position.average_cost = rust_decimal::Decimal::ZERO;
        }
    }
    Ok(Json(snapshot))
}

async fn health() -> ApiResult<serde_json::Value> {
    Ok(Json(
        serde_json::json!({ "status": "ok", "service": "dokkan" }),
    ))
}

async fn openapi() -> impl IntoResponse {
    (
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        include_str!("../../../docs/openapi.json"),
    )
}

// ---------------------------------------------------------------------------
// Phase 7: expenses, cheques, shifts
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct ExpensesQuery {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

async fn list_expenses(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ExpensesQuery>,
) -> ApiResult<Vec<dokkan_db::phase7::Expense>> {
    user.require_permission("expenses")?;
    Ok(Json(
        state
            .db
            .list_expenses(user.company_id, query.from, query.to)
            .await?,
    ))
}

async fn create_expense(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NewExpense>,
) -> ApiResult<dokkan_db::phase7::Expense> {
    user.require_permission("expenses")?;
    Ok(Json(
        state
            .db
            .create_expense(user.company_id, Some(user.user_id), &body)
            .await?,
    ))
}

#[derive(Deserialize)]
struct ChequesQuery {
    direction: Option<String>,
}

async fn list_cheques(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ChequesQuery>,
) -> ApiResult<Vec<dokkan_db::phase7::Cheque>> {
    user.require_permission("cheques")?;
    Ok(Json(
        state
            .db
            .list_cheques(user.company_id, query.direction.as_deref())
            .await?,
    ))
}

async fn create_cheque(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NewCheque>,
) -> ApiResult<dokkan_db::phase7::Cheque> {
    user.require_permission("cheques")?;
    Ok(Json(
        state
            .db
            .create_cheque(user.company_id, Some(user.user_id), &body)
            .await?,
    ))
}

async fn transition_cheque(
    State(state): State<AppState>,
    user: AuthUser,
    Path(cheque_id): Path<Uuid>,
    Json(body): Json<ChequeTransition>,
) -> ApiResult<dokkan_db::phase7::Cheque> {
    user.require_permission("cheques")?;
    Ok(Json(
        state
            .db
            .transition_cheque(user.company_id, cheque_id, Some(user.user_id), &body)
            .await?,
    ))
}

#[derive(Deserialize)]
struct BranchQuery {
    branch_id: Uuid,
}

async fn current_shift(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<BranchQuery>,
) -> ApiResult<Option<dokkan_db::phase7::CurrentShift>> {
    user.require_any(&["shift", "reports"])?;
    let mut current = state
        .db
        .current_shift(user.company_id, query.branch_id)
        .await?;
    // Blind count: whoever closes counts without seeing the expected
    // total or its breakdown; reports holders (owner/accountant) see it.
    if !user.permissions.contains("reports") {
        if let Some(current) = &mut current {
            current.expected_cash = None;
            current.movements.clear();
        }
    }
    Ok(Json(current))
}

async fn open_shift(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<OpenShift>,
) -> ApiResult<dokkan_db::phase7::Shift> {
    user.require_permission("shift")?;
    let shift = state
        .db
        .open_shift(user.company_id, Some(user.user_id), &body)
        .await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "shift.opened",
            "shift",
            Some(shift.id),
            serde_json::json!({ "opening_cash": shift.opening_cash.to_string() }),
        )
        .await;
    Ok(Json(shift))
}

async fn close_shift(
    State(state): State<AppState>,
    user: AuthUser,
    Path(shift_id): Path<Uuid>,
    Json(body): Json<CloseShift>,
) -> ApiResult<dokkan_db::phase7::Shift> {
    user.require_permission("shift")?;
    let shift = state
        .db
        .close_shift(user.company_id, shift_id, Some(user.user_id), &body)
        .await?;
    state
        .db
        .log_audit(
            user.company_id,
            Some(user.user_id),
            "shift.closed",
            "shift",
            Some(shift.id),
            serde_json::json!({
                "expected_cash": shift.expected_cash.map(|v| v.to_string()),
                "counted_cash": shift.counted_cash.map(|v| v.to_string()),
                "difference": shift.difference.map(|v| v.to_string()),
            }),
        )
        .await;
    Ok(Json(shift))
}

async fn list_shifts(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<BranchQuery>,
) -> ApiResult<Vec<dokkan_db::phase7::Shift>> {
    user.require_any(&["shift", "reports"])?;
    Ok(Json(
        state
            .db
            .list_shifts(user.company_id, query.branch_id)
            .await?,
    ))
}

async fn list_installment_plans(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Vec<dokkan_db::phase7::PlanWithInstallments>> {
    user.require_permission("installments")?;
    Ok(Json(
        state.db.list_installment_plans(user.company_id).await?,
    ))
}

async fn create_installment_plan(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NewInstallmentPlan>,
) -> ApiResult<dokkan_db::phase7::PlanWithInstallments> {
    user.require_permission("installments")?;
    Ok(Json(
        state
            .db
            .create_installment_plan(user.company_id, Some(user.user_id), &body)
            .await?,
    ))
}

async fn pay_installment(
    State(state): State<AppState>,
    user: AuthUser,
    Path(installment_id): Path<Uuid>,
    Json(body): Json<PayInstallment>,
) -> ApiResult<dokkan_db::phase7::InstallmentRow> {
    user.require_permission("installments")?;
    Ok(Json(
        state
            .db
            .pay_installment(user.company_id, installment_id, Some(user.user_id), &body)
            .await?,
    ))
}

async fn list_drawer_movements(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<BranchQuery>,
) -> ApiResult<Vec<dokkan_db::phase7::DrawerMovement>> {
    user.require_permission("drawer")?;
    Ok(Json(
        state
            .db
            .list_drawer_movements(user.company_id, query.branch_id)
            .await?,
    ))
}

async fn create_drawer_movement(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NewDrawerMovement>,
) -> ApiResult<dokkan_db::phase7::DrawerMovement> {
    user.require_permission("drawer")?;
    Ok(Json(
        state
            .db
            .create_drawer_movement(user.company_id, Some(user.user_id), &body)
            .await?,
    ))
}

async fn adjust_stock(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<StockAdjustment>,
) -> ApiResult<dokkan_db::phase7::AdjustmentResult> {
    user.require_permission("stock_adjust")?;
    Ok(Json(
        state
            .db
            .adjust_stock(user.company_id, Some(user.user_id), &body)
            .await?,
    ))
}

async fn transfer_stock(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<StockTransfer>,
) -> ApiResult<dokkan_db::phase7::AdjustmentResult> {
    user.require_permission("stock_adjust")?;
    Ok(Json(
        state
            .db
            .transfer_stock(user.company_id, Some(user.user_id), &body)
            .await?,
    ))
}

// ---------------------------------------------------------------------------
// Local-master mirror sync to the cloud copy
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudSyncConfig {
    pub url: String,
    pub key: String,
    #[serde(default = "default_sync_interval")]
    pub interval_minutes: u64,
}

fn default_sync_interval() -> u64 {
    5
}

fn cloud_sync_dir() -> std::path::PathBuf {
    std::env::var_os("DOKKAN_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

pub fn load_cloud_sync_config() -> Option<CloudSyncConfig> {
    let text = std::fs::read_to_string(cloud_sync_dir().join("cloud-sync.json")).ok()?;
    let config: CloudSyncConfig = serde_json::from_str(&text).ok()?;
    if config.url.trim().is_empty() || config.key.trim().is_empty() {
        return None;
    }
    Some(config)
}

fn save_cloud_sync_status(status: &serde_json::Value) {
    let _ = std::fs::write(
        cloud_sync_dir().join("cloud-sync-status.json"),
        status.to_string(),
    );
}

pub fn load_cloud_sync_status() -> serde_json::Value {
    std::fs::read_to_string(cloud_sync_dir().join("cloud-sync-status.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

/// Push a full snapshot of the local company to the cloud mirror.
/// The shop PC stays the master; the cloud copy is for viewing.
pub async fn run_cloud_sync(db: &Db, company_id: Uuid) -> Result<serde_json::Value, String> {
    let config = load_cloud_sync_config().ok_or("لم تُضبط المزامنة بعد، أدخل رابط الخادم ومفتاح المزامنة من الإعدادات")?;
    let attempt = Utc::now().to_rfc3339();
    let result = async {
        let base = config.url.trim().trim_end_matches('/');
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(|e| e.to_string())?;
        // Purchases entered on the mirror (from home) post here first,
        // so this same snapshot already carries them back.
        if let Ok(response) = client
            .get(format!("{base}/sync/pending-purchases"))
            .header("x-sync-key", &config.key)
            .send()
            .await
        {
            if response.status().is_success() {
                if let Ok(rows) = response
                    .json::<Vec<serde_json::Value>>()
                    .await
                {
                    for row in rows {
                        let Some(id) = row.get("id").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        if row.get("company_id").and_then(|v| v.as_str())
                            != Some(company_id.to_string().as_str())
                        {
                            continue;
                        }
                        let outcome = serde_json::from_value::<
                            dokkan_db::posting::PostInvoice,
                        >(
                            row.get("payload").cloned().unwrap_or_default()
                        )
                        .map_err(|e| e.to_string());
                        let outcome = match outcome {
                            Ok(mut invoice) => {
                                invoice.company_id = company_id;
                                db.post_invoice(&invoice)
                                    .await
                                    .map(|_| ())
                                    .map_err(|e| e.to_string())
                            }
                            Err(e) => Err(e),
                        };
                        let _ = client
                            .post(format!("{base}/sync/pending-purchases/{id}/ack"))
                            .header("x-sync-key", &config.key)
                            .json(&serde_json::json!({
                                "ok": outcome.is_ok(),
                                "error": outcome.err(),
                            }))
                            .send()
                            .await;
                    }
                }
            }
        }
        let snapshot = db
            .export_mirror(company_id)
            .await
            .map_err(|e| e.to_string())?;
        let url = format!("{base}/sync/mirror");
        let response = client
            .post(&url)
            .header("x-sync-key", &config.key)
            .json(&snapshot)
            .send()
            .await
            .map_err(|e| format!("لا أستطيع الوصول إلى الخادم عبر الإنترنت: {e}"))?;
        let status = response.status();
        let body: serde_json::Value = response.json().await.unwrap_or_default();
        if !status.is_success() {
            return Err(body
                .get("error")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("ردّ الخادم عبر الإنترنت بـ {status}")));
        }
        Ok::<serde_json::Value, String>(body)
    }
    .await;
    match &result {
        Ok(body) => save_cloud_sync_status(&serde_json::json!({
            "last_attempt": attempt,
            "last_success": Utc::now().to_rfc3339(),
            "rows": body.get("rows"),
            "error": null,
        })),
        Err(error) => {
            let previous = load_cloud_sync_status();
            save_cloud_sync_status(&serde_json::json!({
                "last_attempt": attempt,
                "last_success": previous.get("last_success"),
                "rows": previous.get("rows"),
                "error": error,
            }));
        }
    }
    result
}

fn check_sync_key(headers: &HeaderMap) -> Result<(), ApiError> {
    let expected = std::env::var("DOKKAN_SYNC_KEY").unwrap_or_default();
    let provided = headers
        .get("x-sync-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if expected.len() < 16 || provided != expected {
        return Err(ApiError::forbidden(
            "مفتاح المزامنة خاطئ أو غير مضبوط على الخادم",
        ));
    }
    Ok(())
}

/// A purchase entered on the cloud mirror (from home) is queued here;
/// the shop PC pulls it on its next sync and posts it locally, so
/// stock and money still change only on the master copy.
async fn add_pending_purchase(
    State(state): State<AppState>,
    user: AuthUser,
    Json(mut body): Json<dokkan_db::posting::PostInvoice>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("purchase")?;
    if body.invoice_type != dokkan_db::posting::InvoiceKind::Purchase {
        return Err(ApiError::bad_request(
            "من النسخة المنشورة عبر الإنترنت يمكن إدخال فواتير الشراء فقط",
        ));
    }
    body.company_id = user.company_id;
    body.created_by = Some(user.user_id);
    body.allow_below_cost = false;
    body.allow_price_override = user.permissions.contains("price_override");
    body.allow_negative_stock = false;
    body.table_tax_percent = rust_decimal::Decimal::ZERO;
    for line in &mut body.lines {
        line.tax_rate_percent = Some(rust_decimal::Decimal::ZERO);
        line.price_includes_tax = Some(false);
    }
    if body.client_uuid.is_none() {
        body.client_uuid = Some(Uuid::now_v7());
    }
    let payload = serde_json::to_value(&body)
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let id = state
        .db
        .add_pending_purchase(user.company_id, user.user_id, &payload)
        .await?;
    Ok(Json(serde_json::json!({ "ok": true, "id": id, "pending": true })))
}

async fn list_pending_purchases(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Vec<dokkan_db::pending::PendingPurchase>> {
    check_sync_key(&headers)?;
    Ok(Json(state.db.list_pending_purchases().await?))
}

#[derive(Deserialize)]
struct AckPending {
    ok: bool,
    error: Option<String>,
}

async fn ack_pending_purchase(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<AckPending>,
) -> ApiResult<serde_json::Value> {
    check_sync_key(&headers)?;
    state
        .db
        .ack_pending_purchase(id, body.ok, body.error.as_deref())
        .await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}


/// Latest off-device backup, for disaster recovery on a fresh PC.
/// Same sync key as the mirror/backup upload.
async fn latest_cloud_backup(headers: HeaderMap) -> Result<Response, ApiError> {
    check_sync_key(&headers)?;
    let dir = cloud_sync_dir().join("cloud-backups");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().ends_with(".dump"))
                .collect()
        })
        .unwrap_or_default();
    files.sort_by_key(|e| e.file_name());
    let Some(latest) = files.last() else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "لا توجد نسخة احتياطية على الخادم بعد",
        ));
    };
    let name = latest.file_name().to_string_lossy().into_owned();
    let file = tokio::fs::File::open(latest.path())
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(file));
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "application/octet-stream".to_string()),
            ("x-filename".parse().unwrap(), name),
        ],
        body,
    )
        .into_response())
}

#[derive(Deserialize)]
struct RestoreFromCloud {
    url: String,
    key: String,
}

/// Disaster recovery: download the newest cloud backup and restore
/// it here. Allowed without login only on a fresh install with no
/// company yet (formatted disk); afterwards owner-only.
async fn restore_from_cloud(
    State(state): State<AppState>,
    mut parts: Parts,
    Json(body): Json<RestoreFromCloud>,
) -> ApiResult<serde_json::Value> {
    if state.db.first_company_id().await?.is_some() {
        let user = AuthUser::from_request_parts(&mut parts, &state).await?;
        user.require_permission("users")?;
    }
    let base = body.url.trim().trim_end_matches('/');
    if !base.starts_with("https://") {
        return Err(ApiError::bad_request("رابط الخادم يجب أن يبدأ بـ https"));
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .build()
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let response = client
        .get(format!("{base}/sync/backup/latest"))
        .header("x-sync-key", &body.key)
        .send()
        .await
        .map_err(|e| ApiError::bad_request(format!("لا أستطيع الوصول إلى الخادم: {e}")))?;
    if !response.status().is_success() {
        return Err(ApiError::bad_request(
            "رفض الخادم الطلب، تأكد من الرابط ومفتاح المزامنة",
        ));
    }
    let name = response
        .headers()
        .get("x-filename")
        .and_then(|v| v.to_str().ok())
        .and_then(|n| std::path::Path::new(n).file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".dump"))
        .unwrap_or_else(|| "cloud-restore.dump".into());
    let bytes = response
        .bytes()
        .await
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if bytes.is_empty() {
        return Err(ApiError::bad_request("النسخة الاحتياطية فارغة"));
    }
    let dir = backup_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let path = dir.join(&name);
    std::fs::write(&path, &bytes)
        .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    run_pg_tool(
        "pg_restore",
        vec![
            "--clean".into(),
            "--if-exists".into(),
            "--no-owner".into(),
            "--dbname".into(),
            state.database_url.clone(),
            path.to_string_lossy().into_owned(),
        ],
    )
    .await?;
    state.db.migrate().await?;
    Ok(Json(serde_json::json!({ "restored": name })))
}


async fn receive_mirror(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(snapshot): Json<dokkan_db::mirror::MirrorSnapshot>,
) -> ApiResult<serde_json::Value> {
    let expected = std::env::var("DOKKAN_SYNC_KEY").unwrap_or_default();
    let provided = headers
        .get("x-sync-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if expected.len() < 16 || provided != expected {
        return Err(ApiError::forbidden(
            "مفتاح المزامنة خاطئ أو غير مضبوط على الخادم",
        ));
    }
    let rows = state.db.import_mirror(&snapshot).await?;
    Ok(Json(serde_json::json!({ "ok": true, "rows": rows })))
}

/// Off-device backup: the shop PC uploads its daily dump here so a
/// dead disk or stolen PC does not take the only copy. Same sync
/// key as the mirror; files land in $DOKKAN_HOME/cloud-backups and
/// the newest 14 are kept.
async fn receive_backup(
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> ApiResult<serde_json::Value> {
    let expected = std::env::var("DOKKAN_SYNC_KEY").unwrap_or_default();
    let provided = headers
        .get("x-sync-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if expected.len() < 16 || provided != expected {
        return Err(ApiError::forbidden(
            "مفتاح المزامنة خاطئ أو غير مضبوط على الخادم",
        ));
    }
    let filename = headers
        .get("x-filename")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let safe = filename.ends_with(".dump")
        && filename.len() < 100
        && filename
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !safe || body.is_empty() {
        return Err(ApiError::bad_request("ملف النسخة الاحتياطية غير صالح"));
    }
    let dir = cloud_sync_dir().join("cloud-backups");
    std::fs::create_dir_all(&dir).map_err(|e| {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("مجلد النسخ: {e}"))
    })?;
    std::fs::write(dir.join(&filename), &body).map_err(|e| {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("حفظ النسخة: {e}"))
    })?;
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().ends_with(".dump"))
                .collect()
        })
        .unwrap_or_default();
    files.sort_by_key(|e| e.file_name());
    while files.len() > 14 {
        let old = files.remove(0);
        let _ = std::fs::remove_file(old.path());
    }
    Ok(Json(serde_json::json!({ "ok": true, "bytes": body.len() })))
}

async fn cloud_sync_status(
    State(_state): State<AppState>,
    user: AuthUser,
) -> ApiResult<serde_json::Value> {
    user.require_permission("users")?;
    let config = load_cloud_sync_config();
    Ok(Json(serde_json::json!({
        "configured": config.is_some(),
        "url": config.as_ref().map(|c| c.url.clone()),
        "interval_minutes": config.as_ref().map(|c| c.interval_minutes),
        "status": load_cloud_sync_status(),
    })))
}

#[derive(Deserialize)]
struct CloudSyncConfigBody {
    url: String,
    key: String,
    interval_minutes: Option<u64>,
}

async fn save_cloud_sync_config(
    State(_state): State<AppState>,
    user: AuthUser,
    Json(body): Json<CloudSyncConfigBody>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("users")?;
    let url = body.url.trim().trim_end_matches('/').to_string();
    if !url.starts_with("https://")
        && !url.starts_with("http://127.0.0.1")
        && !url.starts_with("http://localhost")
    {
        return Err(ApiError::bad_request(
            "يجب أن يبدأ رابط الخادم عبر الإنترنت بـ https حتى لا تنتقل البيانات ومفتاح المزامنة مكشوفة",
        ));
    }
    if body.key.trim().len() < 16 {
        return Err(ApiError::bad_request(
            "يجب أن يكون مفتاح المزامنة 16 حرفًا على الأقل",
        ));
    }
    let config = CloudSyncConfig {
        url,
        key: body.key.trim().to_string(),
        interval_minutes: body.interval_minutes.unwrap_or(5).clamp(1, 1440),
    };
    let path = cloud_sync_dir().join("cloud-sync.json");
    std::fs::write(&path, serde_json::to_string(&config).unwrap_or_default()).map_err(|e| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("save sync config: {e}"),
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn cloud_sync_now(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<serde_json::Value> {
    user.require_permission("users")?;
    run_cloud_sync(&state.db, user.company_id)
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}


// ---- Self-update from the online host -------------------------------------
// The cloud mirror also hosts update files under $DOKKAN_HOME/updates/
// (manifest.json + installer). The shop PC checks the manifest, and on
// apply downloads the installer, verifies its SHA-256, and launches it
// silently; the NSIS hook closes the running app first. Data in AppData
// is untouched by the installer.

/// Update host is pinned at build time. It must never come from
/// cloud-sync.json or the environment: that config is writable through
/// the API, and whoever controls the update host controls code
/// execution on the shop PC.
const UPDATE_BASE: &str = "https://mvp-dokkan.spaincentral.cloudapp.azure.com";

/// Ed25519 public key that signs manifest.json in CI
/// (UPDATE_SIGNING_KEY secret). The SHA-256 inside the manifest only
/// proves the installer matches the manifest; this signature proves
/// the manifest itself came from us, even if the update host is
/// compromised.
const UPDATE_PUBLIC_KEY_HEX: &str =
    "ceadfb03d0bd67acd1de03c4944f016549de4eb27a6928d9641cd46103656e5a";

fn verify_manifest_signature(manifest_bytes: &[u8], signature_bytes: &[u8]) -> bool {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    let Ok(key_bytes) = hex::decode(UPDATE_PUBLIC_KEY_HEX) else {
        return false;
    };
    let Ok(key_array) = <[u8; 32]>::try_from(key_bytes.as_slice()) else {
        return false;
    };
    let Ok(verifying_key) = VerifyingKey::from_bytes(&key_array) else {
        return false;
    };
    let Ok(sig_array) = <[u8; 64]>::try_from(signature_bytes) else {
        return false;
    };
    verifying_key
        .verify(manifest_bytes, &Signature::from_bytes(&sig_array))
        .is_ok()
}

#[derive(Deserialize, serde::Serialize, Clone)]
struct UpdateManifest {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    installer_url: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
}

fn update_base() -> &'static str {
    UPDATE_BASE
}

/// Compare build stamps like 2026-12-25.1 vs 2026-12-24.13 numerically.
fn version_newer(candidate: &str, current: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.split(['-', '.'])
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let (a, b) = (parts(candidate), parts(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

async fn fetch_update_manifest() -> Result<UpdateManifest, ApiError> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| ApiError::bad_request(format!("عميل التحديث: {e}")))?;
    let fetch = |path: &'static str| {
        let client = client.clone();
        async move {
            let response = client
                .get(format!("{UPDATE_BASE}{path}"))
                .send()
                .await
                .map_err(|_| {
                    ApiError::bad_request(
                        "لا أستطيع الوصول إلى خادم التحديثات، تأكد من الإنترنت وحاول مرة أخرى",
                    )
                })?;
            if !response.status().is_success() {
                return Err(ApiError::bad_request(
                    "لا توجد تحديثات منشورة على الخادم بعد",
                ));
            }
            response.bytes().await.map_err(|_| {
                ApiError::bad_request("انقطع الاتصال بخادم التحديثات في المنتصف")
            })
        }
    };
    let manifest_bytes = fetch("/updates/manifest.json").await?;
    let signature_bytes = fetch("/updates/manifest.sig").await.map_err(|_| {
        ApiError::bad_request("التحديث المنشور دون توقيع، ولن نثبّته")
    })?;
    if !verify_manifest_signature(&manifest_bytes, &signature_bytes) {
        return Err(ApiError::bad_request(
            "توقيع التحديث غير صحيح، أوقفنا التحديث حفاظًا على الجهاز",
        ));
    }
    serde_json::from_slice::<UpdateManifest>(&manifest_bytes)
        .map_err(|_| ApiError::bad_request("ملف التحديث على الخادم غير مقروء"))
}

#[derive(Deserialize)]
struct UpdateCheckBody {
    current_version: String,
}

async fn check_update(
    State(_state): State<AppState>,
    user: AuthUser,
    Json(body): Json<UpdateCheckBody>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("users")?;
    let manifest = fetch_update_manifest().await?;
    let available = version_newer(&manifest.version, &body.current_version);
    Ok(Json(serde_json::json!({
        "current_version": body.current_version,
        "latest_version": manifest.version,
        "update_available": available,
        "notes": manifest.notes,
        "published_at": manifest.published_at,
        "installer_ready": manifest.installer_url.is_some() && manifest.sha256.is_some(),
    })))
}

async fn apply_update(
    State(_state): State<AppState>,
    user: AuthUser,
    Json(body): Json<UpdateCheckBody>,
) -> ApiResult<serde_json::Value> {
    user.require_permission("users")?;
    let manifest = fetch_update_manifest().await?;
    if !version_newer(&manifest.version, &body.current_version) {
        return Err(ApiError::bad_request("أنت على أحدث نسخة بالفعل"));
    }
    let installer_url = manifest
        .installer_url
        .clone()
        .ok_or_else(|| ApiError::bad_request("التحديث معروف لكن لم يُرفع ملف التثبيت إلى الخادم بعد"))?;
    let expected_sha = manifest
        .sha256
        .clone()
        .ok_or_else(|| ApiError::bad_request("التحديث دون بصمة تحقق، ولن نثبّته"))?;
    // Installer must come from the same https host as the manifest.
    let base = update_base();
    let host_of = |u: &str| {
        u.strip_prefix("https://")
            .map(|rest| rest.split('/').next().unwrap_or("").to_string())
    };
    if host_of(&installer_url).is_none() || host_of(&installer_url) != host_of(base) {
        return Err(ApiError::bad_request(
            "رابط ملف التثبيت ليس من خادم التحديثات نفسه، فأوقفنا التحديث",
        ));
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| ApiError::bad_request(format!("عميل التحديث: {e}")))?;
    let bytes = client
        .get(&installer_url)
        .send()
        .await
        .map_err(|_| ApiError::bad_request("فشل تنزيل التحديث، تأكد من الإنترنت وحاول مرة أخرى"))?
        .error_for_status()
        .map_err(|_| ApiError::bad_request("ملف التثبيت غير موجود على الخادم"))?
        .bytes()
        .await
        .map_err(|_| ApiError::bad_request("انقطع تنزيل التحديث في المنتصف"))?;
    use sha2::Digest;
    let actual_sha = hex::encode(sha2::Sha256::digest(&bytes));
    if !actual_sha.eq_ignore_ascii_case(expected_sha.trim()) {
        return Err(ApiError::bad_request(
            "بصمة ملف التثبيت غير مطابقة، وقد يكون الملف تالفًا — لم نثبّت شيئًا",
        ));
    }
    let dir = cloud_sync_dir().join("updates-download");
    std::fs::create_dir_all(&dir)
        .map_err(|e| ApiError::bad_request(format!("مجلد التحديث: {e}")))?;
    let path = dir.join(format!("Cashier_{}_setup.exe", manifest.version));
    std::fs::write(&path, &bytes)
        .map_err(|e| ApiError::bad_request(format!("حفظ المثبّت: {e}")))?;
    #[cfg(windows)]
    {
        std::process::Command::new(&path)
            .arg("/S")
            .spawn()
            .map_err(|e| ApiError::bad_request(format!("تشغيل المثبّت فشل: {e}")))?;
        Ok(Json(serde_json::json!({
            "ok": true,
            "version": manifest.version,
            "message": "يُثبَّت التحديث الآن، وسيُغلق البرنامج ويُفتح بالنسخة الجديدة",
        })))
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(ApiError::bad_request(
            "التثبيت التلقائي يعمل على نسخة ويندوز فقط، وقد نُزّل الملف وتُحقّق منه",
        ))
    }
}

/// Public: the manifest the shop PC checks. Served from the updates dir
/// on the online host; 404 until the first update is published.
async fn serve_update_manifest() -> Result<Response, ApiError> {
    let path = cloud_sync_dir().join("updates").join("manifest.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "لا يوجد تحديث منشور"))?;
    Ok((
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        text,
    )
        .into_response())
}

/// Public: Ed25519 signature over manifest.json, verified by the shop
/// PC against the public key compiled into it.
async fn serve_update_signature() -> Result<Response, ApiError> {
    let path = cloud_sync_dir().join("updates").join("manifest.sig");
    let bytes = std::fs::read(&path)
        .map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "لا يوجد توقيع منشور"))?;
    Ok((
        [(axum::http::header::CONTENT_TYPE, "application/octet-stream")],
        bytes,
    )
        .into_response())
}

async fn serve_update_file(Path(name): Path<String>) -> Result<Response, ApiError> {
    let safe = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && !name.contains("..");
    if !safe {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "غير موجود"));
    }
    let path = cloud_sync_dir().join("updates").join(&name);
    // Stream from disk: the installer/APK must not be loaded whole
    // into the cloud VM's 1 GiB of RAM.
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "غير موجود"))?;
    let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let content_type = if name.ends_with(".json") {
        "application/json"
    } else {
        "application/octet-stream"
    };
    let body = axum::body::Body::from_stream(tokio_util::io::ReaderStream::new(file));
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, content_type.to_string()),
            (
                axum::http::header::CONTENT_DISPOSITION,
                "attachment".to_string(),
            ),
            (axum::http::header::CONTENT_LENGTH, len.to_string()),
        ],
        body,
    )
        .into_response())
}


/// Cloud mirror mode: viewing only. Sales and edits happen on the shop
/// PC and arrive by sync, so the two copies can never diverge.
/// Event-driven sync: any successful write marks the data dirty and
/// the sync loop pushes within seconds (debounced), instead of only
/// every interval. The interval stays as a fallback and for pulling
/// pending purchases entered on the mirror.
static DATA_DIRTY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static LAST_CHANGE: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

pub fn data_dirty_for_sync() -> bool {
    if !DATA_DIRTY.load(std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    // Debounce: wait for a quiet moment so a burst of sales syncs once.
    LAST_CHANGE
        .lock()
        .ok()
        .and_then(|t| *t)
        .map(|t| t.elapsed().as_secs() >= 8)
        .unwrap_or(true)
}

pub fn clear_data_dirty() {
    DATA_DIRTY.store(false, std::sync::atomic::Ordering::SeqCst);
}

pub fn mark_data_dirty() {
    DATA_DIRTY.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut t) = LAST_CHANGE.lock() {
        *t = Some(std::time::Instant::now());
    }
}

async fn mark_dirty_on_write(
    request: Request<axum::body::Body>,
    next: Next,
) -> Result<Response, ApiError> {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let response = next.run(request).await;
    let is_write = method != Method::GET;
    let excluded = path.starts_with("/auth/")
        || path.starts_with("/sync/")
        || path.starts_with("/backup")
        || path == "/pending-purchases" || path == "/sync/backup/latest";
    if is_write && !excluded && response.status().is_success() {
        mark_data_dirty();
    }
    Ok(response)
}

/// Lightweight check: are purchases waiting on the mirror?
pub async fn cloud_has_pending_purchases() -> bool {
    let Some(config) = load_cloud_sync_config() else {
        return false;
    };
    let base = config.url.trim().trim_end_matches('/');
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
    else {
        return false;
    };
    let Ok(response) = client
        .get(format!("{base}/sync/pending-purchases"))
        .header("x-sync-key", &config.key)
        .send()
        .await
    else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    response
        .json::<Vec<serde_json::Value>>()
        .await
        .map(|rows| !rows.is_empty())
        .unwrap_or(false)
}


// ---------- subscription license enforcement ----------
// The owner admin dashboard signs a license (Ed25519). A provisioned
// company server gets CASHIER_ADMIN_URL/CASHIER_COMPANY_ID/
// CASHIER_COMPANY_KEY, fetches the license, verifies it against the
// pinned public key below, caches the last valid one, and computes:
// active/trial -> full work; 14 days after end_date -> grace, full
// work; after that (or suspended, or >30 days since the last valid
// license while offline) -> read-only: login, reads, reports and
// export keep working, every write is refused server-side. Without
// the env vars (MVP permanent, development) nothing changes.
// Rotating the admin signing key requires a new client build with the
// new pinned key; old licenses then stop verifying.
const LICENSE_PUBLIC_KEY_HEX: &str =
    "0372983d5cbc1f4907547a1226e2e8edf6bcc2e7bd4f5d9006b38101aeb0b651";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LicensePayload {
    company_id: i64,
    name: String,
    plan: String,
    status: String,
    end_date: Option<String>,
    #[serde(default)]
    grace_days: i64,
    #[serde(default)]
    offline_grace_days: i64,
    issued_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SignedLicense {
    payload: LicensePayload,
    payload_b64: String,
    signature_hex: String,
}

fn license_configured() -> bool {
    ["CASHIER_ADMIN_URL", "CASHIER_COMPANY_ID", "CASHIER_COMPANY_KEY"]
        .iter()
        .all(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()))
}

fn license_cache_path() -> std::path::PathBuf {
    cloud_sync_dir().join("license.json")
}

static LICENSE: std::sync::OnceLock<std::sync::RwLock<Option<SignedLicense>>> =
    std::sync::OnceLock::new();

fn license_slot() -> &'static std::sync::RwLock<Option<SignedLicense>> {
    LICENSE.get_or_init(|| {
        let cached = std::fs::read_to_string(license_cache_path())
            .ok()
            .and_then(|t| serde_json::from_str::<SignedLicense>(&t).ok())
            .filter(|l| verify_license(l));
        std::sync::RwLock::new(cached)
    })
}

fn verify_license(lic: &SignedLicense) -> bool {
    use base64::Engine;
    let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(&lic.payload_b64) else {
        return false;
    };
    // The signed bytes must be exactly the payload we act on.
    let Ok(payload) = serde_json::from_slice::<LicensePayload>(&raw) else {
        return false;
    };
    if payload.company_id != lic.payload.company_id
        || payload.plan != lic.payload.plan
        || payload.status != lic.payload.status
        || payload.end_date != lic.payload.end_date
        || payload.issued_at != lic.payload.issued_at
    {
        return false;
    }
    let Ok(sig) = hex::decode(&lic.signature_hex) else {
        return false;
    };
    verify_ed25519(LICENSE_PUBLIC_KEY_HEX, &raw, &sig)
}

fn verify_ed25519(public_key_hex: &str, msg: &[u8], sig: &[u8]) -> bool {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    let Ok(key_bytes) = hex::decode(public_key_hex) else { return false };
    let Ok(key_array) = <[u8; 32]>::try_from(key_bytes.as_slice()) else { return false };
    let Ok(key) = VerifyingKey::from_bytes(&key_array) else { return false };
    let Ok(sig_array) = <[u8; 64]>::try_from(sig) else { return false };
    key.verify(msg, &Signature::from_bytes(&sig_array)).is_ok()
}

/// Effective status today: active | trial | grace | read_only.
/// Pure so tests can pin every boundary.
fn effective_license_status(
    payload: &LicensePayload,
    today: NaiveDate,
    now_ts: i64,
) -> &'static str {
    if payload.status == "suspended" {
        return "read_only";
    }
    if payload.plan == "permanent" {
        return "active";
    }
    let offline_days = if payload.offline_grace_days > 0 { payload.offline_grace_days } else { 30 };
    if now_ts - payload.issued_at > offline_days * 86400 {
        return "read_only";
    }
    let Some(end) = payload
        .end_date
        .as_deref()
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
    else {
        return "read_only";
    };
    if today <= end {
        return if payload.plan == "trial" { "trial" } else { "active" };
    }
    let grace = if payload.grace_days > 0 { payload.grace_days } else { 14 };
    if today <= end + chrono::Duration::days(grace) {
        return "grace";
    }
    "read_only"
}

fn license_read_only() -> bool {
    if !license_configured() {
        return false;
    }
    let guard = license_slot().read().unwrap();
    match guard.as_ref() {
        // Configured but no valid license ever fetched: the offline
        // allowance cannot start, so writes wait for a license.
        None => true,
        Some(lic) => {
            effective_license_status(&lic.payload, Utc::now().date_naive(), Utc::now().timestamp())
                == "read_only"
        }
    }
}

async fn refresh_license() -> Result<(), String> {
    if !license_configured() {
        return Ok(());
    }
    let admin = std::env::var("CASHIER_ADMIN_URL").unwrap().trim_end_matches('/').to_string();
    let cid = std::env::var("CASHIER_COMPANY_ID").unwrap();
    let key = std::env::var("CASHIER_COMPANY_KEY").unwrap();
    let resp = reqwest::Client::new()
        .post(format!("{admin}/api/companies/{cid}/license"))
        .header("X-Company-Key", key)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("license fetch {}", resp.status()));
    }
    let lic: SignedLicense = resp.json().await.map_err(|e| e.to_string())?;
    if !verify_license(&lic) {
        return Err("license signature invalid".into());
    }
    if let Ok(text) = serde_json::to_string(&lic) {
        let _ = std::fs::write(license_cache_path(), text);
    }
    *license_slot().write().unwrap() = Some(lic);
    Ok(())
}

fn spawn_license_refresher() {
    if !license_configured() {
        return;
    }
    tokio::spawn(async move {
        loop {
            if let Err(e) = refresh_license().await {
                tracing::warn!("license refresh failed: {e}");
            }
            tokio::time::sleep(std::time::Duration::from_secs(6 * 3600)).await;
        }
    });
}

async fn license_status() -> Json<serde_json::Value> {
    if !license_configured() {
        return Json(serde_json::json!({"configured": false, "status": "active"}));
    }
    let guard = license_slot().read().unwrap();
    match guard.as_ref() {
        None => Json(serde_json::json!({"configured": true, "status": "read_only"})),
        Some(lic) => {
            let status = effective_license_status(
                &lic.payload,
                Utc::now().date_naive(),
                Utc::now().timestamp(),
            );
            let grace_end = lic.payload.end_date.as_deref().and_then(|d| {
                NaiveDate::parse_from_str(d, "%Y-%m-%d").ok().map(|end| {
                    (end + chrono::Duration::days(if lic.payload.grace_days > 0 {
                        lic.payload.grace_days
                    } else {
                        14
                    }))
                    .to_string()
                })
            });
            Json(serde_json::json!({
                "configured": true, "status": status, "plan": lic.payload.plan,
                "end_date": lic.payload.end_date, "grace_end": grace_end,
                "company_name": lic.payload.name,
            }))
        }
    }
}

async fn license_refresh(_user: AuthUser) -> ApiResult<serde_json::Value> {
    refresh_license()
        .await
        .map_err(|_| ApiError::bad_request("تعذّر تحديث حالة الاشتراك، تحقق من الاتصال"))?;
    Ok(license_status().await)
}

async fn license_readonly(
    request: Request<axum::body::Body>,
    next: Next,
) -> Result<Response, ApiError> {
    let path = request.uri().path().to_string();
    let allowed = request.method() == Method::GET
        || path == "/auth/register-company"
        || path == "/auth/login"
        || path == "/auth/pin-login"
        || path == "/auth/refresh"
        || path == "/auth/logout"
        || path == "/license/refresh";
    if license_read_only() && !allowed {
        return Err(ApiError::forbidden(
            "انتهى الاشتراك، النظام في وضع القراءة والتقارير فقط حتى التجديد",
        ));
    }
    Ok(next.run(request).await)
}

async fn mirror_readonly(
    request: Request<axum::body::Body>,
    next: Next,
) -> Result<Response, ApiError> {
    let readonly = std::env::var("DOKKAN_MIRROR_READONLY").is_ok_and(|v| v == "1");
    let path = request.uri().path().to_string();
    let allowed =
        request.method() == Method::GET || path.starts_with("/auth/") || path == "/sync/mirror" || path == "/sync/backup" || path == "/pending-purchases" || path.starts_with("/sync/pending-purchases") || path == "/license/refresh";
    if readonly && !allowed {
        return Err(ApiError::forbidden(
            "النسخة المنشورة عبر الإنترنت للمتابعة فقط، والبيع والتعديل من جهاز المحل ويصلان إلى هنا بالمزامنة",
        ));
    }
    Ok(next.run(request).await)
}

pub fn router(state: AppState) -> Router {
    spawn_license_refresher();
    let router = Router::new()
        .route("/health", get(health))
        .route("/license/status", get(license_status))
        .route("/license/refresh", post(license_refresh))
        .route("/openapi.json", get(openapi))
        .route("/auth/register-company", post(register_company))
        .route("/auth/login", post(login))
        .route("/auth/pin-login", post(pin_login))
        .route("/me/pin", post(set_my_pin).delete(remove_my_pin))
        .route("/me/password", post(change_my_password))
        .route("/auth/refresh", post(refresh))
        .route("/auth/logout", post(logout))
        .route("/me", get(me))
        .route("/company", patch(rename_company))
        .route("/branches", get(list_branches).post(create_branch))
        .route("/warehouses", get(list_warehouses).post(create_warehouse))
        .route("/parties", get(list_parties).post(create_party))
        .route("/parties/{party_id}", get(get_party).patch(update_party))
        .route("/parties/{party_id}/statement", get(party_statement))
        .route("/parties/{party_id}/balance", get(party_balance))
        .route("/items", get(list_items).post(create_item))
        .route("/items/details", get(list_item_details))
        .route("/items/{item_id}", get(get_item).patch(update_item))
        .route("/items/{item_id}/prices", post(set_item_price))
        .route("/items/{item_id}/customer-prices", post(set_customer_price))
        .route("/invoices", get(list_invoices).post(post_invoice))
        .route("/pending-purchases", post(add_pending_purchase))
        .route("/sync/pending-purchases", get(list_pending_purchases))
        .route("/sync/pending-purchases/{id}/ack", post(ack_pending_purchase))
        .route("/invoices/{invoice_id}", get(get_invoice))
        .route("/payments", get(list_payments).post(post_payment))
        .route("/stock/positions", get(stock_positions))
        .route("/stock/shortages", get(stock_shortages))
        .route("/backup", get(list_backups).post(create_backup))
        .route("/backup/restore", post(restore_backup))
        .route("/backup/restore-from-cloud", post(restore_from_cloud))
        .route("/sync/backup/latest", get(latest_cloud_backup))
        .route("/aging", get(aging))
        .route("/trial-balance", get(trial_balance))
        .route("/cash-balance", get(cash_balance))
        .route("/period-lock", post(lock_period))
        .route("/reports/profit-loss", get(profit_loss))
        .route("/reports/item-profit", get(item_profit))
        .route("/items/bulk-price", post(bulk_adjust_prices))
        .route("/reports/analysis", get(invoice_analysis))
        .route("/reports/vat", get(vat_report))
        .route("/reports/item-movement", get(item_movement))
        .route("/reports/best-sellers", get(best_sellers))
        .route("/reports/sales-by-hour", get(sales_by_hour))
        .route("/reports/sales-comparison", get(sales_comparison))
        .route("/reports/stock-value", get(stock_value))
        .route("/import/items", post(import_items))
        .route("/import/parties", post(import_parties))
        .route("/import/opening-stock", post(import_opening_stock))
        .route("/import/opening-balances", post(import_opening_balances))
        .route("/expenses", get(list_expenses).post(create_expense))
        .route("/cheques", get(list_cheques).post(create_cheque))
        .route("/cheques/{cheque_id}/transition", post(transition_cheque))
        .route("/shifts", get(list_shifts))
        .route("/shifts/current", get(current_shift))
        .route("/shifts/open", post(open_shift))
        .route("/shifts/{shift_id}/close", post(close_shift))
        .route("/users", get(list_users).post(create_user))
        .route("/users/{user_id}", patch(update_user))
        .route("/users/{user_id}/reset-password", post(reset_user_password))
        .route("/reps", get(list_reps))
        .route("/audit-log", get(list_audit_log))
        .route(
            "/installments",
            get(list_installment_plans).post(create_installment_plan),
        )
        .route("/installments/{installment_id}/pay", post(pay_installment))
        .route("/invoices/{invoice_id}/void", post(void_invoice))
        .route(
            "/drawer-movements",
            get(list_drawer_movements).post(create_drawer_movement),
        )
        .route("/stock/adjustments", post(adjust_stock))
        .route("/stock/transfers", post(transfer_stock))
        .route("/sync/push", post(sync_push))
        .route(
            "/sync/mirror",
            post(receive_mirror).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route(
            "/sync/backup",
            post(receive_backup).layer(DefaultBodyLimit::max(256 * 1024 * 1024)),
        )
        .route("/sync/cloud-status", get(cloud_sync_status))
        .route("/sync/cloud-config", post(save_cloud_sync_config))
        .route("/sync/cloud-now", post(cloud_sync_now))
        .route("/sync/snapshot", get(sync_snapshot))
        .route("/updates/manifest.json", get(serve_update_manifest))
        .route("/updates/manifest.sig", get(serve_update_signature))
        .route("/updates/files/{name}", get(serve_update_file))
        .route("/updates/check", post(check_update))
        .route("/updates/apply", post(apply_update))
        // Permissive CORS is for local development; tighten to the real
        // frontend origin before any public deployment.
        .layer(middleware::from_fn(mark_dirty_on_write))
        .layer(middleware::from_fn(mirror_readonly))
        .layer(middleware::from_fn(license_readonly))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state);
    // Phone/browser access: when the web UI bundle is present, the same
    // server serves it, so any browser on the shop network (or the
    // owner's Tailscale) opens the program at http://<pc-address>:18080
    // and logs in with the same accounts and permissions.
    match std::env::var("DOKKAN_WEB_DIR") {
        Ok(dir) if std::path::Path::new(&dir).join("index.html").exists() => {
            let index = std::path::Path::new(&dir).join("index.html");
            router.fallback_service(
                tower_http::services::ServeDir::new(&dir)
                    .fallback(tower_http::services::ServeFile::new(index)),
            )
        }
        _ => router,
    }
}

#[cfg(test)]
mod update_tests {
    use super::{verify_manifest_signature, version_newer};

    #[test]
    fn verifies_ci_manifest_signature() {
        // Signed with the UPDATE_SIGNING_KEY private key via
        // `openssl pkeyutl -sign -rawin` over exactly these bytes.
        let manifest = br#"{"version":"2026-12-25.10"}"#;
        let sig = hex::decode(
            "c54f5b96922ad5066aa8bb21b54dbb5e9f6d2382d1aa6cc16608ec114c403baf\
             13f6f8c7ab5e5a970a437155027832c6f2c3d499d3dd8795590c6774e1a7b90b",
        )
        .unwrap();
        assert!(verify_manifest_signature(manifest, &sig));
        // Any tampering, or a missing/short signature, is refused.
        assert!(!verify_manifest_signature(
            br#"{"version":"2026-12-25.11"}"#,
            &sig
        ));
        assert!(!verify_manifest_signature(manifest, &[]));
    }

    #[test]
    fn compares_build_stamps_numerically() {
        assert!(version_newer("2026-12-25.1", "2026-12-24.13"));
        assert!(version_newer("2026-12-24.14", "2026-12-24.13"));
        assert!(!version_newer("2026-12-24.13", "2026-12-24.13"));
        assert!(!version_newer("2026-12-24.9", "2026-12-24.13"));
    }
}

#[cfg(test)]
mod license_tests {
    use super::{effective_license_status, verify_license, LicensePayload, SignedLicense};
    use chrono::NaiveDate;

    fn payload(plan: &str, status: &str, end: Option<&str>, issued_at: i64) -> LicensePayload {
        LicensePayload {
            company_id: 7, name: "Test".into(), plan: plan.into(), status: status.into(),
            end_date: end.map(str::to_string), grace_days: 14, offline_grace_days: 30, issued_at,
        }
    }
    fn day(s: &str) -> NaiveDate { NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap() }
    const NOW: i64 = 1_800_000_000;

    #[test]
    fn active_grace_then_read_only() {
        let p = payload("annual", "active", Some("2027-01-31"), NOW);
        assert_eq!(effective_license_status(&p, day("2027-01-31"), NOW), "active");
        assert_eq!(effective_license_status(&p, day("2027-02-01"), NOW), "grace");
        assert_eq!(effective_license_status(&p, day("2027-02-14"), NOW), "grace");
        assert_eq!(effective_license_status(&p, day("2027-02-15"), NOW), "read_only");
    }
    #[test]
    fn permanent_never_expires_and_suspended_is_read_only() {
        let p = payload("permanent", "active", None, NOW - 999 * 86400);
        assert_eq!(effective_license_status(&p, day("2030-01-01"), NOW), "active");
        let p = payload("annual", "suspended", Some("2028-01-01"), NOW);
        assert_eq!(effective_license_status(&p, day("2027-06-01"), NOW), "read_only");
    }
    #[test]
    fn offline_allowance_is_30_days() {
        let p = payload("annual", "active", Some("2028-01-01"), NOW - 31 * 86400);
        assert_eq!(effective_license_status(&p, day("2027-06-01"), NOW), "read_only");
        let p = payload("annual", "active", Some("2028-01-01"), NOW - 29 * 86400);
        assert_eq!(effective_license_status(&p, day("2027-06-01"), NOW), "active");
    }
    #[test]
    fn renewal_restores_active() {
        let old = payload("annual", "read_only", Some("2026-12-01"), NOW);
        assert_eq!(effective_license_status(&old, day("2027-01-02"), NOW), "read_only");
        let renewed = payload("annual", "active", Some("2028-01-02"), NOW);
        assert_eq!(effective_license_status(&renewed, day("2027-01-02"), NOW), "active");
    }
    #[test]
    fn forged_license_is_rejected() {
        use base64::Engine;
        let p = payload("annual", "active", Some("2028-01-01"), NOW);
        let raw = serde_json::to_vec(&p).unwrap();
        let lic = SignedLicense {
            payload: p,
            payload_b64: base64::engine::general_purpose::STANDARD.encode(raw),
            signature_hex: "00".repeat(64),
        };
        assert!(!verify_license(&lic));
    }
}
