import { FileText, Plus, Search } from 'lucide-react';
import { useMemo, useState } from 'react';
import { get, post, type Party } from '../api';
import { Empty, ErrorBox, Field, Loading, Modal, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money } from '../format';
import { useLoad } from '../hooks';

type Kind = 'customer' | 'supplier';

export default function Parties() {
  const session = useSession();
  const [kind, setKind] = useState<Kind>('customer');
  const [search, setSearch] = useState('');
  const [showCreate, setShowCreate] = useState(false);

  const { state, reload } = useLoad(async () => {
    const parties = await get<Party[]>(`/parties?kind=${kind}`);
    const balances = await Promise.all(
      parties.map(async (party) => {
        const result = await get<{ balance: string }>(`/parties/${party.id}/balance`);
        return [party.id, result.balance] as const;
      }),
    );
    return { parties, balances: new Map(balances) };
  }, [kind]);

  const filtered = useMemo(() => {
    if (state.status !== 'ready') return [];
    const term = search.trim();
    return term
      ? state.data.parties.filter((p) => p.name.includes(term) || (p.phone ?? '').includes(term))
      : state.data.parties;
  }, [state, search]);

  const kindLabel = kind === 'customer' ? 'العملاء' : 'الموردين';

  return (
    <div>
      <PageHeader
        title="العملاء والموردين"
        subtitle="الأرصدة طالعة من القيود المحاسبية مباشرة"
        actions={
          <button className="btn-primary" onClick={() => setShowCreate(true)}>
            <Plus className="h-4 w-4" />
            {kind === 'customer' ? 'عميل جديد' : 'مورد جديد'}
          </button>
        }
      />

      <div className="mb-4 flex flex-wrap items-center gap-3">
        <div className="grid grid-cols-2 rounded-xl bg-stone-200/60 p-1 text-sm font-semibold">
          {(
            [
              ['customer', 'العملاء'],
              ['supplier', 'الموردين'],
            ] as Array<[Kind, string]>
          ).map(([value, label]) => (
            <button
              key={value}
              onClick={() => setKind(value)}
              className={`rounded-lg px-5 py-2 transition-colors ${kind === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
            >
              {label}
            </button>
          ))}
        </div>
        <div className="relative max-w-xs flex-1">
          <Search className="pointer-events-none absolute start-3 top-1/2 h-4 w-4 -translate-y-1/2 text-stone-400" />
          <input
            className="input !ps-9"
            placeholder="دور بالاسم أو التليفون…"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        </div>
      </div>

      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' &&
        (filtered.length === 0 ? (
          <div className="card">
            <Empty title={`لسه مفيش ${kindLabel}`} hint="ضيف أول واحد عشان تقدر تبيع أو تشتري بالآجل" />
          </div>
        ) : (
          <div className="card overflow-x-auto">
            <table className="w-full min-w-[680px]">
              <thead className="border-b border-stone-100 bg-stone-50/70">
                <tr>
                  <th className="th">الاسم</th>
                  <th className="th">التليفون</th>
                  <th className="th">الرقم الضريبي</th>
                  <th className="th">حد الائتمان</th>
                  <th className="th">{kind === 'customer' ? 'عليه' : 'ليه عندنا'}</th>
                  <th className="th" />
                </tr>
              </thead>
              <tbody className="divide-y divide-stone-100">
                {filtered.map((party) => {
                  const balance = new Decimal(state.data.balances.get(party.id) ?? '0');
                  return (
                    <tr key={party.id} className="transition-colors hover:bg-brand-50/50">
                      <td className="td font-semibold">{party.name}</td>
                      <td className="td text-stone-500" dir="ltr">
                        {party.phone ?? '—'}
                      </td>
                      <td className="td text-stone-500" dir="ltr">
                        {party.tax_id ?? '—'}
                      </td>
                      <td className="td">
                        {party.credit_limit
                          ? `${money(party.credit_limit)} (${party.credit_policy === 'block' ? 'منع' : 'تحذير'})`
                          : 'بدون حد'}
                      </td>
                      <td className={`td font-bold ${balance.gt(0) ? 'text-brick' : 'text-stone-500'}`}>
                        {money(balance)}
                      </td>
                      <td className="td">
                        <button
                          className="btn-ghost !py-1.5 text-[13px]"
                          onClick={() => {
                            sessionStorage.setItem('dokkan.statement_party', party.id);
                            session.navigate('reports');
                          }}
                        >
                          <FileText className="h-4 w-4" />
                          كشف حساب
                        </button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ))}

      {showCreate && (
        <CreateParty
          kind={kind}
          onClose={() => setShowCreate(false)}
          onCreated={() => {
            setShowCreate(false);
            session.toast(kind === 'customer' ? 'اتضاف العميل' : 'اتضاف المورد');
            void reload();
          }}
        />
      )}
    </div>
  );
}

function CreateParty({
  kind,
  onClose,
  onCreated,
}: {
  kind: Kind;
  onClose: () => void;
  onCreated: () => void;
}) {
  const [name, setName] = useState('');
  const [phone, setPhone] = useState('');
  const [taxId, setTaxId] = useState('');
  const [creditLimit, setCreditLimit] = useState('');
  const [creditPolicy, setCreditPolicy] = useState<'warn' | 'block'>('warn');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await post('/parties', {
        kind,
        name,
        phone: phone || null,
        tax_id: taxId || null,
        credit_limit: creditLimit || null,
        credit_policy: creditPolicy,
      });
      onCreated();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'مشكلة في الحفظ');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title={kind === 'customer' ? 'عميل جديد' : 'مورد جديد'} onClose={onClose}>
      <form onSubmit={submit} className="space-y-4">
        <Field label="الاسم">
          <input className="input" value={name} onChange={(e) => setName(e.target.value)} required />
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="التليفون">
            <input className="input" dir="ltr" value={phone} onChange={(e) => setPhone(e.target.value)} placeholder="01…" />
          </Field>
          <Field label="الرقم الضريبي">
            <input className="input" dir="ltr" value={taxId} onChange={(e) => setTaxId(e.target.value)} />
          </Field>
          <Field label="حد الائتمان (اختياري)">
            <input className="input" type="number" min="0" step="any" value={creditLimit} onChange={(e) => setCreditLimit(e.target.value)} placeholder="بدون حد" />
          </Field>
          <Field label="عند تجاوز الحد">
            <select className="input" value={creditPolicy} onChange={(e) => setCreditPolicy(e.target.value as 'warn' | 'block')}>
              <option value="warn">تحذير بس</option>
              <option value="block">منع البيع</option>
            </select>
          </Field>
        </div>
        {error && <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">{error}</p>}
        <div className="flex gap-2">
          <button type="submit" className="btn-primary" disabled={busy}>
            {busy ? 'جاري الحفظ…' : 'حفظ'}
          </button>
          <button type="button" className="btn-ghost" onClick={onClose}>
            إلغاء
          </button>
        </div>
      </form>
    </Modal>
  );
}
