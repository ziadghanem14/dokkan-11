import { CloudUpload, DatabaseBackup, Download, Lock, Plus, RefreshCw, RotateCcw, SlidersHorizontal, Smartphone } from 'lucide-react';
import { useEffect, useState } from 'react';
import { get, post, type BackupInfo, type Branch, type Warehouse } from '../api';
import { Modal, PageHeader } from '../components/ui';
import { useLoad } from '../hooks';
import { useSession } from '../context';
import { todayIso } from '../format';
import { BUILD } from '../build';
import AuditLog from './AuditLog';
import { Tabs } from './Grouped';
import ImportPage from './Import';
import UsersSection from './UsersSection';

const roleLabel: Record<string, string> = {
  owner: 'مالك',
  admin: 'مدير',
  cashier: 'كاشير',
  accountant: 'محاسب',
};

export default function Settings({ initialTab }: { initialTab?: string }) {
  const session = useSession();
  const [branchName, setBranchName] = useState('');
  const [warehouseName, setWarehouseName] = useState('');
  const [warehouseBranch, setWarehouseBranch] = useState(session.branchId);
  const [lockDate, setLockDate] = useState(todayIso());
  const [busy, setBusy] = useState<string | null>(null);

  const permissions = session.me.permissions ?? [];
  const canManage = permissions.includes('settings');
  const canLock = permissions.includes('period_lock');
  const canUsers = permissions.includes('users');
  const canBackup = permissions.includes('backup');
  const canImport = permissions.includes('import');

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

  const branchesSection = (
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
            <p className="text-sm text-stone-400">إضافة الفروع والمخازن محتاجة صلاحية الإعدادات من المالك</p>
          )}
        </section>
  );

  const periodLockSection = (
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
              <p className="text-sm text-stone-400">قفل الفترة محتاج صلاحية قفل الفترة من المالك</p>
            )}
          </section>
  );

  const phoneSection = (
          <section className="card p-5">
            <h2 className="mb-1 flex items-center gap-2 font-bold">
              <Smartphone className="h-5 w-5 text-brand-700" />
              الدخول من الموبايل أو أي متصفح
            </h2>
            <div className="space-y-2 text-sm leading-relaxed text-stone-500">
              <p>
                وانت على نفس شبكة المحل، افتح من موبايلك أو أي جهاز:
                <span className="mx-1 rounded bg-paper px-2 py-0.5 font-bold text-ink" dir="ltr">
                  http://عنوان-الجهاز:18080
                </span>
                وسجل بنفس حسابك وصلاحياتك. عنوان الجهاز هتلاقيه في إعدادات الشبكة على جهاز المحل
                (شكله 192.168.x.x).
              </p>
              <p>
                من بره المحل: ثبت Tailscale على جهاز المحل وموبايلك بنفس الحساب، وافتح
                عنوان الجهاز اللي Tailscale هيدهولك (شكله 100.x.x.x) بنفس البورت 18080.
                كده الدخول من بره بيبقى خاص بيك بس.
              </p>
              <p className="font-semibold text-brick">
                ما تفتحش البورت ده على الراوتر للإنترنت العام، وخلي كلمات سر الحسابات قوية،
                لأن أي حد على شبكة المحل يقدر يوصل لصفحة الدخول.
              </p>
              <p>البرنامج على جهاز المحل لازم يكون مفتوح عشان الدخول من الموبايل يشتغل.</p>
            </div>
          </section>
  );

  const advancedToggle = (
    <section className="card p-5">
      <h2 className="mb-1 flex items-center gap-2 font-bold">
        <SlidersHorizontal className="h-5 w-5 text-brand-700" />
        الوضع المتقدم
      </h2>
      <p className="mb-4 text-sm leading-relaxed text-stone-500">
        بيظهر الحاجات اللي المحل نادرًا ما بيحتاجها: الشيكات والأقساط في صفحة الفلوس،
        أسعار الجملة ونص الجملة والمندوب في البيع، الفروع والمخازن وقفل الفترة هنا،
        وأعمار الديون وميزان المراجعة في التقارير. إقفاله بيخفيها بس، البيانات زي ما هي.
      </p>
      <label className="flex cursor-pointer items-center gap-3 text-sm font-bold">
        <input
          type="checkbox"
          className="h-5 w-5 accent-brand-700"
          checked={session.advanced}
          onChange={(e) => session.setAdvanced(e.target.checked)}
        />
        {session.advanced ? 'الوضع المتقدم شغال' : 'الوضع المتقدم مقفول'}
      </label>
    </section>
  );

  return (
    <div>
      <PageHeader title="الإعدادات" subtitle={`دورك الحالي: ${roleLabel[session.me.role] ?? session.me.role}`} />
      <Tabs
        initialTab={initialTab}
        tabs={[
          {
            id: 'general',
            label: 'عام',
            visible: true,
            content: (
              <div className="grid items-start gap-4 lg:grid-cols-2">
                {phoneSection}
                {session.advanced && branchesSection}
                {session.advanced && periodLockSection}
              </div>
            ),
          },
          {
            id: 'users',
            label: 'المستخدمين والصلاحيات',
            visible: canUsers,
            content: canUsers ? <UsersSection /> : null,
          },
          {
            id: 'import',
            label: 'الاستيراد والترحيل',
            visible: canImport,
            content: canImport ? <ImportPage /> : null,
          },
          {
            id: 'audit',
            label: 'سجل النشاط',
            visible: canUsers,
            content: canUsers ? <AuditLog /> : null,
          },
          {
            id: 'backup-sync',
            label: 'النسخ والمزامنة والتحديثات',
            visible: true,
            content: (
              <div className="grid items-start gap-4 lg:grid-cols-2">
                <BackupSection canManage={canBackup} />
                {canUsers && <CloudSyncSection />}
                {advancedToggle}
                {canUsers && <UpdateSection />}
              </div>
            ),
          },
        ]}
      />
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
        <p className="text-sm text-stone-400">النسخ الاحتياطي والاسترجاع محتاج صلاحية النسخ الاحتياطي من المالك</p>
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

interface CloudSyncStatus {
  configured: boolean;
  url: string | null;
  interval_minutes: number | null;
  status: {
    last_attempt?: string;
    last_success?: string;
    rows?: number;
    error?: string | null;
  };
}

function CloudSyncSection() {
  const session = useSession();
  const [url, setUrl] = useState('');
  const [key, setKey] = useState('');
  const [interval, setIntervalMinutes] = useState('5');
  const [busy, setBusy] = useState<string | null>(null);
  const { state, reload } = useLoad(() => get<CloudSyncStatus>('/sync/cloud-status'), []);
  useEffect(() => {
    if (state.status === 'ready' && state.data.url) {
      setUrl(state.data.url);
      setIntervalMinutes(String(state.data.interval_minutes ?? 5));
    }
  }, [state]);

  async function save() {
    setBusy('save');
    try {
      await post('/sync/cloud-config', {
        url,
        key,
        interval_minutes: Number(interval) || 5,
      });
      session.toast('اتحفظت إعدادات المزامنة، هتتزامن لوحدها كل فترة');
      setKey('');
      reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في الحفظ', 'error');
    } finally {
      setBusy(null);
    }
  }

  async function syncNow() {
    setBusy('sync');
    try {
      const result = await post<{ rows: number }>('/sync/cloud-now', {});
      session.toast(`اتزامن الأونلاين دلوقتي (${result.rows} سجل)`);
      reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'المزامنة فشلت', 'error');
      reload();
    } finally {
      setBusy(null);
    }
  }

  const status = state.status === 'ready' ? state.data.status : {};
  return (
    <section className="card p-5">
      <h2 className="mb-1 flex items-center gap-2 font-bold">
        <CloudUpload className="h-5 w-5 text-brand-700" />
        المزامنة مع الأونلاين
      </h2>
      <p className="mb-4 text-sm leading-relaxed text-stone-500">
        البيع والشغل كله على جهاز المحل زي ما هو، حتى لو النت قطع. كل فترة
        البرنامج بيبعت نسخة محدثة للسيرفر الأونلاين عشان تتابع من موبايلك،
        والنسخة الأونلاين للمتابعة بس.
      </p>
      <div className="space-y-3">
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">رابط الأونلاين</span>
          <input
            className="input"
            dir="ltr"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder="https://mvp-dokkan.westeurope.cloudapp.azure.com"
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">
            مفتاح المزامنة {state.status === 'ready' && state.data.configured ? '(محفوظ، اكتبه تاني بس لو هتغيره)' : ''}
          </span>
          <input
            className="input"
            dir="ltr"
            type="password"
            value={key}
            onChange={(e) => setKey(e.target.value)}
            placeholder="نفس المفتاح اللي على السيرفر"
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">تتزامن كل</span>
          <select
            className="input !w-auto"
            value={interval}
            onChange={(e) => setIntervalMinutes(e.target.value)}
          >
            <option value="1">دقيقة</option>
            <option value="5">5 دقايق</option>
            <option value="15">15 دقيقة</option>
            <option value="30">نص ساعة</option>
            <option value="60">ساعة</option>
          </select>
        </label>
        <div className="flex flex-wrap gap-2">
          <button className="btn-primary" onClick={save} disabled={busy !== null || !url || !key}>
            حفظ الإعدادات
          </button>
          <button
            className="btn-outline"
            onClick={syncNow}
            disabled={busy !== null || !(state.status === 'ready' && state.data.configured)}
          >
            زامِن دلوقتي
          </button>
        </div>
        {status.last_success && (
          <p className="text-sm text-emerald-700">
            آخر مزامنة ناجحة: {new Date(status.last_success).toLocaleString('ar-EG')}
            {status.rows ? ` (${status.rows} سجل)` : ''}
          </p>
        )}
        {status.error && <p className="text-sm font-semibold text-brick">آخر محاولة فشلت: {status.error}</p>}
      </div>
    </section>
  );
}


interface UpdateCheck {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  notes: string | null;
  published_at: string | null;
  installer_ready: boolean;
}

function UpdateSection() {
  const session = useSession();
  const [busy, setBusy] = useState<string | null>(null);
  const [result, setResult] = useState<UpdateCheck | null>(null);

  async function check() {
    setBusy('check');
    try {
      const data = await post<UpdateCheck>('/updates/check', { current_version: BUILD });
      setResult(data);
      session.toast(
        data.update_available
          ? `في نسخة جديدة ${data.latest_version}`
          : 'انت على أحدث نسخة',
      );
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'فحص التحديثات فشل', 'error');
    } finally {
      setBusy(null);
    }
  }

  async function apply() {
    if (
      !window.confirm(
        'التحديث هيتنزل ويتنصب لوحده، والبرنامج هيقفل ويفتح بالنسخة الجديدة. بيانات المحل مش هتتمس. أكمل؟',
      )
    ) {
      return;
    }
    setBusy('apply');
    try {
      const data = await post<{ message: string }>('/updates/apply', {
        current_version: BUILD,
      });
      session.toast(data.message);
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'التحديث فشل', 'error');
    } finally {
      setBusy(null);
    }
  }

  return (
    <section className="card p-5">
      <h2 className="mb-1 flex items-center gap-2 font-bold">
        <RefreshCw size={19} className="text-brand-700" />
        تحديثات البرنامج
      </h2>
      <p className="mb-4 text-sm leading-6 text-stone-500">
        نسختك الحالية <span dir="ltr" className="font-bold">{BUILD}</span>. الفحص بيقارنها
        بالنسخة المنشورة على السيرفر الأونلاين، والتحديث بيتنزل ويتنصب لوحده من غير ما
        يمس بيانات المحل.
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <button className="btn-outline" onClick={check} disabled={busy !== null}>
          {busy === 'check' ? 'بيفحص…' : 'فحص التحديثات'}
        </button>
        {result?.update_available && result.installer_ready && (
          <button className="btn-primary" onClick={apply} disabled={busy !== null}>
            <Download size={17} />
            {busy === 'apply' ? 'بينزّل ويثبّت…' : `حدّث دلوقتي لنسخة ${result.latest_version}`}
          </button>
        )}
      </div>
      {result && !result.update_available && (
        <p className="mt-3 text-sm text-emerald-700">انت على أحدث نسخة ({result.latest_version}).</p>
      )}
      {result?.update_available && (
        <p className="mt-3 text-sm leading-6 text-stone-600">
          في نسخة جديدة <span dir="ltr" className="font-bold">{result.latest_version}</span>
          {result.notes ? ` — ${result.notes}` : ''}
          {!result.installer_ready && ' (ملف التثبيت لسه ما اترفعش على السيرفر)'}
        </p>
      )}
    </section>
  );
}
