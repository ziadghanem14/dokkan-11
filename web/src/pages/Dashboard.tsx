import { useEffect, useRef, useState } from 'react';
import { AlertTriangle, BarChart3, Boxes, Package, RefreshCw, ShoppingCart, Truck, Users, Wallet } from 'lucide-react';
import { get, type Item, type Party, type Shortage, type StockPosition,
  storageScope,
} from '../api';
import { Empty, ErrorBox, Loading, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, qty, todayIso, whatsappLink } from '../format';
import { useLoad } from '../hooks';

interface HourlyRow {
  hour: number;
  invoices: number;
  total: string;
}

interface DashboardData {
  hourly: HourlyRow[];
  cashBalance: string | null;
  items: Item[];
  parties: Party[];
  positions: StockPosition[];
  shortages: Shortage[];
  partial?: boolean;
}

export default function Dashboard() {
  const session = useSession();
  const { state, reload } = useLoad<DashboardData>(async () => {
    let partial = false;
    const guard = <T,>(promise: Promise<T>, fallback: T): Promise<T> =>
      promise.catch(() => {
        partial = true;
        return fallback;
      });
    const [cash, items, parties, positions, shortages, hourly] = await Promise.all([
      (session.me.permissions?.some((k) => k === 'shift' || k === 'sell') ?? true)
        ? guard(get<{ balance: string }>('/cash-balance'), null)
        : Promise.resolve(null),
      get<Item[]>('/items'),
      get<Party[]>('/parties'),
      get<StockPosition[]>(`/stock/positions?warehouse_id=${session.warehouseId}`),
      guard(get<Shortage[]>(`/stock/shortages?warehouse_id=${session.warehouseId}`), []),
      guard(get<HourlyRow[]>(`/reports/sales-by-hour?date=${todayIso()}`), []),
    ]);
    return { cashBalance: cash?.balance ?? null, items, parties, positions, shortages, hourly, partial };
  }, [session.warehouseId]);

  // Right after an update the local server may still be starting;
  // retry a few times instead of leaving incomplete numbers up.
  const retries = useRef(0);
  useEffect(() => {
    if (state.status === 'ready' && state.data.partial && retries.current < 3) {
      retries.current += 1;
      const timer = window.setTimeout(() => void reload(), 4000);
      return () => window.clearTimeout(timer);
    }
  }, [state, reload]);

  const [cashOverride, setCashOverride] = useState<string | null>(null);
  const [refreshingCash, setRefreshingCash] = useState(false);
  const refreshCash = async () => {
    setRefreshingCash(true);
    try {
      const cash = await get<{ balance: string }>('/cash-balance');
      setCashOverride(cash.balance);
    } catch {
      session.toast('تعذّر تحديث رصيد الخزينة، تأكد من الاتصال', 'error');
    } finally {
      setRefreshingCash(false);
    }
  };

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const { cashBalance, items, parties, positions, shortages, hourly } = state.data;
  const inventoryValue = positions.reduce(
    (sum, p) => sum.plus(new Decimal(p.quantity).times(p.average_cost)),
    new Decimal(0),
  );
  const customers = parties.filter((p) => p.kind === 'customer').length;
  const suppliers = parties.filter((p) => p.kind === 'supplier').length;

  const cards = [
    ...(cashBalance !== null
      ? [
          {
            label: 'رصيد الخزينة',
            value: money(cashOverride ?? cashBalance),
            hint: 'النقدية المسجلة في الدرج: مبيعات وسندات قبض، بعد المصروفات والسحوبات',
            icon: Wallet,
            accent: 'bg-amber-50 text-amber2',
            refreshable: true,
          },
        ]
      : []),
    {
      label: 'قيمة المخزون',
      value: money(inventoryValue),
      hint: `${positions.length} صنف له رصيد في المخزن الحالي`,
      icon: Boxes,
      accent: 'bg-brand-50 text-brand-700',
    },
    {
      label: 'الأصناف',
      value: String(items.length),
      hint: 'صنف مُعرَّف في النظام',
      icon: Package,
      accent: 'bg-brand-50 text-brand-700',
    },
    {
      label: 'العملاء والموردون',
      value: `${customers} / ${suppliers}`,
      hint: 'عميل / مورد',
      icon: Users,
      accent: 'bg-brand-50 text-brand-700',
    },
  ];

  const todaySales = hourly.reduce((sum, h) => sum.plus(new Decimal(h.total)), new Decimal(0));
  const todayInvoices = hourly.reduce((sum, h) => sum + h.invoices, 0);
  const greeting = new Date().getHours() < 12 ? 'صباح الخير' : 'مساء الخير';
  const firstName = (session.me.name ?? '').trim().split(' ')[0];
  const shopLogo = localStorage.getItem(`cashier.logo${storageScope()}`);

  return (
    <div>
      {/* Mobile welcome card (owner picked idea 4, phone only) */}
      <section className="welcome-card mb-4 overflow-hidden rounded-[1.75rem] bg-gradient-to-bl from-[#fff4e3] to-[#ffe3c2] p-5 shadow-[0_8px_24px_rgba(190,120,40,0.12)] md:hidden">
        <div className="flex items-center gap-3">
          {shopLogo && <img src={shopLogo} alt="" className="h-12 w-12 rounded-2xl bg-white object-contain p-1" />}
          <div>
            <p className="text-lg font-extrabold text-stone-800">
              {greeting}{firstName ? ` يا ${firstName}` : ''}
            </p>
            <p className="text-sm font-semibold text-stone-500">{session.me.company_name ?? 'Cashier'}</p>
          </div>
        </div>
        <p className="mt-4 text-sm font-semibold text-stone-500">مبيعات اليوم</p>
        <p className="text-4xl font-extrabold tabular-nums text-[#d95f00]">{money(todaySales.toString())}</p>
        <p className="mt-1 text-sm font-semibold text-stone-500">
          {todayInvoices} فاتورة حتى الآن
        </p>
      </section>
      <PageHeader
        title="لوحة المتابعة"
        subtitle="أرقام حقيقية من مخزونك وحساباتك الآن"
        actions={
          <>
            {(!session.me.permissions || session.me.permissions.includes('purchase')) && (
              <button className="btn-outline" onClick={() => session.navigate('purchase')}>
                <Truck className="h-4 w-4" />
                فاتورة شراء
              </button>
            )}
            {(!session.me.permissions || session.me.permissions.includes('sell')) && (
              <button className="btn-amber" onClick={() => session.navigate('pos')}>
                <ShoppingCart className="h-4 w-4" />
                بيع جديد
              </button>
            )}
          </>
        }
      />
      {state.data.partial && (
        <p className="mb-4 rounded-xl border border-amber-200 bg-amber-50 px-4 py-3 text-sm font-semibold text-amber-900">
          تعذّر تحديث بعض الأرقام، المعروض قد لا يكون كاملًا. تحقق من الاتصال ثم حدّث الصفحة.
        </p>
      )}

      <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
        {cards.map((card) => (
          <div key={card.label} className="card p-5 lg:p-6">
            <div className="flex items-start justify-between">
              <p className="text-sm font-semibold text-stone-500">{card.label}</p>
              <span className="flex items-center gap-1.5">
                {'refreshable' in card && card.refreshable ? (
                  <button
                    type="button"
                    onClick={() => void refreshCash()}
                    disabled={refreshingCash}
                    title="تحديث رصيد الخزينة الآن"
                    aria-label="تحديث رصيد الخزينة الآن"
                    className="flex h-9 w-9 items-center justify-center rounded-xl text-stone-400 transition hover:bg-stone-100 hover:text-brand-700 disabled:opacity-50"
                  >
                    <RefreshCw className={`h-[18px] w-[18px] ${refreshingCash ? 'animate-spin' : ''}`} />
                  </button>
                ) : null}
                <span className={`flex h-9 w-9 items-center justify-center rounded-xl ${card.accent}`}>
                  <card.icon className="h-5 w-5" />
                </span>
              </span>
            </div>
            <p className="mt-2 text-[26px] font-bold leading-none lg:mt-3 lg:text-[32px] lg:font-extrabold lg:tabular-nums">{card.value}</p>
            <p className="mt-2 text-[13px] text-stone-400 lg:text-xs">{card.hint}</p>
          </div>
        ))}
      </div>

      <div className="mt-4 grid items-start gap-4 xl:grid-cols-2">
        <section className="card p-5">
          <h2 className="mb-1 flex items-center gap-2 font-bold">
            <BarChart3 className="h-5 w-5 text-brand-700" />
            مبيعات اليوم بالساعة
          </h2>
          {hourly.length === 0 ? (
            <Empty title="لا مبيعات مسجلة اليوم بعد" hint="سيظهر هنا توزيع مبيعات اليوم على الساعات لتعرف أوقات الذروة" />
          ) : (
            <>
              <div className="mt-4 flex h-36 items-end gap-1.5" dir="ltr">
                {Array.from({ length: 24 }, (_, hour) => {
                  const row = hourly.find((h) => h.hour === hour);
                  const max = Math.max(...hourly.map((h) => Number(h.total)), 1);
                  const height = row ? Math.max(4, (Number(row.total) / max) * 100) : 0;
                  const peak = row && Number(row.total) === max;
                  return (
                    <div key={hour} className="flex h-full flex-1 flex-col items-center justify-end gap-1" title={row ? `${hour}:00 — ${money(row.total)} (${row.invoices} فاتورة)` : `${hour}:00`}>
                      <div
                        className={`w-full rounded-t-md ${peak ? 'bg-amber2' : 'bg-brand-600/80'}`}
                        style={{ height: `${height}%`, minHeight: row ? 6 : 2, opacity: row ? 1 : 0.15 }}
                      />
                      <span className="text-[10px] tabular-nums text-stone-400">{hour % 3 === 0 ? hour : ''}</span>
                    </div>
                  );
                })}
              </div>
              <p className="mt-2 text-[13px] text-stone-500">
                ذروة اليوم الساعة{' '}
                <b className="tabular-nums">
                  {hourly.reduce((a, b) => (Number(b.total) > Number(a.total) ? b : a)).hour}:00
                </b>{' '}
                بإجمالي{' '}
                {money(hourly.reduce((sum, h) => sum.plus(h.total), new Decimal(0)).toString())} في{' '}
                {hourly.reduce((sum, h) => sum + h.invoices, 0)} فاتورة.
              </p>
            </>
          )}
        </section>
        <section className="card p-5">
          <h2 className="mb-1 flex items-center gap-2 font-bold">
            <AlertTriangle className="h-5 w-5 text-amber2" />
            أصناف قاربت النفاد
            {shortages.length > 0 && (
              <span className="rounded-full bg-red-50 px-2 py-0.5 text-xs font-bold text-brick">{shortages.length}</span>
            )}
          </h2>
          {shortages.length === 0 ? (
            <Empty
              title="لا توجد أصناف قاربت النفاد الآن"
              hint="حدّد حدًا أدنى لمخزون كل صنف من شاشة الأصناف، وسيظهر هنا ما يقترب من النفاد"
            />
          ) : (
            <>
              <ul className="divide-y divide-stone-100">
                {shortages.slice(0, 8).map((shortage) => (
                  <li key={shortage.item_id} className="flex items-center gap-3 py-2.5 text-sm">
                    <span className="w-12 shrink-0 rounded-md bg-stone-100 py-0.5 text-center font-extrabold tabular-nums" dir="ltr">
                      {shortage.sku}
                    </span>
                    <span className="min-w-0 flex-1 truncate font-medium">{shortage.name}</span>
                    <span className="shrink-0 text-stone-500">
                      موجود <b className={new Decimal(shortage.quantity).lte(0) ? 'text-brick' : 'text-ink'}>{qty(shortage.quantity)}</b>
                      {' '}من حد {qty(shortage.min_stock)} {shortage.base_unit_name}
                    </span>
                  </li>
                ))}
              </ul>
              <div className="mt-3 flex flex-wrap gap-2">
                <button
                  className="btn-ghost !px-2"
                  onClick={() => {
                    const text = shortages
                      .map((x) => `${x.sku} - ${x.name}: موجود ${qty(x.quantity)} ${x.base_unit_name}`)
                      .join('\n');
                    void navigator.clipboard.writeText(`قائمة الأصناف القريبة من النفاد:\n${text}`);
                    session.toast('نُسخت قائمة الأصناف القريبة من النفاد، الصقها في واتساب للمورد');
                  }}
                >
                  نسخ قائمة الأصناف القريبة من النفاد
                </button>
                <a
                  className="btn-ghost !px-2 !text-brand-700"
                  href={whatsappLink(
                    null,
                    `قائمة الأصناف القريبة من النفاد:\n${shortages
                      .map((x) => `${x.sku} - ${x.name}: موجود ${qty(x.quantity)} ${x.base_unit_name}`)
                      .join('\n')}`,
                  )}
                  target="_blank"
                  rel="noreferrer"
                >
                  إرسال عبر واتساب إلى المورد
                </a>
              </div>
            </>
          )}
        </section>

      </div>
    </div>
  );
}
