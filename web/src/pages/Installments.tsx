import { ChevronDown, Plus } from 'lucide-react';
import { useMemo, useState } from 'react';
import { get, post, type Party } from '../api';
import { Empty, ErrorBox, Field, Loading, Modal, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, addDaysIso, money, todayIso } from '../format';
import { useLoad } from '../hooks';

interface InstallmentRow {
  id: string;
  sequence: number;
  due_date: string;
  amount: string;
  paid_amount: string;
  paid_at: string | null;
}

interface Plan {
  plan: {
    id: string;
    party_name: string;
    total: string;
    down_payment: string;
    interest_percent: string;
    interest_amount: string;
    note: string;
    business_date: string;
  };
  installments: InstallmentRow[];
}

export default function Installments() {
  const session = useSession();
  const [showCreate, setShowCreate] = useState(false);
  const [openPlan, setOpenPlan] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  const { state, reload } = useLoad(async () => {
    const [plans, customers] = await Promise.all([
      get<Plan[]>('/installments'),
      get<Party[]>('/parties?kind=customer'),
    ]);
    return { plans, customers: customers.filter((c) => c.is_active) };
  }, []);

  const summary = useMemo(() => {
    if (state.status !== 'ready') return { remaining: new Decimal(0), overdue: 0 };
    let remaining = new Decimal(0);
    let overdue = 0;
    const today = todayIso();
    for (const { installments } of state.data.plans) {
      for (const installment of installments) {
        const left = new Decimal(installment.amount).minus(installment.paid_amount);
        remaining = remaining.plus(left);
        if (left.gt(0) && installment.due_date < today) overdue += 1;
      }
    }
    return { remaining, overdue };
  }, [state]);

  async function pay(installment: InstallmentRow) {
    setBusyId(installment.id);
    try {
      await post(`/installments/${installment.id}/pay`, { amount: null, business_date: todayIso(), client_uuid: crypto.randomUUID() });
      session.toast('سُجّل سداد القسط ودخل الدرج');
      void reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في سداد القسط', 'error');
    } finally {
      setBusyId(null);
    }
  }

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const today = todayIso();

  return (
    <div>
      <PageHeader
        title="الأقساط"
        subtitle={`إجمالي الأقساط المتبقية لدى العملاء: ${money(summary.remaining)}${summary.overdue ? ` — منها ${summary.overdue} قسط تجاوز موعد استحقاقه` : ''}`}
        actions={
          <button className="btn-primary" onClick={() => setShowCreate(true)}>
            <Plus className="h-4 w-4" />
            خطة تقسيط جديدة
          </button>
        }
      />

      {state.data.plans.length === 0 ? (
        <div className="card">
          <Empty
            title="لا توجد خطط تقسيط بعد"
            hint="قسّط حساب عميل على دفعات شهرية، وسيذكّرك البرنامج بما تجاوز موعد استحقاقه"
          />
        </div>
      ) : (
        <div className="space-y-3">
          {state.data.plans.map(({ plan, installments }) => {
            const paidCount = installments.filter((i) =>
              new Decimal(i.paid_amount).gte(i.amount),
            ).length;
            const remaining = installments.reduce(
              (sum, i) => sum.plus(new Decimal(i.amount).minus(i.paid_amount)),
              new Decimal(0),
            );
            const next = installments.find((i) => new Decimal(i.paid_amount).lt(i.amount));
            const expanded = openPlan === plan.id;
            return (
              <section key={plan.id} className="card overflow-hidden">
                <button
                  className="flex w-full flex-wrap items-center gap-3 px-5 py-4 text-start"
                  onClick={() => setOpenPlan(expanded ? null : plan.id)}
                >
                  <span className="min-w-0 flex-1">
                    <span className="block font-bold">{plan.party_name}</span>
                    <span className="block text-[13px] text-stone-500">
                      إجمالي {money(plan.total)}
                      {new Decimal(plan.down_payment).gt(0) && ` · دفعة مقدمة ${money(plan.down_payment)}`}
                      {new Decimal(plan.interest_amount).gt(0) &&
                        ` · فائدة ${money(plan.interest_amount)} (${plan.interest_percent}%)`}
                      {plan.note && ` · ${plan.note}`}
                    </span>
                  </span>
                  <span className="text-sm text-stone-500">
                    دُفع {paidCount} من {installments.length} قسط
                  </span>
                  {remaining.gt(0) ? (
                    <span className="rounded-full bg-amber-50 px-3 py-1 text-sm font-bold tabular-nums text-amber-800">
                      المتبقي {money(remaining)}
                      {next && ` · التالي ${next.due_date}`}
                    </span>
                  ) : (
                    <span className="rounded-full bg-brand-50 px-3 py-1 text-sm font-bold text-brand-700">
                      اكتملت كلها
                    </span>
                  )}
                  <ChevronDown className={`h-5 w-5 text-stone-400 transition-transform ${expanded ? 'rotate-180' : ''}`} />
                </button>
                {expanded && (
                  <ul className="divide-y divide-stone-100 border-t border-stone-100">
                    {installments.map((installment) => {
                      const left = new Decimal(installment.amount).minus(installment.paid_amount);
                      const done = left.lte(0);
                      const overdue = !done && installment.due_date < today;
                      return (
                        <li key={installment.id} className="flex flex-wrap items-center gap-3 px-5 py-3 text-sm">
                          <span className="font-semibold">قسط {installment.sequence}</span>
                          <span className={`tabular-nums ${overdue ? 'font-bold text-brick' : 'text-stone-500'}`} dir="ltr">
                            {installment.due_date}
                          </span>
                          {overdue && <span className="text-[13px] font-bold text-brick">تجاوز موعد استحقاقه</span>}
                          <span className="flex-1" />
                          <span className="font-bold tabular-nums">{money(installment.amount)}</span>
                          {done ? (
                            <span className="rounded-full bg-brand-50 px-2.5 py-1 text-[13px] font-bold text-brand-700">
                              مدفوع
                            </span>
                          ) : (
                            <button
                              className="btn-outline !py-1.5 text-[13px]"
                              disabled={busyId === installment.id}
                              onClick={() => void pay(installment)}
                            >
                              {busyId === installment.id ? 'جارٍ التسجيل…' : `سداد ${money(left)}`}
                            </button>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                )}
              </section>
            );
          })}
        </div>
      )}

      {showCreate && (
        <CreatePlan
          customers={state.data.customers}
          onClose={() => setShowCreate(false)}
          onCreated={() => {
            setShowCreate(false);
            session.toast('أُنشئت خطة التقسيط');
            void reload();
          }}
        />
      )}
    </div>
  );
}

function CreatePlan({
  customers,
  onClose,
  onCreated,
}: {
  customers: Party[];
  onClose: () => void;
  onCreated: () => void;
}) {
  const [partyId, setPartyId] = useState('');
  const [total, setTotal] = useState('');
  const [downPayment, setDownPayment] = useState('0');
  const [count, setCount] = useState('6');
  const [interest, setInterest] = useState('0');
  const [firstDue, setFirstDue] = useState(addDaysIso(todayIso(), 30));
  const [note, setNote] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const preview = useMemo(() => {
    const totalDec = new Decimal(total || '0');
    const downDec = new Decimal(downPayment || '0');
    const countNum = Number(count) || 0;
    if (totalDec.lte(0) || countNum <= 0 || downDec.gt(totalDec)) return null;
    const financed = totalDec.minus(downDec);
    const interestAmount = financed.times(interest || '0').div(100).toDecimalPlaces(2);
    const perInstallment = financed.plus(interestAmount).div(countNum).toDecimalPlaces(2);
    return { interestAmount, perInstallment };
  }, [total, downPayment, count, interest]);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (!partyId) {
      setError('اختر العميل');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await post('/installments', {
        party_id: partyId,
        total,
        down_payment: downPayment || '0',
        count: Number(count),
        interest_percent: interest || '0',
        first_due_date: firstDue,
        business_date: todayIso(),
        note,
        client_uuid: crypto.randomUUID(),
      });
      onCreated();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'مشكلة في إنشاء الخطة');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title="خطة تقسيط جديدة" onClose={onClose}>
      <form onSubmit={submit} className="space-y-4">
        <Field label="العميل">
          <select className="input" value={partyId} onChange={(e) => setPartyId(e.target.value)}>
            <option value="">اختر العميل…</option>
            {customers.map((customer) => (
              <option key={customer.id} value={customer.id}>{customer.name}</option>
            ))}
          </select>
        </Field>
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label="المبلغ الذي سيُقسَّط">
            <input className="input text-center font-bold" dir="ltr" type="number" min="0" step="any" required value={total} onChange={(e) => setTotal(e.target.value)} placeholder="0.00" />
          </Field>
          <Field label="الدفعة المقدمة (تُؤخذ نقدًا الآن)">
            <input className="input text-center" dir="ltr" type="number" min="0" step="any" value={downPayment} onChange={(e) => setDownPayment(e.target.value)} />
          </Field>
          <Field label="عدد الأقساط الشهرية">
            <input className="input text-center" dir="ltr" type="number" min="1" max="120" required value={count} onChange={(e) => setCount(e.target.value)} />
          </Field>
          <Field label="فائدة % على المتبقي (0 إن لم توجد)">
            <input className="input text-center" dir="ltr" type="number" min="0" step="any" value={interest} onChange={(e) => setInterest(e.target.value)} />
          </Field>
          <Field label="موعد أول قسط">
            <input className="input" type="date" required value={firstDue} onChange={(e) => setFirstDue(e.target.value)} />
          </Field>
          <Field label="ملحوظة (اختياري)">
            <input className="input" value={note} onChange={(e) => setNote(e.target.value)} placeholder="مثال: تقسيط هاتف" />
          </Field>
        </div>
        {preview && (
          <p className="rounded-xl bg-paper px-4 py-3 text-sm font-semibold">
            القسط الشهري تقريبًا {money(preview.perInstallment)}
            {preview.interestAmount.gt(0) && ` (منها فائدة إجمالية ${money(preview.interestAmount)})`}
          </p>
        )}
        <p className="text-[13px] leading-relaxed text-stone-500">
          يُفترض أن هذا المبلغ على العميل أصلًا من بيع آجل. ستُسجَّل الدفعة المقدمة نقدًا في الدرج،
          وكل قسط تسدده بعد ذلك سيدخل الدرج ويقلل ما على العميل.
        </p>
        {error && <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">{error}</p>}
        <div className="flex gap-2">
          <button type="submit" className="btn-primary" disabled={busy}>
            {busy ? 'جارٍ الإنشاء…' : 'إنشاء الخطة'}
          </button>
          <button type="button" className="btn-ghost" onClick={onClose}>إلغاء</button>
        </div>
      </form>
    </Modal>
  );
}
