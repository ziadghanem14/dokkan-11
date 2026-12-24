//! Document numbering series and period lock.
//!
//! Numbering is per (branch, device, document type) so two offline devices
//! can never issue the same number; sync later merges distinct series.
//! Period lock: once a period is closed, nothing may post into it — this
//! is what stops backdated entries from silently rewriting past profit.

use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentType {
    SalesInvoice,
    PurchaseInvoice,
    SalesReturn,
    PurchaseReturn,
    ReceiptVoucher,
    PaymentVoucher,
    StockAdjustment,
    StockTransfer,
}

impl DocumentType {
    pub fn prefix(&self) -> &'static str {
        match self {
            DocumentType::SalesInvoice => "INV",
            DocumentType::PurchaseInvoice => "PINV",
            DocumentType::SalesReturn => "SRET",
            DocumentType::PurchaseReturn => "PRET",
            DocumentType::ReceiptVoucher => "RCPT",
            DocumentType::PaymentVoucher => "PAY",
            DocumentType::StockAdjustment => "ADJ",
            DocumentType::StockTransfer => "TRF",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SeriesKey {
    pub branch_id: u64,
    pub device_id: u64,
    pub document_type: DocumentType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentNumber {
    pub key: SeriesKey,
    pub sequence: u64,
}

impl DocumentNumber {
    /// Human-facing form, e.g. `INV-1-2-000123` (type-branch-device-seq).
    pub fn display(&self) -> String {
        format!(
            "{}-{}-{}-{:06}",
            self.key.document_type.prefix(),
            self.key.branch_id,
            self.key.device_id,
            self.sequence
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct Numbering {
    last_issued: HashMap<SeriesKey, u64>,
}

impl Numbering {
    pub fn new() -> Self {
        Self::default()
    }

    /// Restore from persisted last-issued values (e.g. after restart or
    /// sync). Restoring a lower value than already issued in memory is
    /// ignored — numbers must never go backwards.
    pub fn restore(&mut self, key: SeriesKey, last_issued: u64) {
        let entry = self.last_issued.entry(key).or_insert(0);
        *entry = (*entry).max(last_issued);
    }

    pub fn peek_next(&self, key: SeriesKey) -> u64 {
        self.last_issued.get(&key).copied().unwrap_or(0) + 1
    }

    pub fn issue(&mut self, key: SeriesKey) -> DocumentNumber {
        let sequence = self.peek_next(key);
        self.last_issued.insert(key, sequence);
        DocumentNumber { key, sequence }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PeriodLock {
    /// Last day (inclusive) that is closed. `None` = nothing locked.
    pub locked_through_day: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeriodError {
    PostingIntoLockedPeriod { day: i64, locked_through_day: i64 },
    LockWouldMoveBackwards { current: i64, requested: i64 },
}

impl fmt::Display for PeriodError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PeriodError::PostingIntoLockedPeriod {
                day,
                locked_through_day,
            } => write!(
                f,
                "cannot post on day {day}: period locked through day {locked_through_day}"
            ),
            PeriodError::LockWouldMoveBackwards { current, requested } => write!(
                f,
                "period lock cannot move backwards from {current} to {requested}"
            ),
        }
    }
}

impl std::error::Error for PeriodError {}

impl PeriodLock {
    pub fn unlocked() -> Self {
        Self::default()
    }

    pub fn check_posting(&self, day: i64) -> Result<(), PeriodError> {
        if let Some(locked_through_day) = self.locked_through_day {
            if day <= locked_through_day {
                return Err(PeriodError::PostingIntoLockedPeriod {
                    day,
                    locked_through_day,
                });
            }
        }
        Ok(())
    }

    /// Close the period through `day`. Locking only ever moves forward;
    /// reopening a closed period is deliberately not offered here — that
    /// is an audited admin action for the application layer.
    pub fn lock_through(&mut self, day: i64) -> Result<(), PeriodError> {
        if let Some(current) = self.locked_through_day {
            if day < current {
                return Err(PeriodError::LockWouldMoveBackwards {
                    current,
                    requested: day,
                });
            }
        }
        self.locked_through_day = Some(day);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(branch: u64, device: u64) -> SeriesKey {
        SeriesKey {
            branch_id: branch,
            device_id: device,
            document_type: DocumentType::SalesInvoice,
        }
    }

    #[test]
    fn series_are_independent_per_branch_and_device() {
        let mut numbering = Numbering::new();
        assert_eq!(numbering.issue(key(1, 1)).sequence, 1);
        assert_eq!(numbering.issue(key(1, 1)).sequence, 2);
        // Same branch, other offline device: own series, no collision.
        assert_eq!(numbering.issue(key(1, 2)).sequence, 1);
        // Other branch: own series.
        assert_eq!(numbering.issue(key(2, 1)).sequence, 1);
        assert_eq!(numbering.peek_next(key(1, 1)), 3);
        assert_eq!(numbering.issue(key(1, 1)).display(), "INV-1-1-000003");
    }

    #[test]
    fn restore_never_moves_numbers_backwards() {
        let mut numbering = Numbering::new();
        numbering.restore(key(1, 1), 41);
        assert_eq!(numbering.issue(key(1, 1)).sequence, 42);
        numbering.restore(key(1, 1), 10); // stale sync data
        assert_eq!(numbering.peek_next(key(1, 1)), 43);
    }

    #[test]
    fn period_lock_blocks_backdated_posting() {
        let mut lock = PeriodLock::unlocked();
        assert!(lock.check_posting(100).is_ok());
        lock.lock_through(100).unwrap();
        assert!(lock.check_posting(100).is_err());
        assert!(lock.check_posting(99).is_err());
        assert!(lock.check_posting(101).is_ok());
        // Lock only moves forward.
        assert!(lock.lock_through(90).is_err());
        lock.lock_through(130).unwrap();
        assert!(lock.check_posting(130).is_err());
    }
}
