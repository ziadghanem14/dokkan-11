import { get, type Item, type StockPosition, type Warehouse } from '../api';
import { Empty, ErrorBox, Loading, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, qty } from '../format';
import { useLoad } from '../hooks';

export default function Stock() {
  const session = useSession();
  const { state, reload } = useLoad(async () => {
    const [items, positions] = await Promise.all([
      get<Item[]>('/items'),
      get<StockPosition[]>('/stock/positions'),
    ]);
    return { items, positions };
  });

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const itemName = new Map(state.data.items.map((i) => [i.id, i]));
  const warehouseName = new Map(session.warehouses.map((w: Warehouse) => [w.id, w.name]));
  const totalValue = state.data.positions.reduce(
    (sum, p) => sum.plus(new Decimal(p.quantity).times(p.average_cost)),
    new Decimal(0),
  );

  return (
    <div>
      <PageHeader
        title="أرصدة المخزون"
        subtitle={`إجمالي قيمة المخزون ${money(totalValue)} بمتوسط التكلفة المتحرك`}
      />
      {state.data.positions.length === 0 ? (
        <div className="card">
          <Empty title="المخزن فاضي" hint="اعمل فاتورة شراء عشان البضاعة تدخل المخزن" />
        </div>
      ) : (
        <div className="card overflow-x-auto">
          <table className="w-full min-w-[680px]">
            <thead className="border-b border-stone-100 bg-stone-50/70">
              <tr>
                <th className="th">الصنف</th>
                <th className="th">المخزن</th>
                <th className="th">الكمية</th>
                <th className="th">متوسط التكلفة</th>
                <th className="th">القيمة</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-stone-100">
              {state.data.positions.map((position) => {
                const item = itemName.get(position.item_id);
                const quantity = new Decimal(position.quantity);
                return (
                  <tr key={`${position.warehouse_id}-${position.item_id}`} className="hover:bg-brand-50/50">
                    <td className="td font-semibold">{item?.name ?? position.item_id}</td>
                    <td className="td">{warehouseName.get(position.warehouse_id) ?? '—'}</td>
                    <td className={`td font-bold ${quantity.lte(0) ? 'text-brick' : ''}`}>
                      {qty(position.quantity)} {item?.base_unit_name ?? ''}
                    </td>
                    <td className="td">{money(position.average_cost)}</td>
                    <td className="td font-semibold">
                      {money(quantity.times(position.average_cost))}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
