// API client for dokkan-server. Money/quantities travel as decimal
// strings; company and creator come from the JWT on the server side.

const IN_TAURI = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
const IS_ANDROID = typeof navigator !== 'undefined' && /Android/i.test(navigator.userAgent);
/** The Android app is a neutral monitoring client: it has no local
 *  server and no company baked in, so the user enters their company
 *  server address on first launch. Desktop Tauri talks to its embedded
 *  local server; browser/PWA is served by the company server itself. */
export const NEEDS_SERVER_ADDRESS = IN_TAURI && IS_ANDROID && !import.meta.env.VITE_API_URL;

const SERVER_URL_KEY = 'cashier.server_url';

/** Normalize a typed server address, or null when it cannot be one. */
export function normalizeServerUrl(input: string): string | null {
  const trimmed = input.trim().replace(/\/+$/, '');
  if (!trimmed) return null;
  try {
    const url = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`);
    if (url.protocol !== 'https:' && url.protocol !== 'http:') return null;
    if (!url.hostname.includes('.') && url.hostname !== 'localhost') return null;
    const path = url.pathname.replace(/\/+$/, '');
    return `${url.origin}${path === '/' ? '' : path}`;
  } catch {
    return null;
  }
}

export function storedServerUrl(): string {
  try {
    return normalizeServerUrl(localStorage.getItem(SERVER_URL_KEY) ?? '') ?? '';
  } catch {
    return '';
  }
}

export function setServerUrl(url: string) {
  localStorage.setItem(SERVER_URL_KEY, url);
}

/** Owner admin dashboard that resolves a one-time activation code to the
 *  company's server. Temporary Azure host until a product domain exists. */
export const ADMIN_URL =
  (import.meta.env.VITE_ADMIN_URL as string | undefined) ??
  'https://mvp-dokkan.spaincentral.cloudapp.azure.com/dokkan-admin';

export function normalizeActivationCode(input: string): string {
  return input.toUpperCase().replace(/[^A-Z0-9]/g, '');
}
export function formatActivationCode(input: string): string {
  return normalizeActivationCode(input)
    .slice(0, 12)
    .replace(/(.{4})(?=.)/g, '$1-');
}

/** First launch only: redeem the complex company code, store the server
 *  address and signed license it resolves to, never ask again. */
export async function activateWithCode(input: string): Promise<{ companyName: string; serverUrl: string }> {
  const code = normalizeActivationCode(input);
  if (code.length !== 12) throw new Error('الكود ناقص، اكتبه كما وصلك من مسؤول النظام');
  let response: Response;
  try {
    response = await fetch(`${ADMIN_URL}/api/activate`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ code: formatActivationCode(code) }),
      signal: AbortSignal.timeout(15000),
    });
  } catch {
    throw new Error('لا يمكن الوصول إلى خادم التفعيل، تأكد من اتصال الإنترنت');
  }
  const body = (await response.json().catch(() => null)) as
    | { company_name?: string; server_url?: string; license?: unknown; error?: string }
    | null;
  if (!response.ok || !body?.server_url) {
    throw new Error(body?.error ?? 'الكود غير صحيح أو منتهٍ، اطلب كودًا جديدًا من مسؤول النظام');
  }
  const serverUrl = await checkServerUrl(body.server_url);
  setServerUrl(serverUrl);
  try {
    localStorage.setItem(`cashier.license.${encodeURIComponent(serverUrl)}`, JSON.stringify(body.license ?? null));
    localStorage.setItem('cashier.company_name', body.company_name ?? '');
  } catch {
    // best-effort
  }
  return { companyName: body.company_name ?? '', serverUrl };
}

/** Verify an address really is a Dokkan server before saving it. */
export async function checkServerUrl(input: string): Promise<string> {
  const url = normalizeServerUrl(input);
  if (!url) throw new Error('العنوان غير صحيح، اكتبه مثل company.example.com');
  let response: Response;
  try {
    response = await fetch(`${url}/health`, { signal: AbortSignal.timeout(10000) });
  } catch {
    throw new Error('لا يمكن الوصول إلى هذا العنوان، تأكد منه ومن اتصال الإنترنت');
  }
  const body = (await response.json().catch(() => null)) as { service?: string } | null;
  if (!response.ok || body?.service !== 'dokkan') {
    throw new Error('هذا العنوان لا يعمل عليه خادم Cashier');
  }
  return url;
}

/** Company online copies may live under a path on a shared host
 *  (…/c/<subdomain>/, temporary until a product domain exists).
 *  The API then sits under that same prefix; root installs return ''. */
export function browserBasePath(pathname: string): string {
  const m = pathname.match(/^\/c\/[a-z0-9][a-z0-9-]*\//);
  return m ? m[0].slice(0, -1) : '';
}

// In a phone/PC browser the UI is served by dokkan-server itself, so the
// API is the same origin (+ company path when under /c/<sub>/).
// Vite dev (5173) still talks to the dev server.
const BROWSER_API =
  typeof window !== 'undefined' && window.location.port !== '5173'
    ? window.location.origin + browserBasePath(window.location.pathname)
    : 'http://127.0.0.1:8080';

export function apiUrl(): string {
  if (import.meta.env.VITE_API_URL) return import.meta.env.VITE_API_URL as string;
  if (NEEDS_SERVER_ADDRESS) return storedServerUrl();
  return IN_TAURI ? 'http://127.0.0.1:18080' : BROWSER_API;
}

/** Storage namespace per company server on the neutral Android app, so
 *  switching companies never mixes sessions, carts or queued sales.
 *  Desktop/web keep the legacy unscoped keys. */
export function storageScope(): string {
  if (NEEDS_SERVER_ADDRESS && storedServerUrl()) {
    return `.${encodeURIComponent(storedServerUrl())}`;
  }
  // Companies sharing one host under /c/<sub>/ must not share tokens,
  // caches or saved accounts with each other or with the root install.
  if (typeof window !== 'undefined' && browserBasePath(window.location.pathname)) {
    return `.${encodeURIComponent(window.location.origin + browserBasePath(window.location.pathname))}`;
  }
  return '';
}

export interface Tokens {
  access_token: string;
  refresh_token: string;
}

const accessKey = () => `cashier.access_token${storageScope()}`;
const refreshKey = () => `cashier.refresh_token${storageScope()}`;

export function storedTokens(): Tokens | null {
  const access = localStorage.getItem(accessKey());
  const refresh = localStorage.getItem(refreshKey());
  return access && refresh ? { access_token: access, refresh_token: refresh } : null;
}

export function storeTokens(tokens: Tokens) {
  localStorage.setItem(accessKey(), tokens.access_token);
  localStorage.setItem(refreshKey(), tokens.refresh_token);
}

export function clearTokens() {
  localStorage.removeItem(accessKey());
  localStorage.removeItem(refreshKey());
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
    return await fetch(`${apiUrl()}${path}`, { ...init, headers });
  } catch {
    // status 0 = network unreachable (offline). Callers decide: reads
    // fall back to cache, POS sales go to the outbox.
    throw new ApiError(0, 'لا يوجد اتصال بالخادم');
  }
}

// Master data the POS needs while offline. Reports/invoices/payments
// are never cached: stale money numbers are worse than an error.
const CACHEABLE = ['/me', '/branches', '/warehouses', '/parties', '/items', '/stock/positions'];
const cacheKey = (path: string) => `cashier.cache${storageScope()}.${path}`;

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
    if (key?.startsWith(`cashier.cache${storageScope()}.`)) keys.push(key);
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

const savedAccountsKey = () => `cashier.saved_accounts${storageScope()}`;

export function savedAccounts(): SavedAccount[] {
  try {
    const raw = localStorage.getItem(savedAccountsKey());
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
    localStorage.setItem(savedAccountsKey(), JSON.stringify([entry, ...rest].slice(0, 6)));
  } catch {
    // best-effort
  }
}

export function forgetAccount(email: string) {
  try {
    localStorage.setItem(
      savedAccountsKey(),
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
        window.dispatchEvent(new CustomEvent('cashier:offline-cache'));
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
  window.dispatchEvent(new CustomEvent('cashier:api-ok'));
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
