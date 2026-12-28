//! Double-entry journal. An entry that does not balance cannot be built.
//!
//! The shop owner never sees these; they exist so trial balance, profit
//! and VAT reports come out right underneath the simple UI.
//!
//! Covers sale/purchase invoices, returns, receipts/payments, expenses,
//! other income, stock-count adjustments and cheque movements. Each entry
//! type still needs accountant sign-off on the 10 written scenarios
//! (roadmap §1) before commercial release — the shapes here are the
//! standard textbook ones, not a substitute for that review.

use crate::invoice::InvoiceTotals;
use rust_decimal::Decimal;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Account {
    Cash,
    /// Bank / wallets (bank transfer, Vodafone Cash, InstaPay, cleared
    /// cheques): money that never touches the physical drawer.
    Bank,
    Receivables,
    Inventory,
    VatInput,
    Payables,
    VatOutput,
    SalesRevenue,
    SalesReturns,
    OtherIncome,
    Cogs,
    OperatingExpenses,
    InventoryAdjustment,
    NotesReceivable,
    NotesPayable,
    /// Installment interest not yet earned (recognized as paid).
    DeferredInterest,
    TableTaxPayable,
    RoundingDifference,
    /// Equity contra-account for opening balances migrated from a
    /// previous system (opening stock, customer/supplier balances).
    OpeningBalanceEquity,
    /// Owner drawings / deposits (مسحوبات وإيداعات المالك), equity.
    OwnerDrawings,
}

impl Account {
    pub fn code(&self) -> &'static str {
        match self {
            Account::Cash => "101",
            Account::Bank => "106",
            Account::Receivables => "102",
            Account::Inventory => "103",
            Account::VatInput => "104",
            Account::Payables => "201",
            Account::VatOutput => "202",
            Account::SalesRevenue => "401",
            Account::SalesReturns => "402",
            Account::OtherIncome => "403",
            Account::Cogs => "501",
            Account::OperatingExpenses => "503",
            Account::InventoryAdjustment => "504",
            Account::NotesReceivable => "105",
            Account::NotesPayable => "203",
            Account::DeferredInterest => "205",
            Account::TableTaxPayable => "204",
            Account::RoundingDifference => "502",
            Account::OpeningBalanceEquity => "301",
            Account::OwnerDrawings => "302",
        }
    }

    pub fn name_ar(&self) -> &'static str {
        match self {
            Account::Cash => "الخزينة",
            Account::Bank => "البنك والمحافظ",
            Account::Receivables => "العملاء",
            Account::Inventory => "المخزون",
            Account::VatInput => "ضريبة مدخلات",
            Account::Payables => "الموردون",
            Account::VatOutput => "ضريبة مخرجات",
            Account::SalesRevenue => "إيرادات المبيعات",
            Account::SalesReturns => "مرتجعات المبيعات",
            Account::OtherIncome => "إيرادات أخرى",
            Account::Cogs => "تكلفة البضاعة المباعة",
            Account::OperatingExpenses => "مصروفات تشغيل",
            Account::InventoryAdjustment => "تسوية جرد",
            Account::NotesReceivable => "أوراق قبض",
            Account::NotesPayable => "أوراق دفع",
            Account::DeferredInterest => "فوائد تقسيط مؤجلة",
            Account::TableTaxPayable => "ضريبة جدول مستحقة",
            Account::RoundingDifference => "فروق تقريب",
            Account::OpeningBalanceEquity => "أرصدة افتتاحية",
            Account::OwnerDrawings => "مسحوبات وإيداعات المالك",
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
            AccountingError::EmptyEntry => write!(f, "القيد المحاسبي دون مبلغ"),
            AccountingError::Unbalanced { debits, credits } => {
                write!(
                    f,
                    "القيد المحاسبي غير متوازن: المدين {debits} لا يساوي الدائن {credits}"
                )
            }
            AccountingError::NegativeAmount { account } => {
                write!(f, "مبلغ سالب في الحساب {}", account.code())
            }
            AccountingError::BothSidesOnOneLine { account } => {
                write!(
                    f,
                    "الحساب {} فيه مدين ودائن في سطر واحد",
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

    /// A document that moves no money and no valued stock (owner
    /// giving away zero-cost goods) still posts, with no journal.
    pub fn empty() -> Self {
        Self { lines: Vec::new() }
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
    sales_invoice_entry_money(totals, settlement, cogs_total, MoneyAccount::Cash)
}

pub fn sales_invoice_entry_money(
    totals: &InvoiceTotals,
    settlement: Settlement,
    cogs_total: Decimal,
    money: MoneyAccount,
) -> Result<JournalEntry, AccountingError> {
    let debit_account = match settlement {
        Settlement::Cash => money.account(),
        Settlement::Credit => Account::Receivables,
    };
    if totals.total == Decimal::ZERO && cogs_total == Decimal::ZERO {
        return Ok(JournalEntry::empty());
    }
    JournalEntry::new(vec![
        JournalLine::debit(debit_account, totals.total),
        JournalLine::credit(Account::SalesRevenue, totals.net),
        JournalLine::credit(Account::VatOutput, totals.tax),
        JournalLine::credit(Account::TableTaxPayable, totals.table_tax),
        JournalLine::debit(Account::Cogs, cogs_total),
        JournalLine::credit(Account::Inventory, cogs_total),
    ])
}

/// Purchase invoice entry, assuming input VAT is recoverable:
/// Dr Inventory (net + table tax, capitalized into cost), Dr VatInput
/// (tax), Cr Cash/Payables (total).
/// If VAT is not recoverable for a given supplier/item, the caller must
/// pass totals with the tax folded into net — that policy decision is
/// Phase 1B / accountant territory.
pub fn purchase_invoice_entry(
    totals: &InvoiceTotals,
    settlement: Settlement,
) -> Result<JournalEntry, AccountingError> {
    purchase_invoice_entry_money(totals, settlement, MoneyAccount::Cash)
}

pub fn purchase_invoice_entry_money(
    totals: &InvoiceTotals,
    settlement: Settlement,
    money: MoneyAccount,
) -> Result<JournalEntry, AccountingError> {
    let credit_account = match settlement {
        Settlement::Cash => money.account(),
        Settlement::Credit => Account::Payables,
    };
    JournalEntry::new(vec![
        JournalLine::debit(Account::Inventory, totals.net + totals.table_tax),
        JournalLine::debit(Account::VatInput, totals.tax),
        JournalLine::credit(credit_account, totals.total),
    ])
}

/// Sales return: reverse revenue and output VAT, refund cash or reduce
/// receivables, and put goods back into inventory at the cost they left
/// with (`return_cost`, from the original sale — see roadmap review: this
/// choice vs current average needs accountant sign-off).
/// Dr SalesReturns (net), Dr VatOutput (tax), Cr Cash/Receivables (total),
/// Dr Inventory / Cr COGS (return_cost).
pub fn sales_return_entry(
    totals: &InvoiceTotals,
    settlement: Settlement,
    return_cost: Decimal,
) -> Result<JournalEntry, AccountingError> {
    sales_return_entry_money(totals, settlement, return_cost, MoneyAccount::Cash)
}

pub fn sales_return_entry_money(
    totals: &InvoiceTotals,
    settlement: Settlement,
    return_cost: Decimal,
    money: MoneyAccount,
) -> Result<JournalEntry, AccountingError> {
    let credit_account = match settlement {
        Settlement::Cash => money.account(),
        Settlement::Credit => Account::Receivables,
    };
    JournalEntry::new(vec![
        JournalLine::debit(Account::SalesReturns, totals.net),
        JournalLine::debit(Account::VatOutput, totals.tax),
        JournalLine::debit(Account::TableTaxPayable, totals.table_tax),
        JournalLine::credit(credit_account, totals.total),
        JournalLine::debit(Account::Inventory, return_cost),
        JournalLine::credit(Account::Cogs, return_cost),
    ])
}

/// Purchase return: Dr Cash/Payables (total), Cr Inventory (net),
/// Cr VatInput (tax). Assumes the goods leave at the invoiced net value;
/// if average cost has moved since purchase, the difference belongs in
/// InventoryAdjustment and is the caller's/accountant's call.
pub fn purchase_return_entry(
    totals: &InvoiceTotals,
    settlement: Settlement,
) -> Result<JournalEntry, AccountingError> {
    let debit_account = match settlement {
        Settlement::Cash => Account::Cash,
        Settlement::Credit => Account::Payables,
    };
    JournalEntry::new(vec![
        JournalLine::debit(debit_account, totals.total),
        JournalLine::credit(Account::Inventory, totals.net + totals.table_tax),
        JournalLine::credit(Account::VatInput, totals.tax),
    ])
}

/// Where voucher money actually lands: the drawer, or bank/wallet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoneyAccount {
    Cash,
    Bank,
}

impl MoneyAccount {
    pub fn account(&self) -> Account {
        match self {
            MoneyAccount::Cash => Account::Cash,
            MoneyAccount::Bank => Account::Bank,
        }
    }
}

/// Receipt voucher from a customer (سند قبض): Dr Cash/Bank, Cr Receivables.
pub fn customer_receipt_entry(
    amount: Decimal,
    money: MoneyAccount,
) -> Result<JournalEntry, AccountingError> {
    JournalEntry::new(vec![
        JournalLine::debit(money.account(), amount),
        JournalLine::credit(Account::Receivables, amount),
    ])
}

/// Payment voucher to a supplier (سند صرف): Dr Payables, Cr Cash/Bank.
pub fn supplier_payment_entry(
    amount: Decimal,
    money: MoneyAccount,
) -> Result<JournalEntry, AccountingError> {
    JournalEntry::new(vec![
        JournalLine::debit(Account::Payables, amount),
        JournalLine::credit(money.account(), amount),
    ])
}

/// Operating expense paid cash or on credit:
/// Dr OperatingExpenses, Cr Cash/Payables.
pub fn expense_entry(
    amount: Decimal,
    settlement: Settlement,
) -> Result<JournalEntry, AccountingError> {
    let credit_account = match settlement {
        Settlement::Cash => Account::Cash,
        Settlement::Credit => Account::Payables,
    };
    JournalEntry::new(vec![
        JournalLine::debit(Account::OperatingExpenses, amount),
        JournalLine::credit(credit_account, amount),
    ])
}

/// Other income received cash or on credit: Dr Cash/Receivables, Cr OtherIncome.
pub fn other_income_entry(
    amount: Decimal,
    settlement: Settlement,
) -> Result<JournalEntry, AccountingError> {
    let debit_account = match settlement {
        Settlement::Cash => Account::Cash,
        Settlement::Credit => Account::Receivables,
    };
    JournalEntry::new(vec![
        JournalLine::debit(debit_account, amount),
        JournalLine::credit(Account::OtherIncome, amount),
    ])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StockAdjustmentKind {
    /// Counted less than book (عجز): Dr InventoryAdjustment, Cr Inventory.
    Shortage,
    /// Counted more than book (زيادة): Dr Inventory, Cr InventoryAdjustment.
    Surplus,
}

/// Stock-count adjustment at moving-average value (`amount` > 0).
pub fn stock_adjustment_entry(
    kind: StockAdjustmentKind,
    amount: Decimal,
) -> Result<JournalEntry, AccountingError> {
    match kind {
        StockAdjustmentKind::Shortage => JournalEntry::new(vec![
            JournalLine::debit(Account::InventoryAdjustment, amount),
            JournalLine::credit(Account::Inventory, amount),
        ]),
        StockAdjustmentKind::Surplus => JournalEntry::new(vec![
            JournalLine::debit(Account::Inventory, amount),
            JournalLine::credit(Account::InventoryAdjustment, amount),
        ]),
    }
}

/// Net VAT position from journal entries: output VAT owed minus input VAT
/// recoverable. Positive = payable to the tax authority, negative = credit
/// carried forward. This is arithmetic on posted entries only; filing
/// rules and periods are ETA/accountant territory.
pub fn net_vat_position(entries: &[JournalEntry]) -> Decimal {
    entries
        .iter()
        .map(|e| -e.net_for(Account::VatOutput) - e.net_for(Account::VatInput))
        .sum()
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
            invoice_discount: Decimal::ZERO,
            net: d(net),
            tax: d(tax),
            table_tax: Decimal::ZERO,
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
    fn zero_price_zero_cost_sale_has_no_journal() {
        // Owner giving away zero-cost goods: posts with no entry.
        let entry =
            sales_invoice_entry(&totals("0.00", "0.00"), Settlement::Cash, Decimal::ZERO)
                .unwrap();
        assert!(entry.lines().is_empty());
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

    #[test]
    fn sales_return_reverses_sale() {
        let sale = sales_invoice_entry(&totals("200.00", "28.00"), Settlement::Credit, d("110.00"))
            .unwrap();
        let ret = sales_return_entry(&totals("200.00", "28.00"), Settlement::Credit, d("110.00"))
            .unwrap();
        // Sale + full return nets every account back to zero except the
        // revenue/returns pair, which offsets in profit.
        for account in [
            Account::Receivables,
            Account::VatOutput,
            Account::Cogs,
            Account::Inventory,
        ] {
            assert_eq!(
                sale.net_for(account) + ret.net_for(account),
                Decimal::ZERO,
                "{account:?}"
            );
        }
        assert_eq!(
            sale.net_for(Account::SalesRevenue) + ret.net_for(Account::SalesReturns),
            Decimal::ZERO
        );
    }

    #[test]
    fn purchase_return_reverses_purchase() {
        let buy = purchase_invoice_entry(&totals("1000.00", "140.00"), Settlement::Credit).unwrap();
        let ret = purchase_return_entry(&totals("1000.00", "140.00"), Settlement::Credit).unwrap();
        for account in [Account::Inventory, Account::VatInput, Account::Payables] {
            assert_eq!(
                buy.net_for(account) + ret.net_for(account),
                Decimal::ZERO,
                "{account:?}"
            );
        }
    }

    #[test]
    fn vouchers_expense_and_income_balance() {
        let receipt = customer_receipt_entry(d("500"), MoneyAccount::Cash).unwrap();
        assert_eq!(receipt.net_for(Account::Cash), d("500"));
        assert_eq!(receipt.net_for(Account::Receivables), d("-500"));

        let payment = supplier_payment_entry(d("700"), MoneyAccount::Bank).unwrap();
        assert_eq!(payment.net_for(Account::Payables), d("700"));
        assert_eq!(payment.net_for(Account::Bank), d("-700"));
        assert_eq!(payment.net_for(Account::Cash), Decimal::ZERO);

        let rent = expense_entry(d("3000"), Settlement::Cash).unwrap();
        assert_eq!(rent.net_for(Account::OperatingExpenses), d("3000"));
        assert_eq!(rent.net_for(Account::Cash), d("-3000"));

        let income = other_income_entry(d("250"), Settlement::Credit).unwrap();
        assert_eq!(income.net_for(Account::Receivables), d("250"));
        assert_eq!(income.net_for(Account::OtherIncome), d("-250"));

        assert!(customer_receipt_entry(Decimal::ZERO, MoneyAccount::Cash).is_err());
        assert!(expense_entry(d("-1"), Settlement::Cash).is_err());
    }

    #[test]
    fn stock_adjustment_both_directions() {
        let shortage = stock_adjustment_entry(StockAdjustmentKind::Shortage, d("120")).unwrap();
        assert_eq!(shortage.net_for(Account::Inventory), d("-120"));
        assert_eq!(shortage.net_for(Account::InventoryAdjustment), d("120"));

        let surplus = stock_adjustment_entry(StockAdjustmentKind::Surplus, d("80")).unwrap();
        assert_eq!(surplus.net_for(Account::Inventory), d("80"));
        assert_eq!(surplus.net_for(Account::InventoryAdjustment), d("-80"));
    }

    #[test]
    fn net_vat_position_sums_entries() {
        let buy = purchase_invoice_entry(&totals("1000.00", "140.00"), Settlement::Credit).unwrap();
        let sale = sales_invoice_entry(&totals("2000.00", "280.00"), Settlement::Cash, d("900.00"))
            .unwrap();
        assert_eq!(net_vat_position(&[buy, sale]), d("140.00"));
    }
}
