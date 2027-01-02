import { Barcode, FileSpreadsheet, Pencil, Percent, Plus, Search, Trash2 } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { get, patch, post, type Item, type ItemDetail, type StockPosition } from '../api';
import { Empty, ErrorBox, Field, Loading, Modal, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, normalizeSearch, qty, todayIso } from '../format';
import { useLoad } from '../hooks';
import { exportExcel } from '../excel';

interface UnitRow {
  name: string;
  factor: string;
  barcode: string;
  price: string;
  isBase: boolean;
}

export default function Items() {
  const session = useSession();
  const [search, setSearch] = useState('');
  const [showCreate, setShowCreate] = useState(false);
  const [detail, setDetail] = useState<ItemDetail | null>(null);
  const [editing, setEditing] = useState<ItemDetail | null>(null);
  const [showBulk, setShowBulk] = useState(false);
  const [labels, setLabels] = useState<ItemDetail[] | null>(null);

  const { state, reload } = useLoad(async () => {
    const [items, positions] = await Promise.all([
      get<Item[]>('/items'),
      get<StockPosition[]>(`/stock/positions?warehouse_id=${session.warehouseId}`),
    ]);
    return { items, positions };
  }, [session.warehouseId]);

  const filtered = useMemo(() => {
    if (state.status !== 'ready') return [];
    const term = search.trim();
    if (!term) return state.data.items;
    return state.data.items.filter(
      (item) => normalizeSearch(item.name).includes(normalizeSearch(term)) || normalizeSearch(item.sku).includes(normalizeSearch(term)),
    );
  }, [state, search]);

  async function openDetail(item: Item) {
    try {
      setDetail(await get<ItemDetail>(`/items/${item.id}`));
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في تحميل الصنف', 'error');
    }
  }

  return (
    <div>
      <PageHeader
        title="الأصناف"
        subtitle="كل صنف بوحداته ورمزه الشريطي وسعر بيعه"
        actions={
          <div className="flex flex-wrap gap-2">
            <button
              className="btn-outline"
              onClick={async () => {
                try {
                  setLabels(await get<ItemDetail[]>('/items/details'));
                } catch {
                  session.toast('تعذّر تحميل الأصناف للملصقات', 'error');
                }
              }}
            >
              <Barcode className="h-4 w-4" />
              ملصقات الرمز الشريطي
            </button>
            <button className="btn-outline" onClick={() => setShowBulk(true)}>
              <Percent className="h-4 w-4" />
              تعديل جماعي للأسعار
            </button>
            <button
              className="btn-outline"
              disabled={state.status !== 'ready'}
              onClick={() => {
                if (state.status !== 'ready') return;
                void exportExcel(
                  'cashier-items.xlsx',
                  'الأصناف',
                  state.data.items.map((item) => ({
                    الرمز: item.sku,
                    الاسم: item.name,
                    التصنيف: item.category,
                    الوحدة: item.base_unit_name,
                    الرصيد: Number(
                      state.data.positions.find((pos) => pos.item_id === item.id)?.quantity ?? 0,
                    ),
                  })),
                );
              }}
            >
              <FileSpreadsheet className="h-4 w-4" />
              تصدير Excel
            </button>
            <button className="btn-primary" onClick={() => setShowCreate(true)}>
              <Plus className="h-4 w-4" />
              صنف جديد
            </button>
          </div>
        }
      />

      <div className="relative mb-4 max-w-md">
        <Search className="pointer-events-none absolute start-3 top-1/2 h-4 w-4 -translate-y-1/2 text-stone-400" />
        <input
          className="input !ps-9"
          placeholder="ابحث بالاسم أو الرمز…"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
      </div>

      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' &&
        (filtered.length === 0 ? (
          <div className="card">
            <Empty
              title={search ? 'لا يوجد صنف مطابق للبحث' : 'لا توجد أصناف بعد'}
              hint="أضف أول صنف بوحداته، ثم أنشئ فاتورة شراء ليدخل المخزن"
            />
          </div>
        ) : (
          <div className="card overflow-x-auto">
            <table className="w-full min-w-[720px]">
              <thead className="border-b border-stone-100 bg-stone-50/70">
                <tr>
                  <th className="th">الصنف</th>
                  <th className="th">الرمز</th>
                  <th className="th">الوحدة الأساسية</th>
                  <th className="th">الرصيد في المخزن</th>
                  <th className="th">متوسط التكلفة</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-stone-100">
                {filtered.map((item) => {
                  const position = state.data.positions.find((p) => p.item_id === item.id);
                  return (
                    <tr
                      key={item.id}
                      className="cursor-pointer transition-colors hover:bg-brand-50/50"
                      onClick={() => openDetail(item)}
                    >
                      <td className="td font-semibold">
                        {item.name}
                        {!item.is_active && (
                          <span className="ms-2 rounded bg-stone-200 px-1.5 py-0.5 text-xs font-bold text-stone-500">معطّل</span>
                        )}
                      </td>
                      <td className="td text-stone-500" dir="ltr">
                        {item.sku}
                      </td>
                      <td className="td">{item.base_unit_name}</td>
                      <td className="td font-semibold">
                        {item.track_stock ? qty(position?.quantity ?? '0') : 'دون تتبع'}
                      </td>
                      <td className="td">{position ? money(position.average_cost) : '—'}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ))}

      {showBulk && (
        <BulkPriceModal
          categories={
            state.status === 'ready'
              ? [...new Set(state.data.items.map((i) => i.category).filter(Boolean))]
              : []
          }
          onClose={() => setShowBulk(false)}
          onDone={() => {
            setShowBulk(false);
            void reload();
          }}
        />
      )}
      {labels && <LabelsModal details={labels} onClose={() => setLabels(null)} />}
      {showCreate && (
        <CreateItem
          onClose={() => setShowCreate(false)}
          onCreated={() => {
            setShowCreate(false);
            session.toast('أُضيف الصنف بنجاح');
            void reload();
          }}
        />
      )}

      {editing && (
        <CreateItem
          existing={editing}
          onClose={() => setEditing(null)}
          onCreated={() => {
            setEditing(null);
            session.toast('حُفظ تعديل الصنف');
            void reload();
          }}
        />
      )}

      {detail && (
        <Modal title={detail.item.name} onClose={() => setDetail(null)}>
          <dl className="grid grid-cols-2 gap-3 text-sm">
            <div>
              <dt className="text-stone-400">الرمز</dt>
              <dd className="font-semibold" dir="ltr">
                {detail.item.sku}
              </dd>
            </div>
            <div>
              <dt className="text-stone-400">الحد الأدنى للمخزون</dt>
              <dd className="font-semibold">
                {new Decimal(detail.item.min_stock).gt(0)
                  ? `${qty(detail.item.min_stock)} ${detail.item.base_unit_name}`
                  : 'دون تنبيه'}
                {!detail.item.is_active && <span className="ms-2 rounded bg-stone-200 px-1.5 py-0.5 text-xs font-bold text-stone-500">معطّل</span>}
              </dd>
            </div>
            <div>
              <dt className="text-stone-400">التصنيف</dt>
              <dd className="font-semibold">{detail.item.category || 'دون تصنيف'}</dd>
            </div>
          </dl>
          <button
            className="btn-primary mt-4"
            onClick={() => {
              setEditing(detail);
              setDetail(null);
            }}
          >
            <Pencil className="h-4 w-4" />
            تعديل الصنف
          </button>
          <OpeningStockForm
            detail={detail}
            onDone={() => {
              setDetail(null);
              void reload();
            }}
          />
          {session.advanced && <WholesalePrices detail={detail} onSaved={() => void reload()} />}
          <h3 className="mb-2 mt-5 font-bold">الوحدات</h3>
          <table className="w-full">
            <thead className="border-b border-stone-100">
              <tr>
                <th className="th !px-2">الوحدة</th>
                <th className="th !px-2">عدد الوحدات الأساسية فيها</th>
                <th className="th !px-2">الرمز الشريطي</th>
                <th className="th !px-2">سعر البيع</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-stone-100">
              {detail.units.map((unit) => (
                <tr key={unit.id}>
                  <td className="td !px-2 font-semibold">
                    {unit.name}
                    {unit.is_base && <span className="ms-2 rounded bg-brand-50 px-1.5 py-0.5 text-xs text-brand-700">أساسية</span>}
                  </td>
                  <td className="td !px-2">{qty(unit.factor_to_base)}</td>
                  <td className="td !px-2" dir="ltr">
                    {unit.barcode ?? '—'}
                  </td>
                  <td className="td !px-2">{unit.selling_price ? money(unit.selling_price) : '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Modal>
      )}
    </div>
  );
}

function CreateItem({
  existing,
  onClose,
  onCreated,
}: {
  existing?: ItemDetail;
  onClose: () => void;
  onCreated: () => void;
}) {
  const existingUnitNames = new Set(existing?.units.map((u) => u.name) ?? []);
  const [sku, setSku] = useState(existing?.item.sku ?? '');
  const [name, setName] = useState(existing?.item.name ?? '');
  const [category, setCategory] = useState(existing?.item.category ?? '');
  const [trackStock, setTrackStock] = useState(existing?.item.track_stock ?? true);
  const [isActive, setIsActive] = useState(existing?.item.is_active ?? true);
  const [minStock, setMinStock] = useState(
    existing && new Decimal(existing.item.min_stock).gt(0) ? qty(existing.item.min_stock) : '',
  );
  const [units, setUnits] = useState<UnitRow[]>(
    existing
      ? existing.units.map((u) => ({
          name: u.name,
          factor: u.factor_to_base,
          barcode: u.barcode ?? '',
          price: u.selling_price ?? '',
          isBase: u.is_base,
        }))
      : [{ name: 'قطعة', factor: '1', barcode: '', price: '', isBase: true }],
  );
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  function updateUnit(index: number, patch: Partial<UnitRow>) {
    setUnits((rows) => rows.map((row, i) => (i === index ? { ...row, ...patch } : row)));
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const base = units.find((u) => u.isBase);
      const unitRows = units.map((unit) => ({
        name: unit.name,
        factor_to_base: unit.factor,
        barcode: unit.barcode || null,
        selling_price: unit.price || null,
        is_base: unit.isBase,
      }));
      if (existing) {
        await patch(`/items/${existing.item.id}`, {
          name,
          tax_rate_percent: '0',
          price_includes_tax: false,
          track_stock: trackStock,
          is_active: isActive,
          min_stock: minStock || '0',
          category,
          units: unitRows,
        });
      } else {
        await post('/items', {
          sku,
          name,
          base_unit_name: base?.name ?? 'قطعة',
          tax_rate_percent: '0',
          price_includes_tax: false,
          track_stock: trackStock,
          min_stock: minStock || '0',
          category,
          units: unitRows,
        });
      }
      onCreated();
    } catch (err) {
      setError(err instanceof Error ? err.message : existing ? 'مشكلة في حفظ التعديل' : 'مشكلة في إضافة الصنف');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title={existing ? `تعديل: ${existing.item.name}` : 'صنف جديد'} onClose={onClose} wide>
      <form onSubmit={submit} className="space-y-4">
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="اسم الصنف">
            <input className="input" value={name} onChange={(e) => setName(e.target.value)} required placeholder="مثال: سكر أبيض 1 كجم" />
          </Field>
          <Field label="الرمز (SKU)">
            <input className="input disabled:opacity-60" dir="ltr" value={sku} onChange={(e) => setSku(e.target.value)} required placeholder="SUG-1KG" disabled={!!existing} />
          </Field>
          <Field label="التصنيف (مشروبات، وجبات خفيفة…)">
            <input className="input" value={category} onChange={(e) => setCategory(e.target.value)} placeholder="اختياري — لتصفية مربعات البيع" list="cashier-categories" />
            <datalist id="cashier-categories">
              {['مشروبات', 'وجبات خفيفة', 'حلويات', 'سجائر ومعسل', 'بقالة', 'ألبان', 'مجمدات', 'منظفات'].map((name) => (
                <option key={name} value={name} />
              ))}
            </datalist>
          </Field>
          <Field label="الحد الأدنى للمخزون (تنبيه النقص)">
            <input className="input" type="number" min="0" step="any" value={minStock} onChange={(e) => setMinStock(e.target.value)} placeholder="دون تنبيه" />
          </Field>
          <div className="flex items-end gap-5 pb-2 text-sm font-medium">
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={trackStock} onChange={(e) => setTrackStock(e.target.checked)} className="h-4 w-4 accent-brand-700" />
              تتبع مخزون
            </label>
            {existing && (
              <label className="flex items-center gap-2">
                <input type="checkbox" checked={isActive} onChange={(e) => setIsActive(e.target.checked)} className="h-4 w-4 accent-brand-700" />
                صنف نشط (أزل العلامة لتعطيله)
              </label>
            )}
          </div>
        </div>

        <div>
          <div className="mb-2 flex items-center justify-between">
            <h3 className="font-bold">الوحدات</h3>
            <button
              type="button"
              className="btn-ghost !py-1.5 text-[13px]"
              onClick={() =>
                setUnits((rows) => [...rows, { name: '', factor: '', barcode: '', price: '', isBase: false }])
              }
            >
              <Plus className="h-4 w-4" /> وحدة أخرى (دستة / كرتونة)
            </button>
          </div>
          <div className="space-y-2">
            {units.map((unit, index) => (
              <div key={index} className="grid grid-cols-[1fr_110px_1fr_120px_36px] items-end gap-2">
                <Field label={index === 0 ? 'اسم الوحدة' : ''}>
                  <input className="input disabled:opacity-60" value={unit.name} onChange={(e) => updateUnit(index, { name: e.target.value })} required placeholder="قطعة" disabled={existingUnitNames.has(unit.name)} />
                </Field>
                <Field label={index === 0 ? 'معامل التحويل' : ''}>
                  <input
                    className="input"
                    type="number"
                    min="0"
                    step="any"
                    value={unit.factor}
                    disabled={unit.isBase || existingUnitNames.has(unit.name)}
                    onChange={(e) => updateUnit(index, { factor: e.target.value })}
                    required
                  />
                </Field>
                <Field label={index === 0 ? 'الرمز الشريطي' : ''}>
                  <input className="input" dir="ltr" value={unit.barcode} onChange={(e) => updateUnit(index, { barcode: e.target.value })} placeholder="622…" />
                </Field>
                <Field label={index === 0 ? 'سعر البيع' : ''}>
                  <input className="input" type="number" min="0" step="any" value={unit.price} onChange={(e) => updateUnit(index, { price: e.target.value })} placeholder="0.00" />
                </Field>
                {unit.isBase ? (
                  <span className="pb-2.5 text-center text-xs font-bold text-brand-700">أساسية</span>
                ) : existingUnitNames.has(unit.name) ? (
                  <span className="pb-2.5 text-center text-xs text-stone-400">موجودة</span>
                ) : (
                  <button
                    type="button"
                    aria-label="حذف الوحدة"
                    className="mb-1 rounded-lg p-2 text-stone-400 hover:bg-red-50 hover:text-brick"
                    onClick={() => setUnits((rows) => rows.filter((_, i) => i !== index))}
                  >
                    <Trash2 className="h-4 w-4" />
                  </button>
                )}
              </div>
            ))}
          </div>
          <p className="mt-2 text-[13px] text-stone-400">
            ممعامل التحويل هو عدد الوحدات الأساسية في هذه الوحدة هذه الوحدة؛ مثال: الكرتونة 12 قطعة.
            {existing && ' أسماء الوحدات الموجودة وعواملها ثابتة حفاظًا على الفواتير القديمة، لكن يمكنك تغيير سعرها ورمزها الشريطي وإضافة وحدة جديدة.'}
          </p>
        </div>

        {error && <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">{error}</p>}
        <div className="flex justify-start gap-2 pt-1">
          <button type="submit" className="btn-primary" disabled={busy}>
            {busy ? 'جارٍ الحفظ…' : existing ? 'حفظ التعديل' : 'حفظ الصنف'}
          </button>
          <button type="button" className="btn-ghost" onClick={onClose}>
            إلغاء
          </button>
        </div>
      </form>
    </Modal>
  );
}


function OpeningStockForm({ detail, onDone }: { detail: ItemDetail; onDone: () => void }) {
  const session = useSession();
  const [quantity, setQuantity] = useState('');
  const [unitCost, setUnitCost] = useState('0');
  const [busy, setBusy] = useState(false);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    try {
      const result = await post<{ created: number; errors: Array<{ message: string }> }>(
        '/import/opening-stock',
        {
          warehouse_id: session.warehouseId,
          business_date: todayIso(),
          rows: [{ sku: detail.item.sku, quantity, unit_cost: unitCost }],
        },
      );
      if (result.created > 0) {
        session.toast(`أُدخل رصيد ${quantity} ${detail.item.base_unit_name} من ${detail.item.name}`);
        onDone();
      } else {
        session.toast(result.errors[0]?.message ?? 'مشكلة في إدخال الرصيد', 'error');
      }
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في إدخال الرصيد', 'error');
    } finally {
      setBusy(false);
    }
  }

  return (
    <form onSubmit={submit} className="mt-5 rounded-2xl bg-paper p-4">
      <h3 className="mb-1 font-bold">إدخال رصيد موجود فعلًا</h3>
      <p className="mb-3 text-[13px] leading-relaxed text-stone-500">
        إذا كانت البضاعة موجودة في المحل أصلًا ولن تنشئ فاتورة شراء، فأدخل الكمية هنا وستُضاف
        إلى المخزون مباشرة. يمكن أن تكون التكلفة صفرًا إذا لم ترد حسابها، لكن ربح بيعها عندئذٍ
        سيُحسب كله ربحًا لأن تكلفتها صفر.
      </p>
      <div className="grid grid-cols-[1fr_1fr_auto] items-end gap-2">
        <Field label={`الكمية (${detail.item.base_unit_name})`}>
          <input className="input" type="number" min="0" step="any" required value={quantity} onChange={(e) => setQuantity(e.target.value)} placeholder="0" />
        </Field>
        <Field label="تكلفة القطعة">
          <input className="input" type="number" min="0" step="any" required value={unitCost} onChange={(e) => setUnitCost(e.target.value)} placeholder="0.00" />
        </Field>
        <button type="submit" className="btn-outline" disabled={busy}>
          {busy ? 'جارٍ…' : 'إدخال الرصيد'}
        </button>
      </div>
    </form>
  );
}


function WholesalePrices({ detail, onSaved }: { detail: ItemDetail; onSaved: () => void }) {
  const session = useSession();
  const priceOf = (listType: string) =>
    detail.prices?.find((price) => price.list_type === listType)?.price ?? '';
  const [halfWholesale, setHalfWholesale] = useState(priceOf('half_wholesale'));
  const [wholesale, setWholesale] = useState(priceOf('wholesale'));
  const [busy, setBusy] = useState(false);

  async function save() {
    setBusy(true);
    try {
      if (halfWholesale) {
        await post(`/items/${detail.item.id}/prices`, { list_type: 'half_wholesale', price: halfWholesale });
      }
      if (wholesale) {
        await post(`/items/${detail.item.id}/prices`, { list_type: 'wholesale', price: wholesale });
      }
      session.toast('حُفظت أسعار الجملة، وستظهر في نقطة البيع عند اختيار نوع السعر');
      onSaved();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في حفظ الأسعار', 'error');
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="mt-5 rounded-2xl bg-paper p-4">
      <h3 className="mb-1 font-bold">أسعار الجملة ونصف الجملة</h3>
      <p className="mb-3 text-[13px] text-stone-500">
        سعر {detail.item.base_unit_name} الواحدة. وفي نقطة البيع يمكنك التبديل بين التجزئة ونصف الجملة والجملة.
      </p>
      <div className="flex flex-wrap items-end gap-3">
        <Field label="نصف الجملة">
          <input className="input !w-32 text-center" dir="ltr" type="number" min="0" step="any" value={halfWholesale} onChange={(e) => setHalfWholesale(e.target.value)} placeholder="—" />
        </Field>
        <Field label="الجملة">
          <input className="input !w-32 text-center" dir="ltr" type="number" min="0" step="any" value={wholesale} onChange={(e) => setWholesale(e.target.value)} placeholder="—" />
        </Field>
        <button className="btn-outline" onClick={() => void save()} disabled={busy}>
          {busy ? 'جارٍ الحفظ…' : 'حفظ الأسعار'}
        </button>
      </div>
    </div>
  );
}

function BulkPriceModal({
  categories,
  onClose,
  onDone,
}: {
  categories: string[];
  onClose: () => void;
  onDone: () => void;
}) {
  const session = useSession();
  const [percent, setPercent] = useState('');
  const [category, setCategory] = useState('');
  const [busy, setBusy] = useState(false);
  const apply = async () => {
    if (!percent || Number(percent) === 0) return;
    if (
      !window.confirm(
        `سيتغير سعر بيع ${category ? `أصناف «${category}»` : 'كل الأصناف'} بنسبة ${percent}%. هل أنت متأكد؟`,
      )
    ) {
      return;
    }
    setBusy(true);
    try {
      const result = await post<{ changed: number }>('/items/bulk-price', {
        percent,
        category: category || null,
      });
      session.toast(`عُدّلت أسعار ${result.changed} صنف`);
      onDone();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'تعذّر التعديل', 'error');
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal title="تعديل جماعي لأسعار البيع" onClose={onClose}>
      <div className="space-y-3">
        <Field label="النسبة % (موجبة للزيادة وسالبة للتخفيض)">
          <input
            className="input text-center"
            dir="ltr"
            type="number"
            step="any"
            value={percent}
            onChange={(e) => setPercent(e.target.value)}
            placeholder="10 أو -5"
          />
        </Field>
        <Field label="التصنيف">
          <select className="input" value={category} onChange={(e) => setCategory(e.target.value)}>
            <option value="">كل الأصناف</option>
            {categories.map((c) => (
              <option key={c} value={c}>
                {c}
              </option>
            ))}
          </select>
        </Field>
        <button className="btn-primary" disabled={busy || !percent} onClick={() => void apply()}>
          {busy ? 'جارٍ التعديل…' : 'تطبيق التعديل'}
        </button>
      </div>
    </Modal>
  );
}

function BarcodeSvg({ value }: { value: string }) {
  const ref = useRef<SVGSVGElement>(null);
  useEffect(() => {
    let cancelled = false;
    void import('jsbarcode').then((module) => {
      if (!cancelled && ref.current) {
        try {
          module.default(ref.current, value, {
            format: 'CODE128',
            width: 1.6,
            height: 42,
            fontSize: 12,
            margin: 2,
          });
        } catch {
          // Unencodable value: the printed text under it still shows.
        }
      }
    });
    return () => {
      cancelled = true;
    };
  }, [value]);
  return <svg ref={ref} />;
}

function LabelsModal({
  details,
  onClose,
}: {
  details: ItemDetail[];
  onClose: () => void;
}) {
  const [copies, setCopies] = useState('1');
  const printable = details.filter((d) => d.item.is_active);
  const count = Math.max(1, Math.min(20, Number(copies) || 1));
  return (
    <Modal title="ملصقات الرمز الشريطي" onClose={onClose} wide>
      <div className="mb-4 flex flex-wrap items-end gap-3">
        <Field label="نسخ لكل صنف">
          <input
            className="input !w-24 text-center"
            type="number"
            min="1"
            max="20"
            value={copies}
            onChange={(e) => setCopies(e.target.value)}
          />
        </Field>
        <button className="btn-primary" onClick={() => window.print()}>
          طباعة الملصقات
        </button>
        <p className="text-sm text-stone-500">
          {printable.length} صنف. الصنف دون رمز شريطي يُطبع برمزه الداخلي.
        </p>
      </div>
      <div id="labels-print" className="grid grid-cols-3 gap-2">
        {printable.flatMap((detail) => {
          const base = detail.units.find((u) => u.is_base) ?? detail.units[0];
          const code = base?.barcode || detail.item.sku;
          return Array.from({ length: count }, (_, index) => (
            <div
              key={`${detail.item.id}-${index}`}
              className="label-cell rounded-lg border border-stone-200 p-2 text-center"
            >
              <p className="truncate text-[13px] font-bold">{detail.item.name}</p>
              <BarcodeSvg value={code} />
              {base?.selling_price && (
                <p className="text-sm font-extrabold">{money(base.selling_price)}</p>
              )}
            </div>
          ));
        })}
      </div>
    </Modal>
  );
}
