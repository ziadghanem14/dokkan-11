import { DatabaseBackup, Lock, Plus, RotateCcw } from 'lucide-react';
import { useState } from 'react';
import { get, post, type BackupInfo, type Branch, type Warehouse } from '../api';
import { Field, Modal, PageHeader } from '../components/ui';
import { useLoad } from '../hooks';
import { useSession } from '../context';
import { todayIso } from '../format';

const roleLabel: Record<string, string> = {
  owner: 'مالك',
  admin: 'مدير',
  cashier: 'كاشير',
  accountant: 'محاسب',
};

export default function Settings() {
  const session = useSession();
  const [branchName, setBranchName] = useState('');
  const [warehouseName, setWarehouseName] = useState('');
  const [warehouseBranch, setWarehouseBranch] = useState(session.branchId);
  const [userEmail, setUserEmail] = useState('');
  const [userPassword, setUserPassword] = useState('');
  const [userRole, setUserRole] = useState('cashier');
  const [lockDate, setLockDate] = useState(todayIso());
  const [busy, setBusy] = useState<string | null>(null);

  const canManage = session.me.role === 'owner' || session.me.role === 'admin';
  const canLock = canManage || session.me.role === 'accountant';

  async function run(key: string, action: () => Promise<void>, success: string) {
    setBusy(key);
    try {
      await action();
      session.toast(success);
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'حصلت مشكلة', 'error');
    } finally {
      setBusy(null);
    }
  }

  return (
    <div>
      <PageHeader title="الإعدادات" subtitle={`دورك الحالي: ${roleLabel[session.me.role] ?? session.me.role}`} />

      <div className="grid items-start gap-4 lg:grid-cols-2">
        <section className="card p-5">
          <h2 className="mb-1 font-bold">الفروع والمخازن</h2>
          <p className="mb-4 text-sm text-stone-500">
            الفرع والمخزن الحاليين بيتختاروا من الشريط العلوي، وكل فاتورة بتتسجل عليهم
          </p>
          <ul className="mb-4 space-y-2 text-sm">
            {session.branches.map((branch: Branch) => (
              <li key={branch.id} className="rounded-xl bg-paper px-3.5 py-2.5">
                <span className="font-bold">{branch.name}</span>
                <span className="mt-1 block text-stone-500">
                  {session.warehouses
                    .filter((w: Warehouse) => w.branch_id === branch.id)
                    .map((w) => w.name)
                    .join('، ') || 'مفيش مخازن في الفرع ده'}
                </span>
              </li>
            ))}
          </ul>

          {canManage ? (
            <div className="space-y-4">
              <form
                className="flex gap-2"
                onSubmit={(e) => {
                  e.preventDefault();
                  void run(
                    'branch',
                    async () => {
                      await post('/branches', { name: branchName });
                      setBranchName('');
                      await session.refreshOrg();
                    },
                    'اتضاف الفرع',
                  );
                }}
              >
                <input className="input" placeholder="اسم فرع جديد" value={branchName} onChange={(e) => setBranchName(e.target.value)} required />
                <button className="btn-outline shrink-0" disabled={busy === 'branch'}>
                  <Plus className="h-4 w-4" /> فرع
                </button>
              </form>
              <form
                className="flex gap-2"
                onSubmit={(e) => {
                  e.preventDefault();
                  void run(
                    'warehouse',
                    async () => {
                      await post('/warehouses', { branch_id: warehouseBranch, name: warehouseName });
                      setWarehouseName('');
                      await session.refreshOrg();
                    },
                    'اتضاف المخزن',
                  );
                }}
              >
                <select className="input !w-40" value={warehouseBranch} onChange={(e) => setWarehouseBranch(e.target.value)} aria-label="فرع المخزن">
                  {session.branches.map((branch) => (
                    <option key={branch.id} value={branch.id}>
                      {branch.name}
                    </option>
                  ))}
                </select>
                <input className="input" placeholder="اسم مخزن جديد" value={warehouseName} onChange={(e) => setWarehouseName(e.target.value)} required />
                <button className="btn-outline shrink-0" disabled={busy === 'warehouse'}>
                  <Plus className="h-4 w-4" /> مخزن
                </button>
              </form>
            </div>
          ) : (
            <p className="text-sm text-stone-400">إضافة الفروع والمخازن للمالك والمدير بس</p>
          )}
        </section>

        <div className="space-y-4">
          {session.me.role === 'owner' && (
            <section className="card p-5">
              <h2 className="mb-4 font-bold">مستخدم جديد</h2>
              <form
                className="space-y-3"
                onSubmit={(e) => {
                  e.preventDefault();
                  void run(
                    'user',
                    async () => {
                      await post('/users', { email: userEmail, password: userPassword, role: userRole });
                      setUserEmail('');
                      setUserPassword('');
                    },
                    'اتعمل حساب المستخدم',
                  );
                }}
              >
                <div className="grid gap-3 sm:grid-cols-2">
                  <Field label="البريد الإلكتروني">
                    <input className="input" type="email" dir="ltr" value={userEmail} onChange={(e) => setUserEmail(e.target.value)} required />
                  </Field>
                  <Field label="كلمة السر">
                    <input className="input" type="password" dir="ltr" value={userPassword} onChange={(e) => setUserPassword(e.target.value)} required minLength={8} />
                  </Field>
                </div>
                <Field label="الدور">
                  <select className="input" value={userRole} onChange={(e) => setUserRole(e.target.value)}>
                    <option value="cashier">كاشير — بيع وسندات</option>
                    <option value="accountant">محاسب — تقارير وقفل فترة</option>
                    <option value="admin">مدير — إدارة كاملة ما عدا المستخدمين</option>
                  </select>
                </Field>
                <button className="btn-primary" disabled={busy === 'user'}>
                  إنشاء المستخدم
                </button>
              </form>
            </section>
          )}

          <section className="card p-5">
            <h2 className="mb-1 flex items-center gap-2 font-bold">
              <Lock className="h-5 w-5 text-brand-700" />
              قفل الفترة المحاسبية
            </h2>
            <p className="mb-4 text-sm leading-relaxed text-stone-500">
              بعد القفل مفيش فاتورة أو سند هيتسجل بتاريخ في الفترة المقفولة أو قبلها،
              عشان أرباح الشهور اللي فاتت ما تتغيرش. القفل بيتحرك لقدام بس.
            </p>
            {canLock ? (
              <form
                className="flex gap-2"
                onSubmit={(e) => {
                  e.preventDefault();
                  void run(
                    'lock',
                    async () => {
                      await post('/period-lock', { locked_through: lockDate });
                    },
                    `اتقفلت الفترة لحد ${lockDate}`,
                  );
                }}
              >
                <input type="date" className="input" value={lockDate} onChange={(e) => setLockDate(e.target.value)} aria-label="القفل حتى تاريخ" />
                <button className="btn-outline shrink-0" disabled={busy === 'lock'}>
                  قفل الفترة
                </button>
              </form>
            ) : (
              <p className="text-sm text-stone-400">قفل الفترة للمالك والمدير والمحاسب</p>
            )}
          </section>

          <BackupSection canManage={canManage} />
        </div>
      </div>
    </div>
  );
}


function BackupSection({ canManage }: { canManage: boolean }) {
  const session = useSession();
  const [busy, setBusy] = useState<string | null>(null);
  const [restoreTarget, setRestoreTarget] = useState<BackupInfo | null>(null);
  const { state, reload } = useLoad(
    async () => (canManage ? get<BackupInfo[]>('/backup') : []),
    [canManage],
  );

  async function create() {
    setBusy('create');
    try {
      const info = await post<BackupInfo>('/backup', {});
      session.toast(`اتعملت نسخة احتياطية: ${info.filename}`);
      void reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في النسخ الاحتياطي', 'error');
    } finally {
      setBusy(null);
    }
  }

  async function restore() {
    if (!restoreTarget) return;
    setBusy('restore');
    try {
      await post('/backup/restore', { filename: restoreTarget.filename });
      session.toast('اترجعت النسخة الاحتياطية، سجل دخول من جديد لو طلب');
      setRestoreTarget(null);
      void reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في الاسترجاع', 'error');
    } finally {
      setBusy(null);
    }
  }

  const sizeLabel = (bytes: number) =>
    bytes > 1024 * 1024 ? `${(bytes / 1024 / 1024).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;

  return (
    <section className="card p-5">
      <h2 className="mb-1 flex items-center gap-2 font-bold">
        <DatabaseBackup className="h-5 w-5 text-brand-700" />
        النسخ الاحتياطي
      </h2>
      <p className="mb-4 text-sm leading-relaxed text-stone-500">
        نسخة كاملة من بياناتك بتتخزن على نفس الجهاز في فولدر البرنامج. اعمل نسخة كل فترة
        وانسخها على فلاشة أو هارد تاني، لأن نسخة على نفس الهارد مش هتنفع لو الهارد وقع.
      </p>
      {!canManage ? (
        <p className="text-sm text-stone-400">النسخ الاحتياطي والاسترجاع للمالك والمدير</p>
      ) : (
        <>
          <button className="btn-primary" onClick={() => void create()} disabled={busy !== null}>
            <DatabaseBackup className="h-4 w-4" />
            {busy === 'create' ? 'جاري النسخ…' : 'اعمل نسخة احتياطية دلوقتي'}
          </button>
          {state.status === 'ready' && state.data.length > 0 && (
            <ul className="mt-4 divide-y divide-stone-100">
              {state.data.map((backup) => (
                <li key={backup.filename} className="flex items-center gap-3 py-2.5 text-sm">
                  <span className="min-w-0 flex-1">
                    <span className="block truncate font-semibold" dir="ltr">{backup.filename}</span>
                    <span className="text-[13px] text-stone-400">
                      {new Date(backup.created_at).toLocaleString('ar-EG')} · {sizeLabel(backup.size_bytes)}
                    </span>
                  </span>
                  <button
                    className="btn-ghost shrink-0 !py-1.5 text-[13px]"
                    onClick={() => setRestoreTarget(backup)}
                    disabled={busy !== null}
                  >
                    <RotateCcw className="h-4 w-4" />
                    استرجاع
                  </button>
                </li>
              ))}
            </ul>
          )}
          {state.status === 'ready' && state.data.length === 0 && (
            <p className="mt-3 text-sm text-stone-400">لسه مفيش نسخ احتياطية، اعمل أول واحدة دلوقتي.</p>
          )}
        </>
      )}
      {restoreTarget && (
        <Modal title="استرجاع نسخة احتياطية" onClose={() => setRestoreTarget(null)}>
          <p className="leading-relaxed text-stone-600">
            هترجع البيانات لحالة النسخة <b dir="ltr">{restoreTarget.filename}</b>، وكل اللي اتسجل
            بعدها هيتمسح نهائيًا. متأكد؟
          </p>
          <div className="mt-5 flex gap-2">
            <button className="btn-primary !bg-brick hover:!bg-brick" onClick={() => void restore()} disabled={busy !== null}>
              {busy === 'restore' ? 'جاري الاسترجاع…' : 'أيوه، استرجع النسخة'}
            </button>
            <button className="btn-ghost" onClick={() => setRestoreTarget(null)}>
              إلغاء
            </button>
          </div>
        </Modal>
      )}
    </section>
  );
}
