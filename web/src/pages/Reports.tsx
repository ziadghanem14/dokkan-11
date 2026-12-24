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

export default function Reports() {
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
      <PageHeader title="التقارير" subtitle="كشف حساب، أعمار ديون، وميزان مراجعة من القيود مباشرة" />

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
