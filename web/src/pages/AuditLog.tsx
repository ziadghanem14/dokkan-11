import { locale } from '../i18n';
import { useMemo, useState } from 'react';
import { get } from '../api';
import { Empty, ErrorBox, Loading, PageHeader } from '../components/ui';
import { addDaysIso, money, todayIso } from '../format';
import { useLoad } from '../hooks';

interface AuditEntry {
  id: string;
  user_id: string | null;
  user_name: string | null;
  user_email: string | null;
  action: string;
  entity_type: string;
  details: Record<string, unknown>;
  created_at: string;
}

interface ManagedUser {
  id: string;
  name: string;
  email: string;
  role: string;
}

const ACTION_LABEL: Record<string, string> = {
  'invoice.posted': 'تسجيل فاتورة',
  'invoice.voided': 'إلغاء فاتورة',
  'payment.posted': 'سند قبض/صرف',
  'expense.created': 'مصروف',
  'cheque.created': 'إنشاء شيك',
  'cheque.transition': 'حركة شيك',
  'installment_plan.created': 'خطة أقساط',
  'installment.paid': 'سداد قسط',
  'drawer_movement.created': 'سحب/إيداع من الدرج',
  'stock.adjusted': 'جرد وتسوية مخزون',
  'stock.transferred': 'تحويل مخزون',
  'import.opening_stock': 'رصيد افتتاحي',
  'import.opening_balance': 'رصيد عميل/مورد افتتاحي',
  'item.created': 'إضافة صنف',
  'item.updated': 'تعديل صنف/سعر',
  'party.created': 'إضافة عميل/مورد',
  'party.updated': 'تعديل عميل/مورد',
  'user.created': 'إنشاء مستخدم',
  'user.updated': 'تعديل مستخدم/صلاحيات',
  'user.password_reset': 'تغيير كلمة مرور مستخدم',
  'backup.created': 'نسخة احتياطية',
  'backup.restored': 'استرجاع نسخة احتياطية',
  'shift.opened': 'فتح وردية',
  'shift.closed': 'إقفال وردية',
};

const INVOICE_TYPE_LABEL: Record<string, string> = {
  sale: 'بيع',
  purchase: 'شراء',
  sale_return: 'مرتجع بيع',
  purchase_return: 'مرتجع شراء',
  opening_balance: 'رصيد افتتاحي',
};

const ROLE_LABEL: Record<string, string> = {
  owner: 'مالك',
  admin: 'مدير',
  cashier: 'أمين الصندوق',
  accountant: 'محاسب',
};

function summarize(entry: AuditEntry): string {
  const d = entry.details ?? {};
  const parts: string[] = [];
  const text = (key: string) => (typeof d[key] === 'string' ? (d[key] as string) : null);
  const amount = (key: string, label: string) => {
    const value = text(key);
    if (value !== null) parts.push(`${label} ${money(value)}`);
  };
  if (text('name')) parts.push(text('name')!);
  if (text('sku')) parts.push(`الرمز ${text('sku')}`);
  if (text('type')) parts.push(INVOICE_TYPE_LABEL[text('type')!] ?? text('type')!);
  if (text('kind')) parts.push(d.kind === 'receipt' ? 'قبض' : d.kind === 'payment' ? 'صرف' : String(d.kind));
  if (text('role')) parts.push(ROLE_LABEL[text('role')!] ?? text('role')!);
  if (text('email')) parts.push(text('email')!);
  if (text('category')) parts.push(text('category')!);
  if (text('reason')) parts.push(`السبب: ${text('reason')}`);
  if (text('direction')) parts.push(d.direction === 'out' ? 'سحب من الدرج' : 'إيداع في الدرج');
  if (text('filename')) parts.push(text('filename')!);
  if (Array.isArray(d.prices)) {
    const prices = (d.prices as Array<{ unit: string; price: string | null }>)
      .filter((p) => p.price !== null)
      .map((p) => `${p.unit} ${money(p.price!)}`)
      .join('، ');
    if (prices) parts.push(`الأسعار: ${prices}`);
  }
  if (d.permissions && typeof d.permissions === 'object') {
    const changed = Object.entries(d.permissions as Record<string, boolean>)
      .map(([key, value]) => `${key} ${value ? '✓' : '✗'}`)
      .join('، ');
    if (changed) parts.push(changed);
  }
  if (d.is_active === false) parts.push('عُطّل');
  amount('total', 'الإجمالي');
  amount('amount', 'المبلغ');
  amount('opening_cash', 'رصيد بداية الوردية');
  amount('expected_cash', 'المتوقع');
  amount('counted_cash', 'المعدود');
  amount('difference', 'الفرق');
  amount('quantity', 'الكمية');
  if (text('before') && text('counted')) parts.push(`كان ${text('before')} فأصبح ${text('counted')}`);
  if (text('note')) parts.push(text('note')!);
  if (text('action')) parts.push(text('action')!);
  if (text('state')) parts.push(text('state')!);
  if (text('document_number')) {
    const seq = text('document_number')!.split('-').pop();
    parts.push(`فاتورة #${Number(seq) || seq}`);
  }
  return parts.join(' · ');
}

const FILTERS: Array<[string, string]> = [
  ['', 'كل الحركات'],
  ['invoice.', 'فواتير وإلغاء'],
  ['drawer_movement.', 'الدرج'],
  ['item.', 'أصناف وأسعار'],
  ['user.', 'مستخدمون وصلاحيات'],
  ['shift.', 'ورديات'],
  ['expense.', 'مصروفات'],
  ['stock.', 'مخزون وجرد'],
  ['payment.', 'سندات'],
  ['backup.', 'نسخ احتياطي'],
];

export default function AuditLog() {
  const [from, setFrom] = useState(addDaysIso(todayIso(), -6));
  const [to, setTo] = useState(todayIso());
  const [userId, setUserId] = useState('');
  const [action, setAction] = useState('');
  const [search, setSearch] = useState('');

  const users = useLoad(() => get<ManagedUser[]>('/users').catch(() => []), []);
  const { state, reload } = useLoad(
    () =>
      get<AuditEntry[]>(
        `/audit-log?from=${from}&to=${to}${userId ? `&user_id=${userId}` : ''}${action ? `&action=${encodeURIComponent(action)}` : ''}`,
      ),
    [from, to, userId, action],
  );

  const rows = useMemo(() => {
    if (state.status !== 'ready') return [];
    const term = search.trim().toLowerCase();
    if (!term) return state.data;
    return state.data.filter((entry) =>
      `${entry.user_name ?? ''} ${entry.user_email ?? ''} ${ACTION_LABEL[entry.action] ?? entry.action} ${summarize(entry)}`
        .toLowerCase()
        .includes(term),
    );
  }, [state, search]);

  return (
    <div>
      <PageHeader
        title="سجل النشاط"
        subtitle="من فعل ماذا ومتى — هذه الشاشة للمالك فقط، وآخر 300 حركة في الفترة المختارة"
      />

      <div className="card mb-4 flex flex-wrap items-end gap-3 p-4">
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">من</span>
          <input type="date" className="input !w-auto" value={from} onChange={(e) => setFrom(e.target.value)} />
        </label>
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">إلى</span>
          <input type="date" className="input !w-auto" value={to} onChange={(e) => setTo(e.target.value)} />
        </label>
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">المستخدم</span>
          <select className="input !w-auto" value={userId} onChange={(e) => setUserId(e.target.value)}>
            <option value="">الكل</option>
            {users.state.status === 'ready' &&
              users.state.data.map((user) => (
                <option key={user.id} value={user.id}>
                  {user.name || user.email}
                </option>
              ))}
          </select>
        </label>
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">نوع الحركة</span>
          <select className="input !w-auto" value={action} onChange={(e) => setAction(e.target.value)}>
            {FILTERS.map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </select>
        </label>
        <label className="block min-w-[200px] flex-1">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">ابحث في النتائج</span>
          <input
            className="input"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="اسم صنف، سبب إلغاء، رقم فاتورة…"
          />
        </label>
        <div className="flex gap-1.5 pb-1">
          <button
            className="btn-ghost !py-1.5 text-[13px]"
            onClick={() => {
              setFrom(todayIso());
              setTo(todayIso());
            }}
          >
            اليوم
          </button>
          <button
            className="btn-ghost !py-1.5 text-[13px]"
            onClick={() => {
              setFrom(addDaysIso(todayIso(), -6));
              setTo(todayIso());
            }}
          >
            آخر أسبوع
          </button>
          <button
            className="btn-ghost !py-1.5 text-[13px]"
            onClick={() => {
              setFrom(addDaysIso(todayIso(), -29));
              setTo(todayIso());
            }}
          >
            آخر شهر
          </button>
        </div>
      </div>

      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' &&
        (rows.length === 0 ? (
          <Empty title="لا توجد حركات في هذه الفترة" />
        ) : (
          <div className="card overflow-x-auto">
            <table className="w-full min-w-[760px]">
              <thead className="border-b border-stone-100 bg-stone-50/70">
                <tr>
                  <th className="th">متى</th>
                  <th className="th">من</th>
                  <th className="th">ماذا فعل</th>
                  <th className="th">التفاصيل</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-stone-100">
                {rows.map((entry) => (
                  <tr
                    key={entry.id}
                    className={`hover:bg-brand-50/50 ${entry.action === 'invoice.voided' ? 'bg-red-50/40' : ''}`}
                  >
                    <td className="td whitespace-nowrap text-stone-500">
                      {new Date(entry.created_at).toLocaleDateString(locale())}
                      {' · '}
                      {new Date(entry.created_at).toLocaleTimeString(locale(), {
                        hour: '2-digit',
                        minute: '2-digit',
                      })}
                    </td>
                    <td className="td font-semibold">
                      {entry.user_name || entry.user_email || 'النظام'}
                    </td>
                    <td className="td">
                      <span
                        className={`rounded-full px-2 py-0.5 text-[12px] font-bold ${
                          entry.action === 'invoice.voided'
                            ? 'bg-red-100 text-brick'
                            : 'bg-brand-50 text-brand-700'
                        }`}
                      >
                        {ACTION_LABEL[entry.action] ?? entry.action}
                      </span>
                    </td>
                    <td className="td text-stone-600">{summarize(entry) || '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ))}
    </div>
  );
}
