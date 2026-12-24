import { Minus, Plus, Printer, Search, ShoppingCart, Trash2 } from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import {
  ApiError,
  get,
  post,
  type ItemDetail,
  type Party,
  type PostedInvoice,
  type StockPosition,
} from '../api';
import { Empty, ErrorBox, Field, Loading, Modal, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, addDaysIso, money, previewTotals, qty, todayIso } from '../format';
import { useLoad } from '../hooks';
import { deviceId, queueSale } from '../offline';

interface CartLine {
  key: number;
  detail: ItemDetail;
  unitName: string;
  quantity: string;
  unitPrice: string;
  discountType: 'none' | 'percent' | 'amount';
  discountValue: string;
}

let nextKey = 1;

function defaultPrice(detail: ItemDetail, unitName: string): string {
  const unit = detail.units.find((u) => u.name === unitName);
  if (unit?.selling_price) return unit.selling_price;
  const base = detail.units.find((u) => u.is_base);
  if (base?.selling_price && unit) {
    return new Decimal(base.selling_price).times(unit.factor_to_base).toString();
  }
  return '';
}

type InvoiceKind = 'sale' | 'purchase' | 'sale_return' | 'purchase_return';

const TITLES: Record<InvoiceKind, { page: string; subtitle: string; cart: string; submit: string; receipt: string }> = {
  sale: { page: 'نقطة البيع', subtitle: 'دور بالاسم أو الكود أو امسح الباركود، والسلة على الشمال', cart: 'فاتورة البيع', submit: 'تسجيل البيع', receipt: 'فاتورة بيع' },
  purchase: { page: 'فاتورة شراء', subtitle: 'استلم بضاعة من مورد ودخلها المخزن بتكلفتها', cart: 'فاتورة الشراء', submit: 'تسجيل الشراء ودخول المخزن', receipt: 'فاتورة شراء' },
  sale_return: { page: 'مرتجع بيع', subtitle: 'بضاعة راجعة من عميل: هترجع المخزن والفلوس ترجعله أو تتخصم من حسابه', cart: 'مرتجع البيع', submit: 'تسجيل المرتجع', receipt: 'مرتجع بيع' },
  purchase_return: { page: 'مرتجع شراء', subtitle: 'بضاعة راجعة لمورد: هتخرج من المخزن وقيمتها ترجعلك أو تتخصم من حسابه', cart: 'مرتجع الشراء', submit: 'تسجيل المرتجع', receipt: 'مرتجع شراء' },
};

export default function InvoiceBuilder({ kind }: { kind: InvoiceKind }) {
  const session = useSession();
  const isSale = kind === 'sale' || kind === 'sale_return';
  const isReturn = kind === 'sale_return' || kind === 'purchase_return';
  const titles = TITLES[kind];
  const [search, setSearch] = useState('');
  const [cart, setCart] = useState<CartLine[]>([]);
  const [settlement, setSettlement] = useState<'cash' | 'credit'>('cash');
  const [partyId, setPartyId] = useState('');
  const [businessDate, setBusinessDate] = useState(todayIso());
  const [dueDate, setDueDate] = useState(addDaysIso(todayIso(), 30));
  const [invoiceDiscountType, setInvoiceDiscountType] = useState<'none' | 'percent' | 'amount'>('none');
  const [invoiceDiscountValue, setInvoiceDiscountValue] = useState('');
  const [tableTax, setTableTax] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [posted, setPosted] = useState<{ invoice: PostedInvoice; lines: CartLine[]; offline?: boolean } | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  const { state, reload } = useLoad(async () => {
    const [items, parties, positions] = await Promise.all([
      get<Array<{ id: string }>>('/items'),
      get<Party[]>(`/parties?kind=${isSale ? 'customer' : 'supplier'}`),
      get<StockPosition[]>(`/stock/positions?warehouse_id=${session.warehouseId}`),
    ]);
    const all = await Promise.all(items.map((item) => get<ItemDetail>(`/items/${item.id}`)));
    const details = isReturn ? all : all.filter((d) => d.item.is_active);
    return { details, parties: parties.filter((party) => party.is_active), positions };
  }, [kind, session.warehouseId]);

  const filtered = useMemo(() => {
    if (state.status !== 'ready') return [];
    const term = search.trim().toLowerCase();
    if (!term) return state.data.details;
    return state.data.details.filter(
      (detail) =>
        detail.item.name.toLowerCase().includes(term) ||
        detail.item.sku.toLowerCase().includes(term) ||
        detail.units.some((u) => u.barcode === term),
    );
  }, [state, search]);

  const totals = useMemo(
    () =>
      previewTotals(
        cart.map((line) => ({
          quantity: line.quantity,
          unitPrice: line.unitPrice,
          discountType: line.discountType,
          discountValue: line.discountValue,
          taxRatePercent: line.detail.item.tax_rate_percent,
          priceIncludesTax: line.detail.item.price_includes_tax,
        })),
        invoiceDiscountType,
        invoiceDiscountValue,
        tableTax,
      ),
    [cart, invoiceDiscountType, invoiceDiscountValue, tableTax],
  );

  function addToCart(detail: ItemDetail, unitName?: string) {
    const unit = unitName ?? detail.item.base_unit_name;
    setCart((lines) => {
      const existing = lines.find((l) => l.detail.item.id === detail.item.id && l.unitName === unit);
      if (existing) {
        return lines.map((l) =>
          l.key === existing.key
            ? { ...l, quantity: new Decimal(l.quantity || '0').plus(1).toString() }
            : l,
        );
      }
      return [
        ...lines,
        {
          key: nextKey++,
          detail,
          unitName: unit,
          quantity: '1',
          unitPrice: isSale ? defaultPrice(detail, unit) : '',
          discountType: 'none',
          discountValue: '',
        },
      ];
    });
  }

  function onSearchEnter(event: React.KeyboardEvent) {
    if (event.key !== 'Enter' || state.status !== 'ready') return;
    event.preventDefault();
    const term = search.trim();
    // Barcode scanners type the code then Enter: exact barcode wins.
    for (const detail of state.data.details) {
      const unit = detail.units.find((u) => u.barcode === term);
      if (unit) {
        addToCart(detail, unit.name);
        setSearch('');
        return;
      }
    }
    if (filtered.length === 1) {
      addToCart(filtered[0]);
      setSearch('');
    }
  }

  function updateLine(key: number, patch: Partial<CartLine>) {
    setCart((lines) => lines.map((l) => (l.key === key ? { ...l, ...patch } : l)));
  }

  async function submit() {
    setError(null);
    if (cart.length === 0) {
      setError('ضيف صنف واحد على الأقل');
      return;
    }
    if (settlement === 'credit' && !partyId) {
      setError(isSale ? 'اختار العميل للتعامل الآجل' : 'اختار المورد للتعامل الآجل');
      return;
    }
    if (cart.some((l) => !l.unitPrice || new Decimal(l.quantity || '0').lte(0))) {
      setError('راجع الكميات والأسعار: كل سطر لازم كمية وسعر');
      return;
    }
    const payload = {
      company_id: session.me.company_id,
      branch_id: session.branchId,
      warehouse_id: session.warehouseId,
      party_id: partyId || null,
      invoice_type: kind,
      device_id: deviceId(),
      business_date: businessDate,
      due_date: settlement === 'credit' && !isReturn ? dueDate : null,
      settlement,
      invoice_discount: { type: invoiceDiscountType, value: invoiceDiscountValue || '0' },
      table_tax_percent: tableTax || '0',
      lines: cart.map((line) => ({
        item_id: line.detail.item.id,
        description: null,
        unit_name: line.unitName,
        quantity_in_unit: line.quantity,
        unit_price: line.unitPrice,
        discount: { type: line.discountType, value: line.discountValue || '0' },
        tax_rate_percent: null,
        price_includes_tax: null,
      })),
    };
    const finish = (invoice: PostedInvoice, offline: boolean) => {
      setPosted({ invoice, lines: cart, offline });
      setCart([]);
      setInvoiceDiscountType('none');
      setInvoiceDiscountValue('');
      setTableTax('');
      searchRef.current?.focus();
    };
    setBusy(true);
    try {
      const invoice = await post<PostedInvoice>('/invoices', payload);
      finish(invoice, false);
      if (invoice.credit_warning) {
        session.toast('تنبيه: العميل تجاوز حد الائتمان', 'error');
      }
      void reload();
    } catch (err) {
      if (kind === 'sale' && err instanceof ApiError && err.status === 0) {
        // Offline sale: queue it, print a local receipt, sync later.
        const queued = queueSale(payload);
        finish(
          {
            invoice_id: queued.client_uuid,
            document_number: queued.local_number,
            sequence: 0,
            gross: totals.gross.toString(),
            discount: totals.discount.toString(),
            invoice_discount: totals.invoiceDiscount.toString(),
            net: totals.net.toString(),
            tax: totals.tax.toString(),
            table_tax: totals.tableTax.toString(),
            total: totals.total.toString(),
            cogs_total: '0',
            credit_warning: false,
          },
          true,
        );
        session.toast('اتسجلت أوفلاين وهتتزامن أول ما النت يرجع');
      } else if (err instanceof ApiError && err.status === 0) {
        setError('مفيش اتصال بالسيرفر: العملية دي محتاجة نت، البيع بس اللي بيشتغل أوفلاين');
      } else {
        setError(err instanceof Error ? err.message : 'مشكلة في تسجيل الفاتورة');
      }
    } finally {
      setBusy(false);
    }
  }

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const positionOf = (itemId: string) =>
    state.data.positions.find((p) => p.item_id === itemId);
  const partyName = state.data.parties.find((p) => p.id === partyId)?.name;

  return (
    <div>
      <PageHeader
        title={titles.page}
        subtitle={titles.subtitle}
      />

      <div className="grid items-start gap-4 xl:grid-cols-[1fr_430px]">
        {/* Products */}
        <section className="card p-4">
          <div className="relative mb-4">
            <Search className="pointer-events-none absolute start-3 top-1/2 h-5 w-5 -translate-y-1/2 text-stone-400" />
            <input
              ref={searchRef}
              autoFocus
              className="input !py-3 !ps-10 text-base"
              placeholder="ابحث بالاسم أو الكود أو امسح الباركود ثم Enter…"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              onKeyDown={onSearchEnter}
            />
          </div>
          {filtered.length === 0 ? (
            <Empty
              title={state.data.details.length === 0 ? 'لسه مفيش أصناف' : 'مفيش صنف مطابق'}
              hint={state.data.details.length === 0 ? 'ضيف أصناف من شاشة الأصناف الأول' : undefined}
            />
          ) : (
            <div className="overflow-hidden rounded-2xl border border-stone-200">
              <div className="flex items-center gap-3 border-b border-stone-200 bg-stone-50 px-3.5 py-2 text-[13px] font-bold text-stone-500">
                <span className="w-14 shrink-0 text-center">الكود</span>
                <span className="flex-1">الصنف</span>
                <span className="w-24 shrink-0 text-center">المتاح</span>
                <span className="w-24 shrink-0 text-end">السعر</span>
              </div>
              <div className="max-h-[520px] divide-y divide-stone-100 overflow-y-auto">
                {filtered.map((detail) => {
                  const position = positionOf(detail.item.id);
                  const basePrice = defaultPrice(detail, detail.item.base_unit_name);
                  const stockQty = new Decimal(position?.quantity ?? '0');
                  const inCartQty = cart
                    .filter((l) => l.detail.item.id === detail.item.id)
                    .reduce((sum, l) => sum.plus(l.quantity || '0'), new Decimal(0));
                  return (
                    <button
                      key={detail.item.id}
                      onClick={() => addToCart(detail)}
                      className={`flex w-full items-center gap-3 px-3.5 py-2.5 text-start transition-colors hover:bg-brand-50/70 active:bg-brand-50 ${
                        inCartQty.gt(0) ? 'bg-brand-50' : 'bg-white'
                      }`}
                    >
                      <span
                        className="w-14 shrink-0 rounded-lg bg-stone-100 py-1 text-center text-[15px] font-extrabold tabular-nums text-stone-700"
                        dir="ltr"
                      >
                        {detail.item.sku}
                      </span>
                      <span className="min-w-0 flex-1 truncate text-[15px] font-bold">
                        {detail.item.name}
                        {!detail.item.is_active && (
                          <span className="ms-2 rounded bg-stone-200 px-1.5 py-0.5 text-xs font-bold text-stone-500">معطل</span>
                        )}
                        {inCartQty.gt(0) && (
                          <span className="ms-2 rounded-full bg-brand-700 px-2 py-0.5 text-xs font-bold text-white tabular-nums">
                            في السلة {qty(inCartQty.toString())}
                          </span>
                        )}
                      </span>
                      <span className="w-24 shrink-0 text-center text-sm tabular-nums">
                        {detail.item.track_stock ? (
                          <>
                            <b
                              className={
                                stockQty.lt(0)
                                  ? 'text-brick'
                                  : stockQty.eq(0)
                                    ? 'font-semibold text-stone-300'
                                    : 'text-ink'
                              }
                            >
                              {qty(stockQty.toString())}
                            </b>{' '}
                            <span className="text-stone-400">{detail.item.base_unit_name}</span>
                          </>
                        ) : (
                          <span className="text-stone-300">—</span>
                        )}
                      </span>
                      <span className="w-24 shrink-0 text-end text-[15px] font-extrabold tabular-nums text-brand-700">
                        {basePrice ? money(basePrice) : 'بدون سعر'}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </section>

        {/* Cart */}
        <section className="card sticky top-4 p-4">
          <h2 className="mb-3 flex items-center gap-2 font-bold">
            <ShoppingCart className="h-5 w-5 text-brand-700" />
            {titles.cart}
            {cart.length > 0 && (
              <span className="rounded-full bg-brand-50 px-2 py-0.5 text-xs font-bold text-brand-700">
                {cart.length} سطر
              </span>
            )}
          </h2>

          {cart.length === 0 ? (
            <Empty title="السلة فاضية" hint="اختار صنف من القائمة أو امسح باركود" />
          ) : (
            <ul className="max-h-[340px] space-y-3 overflow-y-auto pe-1">
              {cart.map((line) => (
                <li key={line.key} className="rounded-2xl border border-stone-200 p-3">
                  <div className="flex items-start justify-between gap-2">
                    <p className="flex items-center gap-2 font-bold leading-snug">
                      <span
                        className="rounded-md bg-stone-100 px-1.5 py-0.5 text-[13px] font-extrabold tabular-nums text-stone-600"
                        dir="ltr"
                      >
                        {line.detail.item.sku}
                      </span>
                      {line.detail.item.name}
                    </p>
                    <button
                      aria-label="حذف السطر"
                      className="rounded-lg p-1 text-stone-400 hover:bg-red-50 hover:text-brick"
                      onClick={() => setCart((lines) => lines.filter((l) => l.key !== line.key))}
                    >
                      <Trash2 className="h-4 w-4" />
                    </button>
                  </div>
                  <div className="mt-2.5 grid grid-cols-[128px_1fr_112px] items-end gap-2">
                    <label className="block">
                      <span className="mb-1 block text-[12px] font-bold text-stone-400">الكمية</span>
                      <div className="flex items-center rounded-lg border border-stone-300">
                        <button
                          className="px-2 py-1.5 text-stone-500 hover:text-brand-700"
                          aria-label="إنقاص الكمية"
                          onClick={() =>
                            updateLine(line.key, {
                              quantity: Decimal.max(new Decimal(line.quantity || '0').minus(1), 0).toString(),
                            })
                          }
                        >
                          <Minus className="h-4 w-4" />
                        </button>
                        <input
                          className="w-full min-w-0 text-center text-[15px] font-extrabold tabular-nums outline-none" dir="ltr"
                          type="number"
                          min="0"
                          step="any"
                          value={line.quantity}
                          onChange={(e) => updateLine(line.key, { quantity: e.target.value })}
                          aria-label="الكمية"
                        />
                        <button
                          className="px-2 py-1.5 text-stone-500 hover:text-brand-700"
                          aria-label="زيادة الكمية"
                          onClick={() =>
                            updateLine(line.key, {
                              quantity: new Decimal(line.quantity || '0').plus(1).toString(),
                            })
                          }
                        >
                          <Plus className="h-4 w-4" />
                        </button>
                      </div>
                    </label>
                    <label className="block">
                      <span className="mb-1 block text-[12px] font-bold text-stone-400">الوحدة</span>
                      <select
                        className="input !py-1.5"
                        value={line.unitName}
                        onChange={(e) => {
                          const unitName = e.target.value;
                          updateLine(line.key, {
                            unitName,
                            unitPrice: isSale ? defaultPrice(line.detail, unitName) : line.unitPrice,
                          });
                        }}
                        aria-label="الوحدة"
                      >
                        {line.detail.units.map((unit) => (
                          <option key={unit.id} value={unit.name}>
                            {unit.name}
                          </option>
                        ))}
                      </select>
                    </label>
                    <label className="block">
                      <span className="mb-1 block text-[12px] font-bold text-stone-400">سعر الوحدة</span>
                      <input
                        className="input !py-1.5 text-center font-extrabold tabular-nums" dir="ltr"
                        type="number"
                        min="0"
                        step="any"
                        value={line.unitPrice}
                        onChange={(e) => updateLine(line.key, { unitPrice: e.target.value })}
                        placeholder="السعر"
                        aria-label="سعر الوحدة"
                      />
                    </label>
                  </div>
                  <div className="mt-2 flex items-center gap-2 text-[13px]">
                    <select
                      className="input !w-auto !py-1 text-[13px]"
                      value={line.discountType}
                      onChange={(e) =>
                        updateLine(line.key, {
                          discountType: e.target.value as CartLine['discountType'],
                        })
                      }
                      aria-label="نوع خصم السطر"
                    >
                      <option value="none">بدون خصم</option>
                      <option value="percent">خصم %</option>
                      <option value="amount">خصم مبلغ</option>
                    </select>
                    {line.discountType !== 'none' && (
                      <input
                        className="input !w-24 !py-1 text-center"
                        type="number"
                        min="0"
                        step="any"
                        value={line.discountValue}
                        onChange={(e) => updateLine(line.key, { discountValue: e.target.value })}
                        aria-label="قيمة الخصم"
                      />
                    )}
                    <span className="ms-auto font-bold">
                      {money(new Decimal(line.quantity || '0').times(line.unitPrice || '0'))}
                    </span>
                  </div>
                </li>
              ))}
            </ul>
          )}

          <div className="mt-4 space-y-3 border-t border-stone-100 pt-4">
            <div className="grid grid-cols-2 gap-2">
              <div className="grid grid-cols-2 rounded-xl bg-stone-200/60 p-1 text-sm font-semibold">
                {(
                  [
                    ['cash', isReturn ? 'رد نقدي' : 'نقدي'],
                    ['credit', isReturn ? 'خصم حساب' : 'آجل'],
                  ] as const
                ).map(([value, label]) => (
                  <button
                    key={value}
                    onClick={() => setSettlement(value)}
                    className={`rounded-lg py-1.5 ${settlement === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <input
                type="date"
                className="input"
                value={businessDate}
                onChange={(e) => setBusinessDate(e.target.value)}
                aria-label="تاريخ الفاتورة"
              />
            </div>

            <Field label={isSale ? 'العميل' : 'المورد'}>
              <select className="input" value={partyId} onChange={(e) => setPartyId(e.target.value)}>
                <option value="">{settlement === 'credit' ? 'اختر…' : 'بدون (نقدي)'}</option>
                {state.data.parties.map((party) => (
                  <option key={party.id} value={party.id}>
                    {party.name}
                  </option>
                ))}
              </select>
            </Field>

            {settlement === 'credit' && !isReturn && (
              <Field label="تاريخ الاستحقاق">
                <input type="date" className="input" value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
              </Field>
            )}

            <div className="grid grid-cols-[1fr_110px] gap-2">
              <select
                className="input"
                value={invoiceDiscountType}
                onChange={(e) => setInvoiceDiscountType(e.target.value as typeof invoiceDiscountType)}
                aria-label="خصم الفاتورة"
              >
                <option value="none">بدون خصم فاتورة</option>
                <option value="percent">خصم فاتورة %</option>
                <option value="amount">خصم فاتورة مبلغ</option>
              </select>
              <input
                className="input text-center"
                type="number"
                min="0"
                step="any"
                disabled={invoiceDiscountType === 'none'}
                value={invoiceDiscountValue}
                onChange={(e) => setInvoiceDiscountValue(e.target.value)}
                placeholder="القيمة"
                aria-label="قيمة خصم الفاتورة"
              />
            </div>

            <dl className="space-y-1.5 rounded-2xl bg-paper p-3.5 text-sm">
              <div className="flex justify-between">
                <dt className="text-stone-500">قبل الضريبة</dt>
                <dd className="font-semibold">{money(totals.net)}</dd>
              </div>
              <div className="flex justify-between">
                <dt className="text-stone-500">ضريبة القيمة المضافة</dt>
                <dd className="font-semibold">{money(totals.tax)}</dd>
              </div>
              {totals.invoiceDiscount.gt(0) && (
                <div className="flex justify-between">
                  <dt className="text-stone-500">خصم الفاتورة</dt>
                  <dd className="font-semibold text-brand-700">-{money(totals.invoiceDiscount)}</dd>
                </div>
              )}
              <div className="flex items-center justify-between border-t border-stone-200 pt-2">
                <dt className="text-base font-bold">الإجمالي</dt>
                <dd className="text-2xl font-bold text-brand-800">{money(totals.total)}</dd>
              </div>
            </dl>

            {error && (
              <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">
                {error}
              </p>
            )}

            <button
              className="btn-amber w-full !py-3.5 text-base"
              disabled={busy || cart.length === 0}
              onClick={submit}
            >
              {busy ? 'جاري التسجيل…' : titles.submit}
            </button>
            <p className="text-center text-xs text-stone-400">
              الإجمالي المعروض حساب مبدئي، والمبلغ النهائي من السيرفر بعد التسجيل
            </p>
          </div>
        </section>
      </div>

      {posted && (
        <Modal title="اتسجلت الفاتورة" onClose={() => setPosted(null)}>
          <div id="receipt" className="mx-auto max-w-[80mm] text-sm">
            <p className="text-center text-lg font-bold">دكان</p>
            <p className="text-center text-stone-500">
              {titles.receipt} — {posted.invoice.document_number}
            </p>
            <p className="text-center text-stone-500">{businessDate}</p>
            {posted.offline && (
              <p className="mt-1 rounded bg-amber-50 px-2 py-1 text-center text-xs font-semibold text-amber-800">
                فاتورة أوفلاين — هتتزامن برقم رسمي لما النت يرجع
              </p>
            )}
            {partyName && <p className="mt-1 text-center">{isSale ? 'العميل' : 'المورد'}: {partyName}</p>}
            <table className="mt-3 w-full">
              <tbody>
                {posted.lines.map((line) => (
                  <tr key={line.key} className="border-b border-dashed border-stone-200">
                    <td className="py-1.5">
                      {line.detail.item.name}
                      <span className="block text-xs text-stone-500">
                        {qty(line.quantity)} {line.unitName} × {money(line.unitPrice)}
                      </span>
                    </td>
                    <td className="py-1.5 text-end font-semibold">
                      {money(new Decimal(line.quantity || '0').times(line.unitPrice || '0'))}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            <dl className="mt-3 space-y-1">
              <div className="flex justify-between">
                <dt>قبل الضريبة</dt>
                <dd>{money(posted.invoice.net)}</dd>
              </div>
              <div className="flex justify-between">
                <dt>الضريبة</dt>
                <dd>{money(posted.invoice.tax)}</dd>
              </div>
              {new Decimal(posted.invoice.invoice_discount).gt(0) && (
                <div className="flex justify-between">
                  <dt>خصم الفاتورة</dt>
                  <dd>-{money(posted.invoice.invoice_discount)}</dd>
                </div>
              )}
              <div className="flex justify-between border-t border-stone-300 pt-1.5 text-base font-bold">
                <dt>الإجمالي</dt>
                <dd>{money(posted.invoice.total)}</dd>
              </div>
              <div className="flex justify-between">
                <dt>طريقة الدفع</dt>
                <dd>{settlement === 'cash' ? 'نقدي' : 'آجل'}</dd>
              </div>
            </dl>
            <p className="mt-3 text-center text-xs text-stone-500">شكرًا لتعاملكم معنا</p>
          </div>
          <div className="mt-5 flex gap-2">
            <button className="btn-primary flex-1" onClick={() => window.print()}>
              <Printer className="h-4 w-4" />
              طباعة الريسيت
            </button>
            <button className="btn-ghost" onClick={() => setPosted(null)}>
              فاتورة جديدة
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}
