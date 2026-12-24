import { useEffect, useState } from 'react';
import { get, type Aging, type Party, type Statement } from '../api';
import { Empty, ErrorBox, Field, Loading, PageHeader } from '../components/ui';
import { Decimal, addDaysIso, money, todayIso } from '../format';
import { useLoad } from '../hooks';

const accountNames: Record<string, string> = {
  '101': 'الخزينة',
  '102': 'العملاء',
  '103': 'المخزون',
  '104': 'ضريبة مدخلات',
  '105': 'أوراق قبض',
  '201': 'الموردين',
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
};

interface TrialBalance {
  accounts: Array<{ account_code: string; debit: string; credit: string; balance: string }>;
}

function AccountsTab() {
  const [partyId, setPartyId] = useState(() => sessionStorage.getItem('dokkan.statement_party') ?? '');
  const [from, setFrom] = useState(addDaysIso(todayIso(), -90));
  const [to, setTo] = useState(todayIso());
  const [statement, setStatement] = useState<Statement | null>(null);
  const [statementError, setStatementError] = useState<string | null>(null);
  const [loadingStatement, setLoadingStatement] = useState(false);

  const { state, reload } = useLoad(async () => {
    const [parties, aging, trial] = await Promise.all([
      get<Party[]>('/parties'),
      get<Aging>(`/aging?as_of=${todayIso()}`),
      get<TrialBalance>('/trial-balance'),
    ]);
    return { parties, aging, trial };
  });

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
  const totalDebit = trial.accounts.reduce((s, a) => s.plus(a.debit), new Decimal(0));
  const totalCredit = trial.accounts.reduce((s, a) => s.plus(a.credit), new Decimal(0));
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

          {!partyId && <Empty title="اختار عميل أو مورد" hint="هيظهر كشف حركته ورصيده الجاري" />}
          {partyId && loadingStatement && <Loading label="جاري تحميل كشف الحساب…" />}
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
                    {selectedParty.kind === 'customer' ? 'المبلغ عليه' : 'المبلغ ليه عندنا'}
                  </span>
                )}
              </div>
              {statement.lines.length === 0 ? (
                <Empty title="مفيش حركة في الفترة دي" />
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

        <div className="space-y-4">
          <section className="card p-5">
            <h2 className="mb-4 font-bold">أعمار ديون العملاء (النهاردة)</h2>
            <dl className="space-y-2.5 text-sm">
              {[
                ['لسه ما استحققتش', aging.current, false],
                ['متأخرة 1–30 يوم', aging.days_1_30, true],
                ['متأخرة 31–60 يوم', aging.days_31_60, true],
                ['متأخرة 61–90 يوم', aging.days_61_90, true],
                ['متأخرة أكتر من 90 يوم', aging.over_90, true],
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
              {totalDebit.equals(totalCredit) ? ' — الميزان مقفول' : ' — فيه فرق، راجع القيود'}
            </p>
            {trial.accounts.length === 0 ? (
              <Empty title="لسه مفيش قيود" hint="أول فاتورة هتظهر هنا" />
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
      </div>
    </div>
  );
}


type ReportTab = 'accounts' | 'profit' | 'analysis' | 'vat';

export default function Reports() {
  const [tab, setTab] = useState<ReportTab>('profit');
  const tabs: Array<[ReportTab, string]> = [
    ['profit', 'أرباح وخسائر'],
    ['analysis', 'تحليل مبيعات ومشتريات'],
    ['vat', 'ضريبة القيمة المضافة'],
    ['accounts', 'كشف حساب وميزان'],
  ];
  return (
    <div>
      <PageHeader title="التقارير" subtitle="كل الأرقام من القيود والفواتير نفسها، مش حسابات موازية" />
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
      {tab === 'vat' && <VatTab />}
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
          آخر 90 يوم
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
          <Empty title="مفيش فواتير في الفترة دي" />
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full min-w-[640px]">
              <thead className="border-b border-stone-100 bg-stone-50/70">
                <tr>
                  <th className="th">{groupBy === 'day' ? 'اليوم' : groupBy === 'item' ? 'الصنف' : groupBy === 'rep' ? 'المندوب' : type === 'sale' ? 'العميل' : 'المورد'}</th>
                  <th className="th">فواتير</th>
                  <th className="th">الكمية</th>
                  <th className="th">الصافي</th>
                  <th className="th">الضريبة</th>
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
                    <td className="td">{money(row.tax)}</td>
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
                    <td className="td font-bold">{money(totals.tax)}</td>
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

interface VatReport {
  sales_net: string;
  output_tax: string;
  sales_invoices: number;
  purchases_net: string;
  input_tax: string;
  purchase_invoices: number;
  table_tax: string;
  net_payable: string;
  returns_included: boolean;
}

function VatTab() {
  const [from, setFrom] = useState(monthStartIso());
  const [to, setTo] = useState(todayIso());
  const { state, reload } = useLoad(
    () => get<VatReport>(`/reports/vat?from=${from}&to=${to}`),
    [from, to],
  );
  return (
    <section className="card max-w-2xl p-5">
      <PeriodPicker from={from} to={to} setFrom={setFrom} setTo={setTo} />
      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' && (
        <>
          <dl className="space-y-2.5 text-[15px]">
            <div className="flex items-center justify-between">
              <dt className="text-stone-500">
                مبيعات خاضعة ({state.data.sales_invoices} فاتورة) — صافي {money(state.data.sales_net)}
              </dt>
              <dd className="font-semibold">ضريبة مخرجات {money(state.data.output_tax)}</dd>
            </div>
            <div className="flex items-center justify-between">
              <dt className="text-stone-500">
                مشتريات ({state.data.purchase_invoices} فاتورة) — صافي {money(state.data.purchases_net)}
              </dt>
              <dd className="font-semibold">ضريبة مدخلات -{money(state.data.input_tax)}</dd>
            </div>
            <div className="flex items-center justify-between">
              <dt className="text-stone-500">ضريبة جدول</dt>
              <dd className="font-semibold">{money(state.data.table_tax)}</dd>
            </div>
            <div className="flex items-center justify-between rounded-2xl bg-brand-50 px-4 py-3.5">
              <dt className="text-base font-bold text-brand-900">
                {new Decimal(state.data.net_payable).gte(0) ? 'المستحق للمصلحة' : 'رصيد مرحل للفترة الجاية'}
              </dt>
              <dd className="text-2xl font-bold text-brand-800">
                {money(new Decimal(state.data.net_payable).abs())}
              </dd>
            </div>
          </dl>
          {!state.data.returns_included && (
            <p className="mt-4 rounded-xl bg-amber-50 px-4 py-3 text-sm text-amber-800">
              الإقرار ده من فواتير البيع والشراء بس، من غير مرتجعات — تسجيل المرتجعات من
              الواجهة لسه ما اتفعلش، فلو عندك مرتجعات في الفترة دي ضيف أثرها يدويًا.
            </p>
          )}
        </>
      )}
    </section>
  );
}
