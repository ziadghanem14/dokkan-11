import { Banknote, CheckCircle2, ChevronDown, History, Landmark, Minus, Plus, Search, ShoppingCart, Star, StickyNote, Trash2, Wallet } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ApiError,
  get,
  post,
  type ItemDetail,
  type Party,
  type PostedInvoice,
  type StockPosition,
} from '../api';
import { Empty, ErrorBox, Field, Loading, PageHeader } from '../components/ui';
import { useSession } from '../context';
import {
  Decimal,
  addDaysIso,
  evalExpression,
  money,
  normalizeSearch,
  previewTotals,
  qty,
  safeDecimal,
  todayIso,
} from '../format';
import { useLoad } from '../hooks';
import { deviceId, queueSale } from '../offline';
import { playSuccessSound } from '../prefs';
import RecentInvoices, { type RecentInvoiceDetail } from './RecentInvoices';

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

function defaultPrice(detail: ItemDetail, unitName: string, priceList = 'retail'): string {
  const unit = detail.units.find((u) => u.name === unitName);
  if (priceList !== 'retail' && unit) {
    const listed = detail.prices?.find((price) => price.list_type === priceList);
    if (listed) return new Decimal(listed.price).times(unit.factor_to_base).toString();
  }
  if (unit?.selling_price) return unit.selling_price;
  const base = detail.units.find((u) => u.is_base);
  if (base?.selling_price && unit) {
    return new Decimal(base.selling_price).times(unit.factor_to_base).toString();
  }
  return '';
}

const CATEGORY_COLORS = ['#0C5B4C', '#D98E1B', '#2563EB', '#9333EA', '#B3402A', '#0891B2', '#65A30D', '#DB2777'];
function categoryColor(category: string): string {
  let hash = 0;
  for (const ch of category) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
  return CATEGORY_COLORS[hash % CATEGORY_COLORS.length];
}

type InvoiceKind = 'sale' | 'purchase' | 'sale_return' | 'purchase_return';

const TITLES: Record<InvoiceKind, { page: string; subtitle: string; cart: string; submit: string; receipt: string }> = {
  sale: { page: 'نقطة البيع', subtitle: 'ابحث بالاسم أو الرمز أو اقرأ الرمز الشريطي بالماسح، والسلة على اليسار — F2 للبحث، F4 لفاتورة جديدة، F9 للإتمام', cart: 'فاتورة البيع', submit: 'تسجيل البيع', receipt: 'فاتورة بيع' },
  purchase: { page: 'فاتورة شراء', subtitle: 'استلم بضاعة من مورد وأدخلها المخزن بتكلفتها', cart: 'فاتورة الشراء', submit: 'تسجيل الشراء ودخول المخزن', receipt: 'فاتورة شراء' },
  sale_return: { page: 'مرتجع بيع', subtitle: 'بضاعة مرتجعة من عميل: ستعود إلى المخزن وتعود النقود إليه أو تُخصم من حسابه', cart: 'مرتجع البيع', submit: 'تسجيل المرتجع', receipt: 'مرتجع بيع' },
  purchase_return: { page: 'مرتجع شراء', subtitle: 'بضاعة مرتجعة إلى مورد: ستخرج من المخزن وتعود قيمتها إليك أو تُخصم من حسابه', cart: 'مرتجع الشراء', submit: 'تسجيل المرتجع', receipt: 'مرتجع شراء' },
};

export default function InvoiceBuilder({
  kind,
  onCartSummary,
  onSubmitted,
  active = true,
}: {
  kind: InvoiceKind;
  onCartSummary?: (count: number, total: string) => void;
  onSubmitted?: () => void;
  /** Only the visible invoice tab may answer F2/F9; hidden tabs stay
   *  mounted to keep their carts and must not submit. */
  active?: boolean;
}) {
  const session = useSession();
  const isSale = kind === 'sale' || kind === 'sale_return';
  // Cashiers sell at the system price only: the price field, discounts
  // and wholesale lists unlock only with price_override (owner/admin).
  // The server enforces the same rule; this just hides dead controls.
  const canOverridePrice =
    session.me.role !== 'cashier' &&
    (!session.me.permissions || session.me.permissions.includes('price_override'));
  const priceLocked = isSale && !canOverridePrice;
  // Cashier sale screen is review-and-sell only: date, settlement,
  // payment method, customer and note stay at their defaults
  // (today / cash / cash / no customer / no note) and are not shown.
  const hideCashierFooter = kind === 'sale' && session.me.role === 'cashier';
  const isReturn = kind === 'sale_return' || kind === 'purchase_return';
  const titles = TITLES[kind];
  const [search, setSearch] = useState('');
  const [favorites, setFavorites] = useState<string[]>(() => {
    try {
      return JSON.parse(localStorage.getItem('dokkan.favorites') ?? '[]') as string[];
    } catch {
      return [];
    }
  });
  function toggleFavorite(id: string) {
    setFavorites((prev) => {
      const next = prev.includes(id) ? prev.filter((f) => f !== id) : [...prev, id];
      localStorage.setItem('dokkan.favorites', JSON.stringify(next));
      return next;
    });
  }
  const [cart, setCart] = useState<CartLine[]>([]);
  const [settlement, setSettlement] = useState<'cash' | 'credit'>('cash');
  const [paymentMethod, setPaymentMethod] = useState<'cash' | 'wallet' | 'bank'>('cash');
  const [partyId, setPartyId] = useState('');
  const [salesRep, setSalesRep] = useState('');
  const [note, setNote] = useState('');
  const [category, setCategory] = useState('');
  const [priceList, setPriceList] = useState<'retail' | 'wholesale' | 'half_wholesale'>('retail');
  const [tendered, setTendered] = useState('');
  const [showRecent, setShowRecent] = useState(false);
  const [expandedLine, setExpandedLine] = useState<number | null>(null);
  const [showNote, setShowNote] = useState(false);
  const [businessDate, setBusinessDate] = useState(todayIso());
  const [dueDate, setDueDate] = useState(addDaysIso(todayIso(), 30));
  const [invoiceDiscountType, setInvoiceDiscountType] = useState<'none' | 'percent' | 'amount'>('none');
  const [invoiceDiscountValue, setInvoiceDiscountValue] = useState('');
  const [tableTax, setTableTax] = useState('');
  const [additionType, setAdditionType] = useState<'percent' | 'amount'>('percent');
  const [additionValue, setAdditionValue] = useState('');
  const [error, setError] = useState<string | null>(null);
  // Return opened from an original invoice in sales history: the
  // server caps returned quantities at that invoice's lines.
  const [originalInvoiceId] = useState<string | null>(() => {
    if (!isReturn) return null;
    try {
      const raw = sessionStorage.getItem('dokkan.pending_return');
      if (!raw) return null;
      const pending = JSON.parse(raw) as { id: string; kind: string };
      return pending.kind === kind ? pending.id : null;
    } catch {
      return null;
    }
  });
  const [busy, setBusy] = useState(false);
  const [success, setSuccess] = useState<{
    total: string;
    number: string;
    offline?: boolean;
    change?: string;
    receipt?: { name: string; quantity: string; unitPrice: string }[];
    method?: string;
  } | null>(null);

  // Success popup dismisses itself; no button press between sales.
  useEffect(() => {
    if (!success) return;
    const timer = setTimeout(() => setSuccess(null), success.change && new Decimal(success.change).gt(0) ? 4000 : 2000);
    return () => clearTimeout(timer);
  }, [success]);
  // Advanced mode off: wholesale lists and sales rep disappear, so
  // make sure a previously chosen one does not silently stay applied.
  useEffect(() => {
    if (!session.advanced) {
      setPriceList('retail');
      setSalesRep('');
      setNote('');
    }
  }, [session.advanced]);
  const searchRef = useRef<HTMLInputElement>(null);

  // Keyboard flow at the till: F2 search, F9 submit. Enter in the
  // tendered field submits too (wired on that input).
  useEffect(() => {
    if (!active) return;
    function onKey(event: KeyboardEvent) {
      if (session.locked) return;
      if (event.key === 'F2') {
        event.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      } else if (event.key === 'F9') {
        event.preventDefault();
        void submitRef.current();
      }
    }
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [active, session.locked]);

  const { state, reload } = useLoad(async () => {
    const [all, parties, positions, reps, bestSellers] = await Promise.all([
      get<ItemDetail[]>('/items/details'),
      get<Party[]>(`/parties?kind=${isSale ? 'customer' : 'supplier'}`),
      get<StockPosition[]>(`/stock/positions?warehouse_id=${session.warehouseId}`),
      get<string[]>('/reps').catch(() => [] as string[]),
      kind === 'sale'
        ? get<Array<{ item_id: string }>>('/reports/best-sellers?days=30').catch(() => [])
        : Promise.resolve([] as Array<{ item_id: string }>),
    ]);
    const details = isReturn ? all : all.filter((d) => d.item.is_active);
    return { details, parties: parties.filter((party) => party.is_active), positions, reps, bestRank: new Map(bestSellers.map((b, i) => [b.item_id, i])) };
  }, [kind, session.warehouseId]);

  // Cart survives navigation/refresh: saved per invoice kind on this
  // device, restored once item details load, cleared on submit.
  const cartStorageKey = `dokkan.cart.${kind}`;
  const [cartRestored, setCartRestored] = useState(false);
  useEffect(() => {
    if (state.status !== 'ready' || cartRestored) return;
    setCartRestored(true);
    try {
      const raw = localStorage.getItem(cartStorageKey);
      if (!raw) return;
      const saved = JSON.parse(raw) as Array<{
        itemId: string;
        unitName: string;
        quantity: string;
        unitPrice: string;
      }>;
      const lines: CartLine[] = [];
      for (const entry of saved) {
        const detail = state.data.details.find((d) => d.item.id === entry.itemId);
        if (!detail) continue;
        lines.push({
          key: nextKey++,
          detail,
          unitName: entry.unitName,
          quantity: entry.quantity,
          unitPrice: priceLocked
            ? defaultPrice(detail, entry.unitName)
            : entry.unitPrice,
          discountType: 'none',
          discountValue: '',
        });
      }
      if (lines.length > 0) setCart(lines);
    } catch {
      // Corrupt saved cart: start empty rather than crash the till.
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state.status]);
  useEffect(() => {
    if (!cartRestored) return;
    if (cart.length === 0) {
      localStorage.removeItem(cartStorageKey);
    } else {
      localStorage.setItem(
        cartStorageKey,
        JSON.stringify(
          cart.map((line) => ({
            itemId: line.detail.item.id,
            unitName: line.unitName,
            quantity: line.quantity,
            unitPrice: line.unitPrice,
          })),
        ),
      );
    }
  }, [cart, cartRestored, cartStorageKey]);

  const categories = useMemo(() => {
    if (state.status !== 'ready') return [];
    return [...new Set(state.data.details.map((d) => d.item.category).filter(Boolean))].sort();
  }, [state]);

  const filtered = useMemo(() => {
    if (state.status !== 'ready') return [];
    const term = normalizeSearch(search);
    const rank = (id: string) => state.data.bestRank.get(id) ?? Number.MAX_SAFE_INTEGER;
    return state.data.details
      .filter(
        (detail) =>
          (!category || detail.item.category === category) &&
          (!term ||
            normalizeSearch(detail.item.name).includes(term) ||
            normalizeSearch(detail.item.sku).includes(term) ||
            detail.units.some((u) => u.barcode === term)),
      )
      .sort(
        (a, b) =>
          Number(favorites.includes(b.item.id)) - Number(favorites.includes(a.item.id)) ||
          rank(a.item.id) - rank(b.item.id) ||
          a.item.name.localeCompare(b.item.name, 'ar'),
      );
  }, [state, search, category, favorites]);

  const additionPercent =
    additionType === 'percent'
      ? additionValue
      : (() => {
          const base = cart.reduce(
            (sum, line) => sum.plus(safeDecimal(line.quantity).times(safeDecimal(line.unitPrice))),
            new Decimal(0),
          );
          return base.gt(0) && additionValue
            ? safeDecimal(additionValue).div(base).times(100).toDecimalPlaces(6).toString()
            : '';
        })();

  const totals = useMemo(
    () =>
      previewTotals(
        cart.map((line) => ({
          quantity: evalExpression(line.quantity) ?? '0',
          unitPrice: evalExpression(line.unitPrice, 2) ?? '0',
          discountType: line.discountType,
          discountValue: line.discountValue,
          // The shop charges no tax; price on the tile is the price paid.
          taxRatePercent: '0',
          priceIncludesTax: false,
        })),
        invoiceDiscountType,
        invoiceDiscountValue,
        kind === 'purchase' ? additionPercent : tableTax,
      ),
    [cart, invoiceDiscountType, invoiceDiscountValue, tableTax, additionPercent, kind],
  );

  useEffect(() => {
    onCartSummary?.(cart.length, totals.total.toString());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cart.length, totals.total.toString()]);

  useEffect(() => {
    submitRef.current = submit;
  });

  function addToCart(detail: ItemDetail, unitName?: string) {
    const unit = unitName ?? detail.item.base_unit_name;
    setCart((lines) => {
      // Purchases: the same item can arrive in several batches at
      // different prices on one invoice, so every add is its own
      // line with its own editable price. Sales/returns merge.
      const existing =
        kind === 'purchase'
          ? undefined
          : lines.find((l) => l.detail.item.id === detail.item.id && l.unitName === unit);
      if (existing) {
        return lines.map((l) =>
          l.key === existing.key
            ? { ...l, quantity: safeDecimal(l.quantity).plus(1).toString() }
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
          unitPrice: isSale ? defaultPrice(detail, unit, priceList) : '',
          discountType: 'none',
          discountValue: '',
        },
      ];
    });
  }

  /** Tile counter minus: step the base-unit line down, removing it at zero.
   * Purchases hold several lines per item: step the last one down so
   * earlier priced batches stay untouched. */
  function decrementFromCart(detail: ItemDetail) {
    setCart((lines) => {
      const matches = lines.filter((l) => l.detail.item.id === detail.item.id);
      const target =
        kind === 'purchase'
          ? [...matches].reverse().find((l) => l.unitName === detail.item.base_unit_name) ??
            matches[matches.length - 1]
          : matches.find((l) => l.unitName === detail.item.base_unit_name) ?? matches[0];
      if (!target) return lines;
      const next = safeDecimal(target.quantity).minus(1);
      if (next.lte(0)) return lines.filter((l) => l.key !== target.key);
      return lines.map((l) => (l.key === target.key ? { ...l, quantity: next.toString() } : l));
    });
  }

  function onSearchEnter(event: React.KeyboardEvent) {
    if (event.key !== 'Enter' || state.status !== 'ready') return;
    event.preventDefault();
    const term = search.trim();
    // Empty search + Enter (e.g. the Enter that signed in, still
    // repeating as POS mounts and autofocuses) must add nothing.
    if (!term) return;
    // Barcode scanners type the code then Enter: exact barcode wins.
    for (const detail of state.data.details) {
      const unit = detail.units.find((u) => u.barcode === term);
      if (unit) {
        addToCart(detail, unit.name);
        setSearch('');
        return;
      }
    }
    const bySku = state.data.details.find(
      (detail) => detail.item.sku.toLowerCase() === term.toLowerCase(),
    );
    if (bySku) {
      addToCart(bySku);
      setSearch('');
      return;
    }
    if (filtered.length >= 1) {
      addToCart(filtered[0]);
      setSearch('');
    }
  }

  function updateLine(key: number, patch: Partial<CartLine>) {
    setCart((lines) => lines.map((l) => (l.key === key ? { ...l, ...patch } : l)));
  }

  /** Enter in a quantity/price field evaluates the expression in
   * place (100/3 -> 33.33) and moves to the next quantity/price
   * field; it never submits the invoice or adds an item. */
  function onCalcEnter(
    event: React.KeyboardEvent<HTMLInputElement>,
    key: number,
    field: 'quantity' | 'unitPrice',
  ) {
    if (event.key !== 'Enter') return;
    event.preventDefault();
    const value = evalExpression(event.currentTarget.value, field === 'unitPrice' ? 2 : undefined);
    if (value !== null) updateLine(key, { [field]: value });
    const panel = event.currentTarget.closest('.cart-panel');
    const fields = panel
      ? [...panel.querySelectorAll<HTMLInputElement>('input[aria-label="الكمية"], input[aria-label="سعر الوحدة"]:not(:disabled)')]
      : [];
    const next = fields[fields.indexOf(event.currentTarget) + 1];
    if (next) {
      next.focus();
      next.select();
    } else {
      event.currentTarget.select();
    }
  }

  const submitRef = useRef<() => Promise<void>>(async () => {});
  async function submit() {
    setError(null);
    if (cart.length === 0) {
      setError('أضف صنفًا واحدًا على الأقل');
      return;
    }
    if (kind === 'sale' && settlement === 'cash' && tendered && new Decimal(tendered).lt(totals.total)) {
      setError(`العميل دفع ${money(tendered)} والإجمالي ${money(totals.total)}، وينقص ${money(totals.total.minus(tendered))}`);
      return;
    }
    if (settlement === 'credit' && !partyId) {
      setError(isSale ? 'اختر العميل للتعامل الآجل' : 'اختر المورد للتعامل الآجل');
      return;
    }
    if (cart.some((l) => safeDecimal(l.quantity).lte(0))) {
      setError('راجع الكميات: يجب أن تكون كمية كل سطر أكبر من صفر');
      return;
    }
    if (cart.some((l) => safeDecimal(l.unitPrice).lt(0) || (safeDecimal(l.unitPrice).eq(0) && !(isSale && canOverridePrice)))) {
      setError(
        kind === 'purchase' || kind === 'purchase_return'
          ? 'أدخل سعر شراء القطعة (التكلفة) قبل التسجيل. إذا كانت البضاعة لديك أصلًا وأردت إدخالها بصفر، فأدخلها رصيدًا من شاشة الصنف نفسه'
          : 'أدخل سعر بيع القطعة قبل التسجيل، فالسعر صفر لا يصح',
      );
      return;
    }
    const payload = {
      // Idempotency key generated before the first POST: if the server
      // saves but the response is lost, the queued retry carries the
      // same UUID and the server returns the original invoice instead
      // of posting a duplicate.
      client_uuid: crypto.randomUUID(),
      original_invoice_id: originalInvoiceId,
      company_id: session.me.company_id,
      branch_id: session.branchId,
      warehouse_id: session.warehouseId,
      party_id: partyId || null,
      sales_rep: kind === 'sale' && salesRep ? salesRep : null,
      note: note.trim() || null,
      invoice_type: kind,
      device_id: deviceId(),
      business_date: businessDate,
      due_date: settlement === 'credit' && !isReturn ? dueDate : null,
      settlement,
      payment_method: paymentMethod,
      invoice_discount: { type: invoiceDiscountType, value: invoiceDiscountValue || '0' },
      table_tax_percent: (kind === 'purchase' ? additionPercent : tableTax) || '0',
      lines: cart.map((line) => ({
        item_id: line.detail.item.id,
        description: null,
        unit_name: line.unitName,
        quantity_in_unit: evalExpression(line.quantity) ?? line.quantity,
        unit_price: evalExpression(line.unitPrice, 2) ?? line.unitPrice,
        discount: { type: line.discountType, value: line.discountValue || '0' },
        tax_rate_percent: null,
        price_includes_tax: null,
      })),
    };
    const finish = (invoice: PostedInvoice, offline: boolean) => {
      setSuccess({
        receipt: cart.map((line) => ({
          name: line.detail.item.name,
          quantity: line.quantity,
          unitPrice: line.unitPrice,
        })),
        method: paymentMethod,
        total: invoice.total,
        number: invoice.sequence > 0 ? `#${invoice.sequence}` : invoice.document_number,
        offline,
        change:
          kind === 'sale' && settlement === 'cash' && tendered
            ? new Decimal(tendered).minus(invoice.total).toString()
            : undefined,
      });
      setTendered('');
      setCart([]);
      // Reset the sale context too: leaving the customer/credit
      // selected would book the next walk-in cash sale to the
      // previous customer on credit.
      setPartyId('');
      setSettlement('cash');
      setPaymentMethod('cash');
      setSalesRep('');
      setBusinessDate(todayIso());
      setDueDate(addDaysIso(todayIso(), 30));
      setPriceList('retail');
      setInvoiceDiscountType('none');
      setInvoiceDiscountValue('');
      setTableTax('');
      searchRef.current?.focus();
      sessionStorage.removeItem('dokkan.pending_return');
      playSuccessSound();
      onSubmitted?.();
    };
    setBusy(true);
    try {
      // On the online mirror a purchase is queued and posted by the
      // shop PC on its next sync (within minutes).
      if (kind === 'purchase' && session.me.is_mirror) {
        await post('/pending-purchases', payload);
        finish(
          {
            invoice_id: 'pending',
            document_number: 'بانتظار المزامنة',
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
        session.toast('أُرسلت فاتورة الشراء، وستصل إلى جهاز المحل وتُسجَّل خلال دقائق');
        return;
      }
      const invoice = await post<PostedInvoice>('/invoices', payload);
      finish(invoice, false);
      if (invoice.credit_warning) {
        session.toast('تنبيه: العميل تجاوز حد الائتمان', 'error');
      }
      void reload();
    } catch (err) {
      if (kind === 'sale' && err instanceof ApiError && err.status === 0) {
        // Offline sale: queue it, show success, sync later.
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
        session.toast('سُجّلت دون اتصال وستُزامَن فور عودة الإنترنت');
      } else if (err instanceof ApiError && err.status === 0) {
        setError('لا يوجد اتصال بالخادم: هذه العملية تحتاج إلى إنترنت، والبيع وحده يعمل دون اتصال');
      } else {
        setError(err instanceof Error ? err.message : 'مشكلة في تسجيل الفاتورة');
      }
    } finally {
      setBusy(false);
    }
  }

// Desktop: every filtered item fits the grid with no scrolling.
  // Measure the grid box and pick columns/rows whose tiles best fill
  // it; tile content scales down as density rises. Mobile untouched.
  const gridRef = useRef<HTMLDivElement>(null);
  const [gridSize, setGridSize] = useState({ w: 0, h: 0 });
  const [isDesktop, setIsDesktop] = useState(false);
  useEffect(() => {
    const mq = window.matchMedia('(min-width: 1024px)');
    const update = () => setIsDesktop(mq.matches);
    update();
    mq.addEventListener('change', update);
    return () => mq.removeEventListener('change', update);
  }, []);
  useEffect(() => {
    const el = gridRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver((entries) => {
      const r = entries[0].contentRect;
      setGridSize((prev) =>
        Math.abs(prev.w - r.width) < 1 && Math.abs(prev.h - r.height) < 1
          ? prev
          : { w: r.width, h: r.height },
      );
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [filtered.length === 0]);
  const fit = useMemo(() => {
    const n = filtered.length;
    if (!isDesktop || n === 0 || gridSize.w === 0 || gridSize.h === 0) return null;
    const gap = n > 40 ? 6 : n > 20 ? 8 : 12;
    let best = { cols: 3, rows: Math.ceil(n / 3), tileW: 0, tileH: 0, score: -Infinity };
    for (let cols = 1; cols <= n; cols++) {
      const rows = Math.ceil(n / cols);
      const tileW = (gridSize.w - gap * (cols - 1)) / cols;
      const tileH = (gridSize.h - gap * (rows - 1)) / rows;
      if (tileW < 56 || tileH < 40) continue;
      // Prefer tiles near a 1.15 width/height ratio, then larger area;
      // penalise wasted empty cells in the last row.
      const ratioPenalty = Math.abs(Math.log(tileW / tileH / 1.45));
      const waste = cols * rows - n;
      const shortPenalty = tileH < 92 ? (92 - tileH) * 2 : 0;
      const score = Math.min(tileW / 1.45, tileH) - ratioPenalty * 26 - waste * 2 - shortPenalty;
      if (score > best.score) best = { cols, rows, tileW, tileH, score };
    }
    if (best.tileW === 0) {
      const cols = Math.ceil(Math.sqrt(n * (gridSize.w / gridSize.h)));
      best = { cols, rows: Math.ceil(n / cols), tileW: gridSize.w / cols, tileH: gridSize.h / Math.ceil(n / cols), score: 0 };
    }
    // Cap tile size near the ~12-20 item look: a category with two
    // items must not stretch into two giant empty tiles. Capped
    // tiles pack at the top/start of the grid instead of filling it.
    let { cols, rows } = best;
    let tileW = Math.min(best.tileW, 240);
    let tileH = Math.min(best.tileH, 190);
    const capped = tileW < best.tileW - 1 || tileH < best.tileH - 1;
    if (capped) {
      // Re-pack at capped width so few items sit side by side in a
      // row at the top instead of stacking in one column.
      cols = Math.min(n, Math.max(1, Math.floor((gridSize.w + gap) / (240 + gap))));
      rows = Math.ceil(n / cols);
      tileW = Math.min(240, (gridSize.w - gap * (cols - 1)) / cols);
      tileH = Math.min(190, (gridSize.h - gap * (rows - 1)) / rows);
    }
    const pad = tileH >= 128 ? 12 : tileH >= 88 ? 8 : 6;
    const priceFont = tileH >= 150 ? 30 : tileH >= 118 ? 23 : tileH >= 92 ? 18 : tileH >= 70 ? 16 : 14;
    const showTop = tileH >= 118;
    const showMeta = tileH >= 118 && tileW >= 120;
    // Reserve the fixed rows first (category row, meta, price) so a
    // two-line name can never push the price out of the tile: the
    // name font shrinks to whatever height is actually left.
    const nameRoom = tileH - pad * 2 - (showTop ? 34 : 0) - (showMeta ? 18 : 0) - (priceFont * 1.25 + 6);
    const nameFont = Math.max(13, Math.min(24, Math.floor(nameRoom / (2 * 1.35))));
    return {
      ...best,
      cols,
      rows,
      tileW,
      tileH,
      capped,
      gap,
      nameFont,
      priceFont,
      showMeta,
      showTop,
      showBest: tileH >= 118,
      pad,
    };
  }, [filtered.length, gridSize, isDesktop]);

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const data = state.data;
  const positionOf = (itemId: string) =>
    data.positions.find((p) => p.item_id === itemId);

  const canSeeHistory =
    !session.me.permissions || session.me.permissions.includes('sales_history');

  function repeatInvoice(detail: RecentInvoiceDetail) {
    const lines: CartLine[] = [];
    let skipped = 0;
    for (const line of detail.lines) {
      const item = data.details.find((d) => d.item.id === line.item_id);
      const unit = item?.units.find((u) => u.name === line.unit_name);
      if (!item || !unit) {
        skipped += 1;
        continue;
      }
      lines.push({
        key: nextKey++,
        detail: item,
        unitName: line.unit_name,
        quantity: line.quantity_in_unit,
        unitPrice: priceLocked ? defaultPrice(item, line.unit_name) : line.unit_price,
        discountType: 'none',
        discountValue: '',
      });
    }
    if (lines.length === 0) {
      session.toast('أصناف هذه الفاتورة غير موجودة الآن، ولم يُكرَّر شيء', 'error');
      return;
    }
    setCart(lines);
    setShowRecent(false);
    session.toast(
      skipped > 0
        ? `كُرّرت الفاتورة في السلة، وتُخطّي ${skipped} صنف لأنه غير موجود`
        : 'كُرّرت الفاتورة في السلة، راجع وسجّل',
    );
  }

  return (
    <div className="lg:flex lg:h-[calc(100dvh-212px)] lg:min-h-[500px] lg:flex-col">
      <div className={`shrink-0 [&>div]:mb-3 lg:[&>div]:mb-2.5 lg:[&_h1]:text-[20px] lg:[&_p]:hidden lg:[&_button]:!py-1.5 lg:[&_button]:text-[13px] ${kind === 'sale' ? 'lg:hidden' : ''}`}>
      <PageHeader
        title={titles.page}
        subtitle={titles.subtitle}
        actions={
          canSeeHistory ? (
            <button className="btn-outline" onClick={() => setShowRecent(true)}>
              <History className="h-4 w-4" />
              الفواتير السابقة
            </button>
          ) : undefined
        }
      />
      </div>

      {showRecent && (
        <RecentInvoices
          kind={kind}
          onClose={() => setShowRecent(false)}
          onRepeat={repeatInvoice}
        />
      )}

      <div className="grid items-start gap-4 lg:min-h-0 lg:flex-1 lg:items-stretch lg:gap-4 lg:grid-cols-[1fr_292px] lg:[grid-template-rows:minmax(0,1fr)] xl:grid-cols-[1fr_308px]">
        {/* Products */}
        <section className="card flex min-h-0 flex-col overflow-hidden p-4 lg:p-4">
          <div className="lg:flex lg:shrink-0 lg:items-center lg:gap-3">
          <div className="relative mb-3 shrink-0 lg:mb-0 lg:w-[340px] lg:shrink-0">
            <Search className="pointer-events-none absolute start-3 top-1/2 h-5 w-5 -translate-y-1/2 text-stone-400" />
            <input
              ref={searchRef}
              autoFocus
              className="input !py-3 !ps-10 text-base lg:rounded-full lg:!py-2 lg:!ps-11 lg:text-sm"
              placeholder="ابحث بالاسم أو الرمز أو اقرأ الرمز الشريطي بالماسح ثم اضغط Enter…"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              onKeyDown={onSearchEnter}
            />
          </div>
          {(categories.length > 0 || kind === 'sale') && (
            <div className="mb-3 flex shrink-0 flex-wrap items-center gap-1.5 lg:mb-0 lg:min-w-0 lg:flex-1 lg:flex-nowrap lg:overflow-x-auto lg:pb-0.5">
              {categories.length > 0 && (
                <>
                  <button
                    onClick={() => setCategory('')}
                    className={`rounded-full px-3 py-1.5 text-sm font-semibold lg:border lg:px-3 lg:py-1.5 lg:text-[13px] lg:whitespace-nowrap ${!category ? 'bg-brand-700 text-white lg:border-transparent' : 'bg-stone-100 text-stone-600 hover:bg-stone-200 lg:border-stone-200 lg:bg-white lg:hover:border-teal-300 lg:hover:bg-teal-50'}`}
                  >
                    الكل
                  </button>
                  {categories.map((name) => (
                    <button
                      key={name}
                      onClick={() => setCategory(name)}
                      className={`flex items-center gap-1.5 rounded-full px-3 py-1.5 text-sm font-semibold lg:border lg:px-3 lg:py-1.5 lg:text-[13px] lg:whitespace-nowrap ${category === name ? 'bg-brand-700 text-white lg:border-transparent' : 'bg-stone-100 text-stone-600 hover:bg-stone-200 lg:border-stone-200 lg:bg-white lg:hover:border-teal-300 lg:hover:bg-teal-50'}`}
                    >
                      <span
                        aria-hidden
                        className="hidden h-2 w-2 shrink-0 rounded-full lg:block"
                        style={{ backgroundColor: categoryColor(name) }}
                      />
                      {name}
                    </button>
                  ))}
                </>
              )}
              {kind === 'sale' && canOverridePrice && session.advanced && (
                <span className="ms-auto flex rounded-full bg-stone-200/60 p-0.5 text-[13px] font-semibold">
                  {(
                    [
                      ['retail', 'تجزئة'],
                      ['half_wholesale', 'نصف جملة'],
                      ['wholesale', 'جملة'],
                    ] as const
                  ).map(([value, label]) => (
                    <button
                      key={value}
                      onClick={() => setPriceList(value)}
                      className={`rounded-full px-3 py-1 ${priceList === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
                    >
                      {label}
                    </button>
                  ))}
                </span>
              )}
            </div>
          )}
          </div>
          <div className="hidden lg:block lg:h-3 lg:shrink-0" />
          {filtered.length === 0 ? (
            <Empty
              title={state.data.details.length === 0 ? 'لا توجد أصناف بعد' : 'لا يوجد صنف مطابق'}
              hint={state.data.details.length === 0 ? 'أضف أصنافًا من شاشة الأصناف أولًا' : undefined}
            />
          ) : (
            <div
              ref={gridRef}
              data-fit-grid={fit ? `${fit.cols}x${fit.rows}` : undefined}
              className="grid min-h-0 flex-1 content-start grid-cols-2 gap-2 overflow-y-auto pe-1 sm:grid-cols-3 lg:content-start lg:overflow-hidden lg:pe-0"
              style={
                fit
                  ? {
                      gridTemplateColumns: fit.capped
                        ? `repeat(${fit.cols}, ${fit.tileW}px)`
                        : `repeat(${fit.cols}, minmax(0, 1fr))`,
                      gridTemplateRows: fit.capped
                        ? `repeat(${fit.rows}, ${fit.tileH}px)`
                        : `repeat(${fit.rows}, minmax(0, 1fr))`,
                      gap: fit.gap,
                    }
                  : undefined
              }
            >
              {filtered.map((detail, index) => {
                const position = positionOf(detail.item.id);
                const basePrice = defaultPrice(detail, detail.item.base_unit_name, priceList);
                const stockQty = new Decimal(position?.quantity ?? '0');
                const inCartQty = cart
                  .filter((l) => l.detail.item.id === detail.item.id)
                  .reduce((sum, l) => sum.plus(safeDecimal(l.quantity)), new Decimal(0));
                return (
                  <div
                    key={detail.item.id}
                    className={`pos-tile group relative flex min-h-[78px] flex-col items-center justify-center gap-0.5 overflow-hidden rounded-2xl border px-2 py-2 text-center transition-all lg:min-h-0 lg:h-full lg:items-stretch lg:justify-start lg:rounded-[1.25rem] lg:bg-white lg:text-start lg:shadow-[0_1px_2px_rgba(24,24,27,0.03),0_10px_24px_-18px_rgba(24,24,27,0.18)] ${
                      inCartQty.gt(0)
                        ? 'pos-tile-in-cart border-brand-700 bg-brand-50 ring-1 ring-brand-700'
                        : search && index === 0
                          ? 'border-brand-600 bg-brand-50 ring-2 ring-brand-600'
                          : 'border-stone-200 bg-stone-50 hover:border-brand-200 hover:bg-brand-50/60'
                    }`}
                    style={fit ? { padding: fit.pad } : undefined}
                  >
                    <button
                      type="button"
                      onClick={() => addToCart(detail)}
                      aria-label={`إضافة ${detail.item.name} إلى الفاتورة`}
                      className="absolute inset-0 z-0 rounded-[inherit] transition-transform active:scale-[0.98] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-600 focus-visible:ring-inset"
                    />
                    {detail.item.category && (
                      <span
                        aria-hidden
                        className="absolute inset-x-0 top-0 h-1.5 lg:hidden"
                        style={{ backgroundColor: categoryColor(detail.item.category) }}
                      />
                    )}
                    <span className={`pointer-events-none relative mb-1 hidden shrink-0 items-center gap-1.5 text-[12px] font-bold text-stone-400 ${fit && !fit.showTop ? '' : 'lg:flex'}`}>
                      {detail.item.category ? (
                        <>
                          <span aria-hidden className="h-2 w-2 shrink-0 rounded-full" style={{ backgroundColor: categoryColor(detail.item.category) }} />
                          <span className="truncate">{detail.item.category}</span>
                        </>
                      ) : (
                        <span aria-hidden className="h-2 w-2 shrink-0 rounded-full bg-stone-300" />
                      )}
                      <button
                        type="button"
                        aria-label={favorites.includes(detail.item.id) ? `إلغاء تثبيت ${detail.item.name} في المفضلة` : `تثبيت ${detail.item.name} في المفضلة`}
                        className={`relative z-10 ms-auto shrink-0 rounded-full p-1 transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-600 ${favorites.includes(detail.item.id) ? 'text-amber-500' : 'text-stone-300 opacity-0 hover:text-amber-500 group-hover:opacity-100 focus-visible:opacity-100'}`}
                        onClick={(event) => { event.stopPropagation(); toggleFavorite(detail.item.id); }}
                      >
                        <Star className="h-4 w-4" fill={favorites.includes(detail.item.id) ? 'currentColor' : 'none'} />
                      </button>
                      <span className="tile-add flex h-8 w-8 shrink-0 items-center justify-center rounded-[0.65rem] border border-stone-200 bg-stone-50 text-stone-500">
                        <Plus className="h-4 w-4" />
                      </span>
                    </span>
                    <span
                      className="absolute start-2 top-2.5 rounded-md bg-white/80 px-1.5 py-0.5 text-[12px] font-extrabold tabular-nums text-stone-500 lg:hidden"
                      dir="ltr"
                    >
                      {detail.item.sku}
                    </span>
                    <button
                      type="button"
                      aria-label={favorites.includes(detail.item.id) ? `إلغاء تثبيت ${detail.item.name} في المفضلة` : `تثبيت ${detail.item.name} في المفضلة`}
                      title={favorites.includes(detail.item.id) ? 'إلغاء التثبيت' : 'تثبيت في المفضلة'}
                      className={`tile-chip absolute bottom-2 end-2 z-10 rounded-full p-1 transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-600 lg:hidden ${
                        favorites.includes(detail.item.id)
                          ? 'text-amber-500'
                          : 'text-stone-300 hover:text-amber-500 lg:opacity-0 lg:group-hover:opacity-100 lg:focus-visible:opacity-100'
                      }`}
                      onClick={() => toggleFavorite(detail.item.id)}
                    >
                      <Star className="h-4 w-4" fill={favorites.includes(detail.item.id) ? 'currentColor' : 'none'} />
                    </button>
                    {search && index === 0 && (
                      <span className="pointer-events-none absolute bottom-2 start-2 rounded bg-brand-700 px-1.5 py-0.5 text-[11px] font-bold text-white lg:bottom-auto lg:top-5">
                        Enter للإضافة
                      </span>
                    )}
                    {inCartQty.gt(0) && (
                      <span key={inCartQty.toString()} className="animate-pop-in pointer-events-none absolute end-2 top-2 flex h-6 min-w-6 items-center justify-center rounded-full bg-brand-700 px-1.5 text-[13px] font-extrabold tabular-nums text-white lg:hidden">
                        {qty(inCartQty.toString())}
                      </span>
                    )}
                    <span
                      className={`pointer-events-none mt-2 line-clamp-2 break-words text-[15px] font-bold leading-snug [overflow-wrap:anywhere] lg:mt-0.5 lg:min-h-0 lg:flex-1 lg:overflow-hidden lg:py-0.5 lg:font-extrabold lg:leading-[1.35] ${inCartQty.gt(0) ? 'in-cart-name lg:pe-24' : ''}`}
                      style={fit ? { fontSize: fit.nameFont } : undefined}
                    >
                      {detail.item.name}
                      {!detail.item.is_active && (
                        <span className="ms-1.5 rounded bg-stone-200 px-1.5 py-0.5 text-xs font-bold text-stone-500">معطّل</span>
                      )}
                    </span>
                    <span className={`pointer-events-none hidden shrink-0 items-center justify-between text-[11px] font-semibold tabular-nums text-stone-400 ${fit && !fit.showMeta ? '' : 'lg:flex'}`}>
                      <span dir="ltr">{detail.item.sku}</span>
                      {detail.item.track_stock && (
                        <span className={stockQty.lt(0) ? 'font-bold text-brick' : stockQty.eq(0) ? 'text-stone-300' : ''}>
                          {qty(stockQty.toString())} {detail.item.base_unit_name}
                        </span>
                      )}
                    </span>
                    <span className="pointer-events-none flex shrink-0 items-baseline justify-between gap-2 text-[13px] tabular-nums text-stone-500 lg:mt-auto lg:pt-1 lg:leading-[1.25]">
                      <b className="pos-tile-price text-brand-700 lg:font-extrabold" style={fit ? { fontSize: fit.priceFont } : undefined}>{basePrice ? money(basePrice) : 'دون سعر'}</b>
                      {detail.item.track_stock && fit && !fit.showMeta && fit.tileW >= 110 && (
                        <span className={`hidden text-[11px] font-semibold text-stone-400 lg:inline ${stockQty.lt(0) ? 'font-bold text-brick' : ''}`}>
                          {qty(stockQty.toString())} {detail.item.base_unit_name}
                        </span>
                      )}
                      {detail.item.track_stock && (
                        <span className="lg:hidden">
                          {' · '}
                          <span className={stockQty.lt(0) ? 'font-bold text-brick' : stockQty.eq(0) ? 'text-stone-300' : ''}>
                            {qty(stockQty.toString())} {detail.item.base_unit_name}
                          </span>
                        </span>
                      )}
                    </span>
                    {(state.data.bestRank.get(detail.item.id) ?? 99) < 8 && (
                      <span className={`pointer-events-none rounded-full bg-amber-100 px-2 py-0.5 text-[11px] font-extrabold text-amber-800 lg:absolute lg:start-4 lg:top-4 lg:hidden`}>
                        الأكثر مبيعًا
                      </span>
                    )}
                    {inCartQty.gt(0) && (
                      <span className="tile-counter absolute end-2 top-2 z-10 hidden items-center gap-0.5 rounded-xl border border-stone-200 bg-white p-0.5 lg:flex">
                        <button
                          type="button"
                          aria-label={`إنقاص كمية ${detail.item.name}`}
                          onClick={() => decrementFromCart(detail)}
                          className="counter-btn flex h-7 w-7 items-center justify-center rounded-lg text-stone-500 transition-colors hover:bg-stone-100 hover:text-stone-700 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-600"
                        >
                          <Minus className="h-4 w-4" />
                        </button>
                        <span className="counter-value min-w-8 rounded-md bg-stone-50 px-1 py-0.5 text-center text-sm font-extrabold tabular-nums text-stone-700" aria-label={`الكمية في الفاتورة ${qty(inCartQty.toString())}`}>
                          {qty(inCartQty.toString())}
                        </span>
                        <button
                          type="button"
                          aria-label={`زيادة كمية ${detail.item.name}`}
                          onClick={() => addToCart(detail)}
                          className="counter-btn counter-btn-plus flex h-7 w-7 items-center justify-center rounded-lg text-[#0f766e] transition-colors hover:bg-teal-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-brand-600"
                        >
                          <Plus className="h-4 w-4" />
                        </button>
                      </span>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </section>

        {/* Cart */}
        <section className="cart-panel card sticky top-4 flex min-h-0 flex-col overflow-hidden p-4 lg:static lg:max-h-full lg:self-start lg:p-2.5">
          <h2 className="mb-2 flex shrink-0 items-center gap-2 font-bold lg:mb-1.5 lg:text-base">
            <ShoppingCart className="h-5 w-5 text-brand-700" />
            {titles.cart}
            {cart.length > 0 && (
              <span className="rounded-full bg-brand-50 px-2 py-0.5 text-xs font-bold text-brand-700">
                {cart.length} سطر
              </span>
            )}
            {canSeeHistory && (
              <button
                onClick={() => setShowRecent(true)}
                className="ms-auto hidden items-center gap-1 rounded-full px-2 py-1 text-xs font-semibold text-stone-400 transition-colors hover:bg-stone-100 hover:text-teal-700 lg:flex"
                title="الفواتير السابقة"
              >
                <History className="h-3.5 w-3.5" />
                السابقة
              </button>
            )}
          </h2>

          {cart.length === 0 ? (
            <div className="flex items-center justify-center gap-2 py-5 text-center">
              <ShoppingCart className="h-4 w-4 shrink-0 text-stone-300" aria-hidden />
              <p className="text-[13px] font-semibold text-stone-400">
                السلة فارغة — اختر صنفًا من القائمة
              </p>
            </div>
          ) : (
            <ul className="cart-lines min-h-0 flex-1 overflow-y-auto">
              {cart.map((line) => {
                const showDetails = expandedLine === line.key || kind === 'purchase';
                return (
                <li key={line.key} className="cart-line border-b border-stone-100 last:border-b-0">
                  <div className="flex min-h-[48px] items-center gap-1.5 px-0.5 py-1">
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-[13.5px] font-bold leading-tight" title={line.detail.item.name}>{line.detail.item.name}</p>
                      <p className="truncate text-[11px] leading-tight tabular-nums text-stone-400">
                        <span dir="ltr">{line.detail.item.sku}</span>
                        {' · × '}{line.unitPrice || '0'}
                        {line.unitName !== line.detail.item.base_unit_name && <> · {line.unitName}</>}
                      </p>
                    </div>
                    <div className="qty-control flex h-8 w-[86px] shrink-0 items-center gap-0.5 rounded-lg border border-stone-200 p-0.5">
                      <button
                        className="qty-btn flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-md text-stone-500 transition-colors hover:bg-stone-100 hover:text-stone-700"
                        aria-label="إنقاص الكمية"
                        onClick={() => updateLine(line.key, { quantity: Decimal.max(safeDecimal(line.quantity).minus(1), 0).toString() })}
                      >
                        <Minus className="h-3.5 w-3.5" />
                      </button>
                      <input
                        className="w-full min-w-0 bg-transparent text-center text-sm font-extrabold tabular-nums outline-none" dir="ltr"
                        type="text" inputMode="decimal" value={line.quantity}
                        onChange={(e) => updateLine(line.key, { quantity: e.target.value })}
                        onKeyDown={(e) => onCalcEnter(e, line.key, 'quantity')}
                        onBlur={(e) => { const v = evalExpression(e.target.value); if (v !== null) updateLine(line.key, { quantity: v }); }}
                        aria-label="الكمية"
                      />
                      <button
                        className="qty-btn flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-md text-stone-500 transition-colors hover:bg-stone-100 hover:text-stone-700"
                        aria-label="زيادة الكمية"
                        onClick={() => updateLine(line.key, { quantity: safeDecimal(line.quantity).plus(1).toString() })}
                      >
                        <Plus className="h-3.5 w-3.5" />
                      </button>
                    </div>
                    <span className="cart-line-total min-w-[58px] shrink-0 text-end text-[13.5px] font-extrabold tabular-nums lg:text-[#0f766e]">
                      {money(safeDecimal(line.quantity).times(new Decimal(evalExpression(line.unitPrice, 2) ?? '0')))}
                    </span>
                    <span className="flex shrink-0 flex-col">
                      <button
                        type="button"
                        aria-label={showDetails && kind !== 'purchase' ? 'إخفاء سعر ووحدة السطر' : 'تعديل سعر ووحدة السطر'}
                        aria-expanded={showDetails}
                        title="السعر والوحدة"
                        className="rounded p-0.5 text-stone-400 transition-colors hover:bg-stone-100 hover:text-teal-700"
                        onClick={() => setExpandedLine(expandedLine === line.key ? null : line.key)}
                      >
                        <ChevronDown className={`h-3.5 w-3.5 transition-transform ${showDetails ? 'rotate-180' : ''}`} />
                      </button>
                      <button
                        aria-label="حذف السطر"
                        className="rounded p-0.5 text-stone-400 transition-colors hover:bg-red-50 hover:text-brick"
                        onClick={() => setCart((lines) => lines.filter((l) => l.key !== line.key))}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </span>
                  </div>
                  {showDetails && (
                    <div className="mb-1.5 grid grid-cols-2 gap-1.5 px-0.5">
                      <select
                        className="input !py-1 text-[13px]" value={line.unitName}
                        onChange={(e) => { const unitName = e.target.value; updateLine(line.key, { unitName, unitPrice: isSale ? defaultPrice(line.detail, unitName) : line.unitPrice }); }}
                        aria-label="الوحدة"
                      >
                        {line.detail.units.map((unit) => (<option key={unit.id} value={unit.name}>{unit.name}</option>))}
                      </select>
                      <input
                        className="input !py-1 text-center text-[13px] font-extrabold tabular-nums disabled:bg-stone-100 disabled:text-stone-500" dir="ltr"
                        type="text" inputMode="decimal" disabled={priceLocked}
                        title={priceLocked ? 'السعر من النظام ولا يتغير من هنا' : undefined}
                        value={line.unitPrice}
                        onChange={(e) => updateLine(line.key, { unitPrice: e.target.value })}
                        onKeyDown={(e) => onCalcEnter(e, line.key, 'unitPrice')}
                        onBlur={(e) => { const v = evalExpression(e.target.value, 2); if (v !== null) updateLine(line.key, { unitPrice: v }); }}
                        placeholder="السعر" aria-label="سعر الوحدة"
                      />
                      {!priceLocked && session.advanced && kind !== 'purchase' && (
                        <select
                          className="input !py-1 text-[13px]" value={line.discountType}
                          onChange={(e) => updateLine(line.key, { discountType: e.target.value as CartLine['discountType'] })}
                          aria-label="نوع خصم السطر"
                        >
                          <option value="none">دون خصم</option>
                          <option value="percent">خصم %</option>
                          <option value="amount">خصم مبلغ</option>
                        </select>
                      )}
                      {!priceLocked && line.discountType !== 'none' && (
                        <input
                          className="input !py-1 text-center text-[13px]" type="number" min="0" step="any"
                          value={line.discountValue}
                          onChange={(e) => updateLine(line.key, { discountValue: e.target.value })}
                          aria-label="قيمة الخصم"
                        />
                      )}
                    </div>
                  )}
                </li>
                );
              })}
            </ul>
          )}

          <div className="cart-footer mt-1.5 shrink-0 space-y-1.5 border-t border-stone-100 pt-1.5">
            {!hideCashierFooter && (
            <div className="grid grid-cols-[minmax(0,1fr)_142px] gap-1.5">
              <div className="grid grid-cols-2 rounded-full bg-stone-100 p-0.5 text-[13px] font-semibold">
                {(
                  [
                    ['cash', isReturn ? 'رد نقدي' : 'نقدي'],
                    ['credit', isReturn ? 'خصم حساب' : 'آجل'],
                  ] as const
                ).map(([value, label]) => (
                  <button
                    key={value}
                    onClick={() => setSettlement(value)}
                    className={`rounded-full py-1 ${settlement === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <input
                type="date"
                dir="ltr"
                className="input cart-date !px-1.5 text-[12.5px]"
                value={businessDate}
                onChange={(e) => setBusinessDate(e.target.value)}
                aria-label="تاريخ الفاتورة"
              />
            </div>
            )}

            {!hideCashierFooter && settlement === 'cash' && (
              <div className="grid grid-cols-3 gap-1.5 text-[13px] font-semibold">
                {(
                  [
                    ['cash', 'نقدي', Banknote],
                    ['wallet', 'محفظة', Wallet],
                    ['bank', 'بنك', Landmark],
                  ] as const
                ).map(([value, label, Icon]) => (
                  <button
                    key={value}
                    onClick={() => setPaymentMethod(value)}
                    aria-pressed={paymentMethod === value}
                    className={`payment-method-btn flex items-center justify-center gap-1 rounded-full border bg-white py-1 transition-colors ${
                      paymentMethod === value
                        ? 'border-teal-600 bg-teal-50 text-teal-800 payment-method-active'
                        : 'border-stone-200 text-stone-500 hover:border-teal-300 hover:text-teal-700'
                    }`}
                  >
                    <Icon className="h-3.5 w-3.5" aria-hidden />
                    {label}
                  </button>
                ))}
              </div>
            )}

            {!hideCashierFooter && (
            <div className="flex gap-1.5">
              <select className="input min-w-0 flex-1 text-[13px]" value={partyId} onChange={(e) => setPartyId(e.target.value)} aria-label={isSale ? 'العميل' : 'المورد'}>
                <option value="">{settlement === 'credit' ? (isSale ? 'اختر العميل…' : 'اختر المورد…') : isSale ? 'دون عميل (نقدي)' : 'دون مورد (نقدي)'}</option>
                {state.data.parties.map((party) => (
                  <option key={party.id} value={party.id}>
                    {party.name}
                  </option>
                ))}
              </select>
              <button
                type="button"
                aria-label="ملحوظة على الفاتورة"
                aria-expanded={showNote || !!note}
                title="ملحوظة"
                onClick={() => setShowNote((v) => !v)}
                className={`flex shrink-0 items-center justify-center rounded-xl border px-2 transition-colors ${note ? 'border-teal-600 bg-teal-50 text-teal-700' : 'border-stone-200 text-stone-400 hover:text-teal-700'}`}
              >
                <StickyNote className="h-4 w-4" />
              </button>
            </div>
            )}

            {!hideCashierFooter && (showNote || note) && (
            <div>
              <input
                className="input text-[13px]"
                value={note}
                onChange={(e) => setNote(e.target.value)}
                placeholder="ملحوظة على الفاتورة (اختيارية)"
                aria-label="ملحوظة على الفاتورة"
              />
            </div>
            )}

            {kind === 'sale' && !hideCashierFooter && session.advanced && state.data.reps.length > 0 && (
              <Field label="المندوب (اختياري)">
                <select className="input" value={salesRep} onChange={(e) => setSalesRep(e.target.value)}>
                  <option value="">دون مندوب</option>
                  {state.data.reps.map((rep) => (
                    <option key={rep} value={rep}>
                      {rep}
                    </option>
                  ))}
                </select>
              </Field>
            )}

            {settlement === 'credit' && !isReturn && (
              <Field label="تاريخ الاستحقاق">
                <input type="date" className="input" value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
              </Field>
            )}

            {!priceLocked && session.advanced && (
            <div className="grid grid-cols-[1fr_110px] gap-2">
              <select
                className="input"
                value={invoiceDiscountType}
                onChange={(e) => setInvoiceDiscountType(e.target.value as typeof invoiceDiscountType)}
                aria-label="خصم الفاتورة"
              >
                <option value="none">دون خصم فاتورة</option>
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
            )}

            {kind === 'purchase' && (
              <div className="space-y-1.5 rounded-xl border border-stone-200 p-2">
                <div className="grid grid-cols-[minmax(0,1fr)_72px] items-end gap-1.5">
                  <label className="block min-w-0">
                    <span className="mb-0.5 block text-[11px] font-bold text-stone-400">إضافة</span>
                    <div className="flex min-w-0 gap-1">
                      <input className="input min-w-0 flex-1 text-center text-[13px]" type="text" inputMode="decimal" dir="ltr" value={additionValue} onChange={(e) => setAdditionValue(e.target.value)} placeholder="0" aria-label="قيمة الإضافة" />
                      <select className="input !w-[62px] shrink-0 !px-1 text-[13px]" value={additionType} onChange={(e) => setAdditionType(e.target.value as typeof additionType)} aria-label="نوع الإضافة">
                        <option value="percent">%</option>
                        <option value="amount">مبلغ</option>
                      </select>
                    </div>
                  </label>
                  <label className="block">
                    <span className="mb-0.5 block text-[11px] font-bold text-stone-400">خصم %</span>
                    <input className="input text-center text-[13px]" type="text" inputMode="decimal" dir="ltr" value={invoiceDiscountType === 'percent' ? invoiceDiscountValue : ''} onChange={(e) => { setInvoiceDiscountType(e.target.value ? 'percent' : 'none'); setInvoiceDiscountValue(e.target.value); }} placeholder="0" aria-label="خصم الفاتورة بالمئة" />
                  </label>
                </div>
                <button type="button" className="btn-outline w-full !py-1 text-[12.5px]" title="خصم كسور الجنيه من الإجمالي" onClick={() => { const fraction = totals.total.minus(totals.total.floor()); if (fraction.lte(0)) return; setInvoiceDiscountType('amount'); setInvoiceDiscountValue(totals.invoiceDiscount.plus(fraction).toString()); }}>
                  خصم الفكة
                </button>
                {(totals.tableTax.gt(0) || totals.invoiceDiscount.gt(0)) && (
                  <p className="text-[12px] font-semibold text-stone-500">
                    {totals.tableTax.gt(0) && <>إضافة {money(totals.tableTax)} </>}
                    {totals.invoiceDiscount.gt(0) && <>· خصم {money(totals.invoiceDiscount)}</>}
                  </p>
                )}
              </div>
            )}

            <div className="rounded-lg bg-stone-100 px-2.5 py-2">
              {(totals.discount.plus(totals.invoiceDiscount).gt(0) || totals.tableTax.gt(0)) && (
                <dl className="space-y-0.5 text-[12px]">
                  <div className="flex items-center justify-between text-stone-500">
                    <dt>المجموع</dt><dd className="font-bold tabular-nums">{money(totals.gross)}</dd>
                  </div>
                  {totals.discount.plus(totals.invoiceDiscount).gt(0) && (
                    <div className="flex items-center justify-between text-stone-500">
                      <dt>الخصم</dt><dd className="font-bold tabular-nums text-brand-700">−{money(totals.discount.plus(totals.invoiceDiscount))}</dd>
                    </div>
                  )}
                  {totals.tableTax.gt(0) && (
                    <div className="flex items-center justify-between text-stone-500">
                      <dt>الإضافة</dt><dd className="font-bold tabular-nums">{money(totals.tableTax)}</dd>
                    </div>
                  )}
                </dl>
              )}
              <div className="flex items-end justify-between">
                <span className="text-sm font-bold">الإجمالي</span>
                <span className="text-[22px] font-extrabold leading-none tabular-nums text-ink">{money(totals.total)}</span>
              </div>
            </div>
            {kind === 'sale' && settlement === 'cash' && (
              <div>
                <div className="flex items-center gap-2">
                  <span className="shrink-0 text-[13px] font-bold text-stone-500">كم دفع العميل؟</span>
                  <input
                    className="input min-w-0 text-center text-base font-bold"
                    dir="ltr"
                    type="number"
                    min="0"
                    step="any"
                    value={tendered}
                    onChange={(e) => setTendered(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        e.preventDefault();
                        void submit();
                      }
                    }}
                    placeholder="0.00"
                  />
                </div>
                <div className="mt-2 flex flex-wrap gap-1.5 lg:hidden">
                  {[50, 100, 200, 500].map((amount) => (
                    <button
                      key={amount}
                      type="button"
                      className="rounded-full bg-stone-100 px-3 py-1 text-sm font-bold tabular-nums text-stone-600 hover:bg-stone-200 lg:px-2.5 lg:py-0.5 lg:text-[13px]"
                      onClick={() => setTendered(String(amount))}
                    >
                      {amount}
                    </button>
                  ))}
                  <button
                    type="button"
                    className="rounded-full bg-brand-50 px-3 py-1 text-sm font-bold text-brand-700 hover:bg-brand-100 lg:px-2.5 lg:py-0.5 lg:text-[13px]"
                    onClick={() => setTendered(totals.total.toString())}
                  >
                    تمامًا
                  </button>
                </div>
                {tendered && new Decimal(tendered).gte(totals.total) && (
                  <p className="mt-1 flex items-center justify-between text-sm font-extrabold">
                    <span>المتبقي للعميل</span>
                    <span className="tabular-nums text-brand-800">
                      {money(new Decimal(tendered).minus(totals.total))}
                    </span>
                  </p>
                )}
              </div>
            )}

            {error && (
              <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">
                {error}
              </p>
            )}

            <button
              className="btn-amber w-full !py-2.5 text-base lg:rounded-xl"
              disabled={busy || cart.length === 0}
              onClick={submit}
            >
              {busy ? 'جارٍ التسجيل…' : titles.submit}
            </button>
          </div>
        </section>
      </div>

      {success && (
        <div className="pointer-events-none fixed inset-0 z-50 flex items-center justify-center bg-black/15">
          <div className="animate-pop-in flex flex-col items-center gap-1.5 rounded-3xl bg-white px-12 py-8 text-center shadow-2xl">
            <CheckCircle2 className="h-16 w-16 text-brand-700" strokeWidth={1.6} />
            <p className="text-2xl font-extrabold">{kind === 'sale' ? 'تم البيع' : kind === 'purchase' ? 'تم تسجيل الشراء وإدخاله المخزن' : 'تم تسجيل المرتجع'}</p>
            <p className="text-3xl font-extrabold tabular-nums text-brand-800">{money(success.total)}</p>
            <p className="text-sm tabular-nums text-stone-400" dir="ltr">{success.number}</p>
            {success.change !== undefined && new Decimal(success.change).gt(0) && (
              <p className="mt-1 rounded-full bg-amber-50 px-4 py-1.5 text-lg font-extrabold tabular-nums text-amber-800">
                المتبقي للعميل {money(success.change)}
              </p>
            )}
            <button
              className="pointer-events-auto mt-2 rounded-xl bg-brand-700 px-5 py-2 font-bold text-white"
              onClick={() => window.print()}
            >
              طباعة الإيصال
            </button>
            {success.offline && (
              <p className="mt-1 rounded-full bg-amber-50 px-3 py-1 text-[13px] font-semibold text-amber-800">
                دون اتصال — ستُزامَن عند عودة الإنترنت
              </p>
            )}
          </div>
        </div>
      )}
      {success?.receipt && (
        <div id="receipt-print" className="hidden print:block">
          <h1>{session.me.company_name || 'المحل'}</h1>
          <p dir="ltr">{success.number}</p>
          {success.receipt.map((line, index) => (
            <div key={index} className="receipt-line">
              <span>{line.name}</span>
              <span>
                {line.quantity} × {money(line.unitPrice)}
              </span>
            </div>
          ))}
          <p className="receipt-total">الإجمالي {money(success.total)}</p>
          <p>{success.method === 'wallet' ? 'محفظة' : success.method === 'bank' ? 'بنك' : 'نقدي'}</p>
          {success.change !== undefined && new Decimal(success.change).gt(0) && (
            <p>المتبقي {money(success.change)}</p>
          )}
        </div>
      )}
    </div>
  );
}
