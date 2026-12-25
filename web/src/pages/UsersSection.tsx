import { KeyRound, Plus, ShieldCheck } from 'lucide-react';
import { useState } from 'react';
import { get, patch, post } from '../api';
import { Empty, ErrorBox, Field, Loading, Modal } from '../components/ui';
import { useSession } from '../context';
import { useLoad } from '../hooks';

export const PERMISSION_LABELS: Array<[string, string]> = [
  ['sell', 'نقطة البيع'],
  ['purchase', 'المشتريات'],
  ['returns', 'المرتجعات'],
  ['items', 'إدارة الأصناف والأسعار'],
  ['parties', 'العملاء والموردون وكشوفهم'],
  ['payments', 'سندات قبض وصرف'],
  ['expenses', 'المصروفات'],
  ['cheques', 'الشيكات'],
  ['installments', 'الأقساط'],
  ['shift', 'الوردية وإقفال الدرج'],
  ['stock', 'المخزون والأصناف الناقصة'],
  ['reports', 'التقارير والأرباح'],
  ['import', 'الاستيراد والترحيل'],
  ['settings', 'الفروع والمخازن'],
  ['backup', 'النسخ الاحتياطي والاسترجاع'],
  ['period_lock', 'قفل الفترة المحاسبية'],
  ['sales_history', 'سجل المبيعات والفواتير'],
  ['void_invoice', 'إلغاء الفواتير'],
  ['stock_adjust', 'جرد وتسوية وتحويل مخزون'],
  ['drawer', 'سحب وإيداع خزنة'],
  ['below_cost', 'البيع دون التكلفة'],
  ['price_override', 'تغيير سعر البيع والخصم'],
  ['party_credit', 'تعديل حدود ائتمان العملاء'],
];

// Fallback only for old servers; /me role_defaults is the source of
// truth so frontend/backend defaults can never drift apart.
const FALLBACK_ROLE_DEFAULTS: Record<string, string[]> = {
  admin: PERMISSION_LABELS.map(([key]) => key),
  cashier: ['sell', 'returns', 'parties', 'payments', 'expenses', 'installments', 'shift', 'stock', 'sales_history'],
  accountant: ['parties', 'payments', 'expenses', 'cheques', 'installments', 'stock', 'reports', 'period_lock', 'sales_history'],
};

function useRoleDefaults(): Record<string, string[]> {
  const session = useSession();
  return session.me.role_defaults ?? FALLBACK_ROLE_DEFAULTS;
}

const ROLE_LABEL: Record<string, string> = {
  owner: 'مالك',
  admin: 'مدير',
  cashier: 'أمين الصندوق',
  accountant: 'محاسب',
};

interface ManagedUser {
  id: string;
  name: string;
  email: string;
  role: string;
  is_active: boolean;
  permissions: Record<string, boolean>;
  effective_permissions: string[];
}

export default function UsersSection() {
  const session = useSession();
  const [showCreate, setShowCreate] = useState(false);
  const [editing, setEditing] = useState<ManagedUser | null>(null);
  const [resetting, setResetting] = useState<ManagedUser | null>(null);
  const { state, reload } = useLoad(() => get<ManagedUser[]>('/users'), []);

  async function toggleActive(user: ManagedUser) {
    try {
      await patch(`/users/${user.id}`, { is_active: !user.is_active });
      session.toast(user.is_active ? `عُطّل حساب ${user.name || user.email}` : `فُعّل حساب ${user.name || user.email}`);
      void reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'حدثت مشكلة', 'error');
    }
  }

  return (
    <section className="card p-5">
      <div className="mb-1 flex items-center justify-between gap-3">
        <h2 className="flex items-center gap-2 font-bold">
          <ShieldCheck className="h-5 w-5 text-brand-700" />
          المستخدمين والصلاحيات
        </h2>
        <button className="btn-primary !py-2" onClick={() => setShowCreate(true)}>
          <Plus className="h-4 w-4" />
          مستخدم جديد
        </button>
      </div>
      <p className="mb-4 text-sm leading-relaxed text-stone-500">
        أنت المالك وتتحكم فيما يستطيع كل مستخدم فعله بالضبط. أي تغيير في الصلاحيات يعمل
        فورًا، حتى لو كان المستخدم مسجلًا دخوله الآن.
      </p>

      {state.status === 'loading' && <Loading />}
      {state.status === 'error' && <ErrorBox message={state.message} onRetry={reload} />}
      {state.status === 'ready' &&
        (state.data.length === 0 ? (
          <Empty title="لا يوجد مستخدمون" />
        ) : (
          <ul className="divide-y divide-stone-100">
            {state.data.map((user) => (
              <li key={user.id} className="py-3">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="min-w-0 flex-1">
                    <span className="block font-bold">
                      {user.name || user.email}
                      <span className="ms-2 rounded-full bg-brand-50 px-2 py-0.5 text-[12px] font-bold text-brand-700">
                        {ROLE_LABEL[user.role] ?? user.role}
                      </span>
                      {!user.is_active && (
                        <span className="ms-1.5 rounded-full bg-red-50 px-2 py-0.5 text-[12px] font-bold text-brick">
                          معطّل
                        </span>
                      )}
                    </span>
                    <span className="block text-[13px] text-stone-400" dir="ltr">
                      {user.email}
                    </span>
                    <span className="mt-0.5 block text-[13px] text-stone-500">
                      {user.role === 'owner'
                        ? 'صلاحيات كاملة دائمًا'
                        : `${user.effective_permissions.length} صلاحية مفعّلة`}
                    </span>
                  </span>
                  {user.role !== 'owner' && (
                    <>
                      <button className="btn-outline !py-1.5 text-[13px]" onClick={() => setEditing(user)}>
                        الصلاحيات والدور
                      </button>
                      <button
                        className="btn-ghost !py-1.5 text-[13px]"
                        onClick={() => setResetting(user)}
                        title="تغيير كلمة المرور"
                      >
                        <KeyRound className="h-4 w-4" />
                      </button>
                      <button
                        className={`btn-ghost !py-1.5 text-[13px] ${user.is_active ? '!text-brick' : '!text-brand-700'}`}
                        onClick={() => void toggleActive(user)}
                      >
                        {user.is_active ? 'تعطيل' : 'تفعيل'}
                      </button>
                    </>
                  )}
                </div>
              </li>
            ))}
          </ul>
        ))}

      {showCreate && (
        <CreateUser
          onClose={() => setShowCreate(false)}
          onCreated={() => {
            setShowCreate(false);
            session.toast('أُنشئ حساب المستخدم');
            void reload();
          }}
        />
      )}
      {editing && (
        <EditUser
          user={editing}
          onSaved={() => {
            setEditing(null);
            session.toast('حُفظت الصلاحيات وتعمل فورًا');
            void reload();
          }}
        />
      )}
      {resetting && (
        <ResetPassword
          user={resetting}
          onClose={() => setResetting(null)}
          onSaved={() => {
            setResetting(null);
            session.toast('غُيّرت كلمة المرور وأُغلقت جلساته القديمة');
          }}
        />
      )}
    </section>
  );
}

function PermissionCheckboxes({
  role,
  selected,
  onChange,
}: {
  role: string;
  selected: Set<string>;
  onChange: (next: Set<string>) => void;
}) {
  const roleDefaults = useRoleDefaults();
  return (
    <div className="grid gap-1.5 sm:grid-cols-2">
      {PERMISSION_LABELS.map(([key, label]) => {
        const isDefault = (roleDefaults[role] ?? []).includes(key);
        return (
          <label
            key={key}
            className={`flex cursor-pointer items-center gap-2 rounded-xl border px-3 py-2 text-sm font-medium transition-colors ${
              selected.has(key) ? 'border-brand-700 bg-brand-50' : 'border-stone-200 bg-white'
            }`}
          >
            <input
              type="checkbox"
              className="h-4 w-4 accent-brand-700"
              checked={selected.has(key)}
              onChange={(e) => {
                const next = new Set(selected);
                if (e.target.checked) next.add(key);
                else next.delete(key);
                onChange(next);
              }}
            />
            <span className="flex-1">{label}</span>
            {isDefault && <span className="text-[11px] text-stone-400">افتراضي للدور</span>}
          </label>
        );
      })}
    </div>
  );
}

function overridesFromSelection(_role: string, selected: Set<string>): Record<string, boolean> {
  // Send every key explicitly. A diff against role defaults breaks the
  // moment frontend and backend defaults drift: checking a box the UI
  // thinks is default sends nothing and the save silently does nothing.
  const overrides: Record<string, boolean> = {};
  for (const [key] of PERMISSION_LABELS) overrides[key] = selected.has(key);
  return overrides;
}

function CreateUser({ onClose, onCreated }: { onClose: () => void; onCreated: () => void }) {
  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [role, setRole] = useState('cashier');
  const roleDefaults = useRoleDefaults();
  const [selected, setSelected] = useState<Set<string>>(new Set(roleDefaults.cashier));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  function changeRole(next: string) {
    setRole(next);
    setSelected(new Set(roleDefaults[next] ?? []));
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await post('/users', {
        name,
        email,
        password,
        role,
        permissions: overridesFromSelection(role, selected),
      });
      onCreated();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'مشكلة في إنشاء المستخدم');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title="مستخدم جديد" onClose={onClose}>
      <form onSubmit={submit} className="space-y-4">
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label="الاسم">
            <input className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder="مثال: أحمد أمين الصندوق" required />
          </Field>
          <Field label="الدور">
            <select className="input" value={role} onChange={(e) => changeRole(e.target.value)}>
              <option value="cashier">أمين الصندوق</option>
              <option value="accountant">محاسب</option>
              <option value="admin">مدير</option>
            </select>
          </Field>
          <Field label="البريد الإلكتروني (للدخول)">
            <input className="input" type="email" dir="ltr" value={email} onChange={(e) => setEmail(e.target.value)} required />
          </Field>
          <Field label="كلمة المرور">
            <input className="input" type="password" dir="ltr" value={password} onChange={(e) => setPassword(e.target.value)} required minLength={8} />
          </Field>
        </div>
        <div>
          <span className="mb-1.5 block text-sm font-semibold text-stone-600">
            الصلاحيات — حدّد ما يستطيع فعله فقط
          </span>
          <PermissionCheckboxes role={role} selected={selected} onChange={setSelected} />
        </div>
        {error && <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">{error}</p>}
        <div className="flex gap-2">
          <button type="submit" className="btn-primary" disabled={busy}>
            {busy ? 'جارٍ الإنشاء…' : 'إنشاء المستخدم'}
          </button>
          <button type="button" className="btn-ghost" onClick={onClose}>إلغاء</button>
        </div>
      </form>
    </Modal>
  );
}

function EditUser({
  user,
  onSaved,
}: {
  user: ManagedUser;
  onSaved: () => void;
}) {
  const roleDefaults = useRoleDefaults();
  const [name, setName] = useState(user.name);
  const [role, setRole] = useState(user.role);
  const [selected, setSelected] = useState<Set<string>>(new Set(user.effective_permissions));
  const [error, setError] = useState<string | null>(null);
  const [saveState, setSaveState] = useState<'idle' | 'saving' | 'saved'>('idle');

  // Every toggle saves immediately and the checkboxes are then set from
  // the server response, so what is on screen is what is stored. There
  // is no save button to miss below the fold.
  async function persist(nextRole: string, nextSelected: Set<string>, nextName: string) {
    setSaveState('saving');
    setError(null);
    try {
      const updated = await patch<ManagedUser>(`/users/${user.id}`, {
        name: nextName,
        role: nextRole,
        permissions: overridesFromSelection(nextRole, nextSelected),
      });
      setRole(updated.role);
      setSelected(new Set(updated.effective_permissions));
      setSaveState('saved');
    } catch (err) {
      setError(err instanceof Error ? err.message : 'مشكلة في الحفظ');
      setSaveState('idle');
    }
  }

  function changeRole(next: string) {
    const defaults = new Set(roleDefaults[next] ?? []);
    setRole(next);
    setSelected(defaults);
    void persist(next, defaults, name);
  }

  function changeSelected(next: Set<string>) {
    setSelected(next);
    void persist(role, next, name);
  }

  return (
    <Modal title={`صلاحيات ${user.name || user.email}`} onClose={onSaved} wide>
      <div className="space-y-4">
        <div className="grid gap-3 sm:grid-cols-2">
          <Field label="الاسم">
            <input
              className="input"
              value={name}
              onChange={(e) => setName(e.target.value)}
              onBlur={() => {
                if (name !== user.name) void persist(role, selected, name);
              }}
            />
          </Field>
          <Field label="الدور (يغيّر الصلاحيات الافتراضية)">
            <select className="input" value={role} onChange={(e) => changeRole(e.target.value)}>
              <option value="cashier">أمين الصندوق</option>
              <option value="accountant">محاسب</option>
              <option value="admin">مدير</option>
            </select>
          </Field>
        </div>
        <p className="text-sm text-stone-500">
          كل علامة تُحفظ في لحظتها، ولا يوجد زر حفظ تضغطه.
        </p>
        <PermissionCheckboxes role={role} selected={selected} onChange={changeSelected} />
        {error && (
          <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">
            {error}
          </p>
        )}
        <div className="sticky bottom-0 flex items-center gap-3 bg-white py-2">
          <button type="button" className="btn-primary" onClick={onSaved}>
            إغلاق
          </button>
          <span className="text-sm font-semibold text-brand-700" aria-live="polite">
            {saveState === 'saving' ? 'جارٍ الحفظ…' : saveState === 'saved' ? 'حُفظت ✓' : ''}
          </span>
        </div>
      </div>
    </Modal>
  );
}

function ResetPassword({
  user,
  onClose,
  onSaved,
}: {
  user: ManagedUser;
  onClose: () => void;
  onSaved: () => void;
}) {
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await post(`/users/${user.id}/reset-password`, { password });
      onSaved();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'مشكلة في تغيير كلمة المرور');
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal title={`كلمة مرور جديدة لـ ${user.name || user.email}`} onClose={onClose}>
      <form onSubmit={submit} className="space-y-4">
        <Field label="كلمة المرور الجديدة (8 أحرف على الأقل)">
          <input className="input" type="password" dir="ltr" value={password} onChange={(e) => setPassword(e.target.value)} required minLength={8} />
        </Field>
        <p className="text-[13px] text-stone-500">ستُغلق جلساته المفتوحة وسيحتاج إلى الدخول بالكلمة الجديدة.</p>
        {error && <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">{error}</p>}
        <div className="flex gap-2">
          <button type="submit" className="btn-primary" disabled={busy}>
            {busy ? 'جارٍ الحفظ…' : 'تغيير كلمة المرور'}
          </button>
          <button type="button" className="btn-ghost" onClick={onClose}>إلغاء</button>
        </div>
      </form>
    </Modal>
  );
}
