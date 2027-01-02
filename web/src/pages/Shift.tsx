import { locale } from '../i18n';
import { useState } from 'react';
import { get, post } from '../api';
import { Empty, ErrorBox, Field, Loading, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, todayIso } from '../format';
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
  expected_cash: string | null;
  movements: Array<{ document_type: string; amount: string }>;
}

const MOVEMENT_LABEL: Record<string, string> = {
  sale: 'مبيعات نقدية',
  sale_return: 'مرتجعات بيع نقدية',
  purchase: 'مشتريات نقدية',
  purchase_return: 'مرتجعات شراء نقدية',
  expense: 'مصروفات نقدية',
  cheque: 'شيكات حُصّلت/صُرفت',
  receipt: 'سندات قبض من العملاء',
  payment: 'سندات صرف للموردين',
  drawer_movement: 'سحب وإيداع من الدرج',
  installment_plan: 'دفعات مقدمة للأقساط',
  installment_payment: 'سداد أقساط',
  other: 'حركات أخرى',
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
  const expected = current?.expected_cash ? new Decimal(current.expected_cash) : null;
  const counted = countedCash ? new Decimal(countedCash) : null;
  const difference = counted && expected ? counted.minus(expected) : null;

  async function openShift(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    try {
      await post('/shifts/open', { branch_id: session.branchId, opening_cash: openingCash || '0' });
      session.toast('فُتحت الوردية، وأغلقها في آخر اليوم');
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
          ? 'أُقفلت الوردية والدرج مطابق تمامًا'
          : diff.gt(0)
            ? `أُقفلت الوردية وتوجد زيادة ${money(diff)} عن المتوقع`
            : `أُقفلت الوردية ويوجد عجز ${money(diff.abs())} عن المتوقع`,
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
        subtitle="افتح الوردية برصيد الدرج، وفي آخر اليوم عُدّ النقود وسيخبرك البرنامج بالفرق"
      />

      <div className="grid items-start gap-4 lg:grid-cols-2">
        {!current ? (
          <section className="card p-5">
            <h2 className="mb-1 font-bold">لا توجد وردية مفتوحة</h2>
            <p className="mb-4 text-sm leading-relaxed text-stone-500">
              عُدّ النقود الموجودة في الدرج الآن واكتبها، وستُحسب كل حركة نقدية بعد ذلك على هذه الوردية
              حتى تغلقها.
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
                {busy ? 'جارٍ الفتح…' : 'فتح الوردية'}
              </button>
            </form>
          </section>
        ) : (
          <section className="card p-5">
            <h2 className="mb-1 font-bold">وردية مفتوحة</h2>
            <p className="mb-4 text-sm text-stone-500">
              بدأت {new Date(current.shift.opened_at).toLocaleString(locale())} برصيد{' '}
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
              {expected ? (
                <div className="flex items-center justify-between border-t border-stone-200 pt-2.5">
                  <dt className="font-bold">المتوقع وجوده في الدرج الآن</dt>
                  <dd className="text-2xl font-extrabold tabular-nums text-brand-800">{money(expected)}</dd>
                </div>
              ) : (
                <p className="border-t border-stone-200 pt-2.5 text-sm text-stone-500">
                  عدّ دون إظهار المتوقع: عُدّ النقود وأدخلها، وسيظهر المتوقع والفرق بعد إقفال الوردية.
                </p>
              )}
            </dl>

            <form onSubmit={closeShift} className="mt-5 space-y-4">
              <Field label="عُدّ النقود الموجودة في الدرج واكتبها هنا">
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
                    ? 'الدرج مطابق، لا يوجد فرق'
                    : difference.gt(0)
                      ? `توجد زيادة ${money(difference)} عن المتوقع`
                      : `يوجد عجز ${money(difference.abs())} عن المتوقع`}
                </p>
              )}
              <Field label="ملحوظة (اختياري)">
                <input className="input" value={note} onChange={(e) => setNote(e.target.value)} placeholder="مثال: العجز من متبقٍّ دُفع خطأ" />
              </Field>
              <button type="submit" className="btn-amber w-full !py-3" disabled={busy || !counted}>
                {busy ? 'جارٍ القفل…' : 'إقفال الوردية'}
              </button>
            </form>
          </section>
        )}

        <section className="card p-5">
          <h2 className="mb-4 font-bold">ورديات مقفلة سابقة</h2>
          {state.data.history.length === 0 ? (
            <Empty title="لا توجد ورديات مقفلة بعد" hint="ستظهر هنا أول وردية تقفلها مع فرقها" />
          ) : (
            <ul className="divide-y divide-stone-100">
              {state.data.history.map((shift) => {
                const diff = new Decimal(shift.difference ?? '0');
                return (
                  <li key={shift.id} className="py-3 text-sm">
                    <div className="flex items-center justify-between gap-3">
                      <span className="font-semibold">
                        {shift.closed_at ? new Date(shift.closed_at).toLocaleString(locale()) : ''}
                      </span>
                      <span
                        className={`rounded-full px-2.5 py-1 text-[13px] font-bold tabular-nums ${
                          diff.eq(0) ? 'bg-brand-50 text-brand-700' : diff.gt(0) ? 'bg-amber-50 text-amber-800' : 'bg-red-50 text-brick'
                        }`}
                      >
                        {diff.eq(0) ? 'مضبوطة' : diff.gt(0) ? `زيادة ${money(diff)}` : `عجز ${money(diff.abs())}`}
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

      {(session.me.permissions ?? []).includes('drawer') && <DrawerMovements />}
    </div>
  );
}

interface DrawerMovement {
  id: string;
  direction: 'in' | 'out';
  amount: string;
  reason: string;
  note: string;
  is_profit: boolean;
  business_date: string;
  created_at: string;
}

function DrawerMovements() {
  const session = useSession();
  const [direction, setDirection] = useState<'out' | 'in'>('out');
  const [amount, setAmount] = useState('');
  const [reason, setReason] = useState('تسليم للمالك');
  const [comment, setComment] = useState('');
  const [busy, setBusy] = useState(false);
  const { state, reload } = useLoad(
    () => get<DrawerMovement[]>(`/drawer-movements?branch_id=${session.branchId}`),
    [session.branchId],
  );

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (!amount || new Decimal(amount).lte(0)) return;
    setBusy(true);
    try {
      await post('/drawer-movements', {
        client_uuid: crypto.randomUUID(),
        branch_id: session.branchId,
        direction,
        amount,
        reason,
        note: comment.trim(),
        business_date: todayIso(),
      });
      session.toast(direction === 'out' ? 'سُجّل السحب من الخزينة' : 'سُجّل الإيداع في الخزينة');
      setAmount('');
      setComment('');
      void reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في التسجيل', 'error');
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card mt-4 p-5">
      <h2 className="mb-1 font-bold">سحب وإيداع من الدرج</h2>
      <p className="mb-4 text-sm leading-relaxed text-stone-500">
        نقود تخرج من الدرج أو تدخله وليست بيعًا ولا مصروفًا: تسليم للمالك، أو عهدة، أو نقود يضعها المالك
        في الدرج. تُحسب في إقفال الوردية ولا تؤثر في الربح.
      </p>
      <form onSubmit={submit} className="flex flex-wrap items-end gap-3">
        <div className="grid grid-cols-2 rounded-xl bg-stone-200/60 p-1 text-sm font-semibold">
          {(
            [
              ['out', 'سحب من الدرج'],
              ['in', 'إيداع في الدرج'],
            ] as const
          ).map(([value, label]) => (
            <button
              key={value}
              type="button"
              onClick={() => setDirection(value)}
              className={`rounded-lg px-4 py-2 ${direction === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
            >
              {label}
            </button>
          ))}
        </div>
        <Field label="المبلغ">
          <input className="input !w-40 text-center font-bold" dir="ltr" type="number" min="0" step="any" required value={amount} onChange={(e) => setAmount(e.target.value)} placeholder="0.00" />
        </Field>
        <Field label="السبب">
          <select className="input !w-48" value={reason} onChange={(e) => setReason(e.target.value)}>
            <option>تسليم للمالك</option>
            <option>عهدة</option>
            <option>إيداع من المالك</option>
            <option>فئات نقدية صغيرة للدرج</option>
            <option>أخرى</option>
          </select>
        </Field>
        <Field label="تعليق (اختياري)">
          <input
            className="input !w-56"
            value={comment}
            onChange={(e) => setComment(e.target.value)}
            placeholder="مثال: PROFIT لسحب الأرباح"
          />
        </Field>
        <button type="submit" className="btn-primary" disabled={busy}>
          {busy ? 'جارٍ التسجيل…' : 'تسجيل'}
        </button>
      </form>
      {state.status === 'ready' &&
        state.data.some((movement) => movement.is_profit) && (
          <p className="mt-4 rounded-xl bg-brand-50 px-3 py-2 text-sm font-bold text-brand-800">
            إجمالي سحب الأرباح الظاهر: {' '}
            {money(
              state.data
                .filter((movement) => movement.is_profit)
                .reduce((sum, movement) => sum.plus(movement.amount), new Decimal(0)),
            )}
          </p>
        )}
      {state.status === 'ready' && state.data.length > 0 && (
        <ul className="mt-4 divide-y divide-stone-100">
          {state.data.slice(0, 10).map((movement) => (
            <li key={movement.id} className="flex items-center gap-3 py-2.5 text-sm">
              <span
                className={`rounded-full px-2.5 py-1 text-[13px] font-bold ${
                  movement.direction === 'out' ? 'bg-red-50 text-brick' : 'bg-brand-50 text-brand-700'
                }`}
              >
                {movement.direction === 'out' ? 'سحب' : 'إيداع'}
              </span>
              <span className="flex-1">
                {movement.reason || 'دون سبب'}
                {movement.is_profit && (
                  <span className="ms-2 rounded-full bg-brand-700 px-2 py-0.5 text-[12px] font-bold text-white">
                    سحب أرباح
                  </span>
                )}
                {movement.note && (
                  <span className="block text-[13px] text-stone-500">{movement.note}</span>
                )}
                <span className="block text-[13px] text-stone-400">
                  {movement.business_date} · {new Date(movement.created_at).toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' })}
                </span>
              </span>
              <span className="font-bold tabular-nums">
                {movement.direction === 'out' ? '-' : '+'}
                {money(movement.amount)}
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
