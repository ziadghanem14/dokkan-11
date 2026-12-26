import { useEffect, useState } from 'react';
import { get, type Aging, type Item, type Party, type Statement } from '../api';
import { Empty, ErrorBox, Field, Loading, PageHeader } from '../components/ui';
import { Decimal, addDaysIso, money, normalizeSearch, qty, todayIso } from '../format';
import { useSession } from '../context';
import { useLoad } from '../hooks';
import { exportExcel } from '../excel';

const accountNames: Record<string, string> = {
  '101': 'الخزينة',
  '102': 'العملاء',
  '103': 'المخزون',
  '104': 'ضريبة مدخلات',
  '105': 'أوراق قبض',
  '201': 'الموردون',
  '202': 'ضريبة مخرجات',
  '203': 'أوراق دفع',
  '204': 'ضريبة جدول مستحقة',
  '301': 'أرصدة افتتاحية',
  '401': 'إيرادات المبيعات',
  '402': 'مرتجعات المبيعات',
  '403': 'إيرادات أخرى',
  '501': 'تكلفة البضاعة المباعة',
  '502': 'فروق تقريب',
  '503': 'مصروفات تشغيل',
  '504': 'تسوية جرد',
  '106': 'البنك والمحافظ',
  '205': 'فوائد تقسيط مؤجلة',
};

interface TrialBalance {
  accounts: Array<{ account_code: string; debit: string; credit: string; balance: string }>;
}

function AccountsTab() {
  const session = useSession();
  const advanced = session.advanced;
  const [partyId, setPartyId] = useState(() => sessionStorage.getItem('dokkan.statement_party') ?? '');
  const [from, setFrom] = useState(addDaysIso(todayIso(), -90));
  const [to, setTo] = useState(todayIso());
  const [statement, setStatement] = useState<Statement | null>(null);
  const [statementError, setStatementError] = useState<string | null>(null);
  const [loadingStatement, setLoadingStatement] = useState(false);

  const { state, reload } = useLoad(async () => {
    const [parties, aging, trial] = await Promise.all([
      get<Party[]>('/parties'),
      advanced ? get<Aging>(`/aging?as_of=${todayIso()}`) : Promise.resolve(null),
      advanced ? get<TrialBalance>('/trial-balance') : Promise.resolve(null),
    ]);
    return { parties, aging, trial };
  }, [advanced]);

  useEffect(() => {
    if (!partyId) {
      setStatement(null);
      return;
    }
    setLoadingStatement(true);
    setStatementError(null);
    get<Statement>(`/parties/${partyId}/statement?from=${from}&to=${to}`)
      .then(setStatement)
      .catch((err) =>
        setStatementError(err instanceof Error ? err.message : 'مشكلة في كشف الحساب'),
      )
      .finally(() => setLoadingStatement(false));
  }, [partyId, from, to]);

  if (state.status === 'loading') return <Loading />;
  if (state.status === 'error') return <ErrorBox message={state.message} onRetry={reload} />;

  const { parties, aging, trial } = state.data;
  const totalDebit = (trial?.accounts ?? []).reduce((s, a) => s.plus(a.debit), new Decimal(0));
  const totalCredit = (trial?.accounts ?? []).reduce((s, a) => s.plus(a.credit), new Decimal(0));
  const selectedParty = parties.find((p) => p.id === partyId);

  return (
    <div>

      <div className="grid items-start gap-4 xl:grid-cols-2">
        <section className="card p-5">
          <h2 className="mb-4 font-bold">كشف حساب عميل / مورد</h2>
          <div className="grid gap-3 sm:grid-cols-[1fr_150px_150px]">
            <Field label="الطرف">
              <select className="input" value={partyId} onChange={(e) => setPartyId(e.target.value)}>
                <option value="">اختر…</option>
                {parties.map((party) => (
                  <option key={party.id} value={party.id}>
                    {party.name} ({party.kind === 'customer' ? 'عميل' : 'مورد'})
                  </option>
                ))}
              </select>
            </Field>
            <Field label="من">
              <input type="date" className="input" value={from} onChange={(e) => setFrom(e.target.value)} />
            </Field>
            <Field label="إلى">
              <input type="date" className="input" value={to} onChange={(e) => setTo(e.target.value)} />
            </Field>
          </div>

          {!partyId && <Empty title="اختر عميلًا أو موردًا" hint="سيظهر كشف حركته ورصيده الجاري" />}
          {partyId && loadingStatement && <Loading label="جارٍ تحميل كشف الحساب…" />}
          {statementError && <ErrorBox message={statementError} />}
          {statement && !loadingStatement && (
            <div className="mt-4">
              <div className="mb-3 flex flex-wrap gap-4 text-sm">
                <span>
                  رصيد أول المدة: <strong>{money(statement.opening_balance)}</strong>
                </span>
                <span>
                  رصيد آخر المدة: <strong className="text-brand-800">{money(statement.closing_balance)}</strong>
                </span>
                {selectedParty && (
                  <span className="text-stone-400">
                    {selectedParty.kind === 'customer' ? 'المبلغ عليه' : 'المبلغ له عندنا'}
                  </span>
                )}
              </div>
              {statement.lines.length === 0 ? (
                <Empty title="لا توجد حركة في هذه الفترة" />
              ) : (
                <table className="w-full">
                  <thead className="border-b border-stone-100">
                    <tr>
                      <th className="th !px-2">التاريخ</th>
                      <th className="th !px-2">البيان</th>
                      <th className="th !px-2">الحركة</th>
                      <th className="th !px-2">الرصيد</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-stone-100">
                    {statement.lines.map((line, index) => (
                      <tr key={index}>
                        <td className="td !px-2">{line.business_date}</td>
                        <td className="td !px-2" dir="auto">
                          {line.description}
                        </td>
                        <td className={`td !px-2 font-semibold ${new Decimal(line.amount).lt(0) ? 'text-brand-700' : ''}`}>
                          {money(line.amount)}
                        </td>
                        <td className="td !px-2 font-bold">{money(line.running_balance)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          )}
        </section>

        {advanced && aging && trial && (
        <div className="space-y-4">
          <section className="card p-5">
            <h2 className="mb-4 font-bold">أعمار ديون العملاء (اليوم)</h2>
            <dl className="space-y-2.5 text-sm">
              {[
                ['لم يحن موعدها بعد', aging.current, false],
                ['متأخرة 1–30 يومًا', aging.days_1_30, true],
                ['متأخرة 31–60 يومًا', aging.days_31_60, true],
                ['متأخرة 61–90 يومًا', aging.days_61_90, true],
                ['متأخرة أكثر من 90 يومًا', aging.over_90, true],
              ].map(([label, value, isOverdue]) => (
                <div key={label as string} className="flex items-center justify-between">
                  <dt className="text-stone-500">{label}</dt>
                  <dd className={`font-semibold ${isOverdue && new Decimal(value as string).gt(0) ? 'text-brick' : ''}`}>
                    {money(value as string)}
                  </dd>
                </div>
              ))}
              <div className="flex items-center justify-between border-t border-stone-100 pt-2.5">
                <dt className="font-bold">الإجمالي المستحق</dt>
                <dd className="font-bold">{money(aging.total)}</dd>
              </div>
            </dl>
          </section>

          <section className="card p-5">
            <h2 className="mb-1 font-bold">ميزان المراجعة</h2>
            <p className="mb-4 text-[13px] text-stone-400">
              مجموع المدين {money(totalDebit)} = مجموع الدائن {money(totalCredit)}
              {totalDebit.equals(totalCredit) ? ' — الميزان متوازن' : ' — يوجد فرق، راجع القيود'}
            </p>
            {trial.accounts.length === 0 ? (
              <Empty title="لا توجد قيود بعد" hint="ستظهر أول فاتورة هنا" />
            ) : (
              <table className="w-full">
                <thead className="border-b border-stone-100">
                  <tr>
                    <th className="th !px-2">الحساب</th>
                    <th className="th !px-2">مدين</th>
                    <th className="th !px-2">دائن</th>
                    <th className="th !px-2">الرصيد</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-stone-100">
                  {trial.accounts.map((account) => (
                    <tr key={account.account_code}>
                      <td className="td !px-2 font-medium">
                        {accountNames[account.account_code] ?? account.account_code}
                        <span className="ms-2 text-xs text-stone-400">{account.account_code}</span>
                      </td>
                      <td className="td !px-2">{money(account.debit)}</td>
                      <td className="td !px-2">{money(account.credit)}</td>
                      <td className="td !px-2 font-bold">{money(account.balance)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </section>
        </div>
        )}
      </div>
    </div>
  );
}


type ReportTab = 'accounts' | 'profit' | 'analysis' | 'item-profit';

export default function Reports() {
  const session = useSession();
  const [tab, setTab] = useState<ReportTab>('profit');
  const tabs: Array<[ReportTab, string]> = [
    ['profit', 'أرباح وخسائر'],
    ['analysis', 'تحليل مبيعات ومشتريات'],
    ['item-profit', 'ربح كل صنف'],
    ['accounts', session.advanced ? 'كشف حساب وميزان' : 'كشف حساب'],
  ];
  return (
    <div>
      <PageHeader title="التقارير" subtitle="كل الأرقام من القيود والفواتير نفسها، لا من حسابات موازية" />
      <div className="mb-5 flex flex-wrap gap-1 rounded-2xl bg-stone-200/60 p-1 text-sm font-semibold sm:inline-flex">
        {tabs.map(([value, label]) => (
          <button
            key={value}
            onClick={() => setTab(value)}
            className={`rounded-xl px-4 py-2 transition-colors ${tab === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
          >
            {label}
          </button>
        ))}
      </div>
      {tab === 'accounts' && <AccountsTab />}
      {tab === 'profit' && <ProfitLossTab />}
      {tab === 'analysis' && <AnalysisTab />}
      {tab === 'item-profit' && <ItemProfitTab />}
    </div>
  );
}

function monthStartIso(): string {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-01`;
}

function PeriodPicker({
  from,
  to,
  setFrom,
  setTo,
}: {
  from: string;
  to: string;
  setFrom: (v: string) => void;
  setTo: (v: string) => void;
}) {
  return (
    <div className="mb-4 flex flex-wrap items-end gap-3">
      <Field label="من تاريخ">
        <input type="date" className="input !w-44" value={from} onChange={(e) => setFrom(e.target.value)} />
      </Field>
      <Field label="إلى تاريخ">
        <input type="date" className="input !w-44" value={to} onChange={(e) => setTo(e.target.value)} />
      </Field>
      <div className="flex gap-2 pb-0.5">
        <button className="btn-ghost !py-1.5 text-[13px]" onClick={() => { setFrom(monthStartIso()); setTo(todayIso()); }}>
          الشهر الحالي
        </button>
        <button className="btn-ghost !py-1.5 text-[13px]" onClick={() => { setFrom(addDaysIso(todayIso(), -90)); setTo(todayIso()); }}>
          آخر 90 يومًا
        </button>
        <button className="btn-ghost !py-1.5 text-[13px]" onClick={() => { setFrom(`${new Date().getFullYear()}-01-01`); setTo(todayIso()); }}>
          السنة الحالية
        </button>
      </div>
    </div>
  );
}

interface ProfitLoss {
  sales_revenue: string;
  sales_returns: string;
  other_income: string;
  cogs: string;
  gross_profit: string;
  operating_expenses: string;
  inventory_adjustment: string;
  rounding: string;
  net_profit: string;
}

function ProfitLossTab() {
  const [from, setFrom] = useState(monthStartIso());
  const [to, setTo] = useState(todayIso());
  const { state, reload } = useLoad(
    () => get<ProfitLoss>(`/reports/profit-loss?from=${from}&to=${to}`),
    [from, to],
  );
  return (
    <section className="card max-w-2xl p-5">
      <PeriodPicker from={from} to={to} setFrom={setFrom} setTo={setTo} />
      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' && (
        <dl className="space-y-2.5 text-[15px]">
          {[
            ['إيرادات المبيعات', state.data.sales_revenue, false],
            ['مرتجعات المبيعات', state.data.sales_returns, true],
            ['إيرادات أخرى', state.data.other_income, false],
            ['تكلفة البضاعة المباعة', state.data.cogs, true],
          ].map(([label, value, subtract]) => (
            <div key={label as string} className="flex items-center justify-between">
              <dt className="text-stone-500">{label}</dt>
              <dd className="font-semibold">
                {subtract && new Decimal(value as string).gt(0) ? '-' : ''}
                {money(value as string)}
              </dd>
            </div>
          ))}
          <div className="flex items-center justify-between border-t border-stone-200 pt-3">
            <dt className="font-bold">مجمل الربح</dt>
            <dd className={`text-lg font-bold ${new Decimal(state.data.gross_profit).lt(0) ? 'text-brick' : 'text-brand-800'}`}>
              {money(state.data.gross_profit)}
            </dd>
          </div>
          {[
            ['مصروفات تشغيل', state.data.operating_expenses],
            ['تسوية جرد', state.data.inventory_adjustment],
            ['فروق تقريب', state.data.rounding],
          ].map(([label, value]) => (
            <div key={label} className="flex items-center justify-between">
              <dt className="text-stone-500">{label}</dt>
              <dd className="font-semibold">
                {new Decimal(value).gt(0) ? '-' : ''}
                {money(value)}
              </dd>
            </div>
          ))}
          <div className="flex items-center justify-between rounded-2xl bg-brand-50 px-4 py-3.5">
            <dt className="text-base font-bold text-brand-900">صافي الربح</dt>
            <dd className={`text-2xl font-bold ${new Decimal(state.data.net_profit).lt(0) ? 'text-brick' : 'text-brand-800'}`}>
              {money(state.data.net_profit)}
            </dd>
          </div>
        </dl>
      )}
    </section>
  );
}

interface AnalysisRow {
  label: string;
  invoices: number;
  quantity: string;
  net: string;
  tax: string;
  total: string;
}

function AnalysisTab() {
  const [from, setFrom] = useState(monthStartIso());
  const [to, setTo] = useState(todayIso());
  const [type, setType] = useState<'sale' | 'purchase'>('sale');
  const [groupBy, setGroupBy] = useState<'day' | 'item' | 'party' | 'rep'>('item');
  const { state, reload } = useLoad(
    () =>
      get<AnalysisRow[]>(
        `/reports/analysis?type=${type}&group_by=${groupBy}&from=${from}&to=${to}`,
      ),
    [from, to, type, groupBy],
  );
  const totals =
    state.status === 'ready'
      ? state.data.reduce(
          (acc, row) => ({
            quantity: acc.quantity.plus(row.quantity),
            net: acc.net.plus(row.net),
            tax: acc.tax.plus(row.tax),
            total: acc.total.plus(row.total),
          }),
          { quantity: new Decimal(0), net: new Decimal(0), tax: new Decimal(0), total: new Decimal(0) },
        )
      : null;
  return (
    <section className="card p-5">
      <PeriodPicker from={from} to={to} setFrom={setFrom} setTo={setTo} />
      <div className="mb-4 flex flex-wrap gap-3">
        <div className="grid grid-cols-2 rounded-xl bg-stone-200/60 p-1 text-sm font-semibold">
          {(
            [
              ['sale', 'مبيعات'],
              ['purchase', 'مشتريات'],
            ] as const
          ).map(([value, label]) => (
            <button
              key={value}
              onClick={() => setType(value)}
              className={`rounded-lg px-5 py-1.5 ${type === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
            >
              {label}
            </button>
          ))}
        </div>
        <select
          className="input !w-44"
          value={groupBy}
          onChange={(e) => setGroupBy(e.target.value as typeof groupBy)}
          aria-label="التجميع حسب"
        >
          <option value="item">حسب الصنف</option>
          <option value="party">{type === 'sale' ? 'حسب العميل' : 'حسب المورد'}</option>
          <option value="day">حسب اليوم</option>
          {type === 'sale' && <option value="rep">حسب المندوب</option>}
        </select>
      </div>
      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' &&
        (state.data.length === 0 ? (
          <Empty title="لا توجد فواتير في هذه الفترة" />
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full min-w-[640px]">
              <thead className="border-b border-stone-100 bg-stone-50/70">
                <tr>
                  <th className="th">{groupBy === 'day' ? 'اليوم' : groupBy === 'item' ? 'الصنف' : groupBy === 'rep' ? 'المندوب' : type === 'sale' ? 'العميل' : 'المورد'}</th>
                  <th className="th">فواتير</th>
                  <th className="th">الكمية</th>
                  <th className="th">الصافي</th>
                  <th className="th">الإجمالي</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-stone-100">
                {state.data.map((row) => (
                  <tr key={row.label} className="hover:bg-brand-50/50">
                    <td className="td font-semibold">{row.label}</td>
                    <td className="td">{row.invoices}</td>
                    <td className="td">{new Decimal(row.quantity).toDecimalPlaces(4).toString()}</td>
                    <td className="td">{money(row.net)}</td>
                    <td className="td font-bold">{money(row.total)}</td>
                  </tr>
                ))}
              </tbody>
              {totals && (
                <tfoot className="border-t-2 border-stone-200 bg-paper">
                  <tr>
                    <td className="td font-bold">الإجمالي</td>
                    <td className="td" />
                    <td className="td font-bold">{totals.quantity.toDecimalPlaces(4).toString()}</td>
                    <td className="td font-bold">{money(totals.net)}</td>
                    <td className="td font-bold text-brand-800">{money(totals.total)}</td>
                  </tr>
                </tfoot>
              )}
            </table>
          </div>
        ))}
    </section>
  );
}



const MOVEMENT_LABEL: Record<string, string> = {
  sale: 'بيع',
  purchase: 'شراء',
  sale_return: 'مرتجع بيع',
  purchase_return: 'مرتجع شراء',
  opening_stock: 'رصيد افتتاحي',
  stock_adjustment: 'جرد وتسوية',
  stock_transfer: 'تحويل بين المخازن',
  invoice_void: 'إلغاء فاتورة',
};

interface MovementRow {
  business_date: string;
  created_at: string;
  kind: string;
  document_type: string;
  sequence: number | null;
  party_name: string | null;
  user_name: string | null;
  quantity: string;
  unit_cost: string;
  total_cost: string;
  balance_after: string;
}

interface ItemMovement {
  opening: string;
  total_in: string;
  total_out: string;
  closing: string;
  rows: MovementRow[];
}

export function ItemMovementTab() {
  const session = useSession();
  const [itemId, setItemId] = useState('');
  const [search, setSearch] = useState('');
  const [warehouseId, setWarehouseId] = useState(session.warehouseId);
  const [from, setFrom] = useState(addDaysIso(todayIso(), -29));
  const [to, setTo] = useState(todayIso());
  const items = useLoad(() => get<Item[]>('/items'), []);
  const filtered =
    items.state.status === 'ready'
      ? items.state.data.filter(
          (item) =>
            !search.trim() ||
            normalizeSearch(item.name).includes(normalizeSearch(search)) ||
            normalizeSearch(item.sku).includes(normalizeSearch(search)),
        )
      : [];
  const selected = filtered.find((item) => item.id === itemId) ?? filtered[0];
  const { state, reload } = useLoad(
    () =>
      selected
        ? get<ItemMovement>(
            `/reports/item-movement?item_id=${selected.id}&warehouse_id=${warehouseId}&from=${from}&to=${to}`,
          )
        : Promise.resolve(null),
    [selected?.id, warehouseId, from, to],
  );

  return (
    <div>
      <div className="card mb-4 flex flex-wrap items-end gap-3 p-4">
        <label className="block min-w-[180px] flex-1">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">ابحث عن صنف</span>
          <input
            className="input"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="الاسم أو الرمز"
          />
        </label>
        <label className="block min-w-[220px] flex-1">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">الصنف</span>
          <select
            className="input"
            value={selected?.id ?? ''}
            onChange={(e) => setItemId(e.target.value)}
          >
            {filtered.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name} ({item.sku})
              </option>
            ))}
          </select>
        </label>
        {session.warehouses.length > 1 && (
          <label className="block">
            <span className="mb-1 block text-[13px] font-bold text-stone-500">المخزن</span>
            <select className="input !w-auto" value={warehouseId} onChange={(e) => setWarehouseId(e.target.value)}>
              {session.warehouses.map((warehouse) => (
                <option key={warehouse.id} value={warehouse.id}>
                  {warehouse.name}
                </option>
              ))}
            </select>
          </label>
        )}
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">من</span>
          <input type="date" className="input !w-auto" value={from} onChange={(e) => setFrom(e.target.value)} />
        </label>
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">إلى</span>
          <input type="date" className="input !w-auto" value={to} onChange={(e) => setTo(e.target.value)} />
        </label>
      </div>

      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' && state.data && selected && (
        <>
          <div className="mb-4 grid grid-cols-2 gap-3 lg:grid-cols-4">
            {[
              ['رصيد أول الفترة', state.data.opening],
              ['الوارد', state.data.total_in],
              ['الصادر', state.data.total_out],
              ['رصيد آخر الفترة', state.data.closing],
            ].map(([label, value]) => (
              <div key={label} className="card p-4">
                <p className="text-[13px] font-bold text-stone-500">{label}</p>
                <p className="mt-1 text-2xl font-extrabold tabular-nums">
                  {qty(value)} <span className="text-sm font-semibold text-stone-400">{selected.base_unit_name}</span>
                </p>
              </div>
            ))}
          </div>
          {state.data.rows.length === 0 ? (
            <Empty title="لا توجد حركة على هذا الصنف في هذه الفترة" />
          ) : (
            <div className="card overflow-x-auto">
              <table className="w-full min-w-[820px]">
                <thead className="border-b border-stone-100 bg-stone-50/70">
                  <tr>
                    <th className="th">التاريخ</th>
                    <th className="th">الحركة</th>
                    <th className="th">المستند</th>
                    <th className="th">العميل/المورد</th>
                    <th className="th">الكمية</th>
                    <th className="th">تكلفة الوحدة</th>
                    <th className="th">الرصيد بعد الحركة</th>
                    <th className="th">المستخدم</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-stone-100">
                  {state.data.rows.map((row, index) => {
                    const incoming = row.kind === 'inbound';
                    return (
                      <tr key={index} className="hover:bg-brand-50/50">
                        <td className="td whitespace-nowrap text-stone-500">
                          {row.business_date}
                          {' · '}
                          {new Date(row.created_at).toLocaleTimeString('ar-EG', {
                            hour: '2-digit',
                            minute: '2-digit',
                          })}
                        </td>
                        <td className="td">
                          <span
                            className={`rounded-full px-2 py-0.5 text-[12px] font-bold ${
                              incoming ? 'bg-emerald-100 text-emerald-800' : 'bg-amber-100 text-amber-900'
                            }`}
                          >
                            {MOVEMENT_LABEL[row.document_type] ?? row.document_type}
                          </span>
                        </td>
                        <td className="td text-stone-500">{row.sequence ? `#${row.sequence}` : '—'}</td>
                        <td className="td">{row.party_name ?? '—'}</td>
                        <td className={`td font-bold tabular-nums ${incoming ? 'text-emerald-700' : 'text-brick'}`}>
                          {incoming ? '+' : ''}
                          {qty(row.quantity)}
                        </td>
                        <td className="td tabular-nums">{money(row.unit_cost)}</td>
                        <td className="td font-extrabold tabular-nums">{qty(row.balance_after)}</td>
                        <td className="td text-stone-500">{row.user_name ?? '—'}</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}
    </div>
  );
}


interface ItemProfitRow {
  item_id: string;
  name: string;
  quantity: string;
  revenue: string;
  cost: string;
  profit: string;
}

function ItemProfitTab() {
  const [from, setFrom] = useState(monthStartIso());
  const [to, setTo] = useState(todayIso());
  const { state, reload } = useLoad(
    () => get<ItemProfitRow[]>(`/reports/item-profit?from=${from}&to=${to}`),
    [from, to],
  );
  return (
    <section className="card p-5">
      <PeriodPicker from={from} to={to} setFrom={setFrom} setTo={setTo} />
      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' &&
        (state.data.length === 0 ? (
          <Empty title="لا مبيعات في هذه الفترة" hint="غيّر الفترة أو سجّل عملية بيع أولًا" />
        ) : (
          <>
            <button
              className="btn-outline mb-4"
              onClick={() =>
                void exportExcel(
                  'dokkan-item-profit.xlsx',
                  'ربح كل صنف',
                  state.data.map((row) => ({
                    الصنف: row.name,
                    الكمية: Number(row.quantity),
                    الإيراد: Number(row.revenue),
                    التكلفة: Number(row.cost),
                    الربح: Number(row.profit),
                  })),
                )
              }
            >
              تصدير Excel
            </button>
            <div className="overflow-x-auto">
              <table className="w-full min-w-[640px]">
                <thead className="border-b border-stone-100">
                  <tr>
                    <th className="th">الصنف</th>
                    <th className="th">الكمية المباعة</th>
                    <th className="th">الإيراد</th>
                    <th className="th">التكلفة</th>
                    <th className="th">الربح</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-stone-100">
                  {state.data.map((row) => (
                    <tr key={row.item_id}>
                      <td className="td font-semibold">{row.name}</td>
                      <td className="td">{qty(row.quantity)}</td>
                      <td className="td">{money(row.revenue)}</td>
                      <td className="td">{money(row.cost)}</td>
                      <td
                        className={`td font-bold ${new Decimal(row.profit).lt(0) ? 'text-brick' : 'text-brand-800'}`}
                      >
                        {money(row.profit)}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </>
        ))}
    </section>
  );
}
