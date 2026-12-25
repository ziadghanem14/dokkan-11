import { Plus } from 'lucide-react';
import { useState } from 'react';
import { get, post, type Party } from '../api';
import { Empty, ErrorBox, Field, Loading, Modal, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, todayIso } from '../format';
import { useLoad } from '../hooks';

interface Expense {
  id: string;
  category: string;
  amount: string;
  settlement: 'cash' | 'credit';
  party_name: string | null;
  business_date: string;
  note: string;
}

const PRESETS = ['إيجار', 'كهرباء ومياه', 'رواتب', 'نقل وتنقلات', 'صيانة', 'تسويق', 'أدوات ومستهلكات', 'أخرى'];

export default function Expenses() {
  const session = useSession();
  const [showCreate, setShowCreate] = useState(false);
  const { state, reload } = useLoad(async () => {
    const [expenses, suppliers] = await Promise.all([
      get<Expense[]>('/expenses'),
      get<Party[]>('/parties?kind=supplier'),
    ]);
    return { expenses, suppliers: suppliers.filter((s) => s.is_active) };
  }, []);

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const monthPrefix = todayIso().slice(0, 7);
  const monthTotal = state.data.expenses
    .filter((e) => e.business_date.startsWith(monthPrefix))
    .reduce((sum, e) => sum.plus(e.amount), new Decimal(0));

  return (
    <div>
      <PageHeader
        title="المصروفات"
        subtitle={`مصروفات هذا الشهر حتى الآن: ${money(monthTotal)} — وتُخصم من صافي الربح في التقارير`}
        actions={
          <button className="btn-primary" onClick={() => setShowCreate(true)}>
            <Plus className="h-4 w-4" />
            مصروف جديد
          </button>
        }
      />

      {state.data.expenses.length === 0 ? (
        <div className="card">
          <Empty title="لا توجد مصروفات مسجلة بعد" hint="سجّل الإيجار والكهرباء والرواتب ليظهر صافي ربحك صحيحًا" />
        </div>
      ) : (
        <div className="card overflow-x-auto">
          <table className="w-full min-w-[640px]">
            <thead className="border-b border-stone-100 bg-stone-50/70">
              <tr>
                <th className="th">التاريخ</th>
                <th className="th">البند</th>
                <th className="th">طريقة الدفع</th>
                <th className="th">ملحوظة</th>
                <th className="th">المبلغ</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-stone-100">
              {state.data.expenses.map((expense) => (
                <tr key={expense.id} className="transition-colors hover:bg-brand-50/50">
                  <td className="td tabular-nums" dir="ltr">{expense.business_date}</td>
                  <td className="td font-semibold">{expense.category}</td>
                  <td className="td text-stone-500">
                    {expense.settlement === 'cash' ? 'نقدي من الدرج' : `آجل — ${expense.party_name ?? ''}`}
                  </td>
                  <td className="td text-stone-500">{expense.note || '—'}</td>
                  <td className="td font-bold tabular-nums">{money(expense.amount)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {showCreate && (
        <CreateExpense
          suppliers={state.data.suppliers}
          onClose={() => setShowCreate(false)}
          onCreated={() => {
            setShowCreate(false);
            session.toast('سُجّل المصروف');
            void reload();
          }}
        />
      )}
    </div>
  );
}

function CreateExpense({
  suppliers,
  onClose,
  onCreated,
}: {
  suppliers: Party[];
  onClose: () => void;
  onCreated: () => void;
}) {
  const session = useSession();
  const [category, setCategory] = useState(PRESETS[0]);
  const [customCategory, setCustomCategory] = useState('');
  const [amount, setAmount] = useState('');
  const [settlement, setSettlement] = useState<'cash' | 'credit'>('cash');
  const [partyId, setPartyId] = useState('');
  const [businessDate, setBusinessDate] = useState(todayIso());
  const [note, setNote] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    const finalCategory = category === 'أخرى' && customCategory.trim() ? customCategory.trim() : category;
    if (!amount || new Decimal(amount).lte(0)) {
      setError('أدخل مبلغًا أكبر من صفر');
      return;
    }
    if (settlement === 'credit' && !partyId) {
      setError('اختر المورد الذي المصروف آجل عنده');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await post('/expenses', {
        client_uuid: crypto.randomUUID(),
        branch_id: session.branchId,
        category: finalCategory,
        amount,
        settlement,
        party_id: settlement === 'credit' ? partyId : null,
        business_date: businessDate,
        note,
      });
      onCreated();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'مشكلة في الحفظ');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title="مصروف جديد" onClose={onClose}>
      <form onSubmit={submit} className="space-y-4">
        <div>
          <span className="mb-1.5 block text-sm font-semibold text-stone-600">بند المصروف</span>
          <div className="flex flex-wrap gap-1.5">
            {PRESETS.map((preset) => (
              <button
                key={preset}
                type="button"
                onClick={() => setCategory(preset)}
                className={`rounded-full px-3 py-1.5 text-sm font-semibold transition-colors ${
                  category === preset ? 'bg-brand-700 text-white' : 'bg-stone-100 text-stone-600 hover:bg-stone-200'
                }`}
              >
                {preset}
              </button>
            ))}
          </div>
        </div>
        {category === 'أخرى' && (
          <Field label="اسم البند">
            <input className="input" value={customCategory} onChange={(e) => setCustomCategory(e.target.value)} placeholder="مثال: اشتراك إنترنت" />
          </Field>
        )}
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="المبلغ">
            <input className="input text-center font-bold" dir="ltr" type="number" min="0" step="any" required value={amount} onChange={(e) => setAmount(e.target.value)} placeholder="0.00" />
          </Field>
          <Field label="التاريخ">
            <input className="input" type="date" value={businessDate} onChange={(e) => setBusinessDate(e.target.value)} />
          </Field>
        </div>
        <div>
          <span className="mb-1.5 block text-sm font-semibold text-stone-600">طريقة الدفع</span>
          <div className="grid grid-cols-2 rounded-xl bg-stone-200/60 p-1 text-sm font-semibold">
            {(
              [
                ['cash', 'نقدي من الدرج'],
                ['credit', 'آجل عند مورد'],
              ] as const
            ).map(([value, label]) => (
              <button
                key={value}
                type="button"
                onClick={() => setSettlement(value)}
                className={`rounded-lg py-2 ${settlement === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
        {settlement === 'credit' && (
          <Field label="المورد">
            <select className="input" value={partyId} onChange={(e) => setPartyId(e.target.value)}>
              <option value="">اختر المورد…</option>
              {suppliers.map((supplier) => (
                <option key={supplier.id} value={supplier.id}>{supplier.name}</option>
              ))}
            </select>
          </Field>
        )}
        <Field label="ملحوظة (اختياري)">
          <input className="input" value={note} onChange={(e) => setNote(e.target.value)} placeholder="مثال: فاتورة كهرباء شهر 12" />
        </Field>
        {error && <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">{error}</p>}
        <div className="flex gap-2">
          <button type="submit" className="btn-primary" disabled={busy}>
            {busy ? 'جارٍ الحفظ…' : 'تسجيل المصروف'}
          </button>
          <button type="button" className="btn-ghost" onClick={onClose}>إلغاء</button>
        </div>
      </form>
    </Modal>
  );
}
