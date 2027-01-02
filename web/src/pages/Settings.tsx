import { locale } from '../i18n';
import { CloudUpload, DatabaseBackup, Download, Hand, KeyRound, Lock, Moon, Plus, RefreshCw, RotateCcw, SlidersHorizontal, Smartphone, Volume2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { NEEDS_SERVER_ADDRESS, activateWithCode, checkServerUrl, formatActivationCode, del, get, patch, post, rememberAccount, setServerUrl, storedServerUrl,
  storeTokens,
  type Tokens, type BackupInfo, type Branch, type Warehouse,
  storageScope,
} from '../api';
import { Modal, PageHeader } from '../components/ui';
import { useLoad } from '../hooks';
import { useSession } from '../context';
import { todayIso } from '../format';
import { BUILD } from '../build';
import { loadPrefs, savePrefs, type DevicePrefs } from '../prefs';
import LanguageToggle from '../components/LanguageToggle';
import { LicenseSection } from '../components/LicenseStatus';
import AuditLog from './AuditLog';
import { Tabs } from './Grouped';
import ImportPage from './Import';
import UsersSection from './UsersSection';

const roleLabel: Record<string, string> = {
  owner: 'مالك',
  admin: 'مدير',
  cashier: 'أمين الصندوق',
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
      session.toast(error instanceof Error ? error.message : 'حدثت مشكلة', 'error');
    } finally {
      setBusy(null);
    }
  }

  const branchesSection = (
        <section className="card p-5">
          <h2 className="mb-1 font-bold">الفروع والمخازن</h2>
          <p className="mb-4 text-sm text-stone-500">
            يُختار الفرع والمخزن الحاليان من الشريط العلوي، وتُسجَّل كل فاتورة عليهما
          </p>
          <ul className="mb-4 space-y-2 text-sm">
            {session.branches.map((branch: Branch) => (
              <li key={branch.id} className="rounded-xl bg-paper px-3.5 py-2.5">
                <span className="font-bold">{branch.name}</span>
                <span className="mt-1 block text-stone-500">
                  {session.warehouses
                    .filter((w: Warehouse) => w.branch_id === branch.id)
                    .map((w) => w.name)
                    .join('، ') || 'لا توجد مخازن في هذا الفرع'}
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
                    'أُضيف الفرع',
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
                    'أُضيف المخزن',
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
            <p className="text-sm text-stone-400">إضافة الفروع والمخازن تحتاج إلى صلاحية الإعدادات من المالك</p>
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
              بعد القفل لن تُسجَّل أي فاتورة أو سند بتاريخ في الفترة المقفلة أو قبلها،
              حتى لا تتغير أرباح الشهور الماضية. والقفل يتقدم إلى الأمام فقط.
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
                    `أُقفلت الفترة حتى ${lockDate}`,
                  );
                }}
              >
                <input type="date" className="input" value={lockDate} onChange={(e) => setLockDate(e.target.value)} aria-label="القفل حتى تاريخ" />
                <button className="btn-outline shrink-0" disabled={busy === 'lock'}>
                  قفل الفترة
                </button>
              </form>
            ) : (
              <p className="text-sm text-stone-400">قفل الفترة يحتاج إلى صلاحية قفل الفترة من المالك</p>
            )}
          </section>
  );

  const phoneSection = (
          <section className="card p-5">
            <h2 className="mb-1 flex items-center gap-2 font-bold">
              <Smartphone className="h-5 w-5 text-brand-700" />
              الدخول من الهاتف أو أي متصفح
            </h2>
            <div className="space-y-2 text-sm leading-relaxed text-stone-500">
              <p>
                وأنت على شبكة المحل نفسها، افتح من هاتفك أو أي جهاز:
                <span className="mx-1 rounded bg-paper px-2 py-0.5 font-bold text-ink" dir="ltr">
                  http://عنوان-الجهاز:18080
                </span>
                وسجّل دخولك بحسابك وصلاحياتك نفسيهما. ستجد عنوان الجهاز في إعدادات الشبكة على جهاز المحل
                (على صورة 192.168.x.x).
              </p>
              <p>
                من خارج المحل: ثبّت Tailscale على جهاز المحل وهاتفك بالحساب نفسه، وافتح
                عنوان الجهاز الذي سيمنحك إياه Tailscale (على صورة 100.x.x.x) بالمنفذ نفسه 18080.
                وبذلك يكون الدخول من الخارج خاصًا بك وحدك.
              </p>
              <p className="font-semibold text-brick">
                لا تفتح هذا المنفذ على الموجّه للإنترنت العام، واجعل كلمات مرور الحسابات قوية،
                لأن أي شخص على شبكة المحل يستطيع الوصول إلى صفحة الدخول.
              </p>
              <p>يجب أن يكون البرنامج على جهاز المحل مفتوحًا ليعمل الدخول من الهاتف.</p>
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
        يُظهر الأشياء التي نادرًا ما يحتاجها المحل: الشيكات والأقساط في صفحة الأموال،
        أسعار الجملة ونصف الجملة والمندوب في البيع، الفروع والمخازن وقفل الفترة هنا،
        وأعمار الديون وميزان المراجعة في التقارير. إيقافه يخفيها فقط، وتبقى البيانات كما هي.
      </p>
      <label className="flex cursor-pointer items-center gap-3 text-sm font-bold">
        <input
          type="checkbox"
          className="h-5 w-5 accent-brand-700"
          checked={session.advanced}
          onChange={(e) => session.setAdvanced(e.target.checked)}
        />
        {session.advanced ? 'الوضع المتقدم مفعّل' : 'الوضع المتقدم معطّل'}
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
                {NEEDS_SERVER_ADDRESS && <ServerAddressSection />}
                <LicenseSection />
                <ShopIdentitySection />
                <PinSection />
                <PasswordSection />
                <DevicePrefsSection />
                {phoneSection}
                {session.advanced && branchesSection}
                {canLock && periodLockSection}
              </div>
            ),
          },
          {
            id: 'users',
            label: 'المستخدمون والصلاحيات',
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
      session.toast(`أُنشئت نسخة احتياطية: ${info.filename}`);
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
      session.toast('استُرجعت النسخة الاحتياطية، سجّل الدخول من جديد إن طُلب');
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
        نسخة كاملة من بياناتك تُحفظ على الجهاز نفسه في مجلد البرنامج. أنشئ نسخة كل فترة
        وانسخها إلى وحدة تخزين خارجية أو قرص آخر، لأن النسخة على القرص نفسه لن تنفع إذا تعطّل القرص.
      </p>
      {!canManage ? (
        <p className="text-sm text-stone-400">النسخ الاحتياطي والاسترجاع يحتاجان إلى صلاحية النسخ الاحتياطي من المالك</p>
      ) : (
        <>
          <button className="btn-primary" onClick={() => void create()} disabled={busy !== null}>
            <DatabaseBackup className="h-4 w-4" />
            {busy === 'create' ? 'جارٍ النسخ…' : 'أنشئ نسخة احتياطية الآن'}
          </button>
          {state.status === 'ready' && state.data.length > 0 && (
            <ul className="mt-4 divide-y divide-stone-100">
              {state.data.map((backup) => (
                <li key={backup.filename} className="flex items-center gap-3 py-2.5 text-sm">
                  <span className="min-w-0 flex-1">
                    <span className="block truncate font-semibold" dir="ltr">{backup.filename}</span>
                    <span className="text-[13px] text-stone-400">
                      {new Date(backup.created_at).toLocaleString(locale())} · {sizeLabel(backup.size_bytes)}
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
            <p className="mt-3 text-sm text-stone-400">لا توجد نسخ احتياطية بعد، أنشئ أول نسخة الآن.</p>
          )}
        </>
      )}
      {restoreTarget && (
        <Modal title="استرجاع نسخة احتياطية" onClose={() => setRestoreTarget(null)}>
          <p className="leading-relaxed text-stone-600">
            ستعود البيانات إلى حالة النسخة <b dir="ltr">{restoreTarget.filename}</b>، وكل ما سُجّل
            بعدها سيُحذف نهائيًا. هل أنت هل أنت متأكد؟
          </p>
          <div className="mt-5 flex gap-2">
            <button className="btn-primary !bg-brick hover:!bg-brick" onClick={() => void restore()} disabled={busy !== null}>
              {busy === 'restore' ? 'جارٍ الاسترجاع…' : 'نعم، استرجع النسخة'}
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
      session.toast('حُفظت إعدادات المزامنة، وستتم المزامنة تلقائيًا كل فترة');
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
      session.toast(`تمت مزامنة النسخة المنشورة الآن (${result.rows} سجل)`);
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
        المزامنة مع النسخة المنشورة عبر الإنترنت
      </h2>
      <p className="mb-4 text-sm leading-relaxed text-stone-500">
        البيع والعمل كله على جهاز المحل كما هو، حتى لو انقطع الإنترنت. وكل فترة
        يرسل البرنامج نسخة محدّثة إلى الخادم عبر الإنترنت لتتابع من هاتفك،
        والنسخة المنشورة للمتابعة فقط.
      </p>
      <div className="space-y-3">
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">رابط النسخة المنشورة</span>
          <input
            className="input"
            dir="ltr"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder="https://company.example.com"
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">
            مفتاح المزامنة {state.status === 'ready' && state.data.configured ? '(محفوظ، اكتبه مرة أخرى فقط إذا أردت تغييره)' : ''}
          </span>
          <input
            className="input"
            dir="ltr"
            type="password"
            value={key}
            onChange={(e) => setKey(e.target.value)}
            placeholder="المفتاح نفسه الموجود على الخادم"
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">تتم المزامنة كل</span>
          <select
            className="input !w-auto"
            value={interval}
            onChange={(e) => setIntervalMinutes(e.target.value)}
          >
            <option value="1">دقيقة</option>
            <option value="5">5 دقائق</option>
            <option value="15">15 دقيقة</option>
            <option value="30">نصف ساعة</option>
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
            زامن الآن
          </button>
        </div>
        {status.last_success && (
          <p className="text-sm text-emerald-700">
            آخر مزامنة ناجحة: {new Date(status.last_success).toLocaleString(locale())}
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
          ? `توجد نسخة جديدة ${data.latest_version}`
          : 'أنت على أحدث نسخة',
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
        'سيُنزَّل التحديث ويُثبَّت تلقائيًا، وسيُغلق البرنامج ويُفتح بالنسخة الجديدة. لن تُمسّ بيانات المحل. هل أكمل؟',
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
        نسختك الحالية <span dir="ltr" className="font-bold">{BUILD}</span>. يقارنها الفحص
        بالنسخة المنشورة على الخادم عبر الإنترنت، ويُنزَّل التحديث ويُثبَّت تلقائيًا دون أن
        يمس بيانات المحل.
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <button className="btn-outline" onClick={check} disabled={busy !== null}>
          {busy === 'check' ? 'جارٍ الفحص…' : 'فحص التحديثات'}
        </button>
        {result?.update_available && result.installer_ready && (
          <button className="btn-primary" onClick={apply} disabled={busy !== null}>
            <Download size={17} />
            {busy === 'apply' ? 'جارٍ التنزيل والتثبيت…' : `حدّث الآن إلى نسخة ${result.latest_version}`}
          </button>
        )}
      </div>
      {result && !result.update_available && (
        <p className="mt-3 text-sm text-emerald-700">أنت على أحدث نسخة ({result.latest_version}).</p>
      )}
      {result?.update_available && (
        <p className="mt-3 text-sm leading-6 text-stone-600">
          توجد نسخة جديدة <span dir="ltr" className="font-bold">{result.latest_version}</span>
          {result.notes ? ` — ${result.notes}` : ''}
          {!result.installer_ready && ' (لم يُرفع ملف التثبيت إلى الخادم بعد)'}
        </p>
      )}
    </section>
  );
}


function normalizeDigits(value: string): string {
  return value
    .replace(/[٠-٩]/g, (d) => String('٠١٢٣٤٥٦٧٨٩'.indexOf(d)))
    .replace(/[۰-۹]/g, (d) => String('۰۱۲۳۴۵۶۷۸۹'.indexOf(d)))
    .replace(/\D/g, '');
}

/** Neutral Android app only: switch company with a one-time activation
 *  code. Sessions, carts and queued sales are stored per company server,
 *  so switching back restores them. Manual address is support-only. */
function ServerAddressSection() {
  const session = useSession();
  const [code, setCode] = useState('');
  const [url, setUrl] = useState(storedServerUrl());
  const [advanced, setAdvanced] = useState(false);
  const [busy, setBusy] = useState(false);
  const activate = async () => {
    setBusy(true);
    try {
      const { serverUrl } = await activateWithCode(code);
      if (serverUrl === url) { session.toast('هذه هي شركتك الحالية'); return; }
      window.location.reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'تعذّر التفعيل', 'error');
    } finally { setBusy(false); }
  };
  const saveManual = async () => {
    setBusy(true);
    try {
      const checked = await checkServerUrl(url);
      if (checked === storedServerUrl()) { session.toast('هذا هو عنوان الخادم الحالي'); return; }
      setServerUrl(checked);
      window.location.reload();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'تعذّر التحقق من العنوان', 'error');
    } finally { setBusy(false); }
  };
  return (
    <section className="card p-5">
      <h2 className="mb-1 text-base font-bold">تفعيل شركة أخرى</h2>
      <div className="space-y-3">
        <input className="input text-center text-lg font-extrabold tracking-widest" dir="ltr"
          autoCapitalize="characters" autoCorrect="off" autoComplete="off" value={code}
          onChange={(e) => setCode(formatActivationCode(e.target.value))}
          placeholder="XXXX-XXXX-XXXX" aria-label="كود تفعيل الشركة" />
        <button className="btn-primary min-h-[48px] !bg-[#0f766e] px-6 text-base font-extrabold hover:!bg-[#115e59] disabled:!opacity-75"
          disabled={busy || code.replace(/[^A-Za-z0-9]/g, '').length !== 12} onClick={() => void activate()}>
          {busy ? 'جارٍ التفعيل…' : 'تفعيل'}
        </button>
        <button type="button" className="block text-sm font-bold text-stone-400 underline" onClick={() => setAdvanced(!advanced)}>
          عنوان الخادم يدويًا
        </button>
        {advanced && (<>
          <input className="input" dir="ltr" inputMode="url" autoCapitalize="none" autoCorrect="off"
            value={url} onChange={(e) => setUrl(e.target.value)}
            placeholder="company.example.com" aria-label="عنوان خادم الشركة" />
          <button className="btn-primary min-h-[48px] px-6 text-base font-extrabold disabled:!opacity-75"
            disabled={busy || !url.trim()} onClick={() => void saveManual()}>
            {busy ? 'جارٍ التحقق…' : 'التحقق والحفظ'}
          </button>
        </>)}
      </div>
    </section>
  );
}

function ShopIdentitySection() {
  const session = useSession();
  const [name, setName] = useState(session.me.company_name ?? '');
  const [busy, setBusy] = useState(false);
  const canEdit = !session.me.permissions || session.me.permissions.includes('users');
  if (!canEdit) return null;
  const save = async () => {
    setBusy(true);
    try {
      await patch('/company', { name });
      session.toast('حُفظ اسم المحل');
      await session.refreshOrg();
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'تعذّر الحفظ', 'error');
    } finally {
      setBusy(false);
    }
  };
  const onLogo = (file: File | undefined) => {
    if (!file) return;
    // Downscale before storing: a phone photo is megabytes and
    // localStorage (and the webview) choke on it, which looked like
    // a lost server connection. Read via FileReader data URL: blob
    // object URLs are unreliable inside the Tauri webview.
    const reader = new FileReader();
    reader.onerror = () => session.toast('لا أستطيع قراءة هذه الصورة', 'error');
    reader.onload = () => {
      const image = new Image();
      image.onerror = () =>
        session.toast('صيغة الصورة غير مدعومة، استخدم صورة PNG أو JPG', 'error');
      image.onload = () => {
        const size = 256;
        const scale = Math.min(1, size / Math.max(image.width, image.height));
        const canvas = document.createElement('canvas');
        canvas.width = Math.max(1, Math.round(image.width * scale));
        canvas.height = Math.max(1, Math.round(image.height * scale));
        canvas.getContext('2d')?.drawImage(image, 0, 0, canvas.width, canvas.height);
        try {
          localStorage.setItem(`cashier.logo${storageScope()}`, canvas.toDataURL('image/png'));
          session.toast('حُفظ الشعار على هذا الجهاز');
          void session.refreshOrg();
        } catch {
          session.toast('الصورة كبيرة جدًا، اختر صورة أصغر', 'error');
        }
      };
      image.src = String(reader.result);
    };
    reader.readAsDataURL(file);
  };
  return (
    <section className="card p-5">
      <h2 className="mb-1 text-base font-bold">اسم المحل وشعاره</h2>
      <p className="mb-4 text-sm text-stone-500">
        يظهر الاسم في البرنامج وعلى الإيصال المطبوع. الشعار يُحفظ على هذا الجهاز.
      </p>
      <div className="space-y-3">
        <input className="input" value={name} onChange={(e) => setName(e.target.value)} aria-label="اسم المحل" />
        <div className="flex flex-wrap gap-2">
          <button className="btn-primary" disabled={busy || !name.trim()} onClick={() => void save()}>
            حفظ الاسم
          </button>
          <label className="btn-outline cursor-pointer">
            اختيار شعار
            <input type="file" accept="image/*" className="hidden" onChange={(e) => onLogo(e.target.files?.[0])} />
          </label>
        </div>
      </div>
    </section>
  );
}

function PasswordSection() {
  const session = useSession();
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [confirm, setConfirm] = useState('');
  const [busy, setBusy] = useState(false);

  async function save() {
    if (next !== confirm) {
      session.toast('كلمة المرور الجديدة وتأكيدها غير متطابقتين', 'error');
      return;
    }
    setBusy(true);
    try {
      await post('/me/password', { current_password: current, new_password: next });
      setCurrent('');
      setNext('');
      setConfirm('');
      session.toast('غُيّرت كلمة المرور، وسجّل الدخول بها في المرة القادمة');
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'حدثت مشكلة', 'error');
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card p-5">
      <h2 className="mb-1 flex items-center gap-2 font-bold">
        <Lock className="h-5 w-5 text-brand-700" />
        تغيير كلمة المرور
      </h2>
      <p className="mb-4 text-sm leading-relaxed text-stone-500">
        غيّر كلمة مرور حسابك بنفسك. بعد التغيير تنتهي جلساتك على الأجهزة الأخرى.
      </p>
      <div className="space-y-3">
        <input
          className="input"
          type="password"
          autoComplete="current-password"
          placeholder="كلمة المرور الحالية"
          value={current}
          onChange={(e) => setCurrent(e.target.value)}
        />
        <input
          className="input"
          type="password"
          autoComplete="new-password"
          placeholder="كلمة المرور الجديدة (8 أحرف على الأقل)"
          value={next}
          onChange={(e) => setNext(e.target.value)}
        />
        <input
          className="input"
          type="password"
          autoComplete="new-password"
          placeholder="تأكيد كلمة المرور الجديدة"
          value={confirm}
          onChange={(e) => setConfirm(e.target.value)}
        />
        <button
          type="button"
          className="btn-primary"
          disabled={busy || !current || next.length < 8 || !confirm}
          onClick={() => void save()}
        >
          تغيير كلمة المرور
        </button>
      </div>
    </section>
  );
}

function PinSection() {
  const session = useSession();
  const [hasPin, setHasPin] = useState(Boolean(session.me.has_pin));
  const [pin, setPin] = useState('');
  const [confirmPin, setConfirmPin] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);

  async function save() {
    if (pin !== confirmPin) {
      session.toast('الرقم السري وتأكيده غير متطابقين', 'error');
      return;
    }
    setBusy(true);
    try {
      await post('/me/pin', { pin, password });
      // Prove it right away: sign in with the new PIN once, so a PIN
      // that was saved differently than typed can never surprise the
      // cashier at the lock screen.
      if (session.me.email) {
        const tokens = await post<Tokens>('/auth/pin-login', {
          email: session.me.email,
          pin,
        });
        storeTokens(tokens);
      }
      setHasPin(true);
      setPin('');
      setConfirmPin('');
      setPassword('');
      rememberAccount({ ...session.me, has_pin: true });
      session.toast('تم تفعيل الدخول بالرقم السري على جهاز المحل');
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'حدثت مشكلة', 'error');
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    if (!window.confirm('إلغاء الرقم السري؟ سيعود الدخول بالبريد وكلمة المرور فقط.')) return;
    setBusy(true);
    try {
      await del('/me/pin');
      setHasPin(false);
      rememberAccount({ ...session.me, has_pin: false });
      session.toast('أُلغي الرقم السري');
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'حدثت مشكلة', 'error');
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card p-5">
      <h2 className="mb-1 flex items-center gap-2 font-bold">
        <KeyRound size={19} className="text-brand-700" />
        الدخول السريع بالرقم السري
      </h2>
      <p className="mb-4 text-sm leading-6 text-stone-500">
        {hasPin
          ? 'الرقم السري مفعّل لحسابك: اختر اسمك في شاشة الدخول على جهاز المحل وأدخل الرقم فقط، دون بريد أو كلمة مرور. خمس محاولات خاطئة تقفله 15 دقيقة، وكلمة المرور تعمل دائمًا.'
          : 'فعّل رقمًا سريًا من 4 إلى 6 أرقام لحسابك، فتختار اسمك في شاشة الدخول على جهاز المحل وتدخل الرقم فقط، دون كتابة البريد وكلمة المرور كل مرة. لا يعمل الرقم السري على النسخة المنشورة عبر الإنترنت.'}
      </p>
      <div className="flex flex-wrap items-end gap-2">
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">
            {hasPin ? 'رقم سري جديد' : 'الرقم السري'}
          </span>
          <input
            className="input !w-36 text-center tracking-[0.4em]"
            dir="ltr"
            inputMode="numeric"
            type="password"
            maxLength={6}
            value={pin}
            onChange={(e) => setPin(normalizeDigits(e.target.value))}
            placeholder="••••"
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">تأكيد الرقم</span>
          <input
            className="input !w-36 text-center tracking-[0.4em]"
            dir="ltr"
            inputMode="numeric"
            type="password"
            maxLength={6}
            value={confirmPin}
            onChange={(e) => setConfirmPin(normalizeDigits(e.target.value))}
            placeholder="••••"
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-[13px] font-bold text-stone-500">كلمة المرور الحالية</span>
          <input
            className="input !w-44"
            dir="ltr"
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            placeholder="••••••••"
          />
        </label>
        <button className="btn-primary" onClick={save} disabled={busy || pin.length < 4 || !password}>
          {hasPin ? 'تغيير الرقم السري' : 'تفعيل الرقم السري'}
        </button>
        {hasPin && (
          <button className="btn-ghost text-brick" onClick={remove} disabled={busy}>
            إلغاء الرقم السري
          </button>
        )}
      </div>
    </section>
  );
}


function DevicePrefsSection() {
  const [prefs, setPrefs] = useState<DevicePrefs>(() => loadPrefs());

  function update(patch: Partial<DevicePrefs>) {
    setPrefs(savePrefs(patch));
  }

  const toggles: Array<{
    key: 'dark' | 'touch' | 'sound';
    label: string;
    hint: string;
    icon: typeof Moon;
  }> = [
    { key: 'dark', label: 'الوضع الليلي', hint: 'ألوان داكنة مريحة للعين في الإضاءة الضعيفة', icon: Moon },
    { key: 'touch', label: 'وضع اللمس', hint: 'أزرار وبطاقات أصناف أكبر للشاشات اللمسية', icon: Hand },
    { key: 'sound', label: 'صوت تأكيد عند إتمام البيع', hint: 'نغمة قصيرة عند تسجيل كل عملية بيع', icon: Volume2 },
  ];

  return (
    <section className="card p-5">
      <h2 className="mb-1 flex items-center gap-2 font-bold">
        <SlidersHorizontal size={19} className="text-brand-700" />
        تفضيلات هذا الجهاز
      </h2>
      <p className="mb-4 text-sm leading-6 text-stone-500">
        هذه التفضيلات خاصة بهذا الجهاز فقط، ولا تنتقل إلى الأجهزة الأخرى ولا تؤثر في بيانات المحل.
      </p>
      <div className="mb-4 flex items-center gap-3">
        <span className="text-sm font-bold">اللغة</span>
        <LanguageToggle />
      </div>
      <div className="space-y-3">
        {toggles.map((toggle) => (
          <label key={toggle.key} className="flex cursor-pointer items-center gap-3">
            <input
              type="checkbox"
              className="h-5 w-5 shrink-0 accent-brand-700"
              checked={prefs[toggle.key]}
              onChange={(e) => update({ [toggle.key]: e.target.checked })}
            />
            <toggle.icon size={18} className="shrink-0 text-brand-700" />
            <span>
              <span className="block text-sm font-bold">{toggle.label}</span>
              <span className="block text-[13px] text-stone-500">{toggle.hint}</span>
            </span>
          </label>
        ))}
        <label className="flex flex-wrap items-center gap-3 pt-1">
          <Lock size={18} className="shrink-0 text-brand-700" />
          <span className="text-sm font-bold">القفل التلقائي عند عدم الاستخدام</span>
          <select
            className="input !w-auto"
            value={prefs.autoLockMinutes}
            onChange={(e) => update({ autoLockMinutes: Number(e.target.value) })}
            aria-label="القفل التلقائي عند عدم الاستخدام"
          >
            <option value={0}>دون قفل</option>
            <option value={5}>بعد 5 دقائق</option>
            <option value={10}>بعد 10 دقائق</option>
            <option value={15}>بعد 15 دقيقة</option>
            <option value={30}>بعد 30 دقيقة</option>
          </select>
          <span className="w-full text-[13px] text-stone-500">
            عند القفل تبقى الفواتير المفتوحة كما هي، ويُفتح بالرقم السري أو كلمة المرور.
          </span>
        </label>
      </div>
    </section>
  );
}
