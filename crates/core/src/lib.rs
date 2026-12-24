//! Dokkan core: pure business logic, no I/O (no DB, no network, no files).
//!
//! Rules enforced here (roadmap §2):
//! - Money is always `Decimal`, never `f32`/`f64`.
//! - Stock movements are append-only; balance and moving-average cost are
//!   derived by replaying movements in chronological order.
//! - Every journal entry is balanced by construction.

pub mod accounting;
pub mod cheques;
pub mod documents;
pub mod invoice;
pub mod lots;
pub mod money;
pub mod parties;
pub mod pricing;
pub mod stock;
pub mod units;
