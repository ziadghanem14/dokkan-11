// API client for dokkan-server. Money/quantities travel as decimal
// strings; company and creator come from the JWT on the server side.

// Inside the standalone desktop app the embedded server listens on
// 18080; in browser development the dev server is on 8080.
const IN_TAURI = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
// In a phone/PC browser the UI is served by dokkan-server itself, so the
// API is the same origin. Vite dev (5173) still talks to the dev server.
const BROWSER_API =
  typeof window !== 'undefined' && window.location.port !== '5173'
    ? window.location.origin
    : 'http://127.0.0.1:8080';
export const API_URL =
  (import.meta.env.VITE_API_URL as string | undefined) ??
  (IN_TAURI ? 'http://127.0.0.1:18080' : BROWSER_API);

export interface Tokens {
  access_token: string;
  refresh_token: string;
}

const ACCESS_KEY = 'dokkan.access_token';
const REFRESH_KEY = 'dokkan.refresh_token';

export function storedTokens(): Tokens | null {
  const access = localStorage.getItem(ACCESS_KEY);
  const refresh = localStorage.getItem(REFRESH_KEY);
  return access && refresh ? { access_token: access, refresh_token: refresh } : null;
}

export function storeTokens(tokens: Tokens) {
  localStorage.setItem(ACCESS_KEY, tokens.access_token);
  localStorage.setItem(REFRESH_KEY, tokens.refresh_token);
}

export function clearTokens() {
  localStorage.removeItem(ACCESS_KEY);
  localStorage.removeItem(REFRESH_KEY);
}

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

async function rawRequest(path: string, init: RequestInit, token?: string): Promise<Response> {
  const headers: Record<string, string> = { ...(init.headers as Record<string, string>) };
  if (init.body) headers['content-type'] = 'application/json';
  if (token) headers.authorization = `Bearer ${token}`;
  try {
    return await fetch(`${API_URL}${path}`, { ...init, headers });
  } catch {
    // status 0 = network unreachable (offline). Callers decide: reads
    // fall back to cache, POS sales go to the outbox.
    throw new ApiError(0, 'لا يوجد اتصال بالخادم');
  }
}

// Master data the POS needs while offline. Reports/invoices/payments
// are never cached: stale money numbers are worse than an error.
const CACHEABLE = ['/me', '/branches', '/warehouses', '/parties', '/items', '/stock/positions'];
const cacheKey = (path: string) => `dokkan.cache.${path}`;

function readCache<T>(path: string): T | null {
  try {
    const raw = localStorage.getItem(cacheKey(path));
    return raw ? (JSON.parse(raw) as T) : null;
  } catch {
    return null;
  }
}

/** Drop cached master data (previous user's /me, items, parties).
 *  Called on explicit logout; the offline outbox is never cleared
 *  here because it holds unsynced sales. */
export function clearCache() {
  const keys: string[] = [];
  for (let i = 0; i < localStorage.length; i += 1) {
    const key = localStorage.key(i);
    if (key?.startsWith('dokkan.cache.')) keys.push(key);
  }
  keys.forEach((key) => localStorage.removeItem(key));
}

function writeCache(path: string, data: unknown) {
  try {
    localStorage.setItem(cacheKey(path), JSON.stringify(data));
  } catch {
    // storage full: offline cache is best-effort, never block the sale
  }
}

// Single-flight: parallel requests that all hit an expired access token
// must share one refresh, otherwise rotation revokes the token the
// second refresh presents and the user is signed out for no reason.
let refreshInFlight: Promise<Tokens | null> | null = null;

function refreshTokens(): Promise<Tokens | null> {
  if (!refreshInFlight) {
    refreshInFlight = (async () => {
      const tokens = storedTokens();
      if (!tokens) return null;
      try {
        const response = await rawRequest('/auth/refresh', {
          method: 'POST',
          body: JSON.stringify({ refresh_token: tokens.refresh_token }),
        });
        if (!response.ok) return null;
        const next = (await response.json()) as Tokens;
        storeTokens(next);
        return next;
      } catch {
        return null;
      } finally {
        refreshInFlight = null;
      }
    })();
  }
  return refreshInFlight;
}

// Accounts that signed in on this device, for one-tap + PIN sign-in.
// Only name/email/role are kept, never credentials.
export interface SavedAccount {
  email: string;
  name: string;
  role: string;
  has_pin: boolean;
}

const SAVED_ACCOUNTS_KEY = 'dokkan.saved_accounts';

export function savedAccounts(): SavedAccount[] {
  try {
    const raw = localStorage.getItem(SAVED_ACCOUNTS_KEY);
    return raw ? (JSON.parse(raw) as SavedAccount[]) : [];
  } catch {
    return [];
  }
}

export function rememberAccount(me: Me) {
  if (!me.email) return;
  const entry: SavedAccount = {
    email: me.email,
    name: me.name || me.email,
    role: me.role,
    has_pin: Boolean(me.has_pin),
  };
  const rest = savedAccounts().filter((a) => a.email !== entry.email);
  try {
    localStorage.setItem(SAVED_ACCOUNTS_KEY, JSON.stringify([entry, ...rest].slice(0, 6)));
  } catch {
    // best-effort
  }
}

export function forgetAccount(email: string) {
  try {
    localStorage.setItem(
      SAVED_ACCOUNTS_KEY,
      JSON.stringify(savedAccounts().filter((a) => a.email !== email)),
    );
  } catch {
    // best-effort
  }
}

export async function api<T>(path: string, init: RequestInit = {}): Promise<T> {
  const isGet = !init.method || init.method === 'GET';
  const cacheable = isGet && CACHEABLE.some((prefix) => path === prefix || path.startsWith(`${prefix}?`) || path.startsWith(`${prefix}/`));
  try {
    return await apiOnline<T>(path, init, cacheable);
  } catch (error) {
    if (cacheable && error instanceof ApiError && error.status === 0) {
      const cached = readCache<T>(path);
      if (cached !== null) {
        window.dispatchEvent(new CustomEvent('dokkan:offline-cache'));
        return cached;
      }
    }
    throw error;
  }
}

async function apiOnline<T>(path: string, init: RequestInit, cacheable: boolean): Promise<T> {
  // Auth calls (login/PIN) answer 401 for wrong credentials: never
  // refresh-and-retry them (that double-counts PIN attempts toward the
  // lockout) and never clear the stored session because of them.
  const isAuthCall = path.startsWith('/auth/');
  let tokens = storedTokens();
  let response = await rawRequest(path, init, isAuthCall ? undefined : tokens?.access_token);
  if (response.status === 401 && tokens && !isAuthCall) {
    tokens = await refreshTokens();
    if (tokens) {
      response = await rawRequest(path, init, tokens.access_token);
    }
  }
  if (!response.ok) {
    let message = `خطأ ${response.status}`;
    try {
      const body = (await response.json()) as { error?: string };
      if (body.error) message = body.error;
    } catch {
      // keep generic message
    }
    if (response.status === 401 && !isAuthCall) clearTokens();
    throw new ApiError(response.status, message);
  }
  const data = (await response.json()) as T;
  // Any real response proves the local server is reachable, whatever a
  // separate health ping thinks (webview mixed-content rules can block
  // the ping while normal API calls pass).
  window.dispatchEvent(new CustomEvent('dokkan:api-ok'));
  if (cacheable) writeCache(path, data);
  return data;
}

export const get = <T,>(path: string) => api<T>(path);
export const del = <T,>(path: string) => api<T>(path, { method: 'DELETE' });
export const post = <T,>(path: string, body: unknown) =>
  api<T>(path, { method: 'POST', body: JSON.stringify(body) });
export const patch = <T,>(path: string, body: unknown) =>
  api<T>(path, { method: 'PATCH', body: JSON.stringify(body) });

// ---------------------------------------------------------------------------
// Types mirroring the server responses
// ---------------------------------------------------------------------------

export interface Me {
  user_id: string;
  company_id: string;
  company_name?: string;
  role: 'owner' | 'admin' | 'cashier' | 'accountant';
  name?: string;
  email?: string;
  permissions?: string[];
  has_pin?: boolean;
  is_mirror?: boolean;
  role_defaults?: Record<string, string[]>;
}

export interface Branch {
  id: string;
  company_id: string;
  name: string;
}

export interface Warehouse {
  id: string;
  company_id: string;
  branch_id: string;
  name: string;
}

export interface Party {
  id: string;
  company_id: string;
  kind: 'customer' | 'supplier';
  name: string;
  phone: string | null;
  tax_id: string | null;
  credit_limit: string | null;
  credit_policy: 'warn' | 'block';
  is_active: boolean;
}

export interface Item {
  id: string;
  company_id: string;
  sku: string;
  name: string;
  base_unit_name: string;
  tax_rate_percent: string;
  price_includes_tax: boolean;
  track_stock: boolean;
  is_active: boolean;
  min_stock: string;
  category: string;
}

export interface Shortage {
  item_id: string;
  sku: string;
  name: string;
  base_unit_name: string;
  quantity: string;
  min_stock: string;
}

export interface BackupInfo {
  filename: string;
  size_bytes: number;
  created_at: string;
}

export interface ItemUnit {
  id: string;
  item_id: string;
  name: string;
  factor_to_base: string;
  barcode: string | null;
  selling_price: string | null;
  is_base: boolean;
}

export interface ItemDetail {
  item: Item;
  units: ItemUnit[];
  prices: Array<{ list_type: string; price: string }>;
}

export interface StockPosition {
  warehouse_id: string;
  item_id: string;
  quantity: string;
  average_cost: string;
}

export interface PostedInvoice {
  invoice_id: string;
  document_number: string;
  sequence: number;
  gross: string;
  discount: string;
  invoice_discount: string;
  net: string;
  tax: string;
  table_tax: string;
  total: string;
  cogs_total: string;
  credit_warning: boolean;
  duplicate?: boolean;
}

export interface Invoice {
  id: string;
  invoice_type: string;
  document_number: string;
  business_date: string;
  due_date: string | null;
  settlement: string;
  party_id: string | null;
  total: string;
  remaining_amount: string;
  status: string;
}

export interface InvoiceDetail {
  invoice: {
    id: string;
    invoice_type: string;
    document_number: string;
    business_date: string;
    due_date: string | null;
    settlement: string;
    party_id: string | null;
    gross: string;
    discount: string;
    invoice_discount: string;
    net: string;
    tax: string;
    table_tax: string;
    total: string;
    cogs_total: string;
    remaining_amount: string;
    status: string;
  };
  lines: Array<{
    id: string;
    line_no: number;
    item_id: string | null;
    description: string;
    unit_name: string;
    quantity_in_unit: string;
    unit_price: string;
    gross: string;
    discount: string;
    net: string;
    tax: string;
    total: string;
  }>;
}

export interface PostedPayment {
  payment_id: string;
  document_number: string;
  amount: string;
  allocated: string;
  unallocated: string;
}

export interface Aging {
  current: string;
  days_1_30: string;
  days_31_60: string;
  days_61_90: string;
  over_90: string;
  total: string;
  overdue: string;
}

export interface Statement {
  party_id: string;
  opening_balance: string;
  closing_balance: string;
  lines: Array<{
    business_date: string;
    description: string;
    amount: string;
    running_balance: string;
  }>;
}
