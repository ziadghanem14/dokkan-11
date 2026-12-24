import { DatabaseBackup, Lock, Plus } from 'lucide-react';
import { useState } from 'react';
import { post, type Branch, type Warehouse } from '../api';
import { Field, PageHeader } from '../components/ui';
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

          <section className="card p-5">
            <h2 className="mb-1 flex items-center gap-2 font-bold">
              <DatabaseBackup className="h-5 w-5 text-brand-700" />
              النسخ الاحتياطي
            </h2>
            <p className="text-sm leading-relaxed text-stone-500">
              النسخ الاحتياطي بيتم من سيرفر قاعدة البيانات بسكربت{' '}
              <code dir="ltr" className="rounded bg-paper px-1.5 py-0.5 font-semibold text-ink">
                scripts/backup.sh
              </code>{' '}
              (أو <code dir="ltr" className="rounded bg-paper px-1.5 py-0.5 font-semibold text-ink">backup.ps1</code> على
              ويندوز)، وبيعمل نسخة مضغوطة بتاريخ اليوم. شغّله مجدول يوميًا وخلي النسخ بره جهاز السيرفر.
              مفيش زر نسخ احتياطي هنا لأنه لازم يشتغل على السيرفر نفسه، مش من واجهة الكاشير.
            </p>
          </section>
        </div>
      </div>
    </div>
  );
}
