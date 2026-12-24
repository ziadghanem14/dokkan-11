import { AlertTriangle, Boxes, HandCoins, Package, ShoppingCart, Truck, Users, Wallet } from 'lucide-react';
import { get, type Aging, type Item, type Party, type Shortage, type StockPosition } from '../api';
import { Empty, ErrorBox, Loading, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, qty, todayIso, whatsappLink } from '../format';
import { useLoad } from '../hooks';

interface DashboardData {
  cashBalance: string | null;
  items: Item[];
  parties: Party[];
  positions: StockPosition[];
  aging: Aging | null;
  shortages: Shortage[];
}

export default function Dashboard() {
  const session = useSession();
  const { state, reload } = useLoad<DashboardData>(async () => {
    const [cash, items, parties, positions, aging, shortages] = await Promise.all([
      get<{ balance: string }>('/cash-balance').catch(() => null),
      get<Item[]>('/items'),
      get<Party[]>('/parties'),
      get<StockPosition[]>(`/stock/positions?warehouse_id=${session.warehouseId}`),
      get<Aging>(`/aging?as_of=${todayIso()}`).catch(() => null),
      get<Shortage[]>(`/stock/shortages?warehouse_id=${session.warehouseId}`).catch(() => []),
    ]);
    return { cashBalance: cash?.balance ?? null, items, parties, positions, aging, shortages };
  }, [session.warehouseId]);

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const { cashBalance, items, parties, positions, aging, shortages } = state.data;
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
            label: 'اللي في الدرج دلوقتي',
            value: money(cashBalance),
            hint: 'بيع نقدي وسندات قبض، ناقص مصروفات وسحوبات متسجلة',
            icon: Wallet,
            accent: 'bg-amber-50 text-amber2',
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
    ...(aging
      ? [
          {
            label: 'مستحقات عند العملاء',
            value: money(aging.total),
            hint:
              new Decimal(aging.overdue).gt(0)
                ? `منها ${money(aging.overdue)} متأخرة عن ميعادها`
                : 'مفيش مبالغ متأخرة',
            icon: HandCoins,
            accent: new Decimal(aging.overdue).gt(0) ? 'bg-red-50 text-brick' : 'bg-amber-50 text-amber2',
          },
        ]
      : []),
    {
      label: 'الأصناف',
      value: String(items.length),
      hint: 'صنف معرف في النظام',
      icon: Package,
      accent: 'bg-brand-50 text-brand-700',
    },
    {
      label: 'العملاء والموردين',
      value: `${customers} / ${suppliers}`,
      hint: 'عميل / مورد',
      icon: Users,
      accent: 'bg-brand-50 text-brand-700',
    },
  ];

  return (
    <div>
      <PageHeader
        title="لوحة المتابعة"
        subtitle="أرقام حقيقية من مخزنك وحساباتك دلوقتي"
        actions={
          <>
            <button className="btn-outline" onClick={() => session.navigate('purchase')}>
              <Truck className="h-4 w-4" />
              فاتورة شراء
            </button>
            <button className="btn-amber" onClick={() => session.navigate('pos')}>
              <ShoppingCart className="h-4 w-4" />
              بيع جديد
            </button>
          </>
        }
      />

      <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-5">
        {cards.map((card) => (
          <div key={card.label} className="card p-5">
            <div className="flex items-start justify-between">
              <p className="text-sm font-semibold text-stone-500">{card.label}</p>
              <span className={`flex h-9 w-9 items-center justify-center rounded-xl ${card.accent}`}>
                <card.icon className="h-5 w-5" />
              </span>
            </div>
            <p className="mt-2 text-[26px] font-bold leading-none">{card.value}</p>
            <p className="mt-2 text-[13px] text-stone-400">{card.hint}</p>
          </div>
        ))}
      </div>

      <div className="mt-4 grid gap-4 lg:grid-cols-2">
        <section className="card p-5">
          <h2 className="mb-1 flex items-center gap-2 font-bold">
            <AlertTriangle className="h-5 w-5 text-amber2" />
            نواقص قربت تخلص
            {shortages.length > 0 && (
              <span className="rounded-full bg-red-50 px-2 py-0.5 text-xs font-bold text-brick">{shortages.length}</span>
            )}
          </h2>
          {shortages.length === 0 ? (
            <Empty
              title="مفيش نواقص دلوقتي"
              hint="حط حد أدنى للمخزون لكل صنف من شاشة الأصناف، واللي يقرب يخلص هيظهر هنا"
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
                    void navigator.clipboard.writeText(`قائمة نواقص:\n${text}`);
                    session.toast('اتنسخت قائمة النواقص، الصقها في واتساب للمورد');
                  }}
                >
                  نسخ قائمة النواقص
                </button>
                <a
                  className="btn-ghost !px-2 !text-brand-700"
                  href={whatsappLink(
                    null,
                    `قائمة نواقص:\n${shortages
                      .map((x) => `${x.sku} - ${x.name}: موجود ${qty(x.quantity)} ${x.base_unit_name}`)
                      .join('\n')}`,
                  )}
                  target="_blank"
                  rel="noreferrer"
                >
                  إرسال واتساب للمورد
                </a>
              </div>
            </>
          )}
        </section>

        {aging && (
          <section className="card p-5">
            <h2 className="mb-4 font-bold">أعمار ديون العملاء</h2>
            <dl className="space-y-2.5 text-sm">
              {[
                ['لسه ما استحققتش', aging.current],
                ['متأخرة 1–30 يوم', aging.days_1_30],
                ['متأخرة 31–60 يوم', aging.days_31_60],
                ['متأخرة 61–90 يوم', aging.days_61_90],
                ['متأخرة أكتر من 90 يوم', aging.over_90],
              ].map(([label, value]) => (
                <div key={label} className="flex items-center justify-between">
                  <dt className="text-stone-500">{label}</dt>
                  <dd className={`font-semibold ${new Decimal(value).gt(0) && label !== 'لسه ما استحققتش' ? 'text-brick' : ''}`}>
                    {money(value)}
                  </dd>
                </div>
              ))}
              <div className="flex items-center justify-between border-t border-stone-100 pt-2.5">
                <dt className="font-bold">الإجمالي</dt>
                <dd className="font-bold">{money(aging.total)}</dd>
              </div>
            </dl>
            <button className="btn-ghost mt-3 !px-2" onClick={() => session.navigate('reports')}>
              كشف حساب وتفاصيل الديون
            </button>
          </section>
        )}
      </div>
    </div>
  );
}
