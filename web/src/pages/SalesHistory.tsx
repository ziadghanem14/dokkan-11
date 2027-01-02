import { locale } from '../i18n';
import { Ban, Search } from 'lucide-react';
import { useMemo, useState } from 'react';
import { get, post } from '../api';
import { Empty, ErrorBox, Field, Loading, Modal, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, qty, todayIso } from '../format';
import { useLoad } from '../hooks';

interface InvoiceRow {
  id: string;
  invoice_type: string;
  document_number: string;
  sequence: number;
  business_date: string;
  settlement: string;
  total: string;
  remaining_amount: string;
  status: string;
  party_name: string | null;
  sales_rep: string | null;
  note: string;
  void_reason: string | null;
  created_at: string;
}

interface InvoiceDetail {
  invoice: InvoiceRow;
  lines: Array<{
    id: string;
    description: string;
    unit_name: string;
    quantity_in_unit: string;
    unit_price: string;
    total: string;
  }>;
}

const TYPE_LABEL: Record<string, string> = {
  sale: 'بيع',
  purchase: 'شراء',
  sale_return: 'مرتجع بيع',
  purchase_return: 'مرتجع شراء',
  opening_balance: 'رصيد افتتاحي',
};

export default function SalesHistory() {
  const session = useSession();
  const [from, setFrom] = useState(todayIso());
  const [to, setTo] = useState(todayIso());
  const [type, setType] = useState('sale');
  const [search, setSearch] = useState('');
  const [detail, setDetail] = useState<InvoiceDetail | null>(null);
  const [voiding, setVoiding] = useState<InvoiceRow | null>(null);
  const canVoid = (session.me.permissions ?? []).includes('void_invoice');
  const canReturn = (session.me.permissions ?? []).includes('returns');

  const { state, reload } = useLoad(
    () =>
      get<InvoiceRow[]>(
        `/invoices?type=${type}&from=${from}&to=${to}${search.trim() ? `&search=${encodeURIComponent(search.trim())}` : ''}`,
      ),
    [from, to, type, search],
  );

  const summary = useMemo(() => {
    if (state.status !== 'ready') return { count: 0, total: new Decimal(0), cash: new Decimal(0), credit: new Decimal(0) };
    const posted = state.data.filter((row) => row.status === 'posted');
    return {
      count: posted.length,
      total: posted.reduce((sum, row) => sum.plus(row.total), new Decimal(0)),
      cash: posted.filter((r) => r.settlement === 'cash').reduce((sum, r) => sum.plus(r.total), new Decimal(0)),
      credit: posted.filter((r) => r.settlement === 'credit').reduce((sum, r) => sum.plus(r.total), new Decimal(0)),
    };
  }, [state]);

  async function openDetail(row: InvoiceRow) {
    try {
      setDetail(await get<InvoiceDetail>(`/invoices/${row.id}`));
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في فتح الفاتورة', 'error');
    }
  }

  return (
    <div>
      <PageHeader
        title="سجل المبيعات والفواتير"
        subtitle={`${summary.count} فاتورة ${TYPE_LABEL[type]} بإجمالي ${money(summary.total)} — نقدي ${money(summary.cash)} وآجل ${money(summary.credit)}`}
      />

      <div className="card mb-4 flex flex-wrap items-end gap-3 p-4">
        <Field label="النوع">
          <select className="input !w-40" value={type} onChange={(e) => setType(e.target.value)}>
            <option value="sale">بيع</option>
            <option value="purchase">شراء</option>
            <option value="sale_return">مرتجع بيع</option>
            <option value="purchase_return">مرتجع شراء</option>
          </select>
        </Field>
        <Field label="من تاريخ">
          <input type="date" className="input !w-44" value={from} onChange={(e) => setFrom(e.target.value)} />
        </Field>
        <Field label="إلى تاريخ">
          <input type="date" className="input !w-44" value={to} onChange={(e) => setTo(e.target.value)} />
        </Field>
        <div className="flex gap-1.5 pb-0.5">
          <button className="btn-ghost !py-2 text-[13px]" onClick={() => { setFrom(todayIso()); setTo(todayIso()); }}>
            اليوم
          </button>
          <button
            className="btn-ghost !py-2 text-[13px]"
            onClick={() => {
              const first = `${todayIso().slice(0, 8)}01`;
              setFrom(first);
              setTo(todayIso());
            }}
          >
            هذا الشهر
          </button>
        </div>
        <div className="relative min-w-52 flex-1">
          <Search className="pointer-events-none absolute start-3 top-1/2 h-4 w-4 -translate-y-1/2 text-stone-400" />
          <input
            className="input !ps-9"
            placeholder="ابحث برقم الفاتورة أو الملحوظة أو الطرف…"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        </div>
      </div>

      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' &&
        (state.data.length === 0 ? (
          <div className="card">
            <Empty title="لا توجد فواتير في هذه الفترة" hint="وسّع نطاق التاريخ أو تغيير النوع" />
          </div>
        ) : (
          <div className="card overflow-x-auto">
            <table className="w-full min-w-[820px]">
              <thead className="border-b border-stone-100 bg-stone-50/70">
                <tr>
                  <th className="th">رقم الفاتورة</th>
                  <th className="th">الوقت</th>
                  <th className="th">الطرف</th>
                  <th className="th">الدفع</th>
                  <th className="th">المندوب</th>
                  <th className="th">الإجمالي</th>
                  <th className="th">الحالة</th>
                  <th className="th" />
                </tr>
              </thead>
              <tbody className="divide-y divide-stone-100">
                {state.data.map((row) => (
                  <tr
                    key={row.id}
                    className={`cursor-pointer transition-colors hover:bg-brand-50/50 ${row.status === 'void' ? 'opacity-55' : ''}`}
                    onClick={() => void openDetail(row)}
                  >
                    <td className="td font-semibold tabular-nums" dir="ltr" title={row.document_number}>#{row.sequence}</td>
                    <td className="td text-stone-500">
                      {row.business_date} · {new Date(row.created_at).toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' })}
                    </td>
                    <td className="td">
                      {row.party_name ?? 'نقدي دون عميل أو مورد'}
                      {row.note && (
                        <span className="block max-w-56 truncate text-[13px] text-stone-400" title={row.note}>
                          {row.note}
                        </span>
                      )}
                    </td>
                    <td className="td text-stone-500">
                      {row.settlement === 'cash' ? 'نقدي' : `آجل${new Decimal(row.remaining_amount).gt(0) ? ` (المتبقي ${money(row.remaining_amount)})` : ' (سُدّد)'}`}
                    </td>
                    <td className="td text-stone-500">{row.sales_rep ?? '—'}</td>
                    <td className="td font-bold tabular-nums">{money(row.total)}</td>
                    <td className="td">
                      {row.status === 'void' ? (
                        <span className="rounded-full bg-red-50 px-2.5 py-1 text-[13px] font-bold text-brick" title={row.void_reason ?? ''}>
                          ملغاة
                        </span>
                      ) : (
                        <span className="rounded-full bg-brand-50 px-2.5 py-1 text-[13px] font-bold text-brand-700">مسجلة</span>
                      )}
                    </td>
                    <td className="td">
                      {canVoid && row.status === 'posted' && (
                        <button
                          className="btn-ghost !py-1.5 text-[13px] !text-brick"
                          onClick={(event) => {
                            event.stopPropagation();
                            setVoiding(row);
                          }}
                        >
                          <Ban className="h-4 w-4" />
                          إلغاء
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ))}

      {detail && (
        <Modal title={`${TYPE_LABEL[detail.invoice.invoice_type] ?? ''} — ${detail.invoice.document_number}`} onClose={() => setDetail(null)}>
          <p className="mb-3 text-sm text-stone-500">
            {detail.invoice.business_date} · {detail.invoice.party_name ?? 'نقدي دون عميل أو مورد'} ·{' '}
            {detail.invoice.settlement === 'cash' ? 'نقدي' : 'آجل'}
            {detail.invoice.status === 'void' && ` · ملغاة: ${detail.invoice.void_reason ?? ''}`}
          </p>
          {detail.invoice.note && (
            <p className="mb-3 rounded-xl bg-stone-100 px-3 py-2 text-sm">
              <span className="font-bold">ملحوظة: </span>
              {detail.invoice.note}
            </p>
          )}
          <table className="w-full">
            <tbody className="divide-y divide-stone-100">
              {detail.lines.map((line) => (
                <tr key={line.id}>
                  <td className="td !px-1">
                    {line.description}
                    <span className="block text-[13px] text-stone-400">
                      {qty(line.quantity_in_unit)} {line.unit_name} × {money(line.unit_price)}
                    </span>
                  </td>
                  <td className="td !px-1 text-end font-semibold tabular-nums">{money(line.total)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <div className="mt-3 flex justify-between border-t border-stone-200 pt-3 text-lg font-extrabold">
            <span>الإجمالي</span>
            <span className="tabular-nums">{money(detail.invoice.total)}</span>
          </div>
          {canReturn &&
            detail.invoice.status !== 'void' &&
            (detail.invoice.invoice_type === 'sale' ||
              detail.invoice.invoice_type === 'purchase') && (
              <button
                className="btn-outline mt-4"
                onClick={() => {
                  const target =
                    detail.invoice.invoice_type === 'sale' ? 'sale_return' : 'purchase_return';
                  sessionStorage.setItem(
                    'cashier.pending_return',
                    JSON.stringify({ id: detail.invoice.id, kind: target }),
                  );
                  setDetail(null);
                  session.navigate(target);
                }}
              >
                مرتجع
              </button>
            )}
        </Modal>
      )}

      {voiding && (
        <VoidInvoice
          row={voiding}
          onClose={() => setVoiding(null)}
          onDone={() => {
            setVoiding(null);
            session.toast('أُلغيت الفاتورة وعادت البضاعة والنقود إلى حالتهما');
            void reload();
          }}
        />
      )}
    </div>
  );
}

function VoidInvoice({
  row,
  onClose,
  onDone,
}: {
  row: InvoiceRow;
  onClose: () => void;
  onDone: () => void;
}) {
  const [reason, setReason] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await post(`/invoices/${row.id}/void`, { reason, business_date: todayIso() });
      onDone();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'مشكلة في إلغاء الفاتورة');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title="إلغاء فاتورة" onClose={onClose}>
      <form onSubmit={submit} className="space-y-4">
        <p className="leading-relaxed text-stone-600">
          ستُلغي فاتورة <b dir="ltr">{row.document_number}</b> بإجمالي {money(row.total)}.
          ستعود البضاعة والحسابات كما كانت قبلها، وستظل الفاتورة ظاهرة في السجل
          ومكتوب عليها أنها ملغاة وسبب إلغائها.
        </p>
        <Field label="سبب الإلغاء">
          <input className="input" value={reason} onChange={(e) => setReason(e.target.value)} placeholder="مثال: سُجّلت مرتين بالخطأ" required />
        </Field>
        {error && <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">{error}</p>}
        <div className="flex gap-2">
          <button type="submit" className="btn-primary !bg-brick hover:!bg-brick" disabled={busy}>
            {busy ? 'جارٍ الإلغاء…' : 'نعم، ألغِ الفاتورة'}
          </button>
          <button type="button" className="btn-ghost" onClick={onClose}>تراجع</button>
        </div>
      </form>
    </Modal>
  );
}
