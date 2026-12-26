import { Plus } from 'lucide-react';
import { useState } from 'react';
import { get, post, type Party } from '../api';
import { Empty, ErrorBox, Field, Loading, Modal, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, todayIso } from '../format';
import { useLoad } from '../hooks';

interface Cheque {
  id: string;
  direction: 'in' | 'out';
  party_id: string;
  party_name: string;
  cheque_number: string;
  bank: string;
  amount: string;
  due_date: string;
  state: string;
  note: string;
}

const STATE_LABEL: Record<string, { label: string; classes: string }> = {
  received: { label: 'مُستلَم', classes: 'bg-amber-50 text-amber-800' },
  deposited: { label: 'مودع في البنك', classes: 'bg-sky-50 text-sky-800' },
  postponed: { label: 'مؤجل', classes: 'bg-stone-100 text-stone-600' },
  cleared: { label: 'حُصّل', classes: 'bg-brand-50 text-brand-700' },
  issued: { label: 'مُحرَّر', classes: 'bg-amber-50 text-amber-800' },
  paid: { label: 'صُرف', classes: 'bg-brand-50 text-brand-700' },
  bounced: { label: 'مرتد', classes: 'bg-red-50 text-brick' },
};

export default function Cheques() {
  const session = useSession();
  const [direction, setDirection] = useState<'in' | 'out'>('in');
  const [showCreate, setShowCreate] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [postponing, setPostponing] = useState<Cheque | null>(null);

  const { state, reload } = useLoad(async () => {
    const [cheques, customers, suppliers] = await Promise.all([
      get<Cheque[]>(`/cheques?direction=${direction}`),
      get<Party[]>('/parties?kind=customer'),
      get<Party[]>('/parties?kind=supplier'),
    ]);
    return {
      cheques,
      parties: (direction === 'in' ? customers : suppliers).filter((p) => p.is_active),
    };
  }, [direction]);

  async function transition(cheque: Cheque, action: string, dueDate?: string) {
    setBusyId(cheque.id);
    try {
      await post(`/cheques/${cheque.id}/transition`, {
        action,
        due_date: dueDate ?? null,
        business_date: todayIso(),
      });
      session.toast('حُدّثت حالة الشيك');
      setPostponing(null);
      void reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في تحديث الشيك', 'error');
    } finally {
      setBusyId(null);
    }
  }

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const open = state.data.cheques.filter((c) => !['cleared', 'paid', 'bounced'].includes(c.state));
  const openTotal = open.reduce((sum, c) => sum.plus(c.amount), new Decimal(0));
  const today = todayIso();

  return (
    <div>
      <PageHeader
        title="الشيكات"
        subtitle={
          direction === 'in'
            ? `شيكات واردة لم تُحصَّل بعد: ${open.length} بقيمة ${money(openTotal)}`
            : `شيكات صادرة لم تُصرف بعد: ${open.length} بقيمة ${money(openTotal)}`
        }
        actions={
          <button className="btn-primary" onClick={() => setShowCreate(true)}>
            <Plus className="h-4 w-4" />
            {direction === 'in' ? 'شيك وارد جديد' : 'شيك صادر جديد'}
          </button>
        }
      />

      <div className="mb-4 grid w-fit grid-cols-2 rounded-xl bg-stone-200/60 p-1 text-sm font-semibold">
        {(
          [
            ['in', 'واردة من عملاء'],
            ['out', 'صادرة لموردين'],
          ] as const
        ).map(([value, label]) => (
          <button
            key={value}
            onClick={() => setDirection(value)}
            className={`rounded-lg px-5 py-2 transition-colors ${direction === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
          >
            {label}
          </button>
        ))}
      </div>

      {state.data.cheques.length === 0 ? (
        <div className="card">
          <Empty
            title={direction === 'in' ? 'لا توجد شيكات واردة بعد' : 'لا توجد شيكات صادرة بعد'}
            hint="يقلل الشيك حساب العميل/المورد من يوم استلامه، وتدخل النقود البنك عندما يُحصَّل الشيك فعلًا"
          />
        </div>
      ) : (
        <div className="card overflow-x-auto">
          <table className="w-full min-w-[760px]">
            <thead className="border-b border-stone-100 bg-stone-50/70">
              <tr>
                <th className="th">{direction === 'in' ? 'العميل' : 'المورد'}</th>
                <th className="th">رقم الشيك</th>
                <th className="th">البنك</th>
                <th className="th">تاريخ الاستحقاق</th>
                <th className="th">الحالة</th>
                <th className="th">المبلغ</th>
                <th className="th" />
              </tr>
            </thead>
            <tbody className="divide-y divide-stone-100">
              {state.data.cheques.map((cheque) => {
                const stateInfo = STATE_LABEL[cheque.state] ?? { label: cheque.state, classes: 'bg-stone-100 text-stone-600' };
                const overdue = cheque.due_date < today && !['cleared', 'paid', 'bounced'].includes(cheque.state);
                return (
                  <tr key={cheque.id} className="transition-colors hover:bg-brand-50/50">
                    <td className="td font-semibold">{cheque.party_name}</td>
                    <td className="td tabular-nums" dir="ltr">{cheque.cheque_number || '—'}</td>
                    <td className="td text-stone-500">{cheque.bank || '—'}</td>
                    <td className={`td tabular-nums ${overdue ? 'font-bold text-brick' : ''}`} dir="ltr">
                      {cheque.due_date}
                      {overdue && <span className="ms-1.5 text-xs">تجاوز موعد استحقاقه</span>}
                    </td>
                    <td className="td">
                      <span className={`rounded-full px-2.5 py-1 text-[13px] font-bold ${stateInfo.classes}`}>{stateInfo.label}</span>
                    </td>
                    <td className="td font-bold tabular-nums">{money(cheque.amount)}</td>
                    <td className="td">
                      <div className="flex flex-wrap gap-1.5">
                        {cheque.direction === 'in' && (cheque.state === 'received' || cheque.state === 'postponed') && (
                          <button className="btn-ghost !py-1.5 text-[13px]" disabled={busyId === cheque.id} onClick={() => void transition(cheque, 'deposit')}>
                            إيداع في البنك
                          </button>
                        )}
                        {cheque.direction === 'in' && cheque.state === 'deposited' && (
                          <>
                            <button className="btn-ghost !py-1.5 text-[13px] !text-brand-700" disabled={busyId === cheque.id} onClick={() => void transition(cheque, 'clear')}>
                              حُصّل
                            </button>
                            <button className="btn-ghost !py-1.5 text-[13px] !text-brick" disabled={busyId === cheque.id} onClick={() => void transition(cheque, 'bounce')}>
                              ارتد
                            </button>
                          </>
                        )}
                        {cheque.direction === 'in' && (cheque.state === 'received' || cheque.state === 'deposited') && (
                          <button className="btn-ghost !py-1.5 text-[13px]" disabled={busyId === cheque.id} onClick={() => setPostponing(cheque)}>
                            تأجيل
                          </button>
                        )}
                        {cheque.direction === 'out' && cheque.state === 'issued' && (
                          <>
                            <button className="btn-ghost !py-1.5 text-[13px] !text-brand-700" disabled={busyId === cheque.id} onClick={() => void transition(cheque, 'pay')}>
                              صُرف
                            </button>
                            <button className="btn-ghost !py-1.5 text-[13px] !text-brick" disabled={busyId === cheque.id} onClick={() => void transition(cheque, 'bounce')}>
                              ارتد
                            </button>
                          </>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      {showCreate && (
        <CreateCheque
          direction={direction}
          parties={state.data.parties}
          onClose={() => setShowCreate(false)}
          onCreated={() => {
            setShowCreate(false);
            session.toast('سُجّل الشيك');
            void reload();
          }}
        />
      )}
      {postponing && (
        <PostponeCheque
          cheque={postponing}
          onClose={() => setPostponing(null)}
          onSubmit={(dueDate) => void transition(postponing, 'postpone', dueDate)}
        />
      )}
    </div>
  );
}

function PostponeCheque({
  cheque,
  onClose,
  onSubmit,
}: {
  cheque: Cheque;
  onClose: () => void;
  onSubmit: (dueDate: string) => void;
}) {
  const [dueDate, setDueDate] = useState(cheque.due_date);
  return (
    <Modal title={`تأجيل شيك ${cheque.party_name}`} onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          onSubmit(dueDate);
        }}
        className="space-y-4"
      >
        <Field label="تاريخ الاستحقاق الجديد">
          <input className="input" type="date" required value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
        </Field>
        <div className="flex gap-2">
          <button type="submit" className="btn-primary">تأجيل الشيك</button>
          <button type="button" className="btn-ghost" onClick={onClose}>إلغاء</button>
        </div>
      </form>
    </Modal>
  );
}

function CreateCheque({
  direction,
  parties,
  onClose,
  onCreated,
}: {
  direction: 'in' | 'out';
  parties: Party[];
  onClose: () => void;
  onCreated: () => void;
}) {
  const [partyId, setPartyId] = useState('');
  const [chequeNumber, setChequeNumber] = useState('');
  const [bank, setBank] = useState('');
  const [amount, setAmount] = useState('');
  const [dueDate, setDueDate] = useState(todayIso());
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (!partyId) {
      setError(direction === 'in' ? 'اختر العميل صاحب الشيك' : 'اختر المورد المستفيد من الشيك');
      return;
    }
    if (!amount || new Decimal(amount).lte(0)) {
      setError('أدخل مبلغًا أكبر من صفر');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await post('/cheques', {
        direction,
        party_id: partyId,
        cheque_number: chequeNumber,
        bank,
        amount,
        due_date: dueDate,
        business_date: todayIso(),
        note: '',
        client_uuid: crypto.randomUUID(),
      });
      onCreated();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'مشكلة في الحفظ');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title={direction === 'in' ? 'شيك وارد جديد' : 'شيك صادر جديد'} onClose={onClose}>
      <form onSubmit={submit} className="space-y-4">
        <Field label={direction === 'in' ? 'العميل' : 'المورد'}>
          <select className="input" value={partyId} onChange={(e) => setPartyId(e.target.value)}>
            <option value="">اختر…</option>
            {parties.map((party) => (
              <option key={party.id} value={party.id}>{party.name}</option>
            ))}
          </select>
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="المبلغ">
            <input className="input text-center font-bold" dir="ltr" type="number" min="0" step="any" required value={amount} onChange={(e) => setAmount(e.target.value)} placeholder="0.00" />
          </Field>
          <Field label="تاريخ الاستحقاق">
            <input className="input" type="date" required value={dueDate} onChange={(e) => setDueDate(e.target.value)} />
          </Field>
          <Field label="رقم الشيك">
            <input className="input" dir="ltr" value={chequeNumber} onChange={(e) => setChequeNumber(e.target.value)} />
          </Field>
          <Field label="البنك">
            <input className="input" value={bank} onChange={(e) => setBank(e.target.value)} placeholder="مثال: البنك الأهلي" />
          </Field>
        </div>
        <p className="text-[13px] leading-relaxed text-stone-500">
          {direction === 'in'
            ? 'سيقلل الشيك ما على العميل من الآن، وتدخل النقود الدرج عندما تودعه ثم يُحصَّل.'
            : 'سيقلل الشيك ما عليك للمورد من الآن، وتخرج النقود من البنك عندما تصرف الشيك.'}
        </p>
        {error && <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">{error}</p>}
        <div className="flex gap-2">
          <button type="submit" className="btn-primary" disabled={busy}>
            {busy ? 'جارٍ الحفظ…' : 'تسجيل الشيك'}
          </button>
          <button type="button" className="btn-ghost" onClick={onClose}>إلغاء</button>
        </div>
      </form>
    </Modal>
  );
}
