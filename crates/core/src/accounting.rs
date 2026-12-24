//! Double-entry journal. An entry that does not balance cannot be built.
//!
//! The shop owner never sees these; they exist so trial balance, profit
//! and VAT reports come out right underneath the simple UI.
//!
//! Phase 1A covers sale and purchase invoices. Phase 1B adds returns,
//! receipts/payments, expenses, stock adjustments and transfers — each
//! needs accountant sign-off on the 10 written scenarios (roadmap §1).

use crate::invoice::InvoiceTotals;
use rust_decimal::Decimal;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Account {
    Cash,
    Receivables,
    Inventory,
    VatInput,
    Payables,
    VatOutput,
    SalesRevenue,
    Cogs,
    RoundingDifference,
}

impl Account {
    pub fn code(&self) -> &'static str {
        match self {
            Account::Cash => "101",
            Account::Receivables => "102",
            Account::Inventory => "103",
            Account::VatInput => "104",
            Account::Payables => "201",
            Account::VatOutput => "202",
            Account::SalesRevenue => "401",
            Account::Cogs => "501",
            Account::RoundingDifference => "502",
        }
    }

    pub fn name_ar(&self) -> &'static str {
        match self {
            Account::Cash => "الخزينة",
            Account::Receivables => "العملاء",
            Account::Inventory => "المخزون",
            Account::VatInput => "ضريبة مدخلات",
            Account::Payables => "الموردين",
            Account::VatOutput => "ضريبة مخرجات",
            Account::SalesRevenue => "إيرادات المبيعات",
            Account::Cogs => "تكلفة البضاعة المباعة",
            Account::RoundingDifference => "فروق تقريب",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JournalLine {
    pub account: Account,
    pub debit: Decimal,
    pub credit: Decimal,
}

impl JournalLine {
    pub fn debit(account: Account, amount: Decimal) -> Self {
        Self {
            account,
            debit: amount,
            credit: Decimal::ZERO,
        }
    }

    pub fn credit(account: Account, amount: Decimal) -> Self {
        Self {
            account,
            debit: Decimal::ZERO,
            credit: amount,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AccountingError {
    EmptyEntry,
    Unbalanced { debits: Decimal, credits: Decimal },
    NegativeAmount { account: Account },
    BothSidesOnOneLine { account: Account },
}

impl fmt::Display for AccountingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AccountingError::EmptyEntry => write!(f, "journal entry has no amount"),
            AccountingError::Unbalanced { debits, credits } => {
                write!(
                    f,
                    "journal entry unbalanced: debits {debits} != credits {credits}"
                )
            }
            AccountingError::NegativeAmount { account } => {
                write!(f, "negative amount on account {}", account.code())
            }
            AccountingError::BothSidesOnOneLine { account } => {
                write!(
                    f,
                    "account {} has both debit and credit on one line",
                    account.code()
                )
            }
        }
    }
}

impl std::error::Error for AccountingError {}

#[derive(Debug, Clone, PartialEq)]
pub struct JournalEntry {
    lines: Vec<JournalLine>,
}

impl JournalEntry {
    /// Build an entry, dropping zero lines. Fails unless total debits
    /// equal total credits and the entry moves some money.
    pub fn new(lines: Vec<JournalLine>) -> Result<Self, AccountingError> {
        let mut kept = Vec::new();
        for line in lines {
            if line.debit < Decimal::ZERO || line.credit < Decimal::ZERO {
                return Err(AccountingError::NegativeAmount {
                    account: line.account,
                });
            }
            if line.debit > Decimal::ZERO && line.credit > Decimal::ZERO {
                return Err(AccountingError::BothSidesOnOneLine {
                    account: line.account,
                });
            }
            if line.debit > Decimal::ZERO || line.credit > Decimal::ZERO {
                kept.push(line);
            }
        }
        if kept.is_empty() {
            return Err(AccountingError::EmptyEntry);
        }
        let debits: Decimal = kept.iter().map(|l| l.debit).sum();
        let credits: Decimal = kept.iter().map(|l| l.credit).sum();
        if debits != credits {
            return Err(AccountingError::Unbalanced { debits, credits });
        }
        Ok(Self { lines: kept })
    }

    pub fn lines(&self) -> &[JournalLine] {
        &self.lines
    }

    pub fn total_debits(&self) -> Decimal {
        self.lines.iter().map(|l| l.debit).sum()
    }

    pub fn total_credits(&self) -> Decimal {
        self.lines.iter().map(|l| l.credit).sum()
    }

    /// Net movement on one account: positive means net debit.
    pub fn net_for(&self, account: Account) -> Decimal {
        self.lines
            .iter()
            .filter(|l| l.account == account)
            .map(|l| l.debit - l.credit)
            .sum()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settlement {
    Cash,
    Credit,
}

/// Sale invoice entry:
/// Dr Cash/Receivables (total), Cr SalesRevenue (net), Cr VatOutput (tax),
/// plus Dr COGS / Cr Inventory at moving-average cost when goods left stock.
pub fn sales_invoice_entry(
    totals: &InvoiceTotals,
    settlement: Settlement,
    cogs_total: Decimal,
) -> Result<JournalEntry, AccountingError> {
    let debit_account = match settlement {
        Settlement::Cash => Account::Cash,
        Settlement::Credit => Account::Receivables,
    };
    JournalEntry::new(vec![
        JournalLine::debit(debit_account, totals.total),
        JournalLine::credit(Account::SalesRevenue, totals.net),
        JournalLine::credit(Account::VatOutput, totals.tax),
        JournalLine::debit(Account::Cogs, cogs_total),
        JournalLine::credit(Account::Inventory, cogs_total),
    ])
}

/// Purchase invoice entry, assuming input VAT is recoverable:
/// Dr Inventory (net), Dr VatInput (tax), Cr Cash/Payables (total).
/// If VAT is not recoverable for a given supplier/item, the caller must
/// pass totals with the tax folded into net — that policy decision is
/// Phase 1B / accountant territory.
pub fn purchase_invoice_entry(
    totals: &InvoiceTotals,
    settlement: Settlement,
) -> Result<JournalEntry, AccountingError> {
    let credit_account = match settlement {
        Settlement::Cash => Account::Cash,
        Settlement::Credit => Account::Payables,
    };
    JournalEntry::new(vec![
        JournalLine::debit(Account::Inventory, totals.net),
        JournalLine::debit(Account::VatInput, totals.tax),
        JournalLine::credit(credit_account, totals.total),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn totals(net: &str, tax: &str) -> InvoiceTotals {
        InvoiceTotals {
            gross: d(net),
            discount: Decimal::ZERO,
            net: d(net),
            tax: d(tax),
            total: d(net) + d(tax),
        }
    }

    #[test]
    fn cash_sale_with_cogs_balances() {
        let entry =
            sales_invoice_entry(&totals("200.00", "28.00"), Settlement::Cash, d("110.00")).unwrap();
        assert_eq!(entry.total_debits(), d("338.00"));
        assert_eq!(entry.total_credits(), d("338.00"));
        assert_eq!(entry.net_for(Account::Cash), d("228.00"));
        assert_eq!(entry.net_for(Account::SalesRevenue), d("-200.00"));
        assert_eq!(entry.net_for(Account::VatOutput), d("-28.00"));
        assert_eq!(entry.net_for(Account::Cogs), d("110.00"));
        assert_eq!(entry.net_for(Account::Inventory), d("-110.00"));
    }

    #[test]
    fn credit_sale_hits_receivables() {
        let entry = sales_invoice_entry(&totals("100.00", "14.00"), Settlement::Credit, d("60.00"))
            .unwrap();
        assert_eq!(entry.net_for(Account::Receivables), d("114.00"));
        assert_eq!(entry.net_for(Account::Cash), Decimal::ZERO);
    }

    #[test]
    fn exempt_sale_has_no_vat_line() {
        let entry =
            sales_invoice_entry(&totals("100.00", "0.00"), Settlement::Cash, d("60.00")).unwrap();
        assert!(entry
            .lines()
            .iter()
            .all(|l| l.account != Account::VatOutput));
        assert_eq!(entry.total_debits(), entry.total_credits());
    }

    #[test]
    fn free_invoice_still_records_cogs() {
        // 100% discount: no money moves, but stock left the shelf.
        let entry =
            sales_invoice_entry(&totals("0.00", "0.00"), Settlement::Cash, d("45.00")).unwrap();
        assert_eq!(entry.lines().len(), 2);
        assert_eq!(entry.net_for(Account::Cogs), d("45.00"));
    }

    #[test]
    fn completely_empty_entry_is_rejected() {
        assert!(matches!(
            sales_invoice_entry(&totals("0.00", "0.00"), Settlement::Cash, Decimal::ZERO),
            Err(AccountingError::EmptyEntry)
        ));
    }

    #[test]
    fn credit_purchase_with_input_vat() {
        let entry =
            purchase_invoice_entry(&totals("1000.00", "140.00"), Settlement::Credit).unwrap();
        assert_eq!(entry.net_for(Account::Inventory), d("1000.00"));
        assert_eq!(entry.net_for(Account::VatInput), d("140.00"));
        assert_eq!(entry.net_for(Account::Payables), d("-1140.00"));
        assert_eq!(entry.total_debits(), entry.total_credits());
    }

    #[test]
    fn unbalanced_entry_cannot_be_built() {
        let err = JournalEntry::new(vec![
            JournalLine::debit(Account::Cash, d("100")),
            JournalLine::credit(Account::SalesRevenue, d("99")),
        ]);
        assert!(matches!(err, Err(AccountingError::Unbalanced { .. })));
    }

    #[test]
    fn malformed_lines_are_rejected() {
        assert!(matches!(
            JournalEntry::new(vec![JournalLine::debit(Account::Cash, d("-5"))]),
            Err(AccountingError::NegativeAmount { .. })
        ));
        let both = JournalLine {
            account: Account::Cash,
            debit: d("5"),
            credit: d("5"),
        };
        assert!(matches!(
            JournalEntry::new(vec![both]),
            Err(AccountingError::BothSidesOnOneLine { .. })
        ));
    }
}
