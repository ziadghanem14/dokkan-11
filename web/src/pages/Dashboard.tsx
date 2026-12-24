import { AlertTriangle, Boxes, HandCoins, Package, ShoppingCart, Truck, Users } from 'lucide-react';
import { get, type Aging, type Item, type Party, type StockPosition } from '../api';
import { Empty, ErrorBox, Loading, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, qty, todayIso } from '../format';
import { useLoad } from '../hooks';

interface DashboardData {
  items: Item[];
  parties: Party[];
  positions: StockPosition[];
  aging: Aging;
}

export default function Dashboard() {
  const session = useSession();
  const { state, reload } = useLoad<DashboardData>(async () => {
    const [items, parties, positions, aging] = await Promise.all([
      get<Item[]>('/items'),
      get<Party[]>('/parties'),
      get<StockPosition[]>(`/stock/positions?warehouse_id=${session.warehouseId}`),
      get<Aging>(`/aging?as_of=${todayIso()}`),
    ]);
    return { items, parties, positions, aging };
  }, [session.warehouseId]);

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const { items, parties, positions, aging } = state.data;
  const itemName = new Map(items.map((i) => [i.id, i.name]));
  const inventoryValue = positions.reduce(
    (sum, p) => sum.plus(new Decimal(p.quantity).times(p.average_cost)),
    new Decimal(0),
  );
  const customers = parties.filter((p) => p.kind === 'customer').length;
  const suppliers = parties.filter((p) => p.kind === 'supplier').length;
  const emptyPositions = positions.filter((p) => new Decimal(p.quantity).lte(0));

  const cards = [
    {
      label: 'قيمة المخزون',
      value: money(inventoryValue),
      hint: `${positions.length} صنف له رصيد في المخزن الحالي`,
      icon: Boxes,
      accent: 'bg-brand-50 text-brand-700',
    },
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

      <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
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
            أصناف خلصت من المخزن
          </h2>
          {emptyPositions.length === 0 ? (
            <Empty title="كل الأصناف اللي ليها رصيد موجودة" hint="الأصناف اللي رصيدها صفر أو سالب هتظهر هنا" />
          ) : (
            <ul className="divide-y divide-stone-100">
              {emptyPositions.slice(0, 8).map((position) => (
                <li key={position.item_id} className="flex items-center justify-between py-2.5 text-sm">
                  <span className="font-medium">{itemName.get(position.item_id) ?? position.item_id}</span>
                  <span className={new Decimal(position.quantity).lt(0) ? 'font-bold text-brick' : 'text-stone-500'}>
                    الرصيد {qty(position.quantity)}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </section>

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
      </div>
    </div>
  );
}
