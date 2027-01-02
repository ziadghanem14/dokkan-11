import { FileText, MessageCircle, Pencil, Plus, Search } from 'lucide-react';
import { useMemo, useState } from 'react';
import { get, patch, post, type Party } from '../api';
import { Empty, ErrorBox, Field, Loading, Modal, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { Decimal, money, whatsappLink } from '../format';
import { useLoad } from '../hooks';

type Kind = 'customer' | 'supplier';

export default function Parties() {
  const session = useSession();
  const [kind, setKind] = useState<Kind>('customer');
  const [search, setSearch] = useState('');
  const [showCreate, setShowCreate] = useState(false);
  const [editing, setEditing] = useState<Party | null>(null);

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
        title="العملاء والموردون"
        subtitle="تأتي الأرصدة من القيود المحاسبية مباشرة"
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
            placeholder="ابحث بالاسم أو الهاتف…"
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
            <Empty title={`لا يوجد ${kindLabel} بعد`} hint="أضف أول واحد لتتمكن من البيع أو الشراء بالآجل" />
          </div>
        ) : (
          <div className="card overflow-x-auto">
            <table className="w-full min-w-[680px]">
              <thead className="border-b border-stone-100 bg-stone-50/70">
                <tr>
                  <th className="th">الاسم</th>
                  <th className="th">الهاتف</th>
                  <th className="th">الرقم الضريبي</th>
                  <th className="th">حد الائتمان</th>
                  <th className="th">{kind === 'customer' ? 'عليه' : 'له عندنا'}</th>
                  <th className="th" />
                </tr>
              </thead>
              <tbody className="divide-y divide-stone-100">
                {filtered.map((party) => {
                  const balance = new Decimal(state.data.balances.get(party.id) ?? '0');
                  return (
                    <tr key={party.id} className="transition-colors hover:bg-brand-50/50">
                      <td className="td font-semibold">
                        {party.name}
                        {!party.is_active && (
                          <span className="ms-2 rounded bg-stone-200 px-1.5 py-0.5 text-xs font-bold text-stone-500">معطّل</span>
                        )}
                      </td>
                      <td className="td text-stone-500" dir="ltr">
                        {party.phone ?? '—'}
                      </td>
                      <td className="td text-stone-500" dir="ltr">
                        {party.tax_id ?? '—'}
                      </td>
                      <td className="td">
                        {party.credit_limit
                          ? `${money(party.credit_limit)} (${party.credit_policy === 'block' ? 'منع' : 'تحذير'})`
                          : 'دون حد'}
                      </td>
                      <td className={`td font-bold ${balance.gt(0) ? 'text-brick' : 'text-stone-500'}`}>
                        {money(balance)}
                      </td>
                      <td className="td">
                        <div className="flex gap-1.5">
                          <button className="btn-ghost !py-1.5 text-[13px]" onClick={() => setEditing(party)}>
                            <Pencil className="h-4 w-4" />
                            تعديل
                          </button>
                          <button
                            className="btn-ghost !py-1.5 text-[13px]"
                            onClick={() => {
                              sessionStorage.setItem('cashier.statement_party', party.id);
                              session.navigate('reports');
                            }}
                          >
                            <FileText className="h-4 w-4" />
                            كشف حساب
                          </button>
                          {party.phone && (
                            <a
                              className="btn-ghost !py-1.5 text-[13px] !text-brand-700"
                              href={whatsappLink(
                                party.phone,
                                balance.gt(0)
                                  ? kind === 'customer'
                                    ? `مرحبًا ${party.name}، نذكّرك بأن المتبقي من حسابك عندنا ${money(balance)}. شكرًا لتعاملك معنا.`
                                    : `مرحبًا ${party.name}، نؤكد أن المتبقي من حسابكم عندنا ${money(balance)}.`
                                  : `مرحبًا ${party.name}، حسابك عندنا مسدَّد بالكامل ولا يوجد مبلغ متبقٍّ. شكرًا لتعاملك معنا.`,
                              )}
                              target="_blank"
                              rel="noreferrer"
                            >
                              <MessageCircle className="h-4 w-4" />
                              واتساب
                            </a>
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        ))}

      {editing && (
        <CreateParty
          kind={kind}
          existing={editing}
          onClose={() => setEditing(null)}
          onCreated={() => {
            setEditing(null);
            session.toast('حُفظ التعديل');
            void reload();
          }}
        />
      )}
      {showCreate && (
        <CreateParty
          kind={kind}
          onClose={() => setShowCreate(false)}
          onCreated={() => {
            setShowCreate(false);
            session.toast(kind === 'customer' ? 'أُضيف العميل' : 'أُضيف المورد');
            void reload();
          }}
        />
      )}
    </div>
  );
}

function CreateParty({
  kind,
  existing,
  onClose,
  onCreated,
}: {
  kind: Kind;
  existing?: Party;
  onClose: () => void;
  onCreated: () => void;
}) {
  const session = useSession();
  const canCredit = !session.me.permissions || session.me.permissions.includes('party_credit');
  const [name, setName] = useState(existing?.name ?? '');
  const [phone, setPhone] = useState(existing?.phone ?? '');
  const [taxId, setTaxId] = useState(existing?.tax_id ?? '');
  const [creditLimit, setCreditLimit] = useState(existing?.credit_limit ?? '');
  const [creditPolicy, setCreditPolicy] = useState<'warn' | 'block'>(existing?.credit_policy ?? 'warn');
  const [isActive, setIsActive] = useState(existing?.is_active ?? true);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      if (existing) {
        await patch(`/parties/${existing.id}`, {
          name,
          phone: phone || null,
          tax_id: taxId || null,
          credit_limit: creditLimit || null,
          credit_policy: creditPolicy,
          is_active: isActive,
        });
      } else {
        await post('/parties', {
          kind,
          name,
          phone: phone || null,
          tax_id: taxId || null,
          credit_limit: creditLimit || null,
          credit_policy: creditPolicy,
        });
      }
      onCreated();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'مشكلة في الحفظ');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title={existing ? `تعديل: ${existing.name}` : kind === 'customer' ? 'عميل جديد' : 'مورد جديد'} onClose={onClose}>
      <form onSubmit={submit} className="space-y-4">
        <Field label="الاسم">
          <input className="input" value={name} onChange={(e) => setName(e.target.value)} required />
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="الهاتف">
            <input className="input" dir="ltr" value={phone} onChange={(e) => setPhone(e.target.value)} placeholder="01…" />
          </Field>
          <Field label="الرقم الضريبي">
            <input className="input" dir="ltr" value={taxId} onChange={(e) => setTaxId(e.target.value)} />
          </Field>
          <Field label="حد الائتمان (اختياري)">
            <input className="input" type="number" min="0" step="any" value={creditLimit} onChange={(e) => setCreditLimit(e.target.value)} placeholder="دون حد" disabled={!canCredit} />
          </Field>
          <Field label="عند تجاوز الحد">
            <select className="input" value={creditPolicy} onChange={(e) => setCreditPolicy(e.target.value as 'warn' | 'block')} disabled={!canCredit}>
              <option value="warn">تحذير فقط</option>
              <option value="block">منع البيع</option>
            </select>
          </Field>
        </div>
        {!canCredit && (
          <p className="text-sm text-stone-500">حد الائتمان وسياسته يعدّلهما المالك أو المدير فقط.</p>
        )}
        {existing && (
          <label className="flex items-center gap-2 text-sm font-medium">
            <input type="checkbox" checked={isActive} onChange={(e) => setIsActive(e.target.checked)} className="h-4 w-4 accent-brand-700" />
            نشط (أزل العلامة لتعطيله من قوائم البيع والشراء)
          </label>
        )}
        {error && <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">{error}</p>}
        <div className="flex gap-2">
          <button type="submit" className="btn-primary" disabled={busy}>
            {busy ? 'جارٍ الحفظ…' : existing ? 'حفظ التعديل' : 'حفظ'}
          </button>
          <button type="button" className="btn-ghost" onClick={onClose}>
            إلغاء
          </button>
        </div>
      </form>
    </Modal>
  );
}
