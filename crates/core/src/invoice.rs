//! Invoice line and total calculation.
//!
//! Per line: gross -> line discount -> VAT (14% standard in Egypt, but the
//! rate is a parameter) either added on top of the price or already
//! included in it. Amounts are rounded to piastres at line level; invoice
//! totals are the sum of rounded lines, so the printed invoice always
//! adds up exactly.
//!
//! Invoice-level discount is allocated across lines proportionally to
//! line net, and each line's VAT is recomputed on its discounted net.
//! Table tax (ضريبة الجدول) is a caller-supplied percent of discounted
//! net: rates and taxable base vary by goods category in Egyptian law,
//! so the percent and base assumption must be confirmed per category by
//! the accountant — the core only does the arithmetic it is told.

use crate::money::round_money;
use crate::stock::ItemId;
use rust_decimal::Decimal;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Discount {
    #[default]
    None,
    /// Percent of the line gross, 0..=100.
    Percent(Decimal),
    /// Fixed amount off the line gross.
    Amount(Decimal),
}

#[derive(Debug, Clone, PartialEq)]
pub struct InvoiceLine {
    pub item_id: Option<ItemId>,
    pub description: String,
    pub quantity: Decimal,
    pub unit_price: Decimal,
    pub discount: Discount,
    /// VAT rate as a percent, e.g. 14 for 14%. Zero for exempt items.
    pub tax_rate_percent: Decimal,
    /// True when `unit_price` already includes VAT.
    pub price_includes_tax: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineTotals {
    pub gross: Decimal,
    pub discount: Decimal,
    /// Amount before VAT, after discount.
    pub net: Decimal,
    pub tax: Decimal,
    /// Amount the customer pays for this line.
    pub total: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct InvoiceTotals {
    pub gross: Decimal,
    /// Sum of line-level discounts.
    pub discount: Decimal,
    /// Invoice-level discount, already reflected in `net`/`tax`.
    pub invoice_discount: Decimal,
    pub net: Decimal,
    pub tax: Decimal,
    /// Table tax (ضريبة الجدول), included in `total`.
    pub table_tax: Decimal,
    pub total: Decimal,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InvoiceError {
    EmptyInvoice,
    NonPositiveQuantity { quantity: Decimal },
    NegativeUnitPrice { unit_price: Decimal },
    InvalidDiscountPercent { percent: Decimal },
    DiscountExceedsGross { discount: Decimal, gross: Decimal },
    NegativeTaxRate { tax_rate_percent: Decimal },
}

impl fmt::Display for InvoiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InvoiceError::EmptyInvoice => write!(f, "أضف صنفًا واحدًا على الأقل إلى الفاتورة"),
            InvoiceError::NonPositiveQuantity { quantity } => {
                write!(f, "يجب أن تكون كمية السطر موجبة، والقيمة {quantity}")
            }
            InvoiceError::NegativeUnitPrice { unit_price } => {
                write!(f, "لا يجوز أن يكون سعر الوحدة سالبًا، والقيمة {unit_price}")
            }
            InvoiceError::InvalidDiscountPercent { percent } => {
                write!(f, "يجب أن تكون نسبة الخصم من 0 إلى 100، والقيمة {percent}")
            }
            InvoiceError::DiscountExceedsGross { discount, gross } => {
                write!(f, "الخصم {discount} يتجاوز إجمالي السطر {gross}")
            }
            InvoiceError::NegativeTaxRate { tax_rate_percent } => {
                write!(f, "لا يجوز أن تكون نسبة الضريبة سالبة، والقيمة {tax_rate_percent}")
            }
        }
    }
}

impl std::error::Error for InvoiceError {}

impl InvoiceLine {
    pub fn totals(&self) -> Result<LineTotals, InvoiceError> {
        if self.quantity <= Decimal::ZERO {
            return Err(InvoiceError::NonPositiveQuantity {
                quantity: self.quantity,
            });
        }
        if self.unit_price < Decimal::ZERO {
            return Err(InvoiceError::NegativeUnitPrice {
                unit_price: self.unit_price,
            });
        }
        if self.tax_rate_percent < Decimal::ZERO {
            return Err(InvoiceError::NegativeTaxRate {
                tax_rate_percent: self.tax_rate_percent,
            });
        }

        let gross = round_money(self.quantity * self.unit_price);
        let discount = match self.discount {
            Discount::None => Decimal::ZERO,
            Discount::Percent(percent) => {
                if percent < Decimal::ZERO || percent > Decimal::from(100) {
                    return Err(InvoiceError::InvalidDiscountPercent { percent });
                }
                round_money(gross * percent / Decimal::from(100))
            }
            Discount::Amount(amount) => {
                if amount < Decimal::ZERO || amount > gross {
                    return Err(InvoiceError::DiscountExceedsGross {
                        discount: amount,
                        gross,
                    });
                }
                round_money(amount)
            }
        };

        let after_discount = gross - discount;
        let rate = self.tax_rate_percent / Decimal::from(100);
        let (net, tax, total) = if self.price_includes_tax {
            let net = round_money(after_discount / (Decimal::ONE + rate));
            (net, after_discount - net, after_discount)
        } else {
            let tax = round_money(after_discount * rate);
            (after_discount, tax, after_discount + tax)
        };

        Ok(LineTotals {
            gross,
            discount,
            net,
            tax,
            total,
        })
    }
}

pub fn invoice_totals(lines: &[InvoiceLine]) -> Result<InvoiceTotals, InvoiceError> {
    if lines.is_empty() {
        return Err(InvoiceError::EmptyInvoice);
    }
    let mut totals = InvoiceTotals::default();
    for line in lines {
        let t = line.totals()?;
        totals.gross += t.gross;
        totals.discount += t.discount;
        totals.net += t.net;
        totals.tax += t.tax;
        totals.total += t.total;
    }
    Ok(totals)
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct InvoiceAdjustments {
    /// Discount on the invoice net subtotal (percent or fixed amount).
    pub invoice_discount: Discount,
    /// Table-tax percent of discounted net; zero for most goods.
    pub table_tax_percent: Decimal,
}

/// Per-line totals after allocating the invoice-level discount, plus the
/// discount amount itself. Line `total` here is net + VAT; table tax is an
/// invoice-level amount and is not allocated to lines. The persistence
/// layer uses adjusted line net to cost purchased stock, so an invoice
/// discount correctly lowers inventory cost.
pub fn adjusted_line_totals(
    lines: &[InvoiceLine],
    adjustments: &InvoiceAdjustments,
) -> Result<(Vec<LineTotals>, Decimal), InvoiceError> {
    let base = invoice_totals(lines)?;
    if adjustments.table_tax_percent < Decimal::ZERO {
        return Err(InvoiceError::NegativeTaxRate {
            tax_rate_percent: adjustments.table_tax_percent,
        });
    }
    let invoice_discount = match adjustments.invoice_discount {
        Discount::None => Decimal::ZERO,
        Discount::Percent(percent) => {
            if percent < Decimal::ZERO || percent > Decimal::from(100) {
                return Err(InvoiceError::InvalidDiscountPercent { percent });
            }
            round_money(base.net * percent / Decimal::from(100))
        }
        Discount::Amount(amount) => {
            if amount < Decimal::ZERO || amount > base.net {
                return Err(InvoiceError::DiscountExceedsGross {
                    discount: amount,
                    gross: base.net,
                });
            }
            round_money(amount)
        }
    };
    let mut line_totals: Vec<LineTotals> =
        lines.iter().map(|l| l.totals()).collect::<Result<_, _>>()?;
    if invoice_discount == Decimal::ZERO {
        return Ok((line_totals, invoice_discount));
    }
    // Allocate proportionally to line net; last line absorbs rounding
    // remainder so allocations sum exactly to the discount.
    let mut allocated = Decimal::ZERO;
    for (i, (line, totals)) in lines.iter().zip(line_totals.iter_mut()).enumerate() {
        let allocation = if base.net == Decimal::ZERO {
            Decimal::ZERO
        } else if i + 1 == lines.len() {
            invoice_discount - allocated
        } else {
            let share = round_money(invoice_discount * totals.net / base.net);
            allocated += share;
            share
        };
        totals.net -= allocation;
        totals.tax = round_money(totals.net * line.tax_rate_percent / Decimal::from(100));
        totals.total = totals.net + totals.tax;
    }
    Ok((line_totals, invoice_discount))
}

/// Invoice totals with an invoice-level discount and/or table tax.
/// With no adjustments this returns exactly `invoice_totals(lines)`.
pub fn invoice_totals_adjusted(
    lines: &[InvoiceLine],
    adjustments: &InvoiceAdjustments,
) -> Result<InvoiceTotals, InvoiceError> {
    let base = invoice_totals(lines)?;
    let (line_totals, invoice_discount) = adjusted_line_totals(lines, adjustments)?;
    if invoice_discount == Decimal::ZERO && adjustments.table_tax_percent == Decimal::ZERO {
        return Ok(base);
    }
    let net: Decimal = line_totals.iter().map(|t| t.net).sum();
    let tax: Decimal = line_totals.iter().map(|t| t.tax).sum();
    let table_tax = round_money(net * adjustments.table_tax_percent / Decimal::from(100));
    Ok(InvoiceTotals {
        gross: base.gross,
        discount: base.discount,
        invoice_discount,
        net,
        tax,
        table_tax,
        total: net + tax + table_tax,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn line(quantity: &str, unit_price: &str) -> InvoiceLine {
        InvoiceLine {
            item_id: Some(ItemId(1)),
            description: "item".into(),
            quantity: d(quantity),
            unit_price: d(unit_price),
            discount: Discount::None,
            tax_rate_percent: d("14"),
            price_includes_tax: false,
        }
    }

    #[test]
    fn vat_added_on_top() {
        let t = line("2", "100").totals().unwrap();
        assert_eq!(t.gross, d("200.00"));
        assert_eq!(t.net, d("200.00"));
        assert_eq!(t.tax, d("28.00"));
        assert_eq!(t.total, d("228.00"));
    }

    #[test]
    fn vat_extracted_from_inclusive_price() {
        let mut l = line("1", "114");
        l.price_includes_tax = true;
        let t = l.totals().unwrap();
        assert_eq!(t.net, d("100.00"));
        assert_eq!(t.tax, d("14.00"));
        assert_eq!(t.total, d("114.00"));
    }

    #[test]
    fn inclusive_price_rounding_keeps_total_exact() {
        // 100 inclusive of 14% does not split evenly; net+tax must still
        // equal the price the customer saw.
        let mut l = line("1", "100");
        l.price_includes_tax = true;
        let t = l.totals().unwrap();
        assert_eq!(t.net, d("87.72"));
        assert_eq!(t.tax, d("12.28"));
        assert_eq!(t.net + t.tax, t.total);
    }

    #[test]
    fn percent_discount_before_tax() {
        let mut l = line("1", "200");
        l.discount = Discount::Percent(d("10"));
        let t = l.totals().unwrap();
        assert_eq!(t.discount, d("20.00"));
        assert_eq!(t.net, d("180.00"));
        assert_eq!(t.tax, d("25.20"));
        assert_eq!(t.total, d("205.20"));
    }

    #[test]
    fn amount_discount_and_zero_tax() {
        let mut l = line("3", "50");
        l.discount = Discount::Amount(d("30"));
        l.tax_rate_percent = d("0");
        let t = l.totals().unwrap();
        assert_eq!(t.gross, d("150.00"));
        assert_eq!(t.net, d("120.00"));
        assert_eq!(t.tax, d("0.00"));
        assert_eq!(t.total, d("120.00"));
    }

    #[test]
    fn full_discount_is_free_but_valid() {
        let mut l = line("1", "80");
        l.discount = Discount::Percent(d("100"));
        let t = l.totals().unwrap();
        assert_eq!(t.total, d("0.00"));
        assert_eq!(t.tax, d("0.00"));
    }

    #[test]
    fn invoice_totals_are_sum_of_rounded_lines() {
        let mut exempt = line("1", "10");
        exempt.tax_rate_percent = d("0");
        let totals = invoice_totals(&[line("2", "100"), exempt]).unwrap();
        assert_eq!(totals.gross, d("210.00"));
        assert_eq!(totals.net, d("210.00"));
        assert_eq!(totals.tax, d("28.00"));
        assert_eq!(totals.total, d("238.00"));
        assert_eq!(totals.net + totals.tax, totals.total);
    }

    #[test]
    fn invalid_lines_are_rejected() {
        assert!(matches!(
            invoice_totals(&[]),
            Err(InvoiceError::EmptyInvoice)
        ));
        assert!(line("0", "100").totals().is_err());
        assert!(line("1", "-1").totals().is_err());

        let mut l = line("1", "100");
        l.discount = Discount::Percent(d("101"));
        assert!(matches!(
            l.totals(),
            Err(InvoiceError::InvalidDiscountPercent { .. })
        ));

        let mut l = line("1", "100");
        l.discount = Discount::Amount(d("100.01"));
        assert!(matches!(
            l.totals(),
            Err(InvoiceError::DiscountExceedsGross { .. })
        ));

        let mut l = line("1", "100");
        l.tax_rate_percent = d("-14");
        assert!(matches!(
            l.totals(),
            Err(InvoiceError::NegativeTaxRate { .. })
        ));
    }

    #[test]
    fn invoice_discount_reduces_net_and_tax() {
        // Two lines net 200 + 100, 10% invoice discount, 14% VAT.
        let lines = vec![line("2", "100"), line("1", "100")];
        let totals = invoice_totals_adjusted(
            &lines,
            &InvoiceAdjustments {
                invoice_discount: Discount::Percent(d("10")),
                table_tax_percent: d("0"),
            },
        )
        .unwrap();
        assert_eq!(totals.invoice_discount, d("30.00"));
        assert_eq!(totals.net, d("270.00"));
        assert_eq!(totals.tax, d("37.80"));
        assert_eq!(totals.total, d("307.80"));
        assert_eq!(totals.net + totals.tax + totals.table_tax, totals.total);
    }

    #[test]
    fn invoice_discount_amount_with_mixed_tax_rates() {
        let mut exempt = line("1", "100");
        exempt.tax_rate_percent = d("0");
        let lines = vec![line("1", "100"), exempt];
        // 20 off net 200: allocated 10/10, VAT only on first line's 90.
        let totals = invoice_totals_adjusted(
            &lines,
            &InvoiceAdjustments {
                invoice_discount: Discount::Amount(d("20")),
                table_tax_percent: d("0"),
            },
        )
        .unwrap();
        assert_eq!(totals.net, d("180.00"));
        assert_eq!(totals.tax, d("12.60"));
        assert_eq!(totals.total, d("192.60"));
    }

    #[test]
    fn table_tax_added_on_discounted_net() {
        let lines = vec![line("1", "1000")];
        let totals = invoice_totals_adjusted(
            &lines,
            &InvoiceAdjustments {
                invoice_discount: Discount::None,
                table_tax_percent: d("5"),
            },
        )
        .unwrap();
        assert_eq!(totals.net, d("1000.00"));
        assert_eq!(totals.tax, d("140.00"));
        assert_eq!(totals.table_tax, d("50.00"));
        assert_eq!(totals.total, d("1190.00"));
    }

    #[test]
    fn no_adjustments_matches_plain_totals_and_validation() {
        let lines = vec![line("2", "100")];
        assert_eq!(
            invoice_totals_adjusted(&lines, &InvoiceAdjustments::default()).unwrap(),
            invoice_totals(&lines).unwrap()
        );
        assert!(invoice_totals_adjusted(
            &lines,
            &InvoiceAdjustments {
                invoice_discount: Discount::Amount(d("201")),
                table_tax_percent: d("0"),
            },
        )
        .is_err());
        assert!(invoice_totals_adjusted(
            &lines,
            &InvoiceAdjustments {
                invoice_discount: Discount::None,
                table_tax_percent: d("-5"),
            },
        )
        .is_err());
    }
}
