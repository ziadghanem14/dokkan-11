import { locale } from '../i18n';
import { ChevronLeft, ChevronRight, CopyPlus } from 'lucide-react';
import { useEffect, useState } from 'react';
import { get } from '../api';
import { Empty, ErrorBox, Loading, Modal } from '../components/ui';
import { addDaysIso, money, qty, todayIso } from '../format';
import { useLoad } from '../hooks';

export interface RecentInvoiceRow {
  id: string;
  document_number: string;
  sequence: number;
  business_date: string;
  settlement: string;
  total: string;
  status: string;
  party_name: string | null;
  created_at: string;
}

export interface RecentInvoiceDetail {
  invoice: RecentInvoiceRow;
  lines: Array<{
    id: string;
    item_id: string | null;
    description: string;
    unit_name: string;
    quantity_in_unit: string;
    unit_price: string;
    total: string;
  }>;
}

const KIND_LABEL: Record<string, string> = {
  sale: 'فواتير البيع السابقة',
  purchase: 'فواتير الشراء السابقة',
  sale_return: 'مرتجعات البيع السابقة',
  purchase_return: 'مرتجعات الشراء السابقة',
};

/**
 * Recall previous invoices from inside the POS: list on one side,
 * detail on the other, walk older/newer with السابقة / التالية,
 * and optionally repeat the invoice into the current cart.
 */
export default function RecentInvoices({
  kind,
  onClose,
  onRepeat,
}: {
  kind: string;
  onClose: () => void;
  onRepeat: (detail: RecentInvoiceDetail) => void;
}) {
  const { state, reload } = useLoad(
    () =>
      get<RecentInvoiceRow[]>(
        `/invoices?type=${kind}&from=${addDaysIso(todayIso(), -30)}&to=${todayIso()}`,
      ).then((rows) => rows.slice(0, 50)),
    [kind],
  );
  const [index, setIndex] = useState(0);
  const [detail, setDetail] = useState<RecentInvoiceDetail | null>(null);
  const [detailError, setDetailError] = useState<string | null>(null);

  const rows = state.status === 'ready' ? state.data : [];
  const current = rows[index];

  useEffect(() => {
    if (!current) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    setDetail(null);
    setDetailError(null);
    get<RecentInvoiceDetail>(`/invoices/${current.id}`)
      .then((loaded) => {
        if (!cancelled) setDetail(loaded);
      })
      .catch((error) => {
        if (!cancelled) {
          setDetailError(error instanceof Error ? error.message : 'لا أستطيع جلب الفاتورة');
        }
      });
    return () => {
      cancelled = true;
    };
  }, [current?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <Modal title={KIND_LABEL[kind] ?? 'الفواتير السابقة'} onClose={onClose} wide>
      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' &&
        (rows.length === 0 ? (
          <Empty title="لا توجد فواتير في آخر 30 يومًا" />
        ) : (
          <div className="grid gap-4 md:grid-cols-[240px_1fr]">
            <ul className="max-h-[55vh] space-y-1 overflow-y-auto pe-1">
              {rows.map((row, rowIndex) => (
                <li key={row.id}>
                  <button
                    onClick={() => setIndex(rowIndex)}
                    className={`w-full rounded-xl border px-3 py-2 text-start transition-colors ${
                      rowIndex === index
                        ? 'border-brand-700 bg-brand-50'
                        : 'border-stone-200 bg-white hover:bg-stone-50'
                    } ${row.status === 'void' ? 'opacity-50' : ''}`}
                  >
                    <span className="flex items-center justify-between gap-2">
                      <span className="font-bold tabular-nums" dir="ltr">
                        #{row.sequence}
                      </span>
                      <span className="font-bold tabular-nums">{money(row.total)}</span>
                    </span>
                    <span className="mt-0.5 block text-[12px] text-stone-500">
                      {row.business_date} ·{' '}
                      {new Date(row.created_at).toLocaleTimeString(locale(), {
                        hour: '2-digit',
                        minute: '2-digit',
                      })}{' '}
                      · {row.settlement === 'cash' ? 'نقدي' : 'آجل'}
                      {row.party_name ? ` · ${row.party_name}` : ''}
                      {row.status === 'void' ? ' · ملغاة' : ''}
                    </span>
                  </button>
                </li>
              ))}
            </ul>

            <div>
              <div className="mb-3 flex items-center gap-2">
                <button
                  className="btn-outline !py-1.5 text-[13px]"
                  disabled={index >= rows.length - 1}
                  onClick={() => setIndex((value) => Math.min(value + 1, rows.length - 1))}
                >
                  <ChevronRight className="h-4 w-4" /> السابقة
                </button>
                <button
                  className="btn-outline !py-1.5 text-[13px]"
                  disabled={index <= 0}
                  onClick={() => setIndex((value) => Math.max(value - 1, 0))}
                >
                  التالية <ChevronLeft className="h-4 w-4" />
                </button>
                <span className="ms-auto text-[13px] font-semibold text-stone-500">
                  {index + 1} من {rows.length}
                </span>
              </div>

              {detailError && <ErrorBox message={detailError} />}
              {!detail && !detailError && <Loading />}
              {detail && (
                <>
                  <div className="mb-2 flex flex-wrap items-baseline gap-x-3 gap-y-1">
                    <span className="text-lg font-extrabold tabular-nums" dir="ltr">
                      #{detail.invoice.sequence}
                    </span>
                    <span className="text-sm text-stone-500">
                      {detail.invoice.business_date} ·{' '}
                      {detail.invoice.party_name ?? 'نقدي دون عميل أو مورد'} ·{' '}
                      {detail.invoice.settlement === 'cash' ? 'نقدي' : 'آجل'}
                      {detail.invoice.status === 'void' ? ' · ملغاة' : ''}
                    </span>
                    <span className="ms-auto text-xl font-extrabold tabular-nums">
                      {money(detail.invoice.total)}
                    </span>
                  </div>
                  <ul className="divide-y divide-stone-100 rounded-xl border border-stone-200">
                    {detail.lines.map((line) => (
                      <li key={line.id} className="flex items-center gap-3 px-3 py-2 text-sm">
                        <span className="min-w-0 flex-1">
                          <span className="block truncate font-semibold">{line.description}</span>
                          <span className="block text-[12px] text-stone-500 tabular-nums">
                            {qty(line.quantity_in_unit)} {line.unit_name} × {money(line.unit_price)}
                          </span>
                        </span>
                        <span className="font-bold tabular-nums">{money(line.total)}</span>
                      </li>
                    ))}
                  </ul>
                  <button
                    className="btn-primary mt-3"
                    disabled={detail.invoice.status === 'void'}
                    onClick={() => onRepeat(detail)}
                  >
                    <CopyPlus className="h-4 w-4" />
                    تكرار هذه الفاتورة في السلة
                  </button>
                  <p className="mt-2 text-[13px] text-stone-500">
                    يضع التكرار الأصناف والكميات والأسعار نفسها في سلة جديدة، وأنت تراجع
                    وتسجّل بنفسك. الفاتورة القديمة لا تتغير.
                  </p>
                </>
              )}
            </div>
          </div>
        ))}
    </Modal>
  );
}
