import {
  BarChart3,
  Boxes,
  CheckCircle2,
  LayoutDashboard,
  LogOut,
  Package,
  CloudOff,
  ReceiptText,
  RefreshCw,
  Upload,
  Settings as SettingsIcon,
  ShoppingCart,
  Truck,
  Undo2,
  Redo2,
  Users,
  Wallet,
  Landmark,
  CalendarClock,
  History,
  Clock3,
  Receipt,
  XCircle,
  ScrollText,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  API_URL,
  clearTokens,
  get,
  post,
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
import Items from './pages/Items';
import Parties from './pages/Parties';
import Payments from './pages/Payments';
import Expenses from './pages/Expenses';
import Cheques from './pages/Cheques';
import Shift from './pages/Shift';
import Installments from './pages/Installments';
import SalesHistory from './pages/SalesHistory';
import AuditLog from './pages/AuditLog';
import logo from './assets/logo.png';
import { BUILD } from './build';
import ImportPage from './pages/Import';
import Reports from './pages/Reports';
import Settings from './pages/Settings';
import Stock from './pages/Stock';
import { pendingOperations, syncOutbox } from './offline';

const NAV: Array<{ page: Page; label: string; icon: typeof LayoutDashboard; permission?: string }> = [
  { page: 'dashboard', label: 'لوحة المتابعة', icon: LayoutDashboard },
  { page: 'pos', label: 'نقطة البيع', icon: ShoppingCart, permission: 'sell' },
  { page: 'sales_history', label: 'سجل المبيعات', icon: History, permission: 'sales_history' },
  { page: 'purchase', label: 'المشتريات', icon: Truck, permission: 'purchase' },
  { page: 'sale_return', label: 'مرتجع بيع', icon: Undo2, permission: 'returns' },
  { page: 'purchase_return', label: 'مرتجع شراء', icon: Redo2, permission: 'returns' },
  { page: 'items', label: 'الأصناف', icon: Package, permission: 'items' },
  { page: 'parties', label: 'العملاء والموردين', icon: Users, permission: 'parties' },
  { page: 'payments', label: 'سندات قبض وصرف', icon: Wallet, permission: 'payments' },
  { page: 'expenses', label: 'المصروفات', icon: Receipt, permission: 'expenses' },
  { page: 'cheques', label: 'الشيكات', icon: Landmark, permission: 'cheques' },
  { page: 'installments', label: 'الأقساط', icon: CalendarClock, permission: 'installments' },
  { page: 'shift', label: 'الوردية وإقفال الدرج', icon: Clock3, permission: 'shift' },
  { page: 'stock', label: 'المخزون', icon: Boxes, permission: 'stock' },
  { page: 'reports', label: 'التقارير', icon: BarChart3, permission: 'reports' },
  { page: 'import', label: 'الاستيراد والترحيل', icon: Upload, permission: 'import' },
  { page: 'audit_log', label: 'سجل النشاط', icon: ScrollText, permission: 'users' },
  { page: 'settings', label: 'الإعدادات', icon: SettingsIcon },
];

const roleLabel: Record<string, string> = {
  owner: 'مالك',
  admin: 'مدير',
  cashier: 'كاشير',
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
        if (done > 0) toast(`اتزامن ${done} فاتورة أوفلاين`);
        if (summary.failed > 0) {
          toast(`${summary.failed} فاتورة لسه ما اتزامنتش، راجعها وحاول تاني`, 'error');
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
          ? `مش قادر أوصل للسيرفر: ${error.message}`
          : 'مش قادر أوصل للسيرفر',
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
  // fall back to the dashboard instead of leaving a dead screen open.
  useEffect(() => {
    if (!org?.me.permissions) return;
    const item = NAV.find((entry) => entry.page === page);
    if (item?.permission && !org.me.permissions.includes(item.permission)) {
      setPage('dashboard');
    }
  }, [org, page]);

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
      toast,
    };
  }, [org, branchId, warehouseId, loadOrg, toast]);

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
        <Loading label="جاري تجهيز محلك…" />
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
              if (!permissions) return true;
              if (item.page === 'settings') {
                return ['settings', 'users', 'backup', 'period_lock'].some((key) =>
                  permissions.includes(key),
                );
              }
              return !item.permission || permissions.includes(item.permission);
            }).map((item) => (
              <button
                key={item.page}
                onClick={() => setPage(item.page)}
                className={`nav-item ${page === item.page ? 'nav-item-active' : ''} max-lg:justify-center max-lg:px-2`}
                aria-current={page === item.page ? 'page' : undefined}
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
              الفرع والمخزن الحاليين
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
                  أوفلاين — البيع شغال
                </span>
              )}
              {pendingCount > 0 && (
                <button
                  className="btn-outline !py-1.5 text-[13px]"
                  disabled={syncing}
                  onClick={() => void runSync()}
                  title="مزامنة فواتير الأوفلاين دلوقتي"
                >
                  <RefreshCw className={`h-4 w-4 ${syncing ? 'animate-spin' : ''}`} />
                  {syncing ? 'بيزامن…' : `${pendingCount} فاتورة مستنية مزامنة`}
                </button>
              )}
            </span>
          </header>

          <main className="mx-auto max-w-[1440px] p-5">
            {page === 'dashboard' && <Dashboard />}
            {page === 'pos' && <InvoiceBuilder kind="sale" />}
            {page === 'purchase' && <InvoiceBuilder kind="purchase" />}
            {page === 'sale_return' && <InvoiceBuilder kind="sale_return" />}
            {page === 'purchase_return' && <InvoiceBuilder kind="purchase_return" />}
            {page === 'items' && <Items />}
            {page === 'parties' && <Parties />}
            {page === 'payments' && <Payments />}
            {page === 'expenses' && <Expenses />}
            {page === 'cheques' && <Cheques />}
            {page === 'shift' && <Shift />}
            {page === 'installments' && <Installments />}
            {page === 'sales_history' && <SalesHistory />}
            {page === 'stock' && <Stock />}
            {page === 'reports' && <Reports />}
            {page === 'import' && <ImportPage />}
            {page === 'audit_log' && <AuditLog />}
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
