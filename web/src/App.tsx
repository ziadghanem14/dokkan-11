import {
  BarChart3,
  CheckCircle2,
  LayoutDashboard,
  LogOut,
  Package,
  CloudOff,
  ReceiptText,
  RefreshCw,
  Settings as SettingsIcon,
  ShoppingCart,
  Truck,
  Wallet,
  XCircle,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  API_URL,
  clearTokens,
  get,
  post,
  rememberAccount,
  storedTokens,
  type Branch,
  type Me,
  type Warehouse,
} from './api';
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
  { page: 'dashboard', label: 'لوحة المتابعة', icon: LayoutDashboard },
  { page: 'pos', label: 'نقطة البيع', icon: ShoppingCart, permissions: ['sell'] },
  { page: 'goods', label: 'البضاعة', icon: Package, permissions: ['items', 'stock'] },
  { page: 'purchase', label: 'المشتريات', icon: Truck, permissions: ['purchase'] },
  {
    page: 'money',
    label: 'الأموال',
    icon: Wallet,
    permissions: ['shift', 'expenses', 'payments', 'parties', 'cheques', 'installments'],
  },
  { page: 'reports', label: 'التقارير', icon: BarChart3, permissions: ['reports'] },
  {
    page: 'settings',
    label: 'الإعدادات',
    icon: SettingsIcon,
    permissions: ['settings', 'users', 'backup', 'period_lock', 'import'],
  },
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
  pos: ['sell'],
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
  const [authenticated, setAuthenticated] = useState(() => storedTokens() !== null);
  const [org, setOrg] = useState<OrgState | null>(null);
  const [orgError, setOrgError] = useState<string | null>(null);
  const [page, setPage] = useState<Page>('dashboard');
  const [branchId, setBranchId] = useState(() => localStorage.getItem('dokkan.branch_id') ?? '');
  const [warehouseId, setWarehouseId] = useState(
    () => localStorage.getItem('dokkan.warehouse_id') ?? '',
  );
  const [advanced, setAdvancedState] = useState(
    () => localStorage.getItem('dokkan.advanced') === '1',
  );
  const setAdvanced = useCallback((value: boolean) => {
    setAdvancedState(value);
    localStorage.setItem('dokkan.advanced', value ? '1' : '0');
  }, []);
  const [toastState, setToastState] = useState<{ message: string; kind: 'success' | 'error' } | null>(
    null,
  );

  const toast = useCallback((message: string, kind: 'success' | 'error' = 'success') => {
    setToastState({ message, kind });
    window.setTimeout(() => setToastState(null), 4200);
  }, []);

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
        if (done > 0) toast(`زُومنت ${done} فاتورة سُجّلت دون اتصال`);
        if (summary.failed > 0) {
          toast(`${summary.failed} فاتورة لم تُزامَن بعد، راجعها وحاول مرة أخرى`, 'error');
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
        const response = await fetch(`${API_URL}/health`, {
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
    window.addEventListener('dokkan:offline-cache', onCache);
    window.addEventListener('dokkan:api-ok', onApiOk);
    window.addEventListener('dokkan:outbox-changed', onOutbox);
    void ping();
    const interval = window.setInterval(() => void ping(), 15000);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
      window.removeEventListener('online', onOnline);
      window.removeEventListener('offline', onOffline);
      window.removeEventListener('dokkan:offline-cache', onCache);
      window.removeEventListener('dokkan:api-ok', onApiOk);
      window.removeEventListener('dokkan:outbox-changed', onOutbox);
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
    if (branchId) localStorage.setItem('dokkan.branch_id', branchId);
  }, [branchId]);
  useEffect(() => {
    if (warehouseId) localStorage.setItem('dokkan.warehouse_id', warehouseId);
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
    };
  }, [org, branchId, warehouseId, loadOrg, toast, advanced, setAdvanced]);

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
        <Loading label="جارٍ تجهيز محلك…" />
      </div>
    );
  }

  return (
    <SessionContext.Provider value={session}>
      <div className="flex min-h-full">
        {/* Sidebar (right in RTL) */}
        <aside className="sticky top-0 flex h-screen w-[248px] shrink-0 flex-col bg-brand-800 p-4 text-white max-lg:w-[76px] max-lg:px-2.5">
          <div className="mb-7 flex items-center gap-3 px-1.5 pt-1">
            <img src={logo} alt="MVP Gaming Center" className="h-11 w-11 shrink-0 rounded-2xl bg-white object-contain p-0.5" />
            <span className="leading-tight max-lg:hidden">
              <span className="block text-lg font-extrabold tracking-wide" dir="ltr">MVP</span>
              <span className="block text-[11px] font-semibold text-brand-100/70" dir="ltr">GAMING CENTER</span>
            </span>
          </div>

          <nav className="flex-1 space-y-1 overflow-y-auto" aria-label="التنقل الرئيسي">
            {NAV.filter((item) => {
              const permissions = session.me.permissions;
              if (!permissions || !item.permissions) return true;
              return item.permissions.some((key) => permissions.includes(key));
            }).map((item) => (
              <button
                key={item.page}
                onClick={() => setPage(item.page)}
                className={`nav-item ${(NAV_PARENT[page] ?? page) === item.page ? 'nav-item-active' : ''} max-lg:justify-center max-lg:px-2`}
                aria-current={(NAV_PARENT[page] ?? page) === item.page ? 'page' : undefined}
                title={item.label}
              >
                <item.icon className="h-5 w-5 shrink-0" />
                <span className="max-lg:hidden">{item.label}</span>
              </button>
            ))}
          </nav>

          <div className="border-t border-white/10 pt-3">
            <p className="px-1.5 text-sm font-semibold max-lg:hidden">
              {roleLabel[session.me.role] ?? session.me.role}
            </p>
            <button onClick={logout} className="nav-item mt-1 max-lg:justify-center max-lg:px-2" title="تسجيل خروج">
              <LogOut className="h-5 w-5 shrink-0" />
              <span className="max-lg:hidden">تسجيل خروج</span>
            </button>
            <p className="px-1.5 pt-2 text-[11px] font-semibold text-brand-100/50 max-lg:hidden">
              نسخة <span dir="ltr">{BUILD}</span>
            </p>
          </div>
        </aside>

        {/* Main column */}
        <div className="min-w-0 flex-1">
          <header className="sticky top-0 z-30 flex flex-wrap items-center gap-3 border-b border-stone-200/80 bg-paper/90 px-5 py-3 backdrop-blur">
            <span className="flex items-center gap-2 text-sm font-semibold text-stone-500">
              <ReceiptText className="h-4 w-4 text-brand-700" />
              الفرع والمخزن الحاليان
            </span>
            <select
              className="input !w-auto !py-1.5 font-semibold"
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
              className="input !w-auto !py-1.5 font-semibold"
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
              {!online && (
                <span className="flex items-center gap-1.5 rounded-full bg-amber-100 px-3 py-1.5 text-[13px] font-bold text-amber-800">
                  <CloudOff className="h-4 w-4" />
                  دون اتصال — البيع يعمل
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

          <main className="mx-auto max-w-[1440px] p-5">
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
          </main>
        </div>
      </div>

      {toastState && (
        <div
          role="status"
          className={`fixed bottom-5 start-5 z-50 flex items-center gap-2.5 rounded-2xl px-4 py-3 text-sm font-semibold text-white shadow-lg ${
            toastState.kind === 'success' ? 'bg-brand-800' : 'bg-brick'
          }`}
        >
          {toastState.kind === 'success' ? (
            <CheckCircle2 className="h-5 w-5 text-amber2" />
          ) : (
            <XCircle className="h-5 w-5" />
          )}
          {toastState.message}
        </div>
      )}
    </SessionContext.Provider>
  );
}
