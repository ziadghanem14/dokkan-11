import { Plus } from 'lucide-react';
import { useEffect, useState } from 'react';
import { get, post, type Invoice, type Party, type PostedPayment } from '../api';
import { Empty, ErrorBox, Field, Loading, Modal, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, todayIso } from '../format';
import { useLoad } from '../hooks';

interface PaymentRow {
  id: string;
  kind: string;
  amount: string;
  business_date: string;
  method: string;
  document_number: string;
  party_id: string;
}

const methodLabel: Record<string, string> = {
  cash: 'نقدي',
  bank: 'تحويل بنكي',
  cheque: 'شيك',
};

export default function Payments() {
  const session = useSession();
  const [showCreate, setShowCreate] = useState(false);

  const { state, reload } = useLoad(async () => {
    const [payments, parties] = await Promise.all([
      get<PaymentRow[]>('/payments'),
      get<Party[]>('/parties'),
    ]);
    return { payments, parties };
  });

  return (
    <div>
      <PageHeader
        title="سندات القبض والصرف"
        subtitle="تحصيل من العملاء ودفع للموردين، مع التخصيص على الفواتير المفتوحة"
        actions={
          <button className="btn-primary" onClick={() => setShowCreate(true)}>
            <Plus className="h-4 w-4" />
            سند جديد
          </button>
        }
      />

      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' &&
        (state.data.payments.length === 0 ? (
          <div className="card">
            <Empty title="لا توجد سندات بعد" hint="سيظهر هنا أول تحصيل أو دفعة" />
          </div>
        ) : (
          <div className="card overflow-x-auto">
            <table className="w-full min-w-[680px]">
              <thead className="border-b border-stone-100 bg-stone-50/70">
                <tr>
                  <th className="th">رقم السند</th>
                  <th className="th">النوع</th>
                  <th className="th">الطرف</th>
                  <th className="th">التاريخ</th>
                  <th className="th">الطريقة</th>
                  <th className="th">المبلغ</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-stone-100">
                {state.data.payments.map((payment) => (
                  <tr key={payment.id} className="hover:bg-brand-50/50">
                    <td className="td font-semibold" dir="ltr">
                      {payment.document_number}
                    </td>
                    <td className="td">
                      <span
                        className={`rounded-full px-2.5 py-1 text-xs font-bold ${
                          payment.kind === 'receipt'
                            ? 'bg-brand-50 text-brand-700'
                            : 'bg-amber-50 text-amber2'
                        }`}
                      >
                        {payment.kind === 'receipt' ? 'سند قبض' : 'سند صرف'}
                      </span>
                    </td>
                    <td className="td">
                      {state.data.parties.find((p) => p.id === payment.party_id)?.name ?? '—'}
                    </td>
                    <td className="td">{payment.business_date}</td>
                    <td className="td">{methodLabel[payment.method] ?? payment.method}</td>
                    <td className="td font-bold">{money(payment.amount)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ))}

      {showCreate && (
        <CreatePayment
          onClose={() => setShowCreate(false)}
          onCreated={(posted) => {
            setShowCreate(false);
            session.toast(
              `سُجّل السند ${posted.document_number}` +
                (new Decimal(posted.unallocated).gt(0)
                  ? `، ويوجد ${money(posted.unallocated)} دفعة مقدمة غير مخصصة`
                  : ''),
            );
            void reload();
          }}
        />
      )}
    </div>
  );
}

function CreatePayment({
  onClose,
  onCreated,
}: {
  onClose: () => void;
  onCreated: (posted: PostedPayment) => void;
}) {
  const session = useSession();
  const [kind, setKind] = useState<'receipt' | 'payment'>('receipt');
  const [partyId, setPartyId] = useState('');
  const [amount, setAmount] = useState('');
  const [method, setMethod] = useState('cash');
  const [date, setDate] = useState(todayIso());
  const [openInvoices, setOpenInvoices] = useState<Invoice[]>([]);
  const [allocations, setAllocations] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const { state: partiesState } = useLoad(
    () => get<Party[]>(`/parties?kind=${kind === 'receipt' ? 'customer' : 'supplier'}`),
    [kind],
  );

  useEffect(() => {
    setPartyId('');
    setOpenInvoices([]);
    setAllocations({});
  }, [kind]);

  useEffect(() => {
    if (!partyId) {
      setOpenInvoices([]);
      return;
    }
    get<Invoice[]>(`/invoices?party_id=${partyId}&open=true`)
      .then((invoices) => {
        setOpenInvoices(invoices);
        // Pre-allocate oldest first up to the typed amount when present.
        setAllocations({});
      })
      .catch((err) => setError(err instanceof Error ? err.message : 'مشكلة في تحميل الفواتير'));
  }, [partyId]);

  const allocatedTotal = Object.values(allocations).reduce(
    (sum, value) => sum.plus(value || '0'),
    new Decimal(0),
  );

  function autoAllocate() {
    let remaining = new Decimal(amount || '0');
    const next: Record<string, string> = {};
    const sorted = [...openInvoices].sort((a, b) =>
      (a.due_date ?? a.business_date).localeCompare(b.due_date ?? b.business_date),
    );
    for (const invoice of sorted) {
      if (remaining.lte(0)) break;
      const take = Decimal.min(remaining, new Decimal(invoice.remaining_amount));
      next[invoice.id] = take.toString();
      remaining = remaining.minus(take);
    }
    setAllocations(next);
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (!partyId) {
      setError(kind === 'receipt' ? 'اختر العميل' : 'اختر المورد');
      return;
    }
    if (allocatedTotal.gt(amount || '0')) {
      setError('مجموع التخصيص أكبر من مبلغ السند');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const posted = await post<PostedPayment>('/payments', {
        client_uuid: crypto.randomUUID(),
        company_id: session.me.company_id,
        branch_id: session.branchId,
        party_id: partyId,
        kind,
        amount,
        business_date: date,
        method,
        device_id: 'desktop-1',
        allocations: Object.entries(allocations)
          .filter(([, value]) => new Decimal(value || '0').gt(0))
          .map(([invoice_id, value]) => ({ invoice_id, amount: value })),
      });
      onCreated(posted);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'مشكلة في تسجيل السند');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title="سند جديد" onClose={onClose} wide>
      <form onSubmit={submit} className="space-y-4">
        <div className="grid grid-cols-2 rounded-xl bg-stone-200/60 p-1 text-sm font-semibold">
          {(
            [
              ['receipt', 'سند قبض من عميل'],
              ['payment', 'سند صرف لمورد'],
            ] as const
          ).map(([value, label]) => (
            <button
              key={value}
              type="button"
              onClick={() => setKind(value)}
              className={`rounded-lg py-2 ${kind === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={kind === 'receipt' ? 'العميل' : 'المورد'}>
            <select className="input" value={partyId} onChange={(e) => setPartyId(e.target.value)} required>
              <option value="">اختر…</option>
              {partiesState.status === 'ready' &&
                partiesState.data.map((party) => (
                  <option key={party.id} value={party.id}>
                    {party.name}
                  </option>
                ))}
            </select>
          </Field>
          <Field label="المبلغ">
            <input className="input" type="number" min="0" step="any" value={amount} onChange={(e) => setAmount(e.target.value)} required placeholder="0.00" />
          </Field>
          <Field label="طريقة الدفع">
            <select className="input" value={method} onChange={(e) => setMethod(e.target.value)}>
              <option value="cash">نقدي</option>
              <option value="bank">تحويل بنكي</option>
              <option value="cheque">شيك</option>
            </select>
          </Field>
          <Field label="التاريخ">
            <input type="date" className="input" value={date} onChange={(e) => setDate(e.target.value)} />
          </Field>
        </div>

        {partyId && (
          <div>
            <div className="mb-2 flex items-center justify-between">
              <h3 className="font-bold">تخصيص على فواتير غير مسدَّدة</h3>
              <button type="button" className="btn-ghost !py-1.5 text-[13px]" onClick={autoAllocate} disabled={!amount}>
                خصّص الأقدم أولًا
              </button>
            </div>
            {openInvoices.length === 0 ? (
              <p className="rounded-xl bg-paper px-4 py-3 text-sm text-stone-500">
                لا توجد فواتير غير مسدَّدة لهذا الطرف، وسيُسجَّل المبلغ دفعة مقدمة
              </p>
            ) : (
              <ul className="divide-y divide-stone-100 rounded-2xl border border-stone-200">
                {openInvoices.map((invoice) => (
                  <li key={invoice.id} className="flex items-center gap-3 px-4 py-2.5 text-sm">
                    <span className="whitespace-nowrap text-[13px] font-semibold" dir="ltr">
                      {invoice.document_number}
                    </span>
                    <span className="whitespace-nowrap text-stone-400">
                      استحقاق {invoice.due_date ?? invoice.business_date}
                    </span>
                    <span className="ms-auto font-semibold text-brick">
                      المتبقي {money(invoice.remaining_amount)}
                    </span>
                    <input
                      className="input !w-32 !py-1.5 text-center"
                      type="number"
                      min="0"
                      step="any"
                      max={invoice.remaining_amount}
                      value={allocations[invoice.id] ?? ''}
                      onChange={(e) =>
                        setAllocations((current) => ({ ...current, [invoice.id]: e.target.value }))
                      }
                      placeholder="0.00"
                      aria-label={`تخصيص ${invoice.document_number}`}
                    />
                  </li>
                ))}
              </ul>
            )}
            <p className="mt-2 text-[13px] text-stone-500">
              المخصص {money(allocatedTotal)}
              {amount && allocatedTotal.lt(amount) && (
                <>، والمتبقي {money(new Decimal(amount).minus(allocatedTotal))} سيكون دفعة مقدمة</>
              )}
            </p>
          </div>
        )}

        {error && <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">{error}</p>}
        <div className="flex gap-2">
          <button type="submit" className="btn-primary" disabled={busy}>
            {busy ? 'جارٍ التسجيل…' : 'تسجيل السند'}
          </button>
          <button type="button" className="btn-ghost" onClick={onClose}>
            إلغاء
          </button>
        </div>
      </form>
    </Modal>
  );
}
