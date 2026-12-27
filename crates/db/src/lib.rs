//! Dokkan persistence layer. All business calculations come from
//! `dokkan-core`; this crate loads state, calls the core, and saves
//! results inside PostgreSQL transactions.

pub mod audit;
pub mod import;
pub mod master;
pub mod mirror;
pub mod models;
pub mod payments;
pub mod pending;
pub mod permissions;
pub mod phase7;
pub mod posting;
pub mod reports;
pub mod sync;
pub mod users;

use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("حدث خطأ داخلي، حاول مرة أخرى، وإن تكرر تواصل مع الدعم")]
    Sqlx(#[from] sqlx::Error),
    #[error("{0} غير موجود")]
    NotFound(&'static str),
    #[error("{0}")]
    Validation(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("هذه البيانات مسجلة من قبل")]
    Conflict(String),
    #[error("{0}")]
    Invoice(#[from] dokkan_core::invoice::InvoiceError),
    #[error("{0}")]
    Stock(#[from] dokkan_core::stock::StockError),
    #[error("{0}")]
    Accounting(#[from] dokkan_core::accounting::AccountingError),
    #[error("{0}")]
    Units(#[from] dokkan_core::units::UnitError),
    #[error("الفترة مقفلة حتى {locked_through}، ولا يجوز التسجيل بتاريخ {business_date}")]
    PeriodLocked {
        locked_through: chrono::NaiveDate,
        business_date: chrono::NaiveDate,
    },
    #[error("سيتجاوز هذا حد الائتمان: الحد {limit}، وسيصبح الرصيد {balance_after}")]
    CreditLimitExceeded {
        limit: rust_decimal::Decimal,
        balance_after: rust_decimal::Decimal,
    },
}

impl DbError {
    pub(crate) fn map_conflict(err: sqlx::Error) -> Self {
        if let sqlx::Error::Database(db) = &err {
            if db.code().as_deref() == Some("23505") {
                return DbError::Conflict(db.message().to_string());
            }
        }
        DbError::Sqlx(err)
    }
}

pub type DbResult<T> = Result<T, DbError>;

#[derive(Debug, Clone)]
pub struct Db {
    pool: PgPool,
}

impl Db {
    pub async fn connect(database_url: &str) -> DbResult<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .acquire_timeout(Duration::from_secs(10))
            .connect(database_url)
            .await?;
        Ok(Self { pool })
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn migrate(&self) -> DbResult<()> {
        sqlx::migrate!("../../migrations")
            .run(&self.pool)
            .await
            .map_err(|e| DbError::Validation(format!("migration failed: {e}")))?;
        Ok(())
    }
}

pub(crate) fn day_number(date: chrono::NaiveDate) -> i64 {
    date.signed_duration_since(chrono::NaiveDate::from_ymd_opt(1970, 1, 1).expect("epoch"))
        .num_days()
}
