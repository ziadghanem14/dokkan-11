import { useState } from 'react';
import { get, post } from '../api';
import { Empty, ErrorBox, Field, Loading, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money } from '../format';
import { useLoad } from '../hooks';

interface ShiftRow {
  id: string;
  status: 'open' | 'closed';
  opening_cash: string;
  opened_at: string;
  counted_cash: string | null;
  expected_cash: string | null;
  difference: string | null;
  note: string;
  closed_at: string | null;
}

interface CurrentShift {
  shift: ShiftRow;
  expected_cash: string;
  movements: Array<{ document_type: string; amount: string }>;
}

const MOVEMENT_LABEL: Record<string, string> = {
  sale: 'مبيعات نقدي',
  sale_return: 'مرتجعات بيع نقدي',
  purchase: 'مشتريات نقدي',
  purchase_return: 'مرتجعات شراء نقدي',
  expense: 'مصروفات نقدي',
  cheque: 'شيكات اتحصلت/اتصرفت',
  receipt: 'سندات قبض من عملاء',
  payment: 'سندات صرف لموردين',
  other: 'حركات تانية',
};

export default function Shift() {
  const session = useSession();
  const [openingCash, setOpeningCash] = useState('0');
  const [countedCash, setCountedCash] = useState('');
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);

  const { state, reload } = useLoad(async () => {
    const [current, history] = await Promise.all([
      get<CurrentShift | null>(`/shifts/current?branch_id=${session.branchId}`),
      get<ShiftRow[]>(`/shifts?branch_id=${session.branchId}`),
    ]);
    return { current, history: history.filter((s) => s.status === 'closed') };
  }, [session.branchId]);

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const current = state.data.current;
  const expected = current ? new Decimal(current.expected_cash) : new Decimal(0);
  const counted = countedCash ? new Decimal(countedCash) : null;
  const difference = counted ? counted.minus(expected) : null;

  async function openShift(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    try {
      await post('/shifts/open', { branch_id: session.branchId, opening_cash: openingCash || '0' });
      session.toast('اتفتحت الوردية، بيع براحتك واقفلها آخر اليوم');
      void reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في فتح الوردية', 'error');
    } finally {
      setBusy(false);
    }
  }

  async function closeShift(event: React.FormEvent) {
    event.preventDefault();
    if (!current || !counted) return;
    setBusy(true);
    try {
      const closed = await post<ShiftRow>(`/shifts/${current.shift.id}/close`, {
        counted_cash: countedCash,
        note,
      });
      const diff = new Decimal(closed.difference ?? '0');
      session.toast(
        diff.eq(0)
          ? 'اتقفلت الوردية والدرج مظبوط على القرش'
          : diff.gt(0)
            ? `اتقفلت الوردية وفي زيادة ${money(diff)} عن المتوقع`
            : `اتقفلت الوردية وفي عجز ${money(diff.abs())} عن المتوقع`,
        diff.eq(0) ? 'success' : 'error',
      );
      setCountedCash('');
      setNote('');
      void reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في قفل الوردية', 'error');
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <PageHeader
        title="الوردية وإقفال الدرج"
        subtitle="افتح الوردية برصيد الدرج، وآخر اليوم عد الفلوس والبرنامج يقولك الفرق"
      />

      <div className="grid items-start gap-4 lg:grid-cols-2">
        {!current ? (
          <section className="card p-5">
            <h2 className="mb-1 font-bold">مفيش وردية مفتوحة</h2>
            <p className="mb-4 text-sm leading-relaxed text-stone-500">
              عد الفلوس اللي في الدرج دلوقتي واكتبها، وكل حركة نقدي بعد كده هتتحسب على الوردية دي
              لحد ما تقفلها.
            </p>
            <form onSubmit={openShift} className="space-y-4">
              <Field label="رصيد بداية الوردية في الدرج">
                <input
                  className="input text-center text-lg font-bold"
                  dir="ltr"
                  type="number"
                  min="0"
                  step="any"
                  required
                  value={openingCash}
                  onChange={(e) => setOpeningCash(e.target.value)}
                />
              </Field>
              <button type="submit" className="btn-amber w-full !py-3" disabled={busy}>
                {busy ? 'جاري الفتح…' : 'فتح الوردية'}
              </button>
            </form>
          </section>
        ) : (
          <section className="card p-5">
            <h2 className="mb-1 font-bold">وردية مفتوحة</h2>
            <p className="mb-4 text-sm text-stone-500">
              بدأت {new Date(current.shift.opened_at).toLocaleString('ar-EG')} برصيد{' '}
              {money(current.shift.opening_cash)}
            </p>
            <dl className="space-y-2 rounded-2xl bg-paper p-4 text-sm">
              <div className="flex justify-between">
                <dt className="text-stone-500">رصيد البداية</dt>
                <dd className="font-semibold tabular-nums">{money(current.shift.opening_cash)}</dd>
              </div>
              {current.movements.map((movement) => {
                const amount = new Decimal(movement.amount);
                return (
                  <div key={movement.document_type} className="flex justify-between">
                    <dt className="text-stone-500">{MOVEMENT_LABEL[movement.document_type] ?? movement.document_type}</dt>
                    <dd className={`font-semibold tabular-nums ${amount.lt(0) ? 'text-brick' : 'text-brand-700'}`}>
                      {amount.gt(0) ? '+' : ''}
                      {money(amount)}
                    </dd>
                  </div>
                );
              })}
              <div className="flex items-center justify-between border-t border-stone-200 pt-2.5">
                <dt className="font-bold">المفروض في الدرج دلوقتي</dt>
                <dd className="text-2xl font-extrabold tabular-nums text-brand-800">{money(expected)}</dd>
              </div>
            </dl>

            <form onSubmit={closeShift} className="mt-5 space-y-4">
              <Field label="عد الفلوس اللي في الدرج واكتبها هنا">
                <input
                  className="input text-center text-lg font-bold"
                  dir="ltr"
                  type="number"
                  min="0"
                  step="any"
                  required
                  value={countedCash}
                  onChange={(e) => setCountedCash(e.target.value)}
                  placeholder="0.00"
                />
              </Field>
              {difference && (
                <p
                  className={`rounded-xl px-4 py-3 text-sm font-bold ${
                    difference.eq(0)
                      ? 'bg-brand-50 text-brand-700'
                      : difference.gt(0)
                        ? 'bg-amber-50 text-amber-800'
                        : 'bg-red-50 text-brick'
                  }`}
                >
                  {difference.eq(0)
                    ? 'الدرج مظبوط، مفيش فرق'
                    : difference.gt(0)
                      ? `في زيادة ${money(difference)} عن المتوقع`
                      : `في عجز ${money(difference.abs())} عن المتوقع`}
                </p>
              )}
              <Field label="ملحوظة (اختياري)">
                <input className="input" value={note} onChange={(e) => setNote(e.target.value)} placeholder="مثال: العجز من باقي اتدفع غلط" />
              </Field>
              <button type="submit" className="btn-amber w-full !py-3" disabled={busy || !counted}>
                {busy ? 'جاري القفل…' : 'إقفال الوردية'}
              </button>
            </form>
          </section>
        )}

        <section className="card p-5">
          <h2 className="mb-4 font-bold">ورديات مقفولة قبل كده</h2>
          {state.data.history.length === 0 ? (
            <Empty title="لسه مفيش ورديات مقفولة" hint="أول وردية تقفلها هتظهر هنا بفرقها" />
          ) : (
            <ul className="divide-y divide-stone-100">
              {state.data.history.map((shift) => {
                const diff = new Decimal(shift.difference ?? '0');
                return (
                  <li key={shift.id} className="py-3 text-sm">
                    <div className="flex items-center justify-between gap-3">
                      <span className="font-semibold">
                        {shift.closed_at ? new Date(shift.closed_at).toLocaleString('ar-EG') : ''}
                      </span>
                      <span
                        className={`rounded-full px-2.5 py-1 text-[13px] font-bold tabular-nums ${
                          diff.eq(0) ? 'bg-brand-50 text-brand-700' : diff.gt(0) ? 'bg-amber-50 text-amber-800' : 'bg-red-50 text-brick'
                        }`}
                      >
                        {diff.eq(0) ? 'مظبوطة' : diff.gt(0) ? `زيادة ${money(diff)}` : `عجز ${money(diff.abs())}`}
                      </span>
                    </div>
                    <p className="mt-1 text-stone-500 tabular-nums">
                      بداية {money(shift.opening_cash)} · متوقع {money(shift.expected_cash ?? '0')} · معدود{' '}
                      {money(shift.counted_cash ?? '0')}
                      {shift.note && ` · ${shift.note}`}
                    </p>
                  </li>
                );
              })}
            </ul>
          )}
        </section>
      </div>
    </div>
  );
}
