import {
  BarChart3,
  CheckCircle2,
  Delete,
  LayoutDashboard,
  LogOut,
  Package,
  CloudOff,
  ReceiptText,
  RefreshCw,
  Search,
  Settings as SettingsIcon,
  ShoppingCart,
  TriangleAlert,
  Truck,
  Wallet,
  X,
  XCircle,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  apiUrl,
  storageScope,
  clearCache,
  clearTokens,
  get,
  post,
  rememberAccount,
  storedTokens,
  storeTokens,
  type Branch,
  type Item,
  type Me,
  type Party,
  type Tokens,
  type Warehouse,
} from './api';
import { applyPrefs, loadPrefs } from './prefs';
import { applyLang } from './i18n';
import { normalizeSearch } from './format';
import { LicenseBanner } from './components/LicenseStatus';
import { ErrorBox, Loading } from './components/ui';
import { SessionContext, type Page, type Session } from './context';
import Auth from './pages/Auth';
import Dashboard from './pages/Dashboard';
import InvoiceBuilder from './pages/InvoiceBuilder';
import logo from './assets/logo.png';
import { BUILD } from './build';
import Reports from './pages/Reports';
import Settings from './pages/Settings';
import { GoodsPage, MoneyPage, MultiInvoice, PosPage } from './pages/Grouped';
import { pendingOperations, syncOutbox } from './offline';

const NAV: Array<{
  page: Page;
  label: string;
  icon: typeof LayoutDashboard;
  /** Visible when the user has ANY of these permissions. */
  permissions?: string[];
}> = [
  { page: 'dashboard', label: 'المتابعة', icon: LayoutDashboard },
  { page: 'pos', label: 'البيع', icon: ShoppingCart, permissions: ['sell', 'sales_history'] },
  { page: 'goods', label: 'البضاعة', icon: Package, permissions: ['items', 'stock'] },
  { page: 'purchase', label: 'المشتريات', icon: Truck, permissions: ['purchase'] },
  {
    page: 'money',
    label: 'الأموال',
    icon: Wallet,
    permissions: ['shift', 'expenses', 'payments', 'parties', 'cheques', 'installments'],
  },
  { page: 'reports', label: 'التقارير', icon: BarChart3, permissions: ['reports'] },
  // Settings is visible to everyone: the general tab holds each
  // user's own PIN and device preferences. Sensitive tabs inside
  // stay permission-gated. (Cashiers could not set a PIN before
  // because the whole page was hidden from them.)
  { page: 'settings', label: 'الإعدادات', icon: SettingsIcon },
];

/** Old page values still work for internal navigation; they render the
 * grouped page with the right tab and highlight that nav item. */
const NAV_PARENT: Partial<Record<Page, Page>> = {
  sales_history: 'pos',
  sale_return: 'pos',
  purchase_return: 'purchase',
  items: 'goods',
  stock: 'goods',
  parties: 'money',
  payments: 'money',
  expenses: 'money',
  cheques: 'money',
  installments: 'money',
  shift: 'money',
  import: 'settings',
  audit_log: 'settings',
};

/** Permissions (any-of) each page needs; used to fall back to the
 * dashboard when a permission is revoked mid-session. */
const PAGE_PERMISSIONS: Partial<Record<Page, string[]>> = {
  pos: ['sell', 'sales_history'],
  purchase: ['purchase'],
  sale_return: ['returns'],
  purchase_return: ['returns'],
  sales_history: ['sales_history'],
  goods: ['items', 'stock'],
  items: ['items'],
  stock: ['stock'],
  money: ['shift', 'expenses', 'payments', 'parties', 'cheques', 'installments'],
  shift: ['shift'],
  expenses: ['expenses'],
  payments: ['payments'],
  parties: ['parties'],
  cheques: ['cheques'],
  installments: ['installments'],
  reports: ['reports'],
  import: ['import'],
  audit_log: ['users'],
};

const roleLabel: Record<string, string> = {
  owner: 'مالك',
  admin: 'مدير',
  cashier: 'أمين الصندوق',
  accountant: 'محاسب',
};

interface OrgState {
  me: Me;
  branches: Branch[];
  warehouses: Warehouse[];
}

export default function App() {
  const [authenticated, setAuthenticated] = useState(() => {
    // Desktop app: every launch starts signed out (owner's rule).
    // After an update the app used to reopen straight into the
    // account while the local server was still starting, showing
    // incomplete numbers until a manual close/reopen. The sign-in
    // screen waits for the server, so this also fixes that.
    // sessionStorage survives a reload inside one launch, not a
    // restart. Browser/PWA keeps its session.
    const isDesktop =
      '__TAURI_INTERNALS__' in window && !/Android/i.test(navigator.userAgent);
    if (isDesktop && !sessionStorage.getItem('cashier.launched')) {
      sessionStorage.setItem('cashier.launched', '1');
      clearTokens();
      clearCache();
      return false;
    }
    return storedTokens() !== null;
  });
  const [org, setOrg] = useState<OrgState | null>(null);
  const [orgError, setOrgError] = useState<string | null>(null);
  const [page, setPage] = useState<Page>('dashboard');
  const [branchId, setBranchId] = useState(() => localStorage.getItem(`cashier.branch_id${storageScope()}`) ?? '');
  const [warehouseId, setWarehouseId] = useState(
    () => localStorage.getItem(`cashier.warehouse_id${storageScope()}`) ?? '',
  );
  const [advanced, setAdvancedState] = useState(
    () => localStorage.getItem('cashier.advanced') === '1',
  );
  const setAdvanced = useCallback((value: boolean) => {
    setAdvancedState(value);
    localStorage.setItem('cashier.advanced', value ? '1' : '0');
  }, []);
  const [toasts, setToasts] = useState<
    Array<{ id: number; message: string; kind: 'success' | 'error' }>
  >([]);

  const toast = useCallback((message: string, kind: 'success' | 'error' = 'success') => {
    const id = Date.now() + Math.random();
    setToasts((current) => [...current.slice(-2), { id, message, kind }]);
    window.setTimeout(
      () => setToasts((current) => current.filter((t) => t.id !== id)),
      4200,
    );
  }, []);

  const [paletteOpen, setPaletteOpen] = useState(false);
  const [locked, setLocked] = useState(false);
  const [autoLockMinutes, setAutoLockMinutes] = useState(() => loadPrefs().autoLockMinutes);

  // Device preferences (dark/touch) apply immediately, also on the
  // sign-in screen; the prefs event keeps auto-lock in sync.
  const [, setLangTick] = useState(0);
  useEffect(() => {
    applyPrefs();
    applyLang();
    const onLang = () => { applyLang(); setLangTick((n) => n + 1); };
    window.addEventListener('cashier:lang', onLang);
    const onPrefs = () => {
      applyPrefs();
      setAutoLockMinutes(loadPrefs().autoLockMinutes);
    };
    window.addEventListener('cashier:prefs', onPrefs);
    return () => { window.removeEventListener('cashier:prefs', onPrefs); window.removeEventListener('cashier:lang', onLang); };
  }, []);

  useEffect(() => {
    if (!authenticated) return;
    const onKey = (event: KeyboardEvent) => {
      if (locked) return;
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        setPaletteOpen((current) => !current);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [authenticated, locked]);

  // Idle auto-lock: the app stays mounted (open invoice carts survive),
  // only an overlay asks for the PIN/password again.
  useEffect(() => {
    if (!authenticated || locked || autoLockMinutes <= 0) return;
    let timer = 0;
    const reset = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => setLocked(true), autoLockMinutes * 60_000);
    };
    reset();
    window.addEventListener('pointerdown', reset);
    window.addEventListener('keydown', reset);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('pointerdown', reset);
      window.removeEventListener('keydown', reset);
    };
  }, [authenticated, locked, autoLockMinutes]);

  // "Online" means our server answers, not that the PC has internet:
  // the standalone server is local, so navigator.onLine lies in shops
  // without internet while everything actually works.
  const [online, setOnline] = useState(true);
  const [pendingCount, setPendingCount] = useState(() => pendingOperations().length);
  const [syncing, setSyncing] = useState(false);

  const runSync = useCallback(async () => {
    if (pendingOperations().length === 0) return;
    setSyncing(true);
    try {
      const summary = await syncOutbox();
      if (summary) {
        setOnline(true);
        const done = summary.posted + summary.duplicates;
        if (done > 0) toast(`زُومِنَت ${done} فاتورة سُجّلت دون اتصال`);
        if (summary.failed > 0) {
          toast(`${summary.failed} فاتورة لم تُزامَنْ بعد، راجعها وحاول مرة أخرى`, 'error');
        }
        for (const warning of summary.warnings) toast(warning, 'error');
      }
    } catch {
      setOnline(false);
    } finally {
      setSyncing(false);
      setPendingCount(pendingOperations().length);
    }
  }, [toast]);

  useEffect(() => {
    let cancelled = false;
    let lastApiOk = 0;
    const onApiOk = () => {
      lastApiOk = Date.now();
      setOnline(true);
    };
    const ping = async () => {
      try {
        const controller = new AbortController();
        const timer = window.setTimeout(() => controller.abort(), 3000);
        const response = await fetch(`${apiUrl()}/health`, {
          signal: controller.signal,
          cache: 'no-store',
        });
        window.clearTimeout(timer);
        if (cancelled) return;
        if (response.ok) {
          lastApiOk = Date.now();
          setOnline(true);
          void runSync();
        } else if (Date.now() - lastApiOk > 20000) {
          setOnline(false);
        }
      } catch {
        // A blocked/failed ping does not override API calls that are
        // succeeding right now.
        if (!cancelled && Date.now() - lastApiOk > 20000) setOnline(false);
      }
    };
    const onOnline = () => void ping();
    const onOffline = () => void ping();
    const onCache = () => setOnline(false);
    const onOutbox = () => setPendingCount(pendingOperations().length);
    window.addEventListener('online', onOnline);
    window.addEventListener('offline', onOffline);
    window.addEventListener('cashier:offline-cache', onCache);
    window.addEventListener('cashier:api-ok', onApiOk);
    window.addEventListener('cashier:outbox-changed', onOutbox);
    void ping();
    const interval = window.setInterval(() => void ping(), 15000);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
      window.removeEventListener('online', onOnline);
      window.removeEventListener('offline', onOffline);
      window.removeEventListener('cashier:offline-cache', onCache);
      window.removeEventListener('cashier:api-ok', onApiOk);
      window.removeEventListener('cashier:outbox-changed', onOutbox);
    };
  }, [runSync]);

  const loadOrg = useCallback(async () => {
    setOrgError(null);
    try {
      const [me, branches, warehouses] = await Promise.all([
        get<Me>('/me'),
        get<Branch[]>('/branches'),
        get<Warehouse[]>('/warehouses'),
      ]);
      rememberAccount(me);
      setOrg({ me, branches, warehouses });
      setBranchId((current) =>
        branches.some((b) => b.id === current) ? current : (branches[0]?.id ?? ''),
      );
      setWarehouseId((current) =>
        warehouses.some((w) => w.id === current) ? current : (warehouses[0]?.id ?? ''),
      );
    } catch (error) {
      if (!storedTokens()) {
        setAuthenticated(false);
        return;
      }
      setOrgError(
        error instanceof Error
          ? `لا أستطيع الوصول إلى الخادم: ${error.message}`
          : 'لا أستطيع الوصول إلى الخادم',
      );
    }
  }, []);

  useEffect(() => {
    if (authenticated) void loadOrg();
  }, [authenticated, loadOrg]);

  // Permissions are enforced live on the server; refresh /me regularly
  // so the nav reflects an owner's change without re-login or reload.
  // Without this, a granted permission looks like it never saved.
  useEffect(() => {
    if (!authenticated) return;
    let cancelled = false;
    const refreshMe = async () => {
      try {
        const me = await get<Me>('/me');
        if (cancelled) return;
        setOrg((current) => {
          if (!current) return current;
          const before = JSON.stringify(current.me.permissions ?? []);
          const after = JSON.stringify(me.permissions ?? []);
          if (before === after && current.me.role === me.role) return current;
          return { ...current, me };
        });
      } catch {
        // offline or session ended: health ping / next load handles it
      }
    };
    const interval = window.setInterval(() => void refreshMe(), 10000);
    window.addEventListener('focus', refreshMe);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
      window.removeEventListener('focus', refreshMe);
    };
  }, [authenticated]);

  // If the owner revokes the permission for the page being viewed,
  // fall back instead of leaving a dead screen open. Turning advanced
  // mode off while on cheques/installments lands on the money page.
  useEffect(() => {
    if (!advanced && (page === 'cheques' || page === 'installments')) {
      setPage('money');
      return;
    }
    const permissions = org?.me.permissions;
    if (!permissions) return;
    const required = PAGE_PERMISSIONS[page];
    if (required && !required.some((key) => permissions.includes(key))) {
      setPage('dashboard');
    }
  }, [org, page, advanced]);

  useEffect(() => {
    if (branchId) localStorage.setItem(`cashier.branch_id${storageScope()}`, branchId);
  }, [branchId]);
  useEffect(() => {
    if (warehouseId) localStorage.setItem(`cashier.warehouse_id${storageScope()}`, warehouseId);
  }, [warehouseId]);

  // Keep warehouse inside the selected branch when possible.
  useEffect(() => {
    if (!org || !branchId) return;
    const current = org.warehouses.find((w) => w.id === warehouseId);
    if (!current || current.branch_id !== branchId) {
      const first = org.warehouses.find((w) => w.branch_id === branchId);
      if (first) setWarehouseId(first.id);
    }
  }, [org, branchId, warehouseId]);

  const session = useMemo<Session | null>(() => {
    if (!org) return null;
    return {
      me: org.me,
      branches: org.branches,
      warehouses: org.warehouses,
      branchId,
      warehouseId,
      setBranchId,
      setWarehouseId,
      refreshOrg: loadOrg,
      navigate: setPage,
      advanced,
      setAdvanced,
      toast,
      locked,
    };
  }, [org, branchId, warehouseId, loadOrg, toast, advanced, setAdvanced, locked]);

  async function logout() {
    const tokens = storedTokens();
    if (tokens) {
      try {
        await post('/auth/logout', { refresh_token: tokens.refresh_token });
      } catch {
        // Local logout proceeds regardless.
      }
    }
    clearTokens();
    clearCache();
    setOrg(null);
    setAuthenticated(false);
    setPage('dashboard');
  }

  if (!authenticated) {
    return <Auth onAuthenticated={() => setAuthenticated(true)} />;
  }

  if (orgError) {
    return (
      <div className="mx-auto flex min-h-full max-w-lg flex-col justify-center p-6">
        <ErrorBox message={orgError} onRetry={() => void loadOrg()} />
        <button className="btn-ghost mt-4 self-center" onClick={logout}>
          تسجيل خروج
        </button>
      </div>
    );
  }

  if (!session) {
    return (
      <div className="flex min-h-full items-center justify-center">
        <Loading label="جارٍ تجهيز البرنامج…" />
      </div>
    );
  }

  return (
    <SessionContext.Provider value={session}>
      <div className="flex min-h-full">
        {/* Sidebar (right in RTL) */}
        <aside className="sticky top-0 flex h-screen w-[248px] shrink-0 flex-col overflow-x-hidden bg-brand-800 p-4 text-white max-lg:w-[76px] max-lg:px-2.5 max-md:hidden lg:w-[88px] lg:px-3 lg:py-5">
          <div className="mb-7 flex items-center gap-3 px-1.5 pt-1 lg:justify-center lg:px-0" title={`${session.me.company_name || 'المحل'} — نسخة ${BUILD}`}>
            <img
              src={localStorage.getItem(`cashier.logo${storageScope()}`) || logo}
              alt={session.me.company_name || 'المحل'}
              className="h-11 w-11 shrink-0 rounded-2xl bg-white object-contain p-0.5"
            />
            <span className="leading-tight max-lg:hidden lg:hidden">
              <span className="block text-lg font-extrabold tracking-wide">
                {session.me.company_name || 'المحل'}
              </span>
              <span className="block text-[11px] font-semibold text-brand-100/70">
                إدارة المحل والمخزون
              </span>
            </span>
          </div>

          <nav className="sidebar-nav min-h-0 flex-1 space-y-1 overflow-x-hidden overflow-y-auto" aria-label="التنقل الرئيسي">
            {NAV.filter((item) => {
              const permissions = session.me.permissions;
              if (!permissions || !item.permissions) return true;
              return item.permissions.some((key) => permissions.includes(key));
            }).map((item) => (
              <button
                key={item.page}
                onClick={() => setPage(item.page)}
                className={`nav-item ${(NAV_PARENT[page] ?? page) === item.page ? 'nav-item-active' : ''} max-lg:justify-center max-lg:px-2 lg:flex-col lg:justify-center lg:gap-1 lg:px-1 lg:py-2`}
                aria-current={(NAV_PARENT[page] ?? page) === item.page ? 'page' : undefined}
                aria-label={item.label}
                title={item.label}
              >
                <item.icon className="h-5 w-5 shrink-0" />
                <span className="max-lg:hidden lg:block lg:max-w-full lg:truncate lg:text-[10px] lg:font-bold lg:leading-tight">{item.label}</span>
              </button>
            ))}
          </nav>

          <div className="flex shrink-0 flex-col items-stretch border-t border-white/10 pt-3 lg:border-stone-200">
            <p className="px-1.5 text-sm font-semibold max-lg:hidden lg:hidden">
              {roleLabel[session.me.role] ?? session.me.role}
            </p>
            <button onClick={logout} className="nav-item mt-1 max-lg:justify-center max-lg:px-2 lg:flex-col lg:justify-center lg:gap-1 lg:px-1 lg:py-2" title="تسجيل خروج" aria-label="تسجيل خروج">
              <LogOut className="h-5 w-5 shrink-0" />
              <span className="max-lg:hidden lg:block lg:text-[10px] lg:font-bold lg:leading-tight">خروج</span>
            </button>
          </div>
        </aside>

        {/* Main column */}
        <div className="min-w-0 flex-1 max-md:pb-24">
          <header className="sticky top-0 z-30 flex flex-wrap items-center gap-3 border-b border-stone-200/80 bg-paper/90 px-5 py-3 backdrop-blur max-md:border-[#f3e3cf] max-md:bg-[#f7f0e6]/90 lg:gap-4 lg:px-8 lg:py-2">
            <span className="hidden min-w-0 flex-col leading-tight lg:flex">
              <span className="truncate text-[15px] font-extrabold text-ink">
                مرحبًا{session.me.name ? `، ${session.me.name.trim().split(' ')[0]}` : ''}
              </span>
              <span className="truncate text-xs font-semibold text-stone-400 lg:hidden">
                {session.me.company_name || 'المحل'} · {roleLabel[session.me.role] ?? session.me.role}
              </span>
            </span>
            <span className="flex items-center gap-2 text-sm font-semibold text-stone-500 max-md:hidden lg:hidden">
              <ReceiptText className="h-4 w-4 text-brand-700" />
              الفرع والمخزن الحاليان
            </span>
            <select
              className="input !w-auto !py-1.5 font-semibold lg:border-transparent lg:bg-transparent lg:!py-1 lg:text-[13px] lg:font-semibold lg:text-stone-500 lg:shadow-none lg:hover:bg-stone-100"
              title="الفرع الحالي"
              value={branchId}
              onChange={(e) => setBranchId(e.target.value)}
              aria-label="الفرع الحالي"
            >
              {session.branches.map((branch) => (
                <option key={branch.id} value={branch.id}>
                  {branch.name}
                </option>
              ))}
            </select>
            <select
              className="input !w-auto !py-1.5 font-semibold max-md:hidden lg:border-transparent lg:bg-transparent lg:!py-1 lg:text-[13px] lg:font-semibold lg:text-stone-500 lg:shadow-none lg:hover:bg-stone-100"
              title="المخزن الحالي"
              value={warehouseId}
              onChange={(e) => setWarehouseId(e.target.value)}
              aria-label="المخزن الحالي"
            >
              {session.warehouses
                .filter((w) => w.branch_id === branchId)
                .map((warehouse) => (
                  <option key={warehouse.id} value={warehouse.id}>
                    {warehouse.name}
                  </option>
                ))}
            </select>
            <span className="ms-auto flex items-center gap-2">
              <button
                className="btn-outline !py-1.5 text-[13px] lg:min-w-[210px] lg:justify-start lg:rounded-full lg:border-transparent lg:bg-stone-100/80 lg:!py-1.5 lg:ps-4 lg:text-stone-500"
                onClick={() => setPaletteOpen(true)}
                title="بحث شامل في الصفحات والأصناف والعملاء والموردين"
              >
                <Search className="h-4 w-4" />
                بحث شامل
                <span dir="ltr" className="rounded bg-stone-100 px-1.5 py-0.5 text-[11px] font-bold text-stone-500 max-md:hidden">
                  Ctrl+K
                </span>
              </button>
              {!online && (
                <span className="flex items-center gap-1.5 rounded-full bg-amber-100 px-3 py-1.5 text-[13px] font-bold text-amber-800">
                  <CloudOff className="h-4 w-4" />
                  لا يوجد اتصال — البيع يعمل
                </span>
              )}
              {pendingCount > 0 && (
                <button
                  className="btn-outline !py-1.5 text-[13px]"
                  disabled={syncing}
                  onClick={() => void runSync()}
                  title="مزامنة الفواتير المسجلة دون اتصال الآن"
                >
                  <RefreshCw className={`h-4 w-4 ${syncing ? 'animate-spin' : ''}`} />
                  {syncing ? 'جارٍ المزامنة…' : `${pendingCount} فاتورة بانتظار المزامنة`}
                </button>
              )}
            </span>
          </header>

          <AlertStrip session={session} onNavigate={setPage} />
          <LicenseBanner />

          <main className="mx-auto max-w-[1600px] p-4 lg:px-8 lg:py-5">
            <div key={page} className="page-in">
            {page === 'dashboard' && <Dashboard />}
            {page === 'pos' && <PosPage />}
            {page === 'sales_history' && <PosPage key="history" initialTab="history" />}
            {page === 'purchase' && <MultiInvoice kind="purchase" />}
            {page === 'sale_return' && <InvoiceBuilder kind="sale_return" />}
            {page === 'purchase_return' && <InvoiceBuilder kind="purchase_return" />}
            {page === 'goods' && <GoodsPage />}
            {page === 'items' && <GoodsPage key="items" initialTab="items" />}
            {page === 'stock' && <GoodsPage key="stock" initialTab="stock" />}
            {page === 'money' && <MoneyPage />}
            {(page === 'shift' ||
              page === 'expenses' ||
              page === 'payments' ||
              page === 'parties' ||
              page === 'cheques' ||
              page === 'installments') && <MoneyPage key={page} initialTab={page} />}
            {page === 'reports' && <Reports />}
            {page === 'import' && <Settings key="import" initialTab="import" />}
            {page === 'audit_log' && <Settings key="audit" initialTab="audit" />}
            {page === 'settings' && <Settings />}
            </div>
          </main>
        </div>
      </div>

      {paletteOpen && (
        <CommandPalette
          permissions={session.me.permissions}
          onClose={() => setPaletteOpen(false)}
          onNavigate={(target) => {
            setPage(target);
            setPaletteOpen(false);
          }}
        />
      )}

      {/* Phone bottom navigation (monitoring app) */}
      <nav
        aria-label="التنقل في الهاتف"
        className="fixed inset-x-3 bottom-3 z-40 hidden rounded-full bg-white/95 p-1.5 pb-[max(0.375rem,env(safe-area-inset-bottom))] shadow-[0_10px_30px_rgba(120,70,10,0.18)] backdrop-blur max-md:block"
      >
        <div className="flex items-center justify-between gap-1">
          {NAV.filter((item) => {
            const permissions = session.me.permissions;
            if (!permissions || !item.permissions) return true;
            return item.permissions.some((key) => permissions.includes(key));
          }).map((item) => {
            const active = (NAV_PARENT[page] ?? page) === item.page;
            return (
              <button
                key={item.page}
                onClick={() => setPage(item.page)}
                aria-current={active ? 'page' : undefined}
                className={`flex items-center justify-center gap-1.5 rounded-full text-[12px] font-bold transition-all ${
                  active
                    ? 'bg-[#ee6c00] px-4 py-2.5 text-white'
                    : 'bg-[#faf1e3] p-2.5 text-stone-600'
                }`}
              >
                <item.icon className="h-5 w-5 shrink-0" />
                {active &&
                  item.label.replace('لوحة المتابعة', 'المتابعة').replace('نقطة البيع', 'البيع')}
              </button>
            );
          })}
        </div>
      </nav>

      {locked && (
        <LockScreen
          me={session.me}
          onUnlock={() => setLocked(false)}
          onLogout={() => {
            setLocked(false);
            void logout();
          }}
        />
      )}

      <div className="fixed bottom-5 start-5 z-50 flex flex-col gap-2">
        {toasts.map((t) => (
          <div
            key={t.id}
            role="status"
            className={`flex items-center gap-2.5 rounded-2xl px-4 py-3 text-sm font-semibold text-white shadow-lg ${
              t.kind === 'success' ? 'bg-brand-800' : 'bg-brick'
            }`}
          >
            {t.kind === 'success' ? (
              <CheckCircle2 className="h-5 w-5 text-amber2" />
            ) : (
              <XCircle className="h-5 w-5" />
            )}
            {t.message}
          </div>
        ))}
      </div>
    </SessionContext.Provider>
  );
}

interface ShopAlert {
  id: string;
  text: string;
  page: Page;
}

/** Amber strip under the header: only real, actionable problems
 * (shortages, no open shift, stale/failed cloud sync). Silent on
 * fetch errors; dismissing hides until the alert set changes. */
function AlertStrip({
  session,
  onNavigate,
}: {
  session: Session;
  onNavigate: (page: Page) => void;
}) {
  const [alerts, setAlerts] = useState<ShopAlert[]>([]);
  const [dismissedKey, setDismissedKey] = useState('');
  const permissions = session.me.permissions;
  const has = useCallback(
    (...keys: string[]) => !permissions || keys.some((key) => permissions.includes(key)),
    [permissions],
  );
  const { branchId, warehouseId } = session;

  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      const found: ShopAlert[] = [];
      if (warehouseId && has('stock', 'items', 'reports')) {
        try {
          const shortages = await get<unknown[]>(`/stock/shortages?warehouse_id=${warehouseId}`);
          if (Array.isArray(shortages) && shortages.length > 0) {
            found.push({
              id: `shortages-${shortages.length}`,
              text: `${shortages.length} صنفًا وصل إلى حد النفاد أو قاربه`,
              page: 'stock',
            });
          }
        } catch {
          // alerts are best-effort
        }
      }
      if (branchId && has('shift')) {
        try {
          const current = await get<unknown>(`/shifts/current?branch_id=${branchId}`);
          if (!current) {
            found.push({ id: 'no-shift', text: 'لا توجد وردية مفتوحة الآن', page: 'shift' });
          }
        } catch {
          // alerts are best-effort
        }
      }
      if (has('users')) {
        try {
          const cloud = await get<{
            configured: boolean;
            status: { last_success?: string; error?: string | null };
          }>('/sync/cloud-status');
          if (cloud.configured && cloud.status.error) {
            found.push({
              id: 'sync-error',
              text: 'آخر مزامنة عبر الإنترنت فشلت',
              page: 'settings',
            });
          } else if (
            cloud.configured &&
            cloud.status.last_success &&
            Date.now() - new Date(cloud.status.last_success).getTime() > 30 * 60_000
          ) {
            found.push({
              id: 'sync-stale',
              text: 'آخر مزامنة عبر الإنترنت منذ أكثر من نصف ساعة',
              page: 'settings',
            });
          }
        } catch {
          // alerts are best-effort
        }
      }
      if (!cancelled) setAlerts(found);
    };
    void load();
    const interval = window.setInterval(() => void load(), 60_000);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
    };
  }, [branchId, warehouseId, has]);

  const key = alerts.map((alert) => alert.id).join('|');
  if (alerts.length === 0 || key === dismissedKey) return null;
  return (
    <div className="alert-strip flex flex-wrap items-center gap-2 border-b border-amber-200 bg-amber-50 px-5 py-2 lg:fixed lg:bottom-3 lg:start-24 lg:z-30 lg:rounded-full lg:border lg:border-amber-200 lg:bg-amber-50 lg:px-3 lg:py-1 lg:shadow-sm">
      <TriangleAlert className="h-4 w-4 shrink-0 text-amber-700" />
      {alerts.map((alert) => (
        <button
          key={alert.id}
          onClick={() => onNavigate(alert.page)}
          className="rounded-full bg-amber-100 px-3 py-1 text-[13px] font-bold text-amber-800 transition-colors hover:bg-amber-200 lg:bg-transparent lg:px-1.5 lg:py-0.5 lg:text-xs lg:font-semibold lg:text-amber-700 lg:hover:bg-amber-100"
        >
          {alert.text}
        </button>
      ))}
      <button
        className="ms-auto text-amber-700 hover:text-amber-900"
        aria-label="إخفاء التنبيهات"
        title="إخفاء التنبيهات"
        onClick={() => setDismissedKey(key)}
      >
        <X className="h-4 w-4" />
      </button>
    </div>
  );
}

interface PaletteEntry {
  id: string;
  label: string;
  hint: string;
  kindLabel: string;
  page: Page;
  searchText: string;
}

/** Ctrl+K global search over pages, items and parties. */
function CommandPalette({
  permissions,
  onClose,
  onNavigate,
}: {
  permissions?: string[];
  onClose: () => void;
  onNavigate: (page: Page) => void;
}) {
  const [query, setQuery] = useState('');
  const [highlight, setHighlight] = useState(0);
  const [remote, setRemote] = useState<PaletteEntry[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    inputRef.current?.focus();
    let cancelled = false;
    void (async () => {
      const entries: PaletteEntry[] = [];
      try {
        const items = await get<Item[]>('/items');
        for (const item of items) {
          entries.push({
            id: `item-${item.id}`,
            label: item.name,
            hint: item.sku,
            kindLabel: 'صنف',
            page: 'items',
            searchText: normalizeSearch(`${item.name} ${item.sku} ${item.category}`),
          });
        }
      } catch {
        // pages still searchable
      }
      try {
        const parties = await get<Party[]>('/parties');
        for (const party of parties) {
          entries.push({
            id: `party-${party.id}`,
            label: party.name,
            hint: party.phone ?? '',
            kindLabel: party.kind === 'supplier' ? 'مورد' : 'عميل',
            page: 'parties',
            searchText: normalizeSearch(`${party.name} ${party.phone ?? ''}`),
          });
        }
      } catch {
        // pages still searchable
      }
      if (!cancelled) setRemote(entries);
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  const pages: PaletteEntry[] = NAV.filter(
    (item) =>
      !permissions || !item.permissions || item.permissions.some((key) => permissions.includes(key)),
  ).map((item) => ({
    id: `page-${item.page}`,
    label: item.label,
    hint: '',
    kindLabel: 'صفحة',
    page: item.page,
    searchText: normalizeSearch(item.label),
  }));

  const term = normalizeSearch(query);
  const results = [...pages, ...remote]
    .filter((entry) => !term || entry.searchText.includes(term))
    .slice(0, 12);
  const active = Math.min(highlight, Math.max(results.length - 1, 0));

  function onKeyDown(event: React.KeyboardEvent) {
    if (event.key === 'Escape') {
      onClose();
    } else if (event.key === 'ArrowDown') {
      event.preventDefault();
      setHighlight((current) => Math.min(current + 1, results.length - 1));
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setHighlight((current) => Math.max(current - 1, 0));
    } else if (event.key === 'Enter' && results[active]) {
      onNavigate(results[active].page);
    }
  }

  return (
    <div
      className="fixed inset-0 z-[60] flex items-start justify-center bg-black/45 p-4 pt-[12vh]"
      onClick={onClose}
      role="dialog"
      aria-modal="true"
      aria-label="بحث شامل"
    >
      <div
        className="card w-full max-w-lg overflow-hidden shadow-2xl"
        onClick={(event) => event.stopPropagation()}
      >
        <div className="flex items-center gap-2 border-b border-stone-200 px-4">
          <Search className="h-5 w-5 shrink-0 text-stone-400" />
          <input
            ref={inputRef}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setHighlight(0);
            }}
            onKeyDown={onKeyDown}
            placeholder="ابحث عن صفحة أو صنف أو عميل أو مورد…"
            className="w-full bg-transparent py-3.5 text-base outline-none placeholder:text-stone-400"
            aria-label="بحث شامل"
          />
          <span dir="ltr" className="rounded bg-stone-100 px-1.5 py-0.5 text-[11px] font-bold text-stone-500">
            Esc
          </span>
        </div>
        <div className="max-h-[50vh] overflow-y-auto p-2">
          {results.length === 0 ? (
            <p className="px-3 py-6 text-center text-sm text-stone-500">
              لا توجد نتائج مطابقة لبحثك
            </p>
          ) : (
            results.map((entry, index) => (
              <button
                key={entry.id}
                onClick={() => onNavigate(entry.page)}
                onMouseEnter={() => setHighlight(index)}
                className={`flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-start ${
                  index === active ? 'bg-brand-50' : ''
                }`}
              >
                <span className="min-w-0 flex-1">
                  <span className="block truncate font-bold">{entry.label}</span>
                  {entry.hint && (
                    <span className="block truncate text-[13px] text-stone-500" dir="auto">
                      {entry.hint}
                    </span>
                  )}
                </span>
                <span className="shrink-0 rounded-full bg-stone-100 px-2.5 py-0.5 text-xs font-bold text-stone-500">
                  {entry.kindLabel}
                </span>
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
}

/** Idle lock overlay; the app underneath stays mounted. */
function LockScreen({
  me,
  onUnlock,
  onLogout,
}: {
  me: Me;
  onUnlock: () => void;
  onLogout: () => void;
}) {
  const [pin, setPin] = useState('');
  const [email, setEmail] = useState(me.email ?? '');
  const [password, setPassword] = useState('');
  const [usePassword, setUsePassword] = useState(!me.has_pin);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const name = me.name || me.email || roleLabel[me.role] || '';

  async function submitPin(value: string) {
    if (value.length < 4 || busy) return;
    setBusy(true);
    setError(null);
    try {
      const tokens = await post<Tokens>('/auth/pin-login', { email: me.email, pin: value });
      storeTokens(tokens);
      onUnlock();
    } catch (err) {
      setPin('');
      setError(err instanceof Error ? err.message : 'الرقم السري غير صحيح');
    } finally {
      setBusy(false);
    }
  }

  function pressDigit(digit: string) {
    if (busy || pin.length >= 6) return;
    const next = pin + digit;
    setPin(next);
    if (next.length === 6) void submitPin(next);
  }

  // Physical keyboard works too: digits (incl. Arabic-Indic), Backspace, Enter.
  useEffect(() => {
    if (usePassword) return;
    function onKey(event: KeyboardEvent) {
      const digit = event.key
        .replace(/[٠-٩]/g, (d) => String('٠١٢٣٤٥٦٧٨٩'.indexOf(d)))
        .replace(/[۰-۹]/g, (d) => String('۰۱۲۳۴۵۶۷۸۹'.indexOf(d)));
      if (/^[0-9]$/.test(digit)) {
        event.preventDefault();
        pressDigit(digit);
      } else if (event.key === 'Backspace') {
        event.preventDefault();
        if (!busy) setPin((current) => current.slice(0, -1));
      } else if (event.key === 'Enter') {
        event.preventDefault();
        void submitPin(pin);
      }
    }
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
    // pressDigit/submitPin read pin+busy, both listed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pin, busy, usePassword]);

  async function submitPassword(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const tokens = await post<Tokens>('/auth/login', { email, password });
      storeTokens(tokens);
      onUnlock();
    } catch (err) {
      setPassword('');
      setError(err instanceof Error ? err.message : 'كلمة المرور غير صحيحة');
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="fixed inset-0 z-[70] flex items-center justify-center bg-brand-800 p-6 text-white">
      <div className="w-full max-w-sm text-center">
        <img
          src={localStorage.getItem(`cashier.logo${storageScope()}`) || logo}
          alt="Cashier"
          className="mx-auto h-16 w-16 rounded-2xl bg-white object-contain p-1"
        />
        <h1 className="mt-4 text-2xl font-bold">قُفل البرنامج لعدم الاستخدام</h1>
        <p className="mt-1.5 text-sm text-brand-100/85">
          {name} — {usePassword ? 'أدخل كلمة المرور للمتابعة' : 'أدخل الرقم السري للمتابعة'}
        </p>

        {error && (
          <p className="mt-4 rounded-xl border border-red-300/40 bg-red-500/15 px-4 py-2.5 text-sm font-semibold text-red-100">
            {error}
          </p>
        )}

        {usePassword ? (
          <form onSubmit={submitPassword} className="mt-6 space-y-3 text-start">
            {!me.email && (
              <input
                className="input"
                type="email"
                dir="ltr"
                value={email}
                onChange={(event) => setEmail(event.target.value)}
                placeholder="البريد الإلكتروني"
                required
                autoComplete="email"
              />
            )}
            <input
              className="input"
              type="password"
              dir="ltr"
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              placeholder="كلمة المرور"
              required
              autoComplete="current-password"
              autoFocus
            />
            <button type="submit" className="btn-amber w-full !py-3 text-base" disabled={busy}>
              {busy ? 'جارٍ التحقق…' : 'فتح القفل'}
            </button>
          </form>
        ) : (
          <>
            <div className="mt-5 flex justify-center gap-2" dir="ltr" aria-label={`أدخلت ${pin.length} أرقام`}>
              {[0, 1, 2, 3, 4, 5].map((i) => (
                <span
                  key={i}
                  className={`h-3.5 w-3.5 rounded-full border-2 ${
                    i < pin.length ? 'border-white bg-white' : 'border-white/40'
                  } ${i >= 4 && pin.length <= i ? 'opacity-40' : ''}`}
                />
              ))}
            </div>
            <div className="mx-auto mt-6 grid max-w-[260px] grid-cols-3 gap-2" dir="ltr">
              {['1', '2', '3', '4', '5', '6', '7', '8', '9'].map((digit) => (
                <button
                  key={digit}
                  onClick={() => pressDigit(digit)}
                  disabled={busy}
                  className="rounded-2xl bg-white/10 py-3.5 text-xl font-bold transition-colors hover:bg-white/20 active:bg-white/25 disabled:opacity-50"
                >
                  {digit}
                </button>
              ))}
              <button
                onClick={() => setPin((current) => current.slice(0, -1))}
                disabled={busy || pin.length === 0}
                aria-label="حذف آخر رقم"
                className="flex items-center justify-center rounded-2xl bg-white/10 py-3.5 transition-colors hover:bg-white/20 disabled:opacity-40"
              >
                <Delete size={20} />
              </button>
              <button
                onClick={() => pressDigit('0')}
                disabled={busy}
                className="rounded-2xl bg-white/10 py-3.5 text-xl font-bold transition-colors hover:bg-white/20 active:bg-white/25 disabled:opacity-50"
              >
                0
              </button>
              <button
                onClick={() => void submitPin(pin)}
                disabled={busy || pin.length < 4}
                className="rounded-2xl bg-amber2 py-3.5 text-base font-bold text-white transition-colors hover:brightness-95 disabled:opacity-40"
              >
                {busy ? '…' : 'فتح'}
              </button>
            </div>
          </>
        )}

        <div className="mt-6 flex flex-col items-center gap-1">
          {me.has_pin && (
            <button
              className="rounded-lg px-3 py-2 text-sm font-semibold text-brand-100/85 hover:bg-white/10 hover:text-white"
              onClick={() => {
                setUsePassword((current) => !current);
                setError(null);
                setPin('');
              }}
            >
              {usePassword ? 'الفتح بالرقم السري بدلًا من ذلك' : 'الفتح بكلمة المرور بدلًا من ذلك'}
            </button>
          )}
          <button
            className="flex items-center gap-2 rounded-lg px-3 py-2 text-sm font-semibold text-brand-100/85 hover:bg-white/10 hover:text-white"
            onClick={onLogout}
          >
            <LogOut className="h-4 w-4" />
            تسجيل الخروج
          </button>
        </div>
      </div>
    </div>
  );
}
