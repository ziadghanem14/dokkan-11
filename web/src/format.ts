import Decimal from 'decimal.js';

Decimal.set({ rounding: Decimal.ROUND_HALF_UP });

export { Decimal };

/** "1710.00" -> "1,710.00 ج.م" */
export function money(value: string | Decimal): string {
  const d = new Decimal(value);
  const formatted = d.toFixed(2).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  return `${formatted} ج.م`;
}

/** Trim trailing zeros for quantities: "19.0000" -> "19", "2.5000" -> "2.5" */
export function qty(value: string | Decimal): string {
  const d = new Decimal(value);
  return d.toDecimalPlaces(4).toString();
}

export function todayIso(): string {
  const now = new Date();
  const local = new Date(now.getTime() - now.getTimezoneOffset() * 60000);
  return local.toISOString().slice(0, 10);
}

export function addDaysIso(iso: string, days: number): string {
  const date = new Date(`${iso}T00:00:00`);
  date.setDate(date.getDate() + days);
  const local = new Date(date.getTime() - date.getTimezoneOffset() * 60000);
  return local.toISOString().slice(0, 10);
}

export interface PreviewLine {
  quantity: string;
  unitPrice: string;
  discountType: 'none' | 'percent' | 'amount';
  discountValue: string;
  taxRatePercent: string;
  priceIncludesTax: boolean;
}

export interface PreviewTotals {
  gross: Decimal;
  discount: Decimal;
  invoiceDiscount: Decimal;
  net: Decimal;
  tax: Decimal;
  tableTax: Decimal;
  total: Decimal;
}

/**
 * Client-side preview mirroring dokkan-core invoice math (line rounding,
 * invoice discount allocated by net, VAT recomputed on discounted net).
 * The server response is authoritative; this only drives the live total.
 */
export function previewTotals(
  lines: PreviewLine[],
  invoiceDiscountType: 'none' | 'percent' | 'amount',
  invoiceDiscountValue: string,
  tableTaxPercent: string,
): PreviewTotals {
  const round2 = (d: Decimal) => d.toDecimalPlaces(2);
  const lineCalcs = lines.map((line) => {
    const gross = round2(new Decimal(line.quantity || '0').times(line.unitPrice || '0'));
    let discount = new Decimal(0);
    if (line.discountType === 'percent') {
      discount = round2(gross.times(line.discountValue || '0').div(100));
    } else if (line.discountType === 'amount') {
      discount = round2(new Decimal(line.discountValue || '0'));
    }
    const afterDiscount = gross.minus(discount);
    const rate = new Decimal(line.taxRatePercent || '0').div(100);
    let net: Decimal;
    let tax: Decimal;
    if (line.priceIncludesTax) {
      net = round2(afterDiscount.div(rate.plus(1)));
      tax = afterDiscount.minus(net);
    } else {
      net = afterDiscount;
      tax = round2(net.times(rate));
    }
    return { gross, discount, net, tax, rate };
  });

  const gross = lineCalcs.reduce((s, l) => s.plus(l.gross), new Decimal(0));
  const discount = lineCalcs.reduce((s, l) => s.plus(l.discount), new Decimal(0));
  const baseNet = lineCalcs.reduce((s, l) => s.plus(l.net), new Decimal(0));

  let invoiceDiscount = new Decimal(0);
  if (invoiceDiscountType === 'percent') {
    invoiceDiscount = round2(baseNet.times(invoiceDiscountValue || '0').div(100));
  } else if (invoiceDiscountType === 'amount') {
    invoiceDiscount = round2(new Decimal(invoiceDiscountValue || '0'));
  }

  let net = new Decimal(0);
  let tax = new Decimal(0);
  let allocated = new Decimal(0);
  lineCalcs.forEach((line, index) => {
    let allocation = new Decimal(0);
    if (invoiceDiscount.gt(0) && baseNet.gt(0)) {
      if (index === lineCalcs.length - 1) {
        allocation = invoiceDiscount.minus(allocated);
      } else {
        allocation = round2(invoiceDiscount.times(line.net).div(baseNet));
        allocated = allocated.plus(allocation);
      }
    }
    const discountedNet = line.net.minus(allocation);
    net = net.plus(discountedNet);
    tax =
      invoiceDiscount.gt(0)
        ? tax.plus(round2(discountedNet.times(line.rate)))
        : tax.plus(line.tax);
  });

  const tableTax = round2(net.times(tableTaxPercent || '0').div(100));
  return {
    gross,
    discount,
    invoiceDiscount,
    net,
    tax,
    tableTax,
    total: net.plus(tax).plus(tableTax),
  };
}

/** wa.me deep link; Egyptian local numbers (01xxxxxxxxx) become 20... */
export function whatsappLink(phone: string | null | undefined, message: string): string {
  const digits = (phone ?? '').replace(/\D/g, '');
  const international = digits.startsWith('20')
    ? digits
    : digits.startsWith('0')
      ? `2${digits}`
      : digits;
  const base = international ? `https://wa.me/${international}` : 'https://wa.me/';
  return `${base}?text=${encodeURIComponent(message)}`;
}

/** Arabic-insensitive search: ة/ه, ي/ى, إ/ا, diacritics, Arabic digits. */
export function normalizeSearch(text: string): string {
  return text
    .toLowerCase()
    .replace(/[ً-ٰٟ]/g, '')
    .replace(/[إأآا]/g, 'ا')
    .replace(/ة/g, 'ه')
    .replace(/ى/g, 'ي')
    .replace(/ؤ/g, 'و')
    .replace(/ئ/g, 'ي')
    .replace(/[٠-٩]/g, (d) => String('٠١٢٣٤٥٦٧٨٩'.indexOf(d)))
    .trim();
}
