import { get, post, type Item, type StockPosition, type Warehouse } from '../api';
import { useState } from 'react';
import { Field } from '../components/ui';
import { todayIso } from '../format';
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
      {(session.me.permissions ?? []).includes('stock_adjust') && (
        <div className="mb-4 grid items-start gap-4 lg:grid-cols-2">
          <CountAdjustment
            items={state.data.items.filter((item) => item.track_stock && item.is_active)}
            positions={state.data.positions}
            onDone={() => void reload()}
          />
          <TransferStock
            items={state.data.items.filter((item) => item.track_stock && item.is_active)}
            positions={state.data.positions}
            onDone={() => void reload()}
          />
        </div>
      )}
      {state.data.positions.length === 0 ? (
        <div className="card">
          <Empty title="المخزن فارغ" hint="أنشئ فاتورة شراء لتدخل البضاعة إلى المخزن" />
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


function CountAdjustment({
  items,
  positions,
  onDone,
}: {
  items: Item[];
  positions: StockPosition[];
  onDone: () => void;
}) {
  const session = useSession();
  const [warehouseId, setWarehouseId] = useState(session.warehouseId);
  const [itemId, setItemId] = useState('');
  const [counted, setCounted] = useState('');
  const [busy, setBusy] = useState(false);
  const current = positions.find((p) => p.warehouse_id === warehouseId && p.item_id === itemId);
  const item = items.find((i) => i.id === itemId);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (!itemId || counted === '') return;
    const systemQty = new Decimal(current?.quantity ?? '0');
    const countedQty = new Decimal(counted);
    if (countedQty.lt(systemQty)) {
      const shortage = systemQty.minus(countedQty);
      if (
        !window.confirm(
          `الرصيد في البرنامج ${qty(systemQty.toString())} وعددت ${qty(counted)}، أي عجز ${qty(shortage.toString())} ${item?.base_unit_name ?? ''}.\nسيُنشأ تلقائيًا فاتورة بيع نقدية بالعجز بسعر بيع الصنف، وستزيد النقود المتوقعة في الدرج بقيمتها. متابعة؟`,
        )
      ) {
        return;
      }
    }
    setBusy(true);
    try {
      const result = await post<{ before: string; counted: string; difference: string; value: string; invoice_number: string | null; unit_price: string | null }>(
        '/stock/adjustments',
        {
          warehouse_id: warehouseId,
          item_id: itemId,
          counted_quantity: counted,
          business_date: todayIso(),
          note: '',
        },
      );
      const diff = new Decimal(result.difference);
      session.toast(
        diff.gt(0)
          ? `سُجّلت زيادة جرد ${qty(result.difference)} بقيمة ${money(result.value)}`
          : `عجز جرد ${qty(diff.abs().toString())} × ${money(result.unit_price ?? '0')}: أُنشئت فاتورة بيع نقدية ${result.invoice_number ?? ''} بقيمة ${money(result.value)}`,
        diff.gt(0) ? 'success' : 'error',
      );
      setCounted('');
      onDone();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في التسوية', 'error');
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card p-5">
      <h2 className="mb-1 font-bold">جرد وتسوية</h2>
      <p className="mb-4 text-sm text-stone-500">
        عُدّ الصنف فعليًا واكتب ما وجدته. إن نقص العدد عن رصيد البرنامج أُنشئت تلقائيًا فاتورة بيع نقدية بالعجز بسعر بيع الصنف، وإن زاد سُجّلت الزيادة تسوية جرد.
      </p>
      <form onSubmit={submit} className="space-y-3">
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label="المخزن">
            <select className="input" value={warehouseId} onChange={(e) => setWarehouseId(e.target.value)}>
              {session.warehouses.map((warehouse) => (
                <option key={warehouse.id} value={warehouse.id}>{warehouse.name}</option>
              ))}
            </select>
          </Field>
          <Field label="الصنف">
            <select className="input" value={itemId} onChange={(e) => setItemId(e.target.value)} required>
              <option value="">اختر الصنف…</option>
              {items.map((entry) => (
                <option key={entry.id} value={entry.id}>
                  {entry.sku} — {entry.name}
                </option>
              ))}
            </select>
          </Field>
        </div>
        {item && (
          <p className="text-sm text-stone-500">
            الرصيد في البرنامج الآن:{' '}
            <b className="tabular-nums text-ink">{qty(current?.quantity ?? '0')} {item.base_unit_name}</b>
          </p>
        )}
        <div className="flex items-end gap-3">
          <Field label="الكمية التي عددتها فعليًا">
            <input className="input !w-44 text-center font-bold" dir="ltr" type="number" min="0" step="any" required value={counted} onChange={(e) => setCounted(e.target.value)} placeholder="0" />
          </Field>
          <button type="submit" className="btn-primary" disabled={busy || !itemId}>
            {busy ? 'جارٍ التسوية…' : 'تسجيل الجرد'}
          </button>
        </div>
      </form>
    </section>
  );
}

function TransferStock({
  items,
  positions,
  onDone,
}: {
  items: Item[];
  positions: StockPosition[];
  onDone: () => void;
}) {
  const session = useSession();
  const [fromWarehouse, setFromWarehouse] = useState(session.warehouseId);
  const [toWarehouse, setToWarehouse] = useState('');
  const [itemId, setItemId] = useState('');
  const [quantity, setQuantity] = useState('');
  const [busy, setBusy] = useState(false);
  const current = positions.find((p) => p.warehouse_id === fromWarehouse && p.item_id === itemId);
  const item = items.find((i) => i.id === itemId);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (!itemId || !toWarehouse || !quantity) return;
    setBusy(true);
    try {
      await post('/stock/transfers', {
        from_warehouse_id: fromWarehouse,
        to_warehouse_id: toWarehouse,
        item_id: itemId,
        quantity,
        business_date: todayIso(),
      });
      session.toast('حُوّلت البضاعة إلى المخزن الآخر');
      setQuantity('');
      onDone();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في التحويل', 'error');
    } finally {
      setBusy(false);
    }
  }

  if (session.warehouses.length < 2) {
    return (
      <section className="card p-5">
        <h2 className="mb-1 font-bold">تحويل بين مخازن</h2>
        <p className="text-sm leading-relaxed text-stone-500">
          لديك مخزن واحد فقط الآن. أضف مخزنًا آخر من الإعدادات لتتمكن من تحويل البضاعة بينهما.
        </p>
      </section>
    );
  }

  return (
    <section className="card p-5">
      <h2 className="mb-1 font-bold">تحويل بين مخازن</h2>
      <p className="mb-4 text-sm text-stone-500">تُنقل البضاعة بمتوسط تكلفتها، دون أن تؤثر في الأرباح.</p>
      <form onSubmit={submit} className="space-y-3">
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label="من مخزن">
            <select className="input" value={fromWarehouse} onChange={(e) => setFromWarehouse(e.target.value)}>
              {session.warehouses.map((warehouse) => (
                <option key={warehouse.id} value={warehouse.id}>{warehouse.name}</option>
              ))}
            </select>
          </Field>
          <Field label="إلى مخزن">
            <select className="input" value={toWarehouse} onChange={(e) => setToWarehouse(e.target.value)} required>
              <option value="">اختر المخزن…</option>
              {session.warehouses
                .filter((warehouse) => warehouse.id !== fromWarehouse)
                .map((warehouse) => (
                  <option key={warehouse.id} value={warehouse.id}>{warehouse.name}</option>
                ))}
            </select>
          </Field>
        </div>
        <Field label="الصنف">
          <select className="input" value={itemId} onChange={(e) => setItemId(e.target.value)} required>
            <option value="">اختر الصنف…</option>
            {items.map((entry) => (
              <option key={entry.id} value={entry.id}>
                {entry.sku} — {entry.name}
              </option>
            ))}
          </select>
        </Field>
        {item && (
          <p className="text-sm text-stone-500">
            المتاح في مخزن المصدر:{' '}
            <b className="tabular-nums text-ink">{qty(current?.quantity ?? '0')} {item.base_unit_name}</b>
          </p>
        )}
        <div className="flex items-end gap-3">
          <Field label="كمية التحويل">
            <input className="input !w-44 text-center font-bold" dir="ltr" type="number" min="0" step="any" required value={quantity} onChange={(e) => setQuantity(e.target.value)} placeholder="0" />
          </Field>
          <button type="submit" className="btn-primary" disabled={busy || !itemId || !toWarehouse}>
            {busy ? 'جارٍ التحويل…' : 'تحويل'}
          </button>
        </div>
      </form>
    </section>
  );
}
