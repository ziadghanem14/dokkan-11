import logo from '../assets/logo.png';
import { KeyRound, LockOpen, Mail, X } from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import {
  NEEDS_SERVER_ADDRESS,
  activateWithCode,
  checkServerUrl,
  formatActivationCode,
  forgetAccount,
  post,
  savedAccounts,
  setServerUrl,
  storeTokens,
  storedServerUrl,
  type SavedAccount,
  type Tokens,
} from '../api';
import { BUILD } from '../build';
import LanguageToggle from '../components/LanguageToggle';

const roleLabel: Record<string, string> = {
  owner: 'مدير النظام',
  admin: 'مدير',
  cashier: 'أمين الصندوق',
  accountant: 'محاسب',
};

function normalizeDigits(value: string): string {
  return value
    .replace(/[٠-٩]/g, (d) => String('٠١٢٣٤٥٦٧٨٩'.indexOf(d)))
    .replace(/[۰-۹]/g, (d) => String('۰۱۲۳۴۵۶۷۸۹'.indexOf(d)))
    .replace(/\D/g, '');
}

/**
 * Sign-in in the classic shop-counter layout the owner asked for:
 * green welcome header, user list to pick from, secret field under it,
 * one big amber "دخول النظام" button, and a green bottom bar.
 */
export default function Auth({ onAuthenticated }: { onAuthenticated: () => void }) {
  const [accounts, setAccounts] = useState<SavedAccount[]>(() => savedAccounts());
  const [selectedEmail, setSelectedEmail] = useState<string>(() => accounts[0]?.email ?? '');
  const [mode, setMode] = useState<'accounts' | 'login' | 'register' | 'restore' | 'server' | 'activate'>(
    NEEDS_SERVER_ADDRESS && !storedServerUrl()
      ? 'activate'
      : accounts.length > 0
        ? 'accounts'
        : 'login',
  );
  const [serverUrl, setServerUrlInput] = useState(storedServerUrl());
  const [activationCode, setActivationCode] = useState('');
  const [usePin, setUsePin] = useState<boolean>(() => Boolean(accounts[0]?.has_pin));
  const [companyName, setCompanyName] = useState('');
  const [restoreUrl, setRestoreUrl] = useState('');
  const [restoreKey, setRestoreKey] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [pin, setPin] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const secretRef = useRef<HTMLInputElement>(null);

  const selected = useMemo(
    () => accounts.find((account) => account.email === selectedEmail) ?? accounts[0] ?? null,
    [accounts, selectedEmail],
  );

  function pickAccount(account: SavedAccount) {
    setSelectedEmail(account.email);
    setUsePin(Boolean(account.has_pin));
    setPin('');
    setPassword('');
    setError(null);
    secretRef.current?.focus();
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      if (mode === 'activate') {
        await activateWithCode(activationCode);
        const next = savedAccounts();
        setAccounts(next);
        setSelectedEmail(next[0]?.email ?? '');
        setUsePin(Boolean(next[0]?.has_pin));
        setMode(next.length > 0 ? 'accounts' : 'login');
        return;
      }
      if (mode === 'server') {
        const url = await checkServerUrl(serverUrl);
        setServerUrl(url);
        const next = savedAccounts();
        setAccounts(next);
        setSelectedEmail(next[0]?.email ?? '');
        setUsePin(Boolean(next[0]?.has_pin));
        setMode(next.length > 0 ? 'accounts' : 'login');
        return;
      }
      let tokens: Tokens;
      if (mode === 'accounts') {
        if (!selected) return;
        tokens = usePin
          ? await post<Tokens>('/auth/pin-login', { email: selected.email, pin })
          : await post<Tokens>('/auth/login', { email: selected.email, password });
      } else if (mode === 'login') {
        tokens = await post<Tokens>('/auth/login', { email, password });
      } else if (mode === 'restore') {
        await post('/backup/restore-from-cloud', { url: restoreUrl, key: restoreKey });
        setMode('login');
        setError('استُعيدت البيانات من النسخة الاحتياطية، سجّل الدخول بحسابك');
        return;
      } else {
        tokens = await post<Tokens>('/auth/register-company', {
          company_name: companyName,
          email,
          password,
        });
      }
      storeTokens(tokens);
      onAuthenticated();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'حدثت مشكلة، حاول مرة أخرى');
      setPin('');
      setPassword('');
      secretRef.current?.focus();
    } finally {
      setBusy(false);
    }
  }

  const secretReady =
    mode === 'accounts'
      ? usePin
        ? pin.length >= 4
        : password.length > 0
      : mode === 'activate'
        ? activationCode.replace(/[^A-Za-z0-9]/g, '').length === 12
        : mode === 'server'
          ? serverUrl.trim().length > 0
        : mode === 'restore'
          ? restoreUrl.trim().length > 0 && restoreKey.length >= 16
        : email.length > 0 && password.length > 0 && (mode === 'login' || companyName.length > 0);

  return (
    <div className="flex min-h-full flex-col bg-paper">
      <header className="relative overflow-hidden bg-gradient-to-l from-brand-800 via-brand-700 to-brand-600 px-6 py-6 text-white sm:px-10">
        <div className="mx-auto flex max-w-5xl flex-wrap items-center gap-3 sm:gap-5">
          <img
            src={logo}
            alt="Cashier"
            className="h-14 w-14 shrink-0 rounded-3xl sm:h-20 sm:w-20 bg-white object-contain p-1.5 shadow-lg"
          />
          <div>
            <h1 className="text-3xl font-extrabold leading-tight sm:text-5xl">أهلًا وسهلًا</h1>
            <p className="mt-1 text-base text-brand-100/90 sm:text-lg">
              Cashier
            </p>
          </div>
          <span className="ms-auto flex items-center gap-3">
            <LanguageToggle className="text-white" />
            <span className="hidden text-xs font-semibold text-brand-100/60 sm:block" dir="ltr">
              {BUILD}
            </span>
          </span>
        </div>
        <div
          aria-hidden
          className="pointer-events-none absolute -bottom-24 -left-16 h-56 w-56 rounded-full border-[22px] border-white/5"
        />
      </header>

      <main className="flex flex-1 items-start justify-center p-5 pt-8 sm:items-center sm:p-8">
        <form onSubmit={submit} className="w-full max-w-5xl">
          {error && (
            <p className="mx-auto mb-5 max-w-2xl rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-center font-semibold text-brick">
              {error}
            </p>
          )}
          <div className="grid items-stretch gap-6 md:grid-cols-[1fr_300px]">
            <section className="rounded-3xl border border-stone-200 bg-white p-5 shadow-card sm:p-6">
              {mode === 'accounts' ? (
                <>
                  <span className="mb-2 block text-lg font-extrabold">اختر المستخدم</span>
                  <div
                    role="listbox"
                    aria-label="المستخدمون على هذا الجهاز"
                    className="h-44 overflow-y-auto rounded-xl border-2 border-stone-300 bg-white"
                  >
                    {accounts.map((account) => {
                      const active = selected?.email === account.email;
                      return (
                        <div
                          key={account.email}
                          className={`flex items-center gap-2 px-3 py-2 ${
                            active ? 'bg-blue-600 text-white' : 'hover:bg-stone-100'
                          }`}
                        >
                          <button
                            type="button"
                            role="option"
                            aria-selected={active}
                            onClick={() => pickAccount(account)}
                            className="min-w-0 flex-1 text-right"
                          >
                            <span className="block truncate text-lg font-bold leading-snug">
                              {account.name}
                            </span>
                            <span
                              className={`block text-[13px] leading-snug ${
                                active ? 'text-blue-100' : 'text-stone-500'
                              }`}
                            >
                              {roleLabel[account.role] ?? account.role}
                              {account.has_pin ? ' · بالرقم السري' : ' · بكلمة المرور'}
                            </span>
                          </button>
                          <button
                            type="button"
                            aria-label={`إزالة حساب ${account.name} من هذا الجهاز`}
                            title="إزالة من هذا الجهاز"
                            className={active ? 'text-blue-200 hover:text-white' : 'text-stone-300 hover:text-brick'}
                            onClick={() => {
                              forgetAccount(account.email);
                              const next = savedAccounts();
                              setAccounts(next);
                              if (next.length === 0) setMode('login');
                              else if (selectedEmail === account.email) pickAccount(next[0]);
                            }}
                          >
                            <X size={16} />
                          </button>
                        </div>
                      );
                    })}
                  </div>

                  <label className="mb-2 mt-5 block text-lg font-extrabold" htmlFor="auth-secret">
                    {usePin ? 'الرقم السري' : 'كلمة المرور'}
                  </label>
                  {usePin ? (
                    <input
                      id="auth-secret"
                      ref={secretRef}
                      className="input !py-3 text-center text-2xl font-extrabold tracking-[0.5em]"
                      dir="ltr"
                      type="password"
                      inputMode="numeric"
                      autoComplete="one-time-code"
                      maxLength={6}
                      value={pin}
                      onChange={(e) => setPin(normalizeDigits(e.target.value).slice(0, 6))}
                      placeholder="••••"
                      autoFocus
                    />
                  ) : (
                    <input
                      id="auth-secret"
                      ref={secretRef}
                      className="input !py-3 text-center text-lg"
                      dir="ltr"
                      type="password"
                      autoComplete="current-password"
                      value={password}
                      onChange={(e) => setPassword(e.target.value)}
                      placeholder="••••••••"
                      autoFocus
                    />
                  )}
                  {selected?.has_pin && (
                    <button
                      type="button"
                      className="btn-ghost mt-3 text-sm"
                      onClick={() => {
                        setUsePin((current) => !current);
                        setPin('');
                        setPassword('');
                        setError(null);
                        secretRef.current?.focus();
                      }}
                    >
                      <KeyRound size={15} />
                      {usePin
                        ? 'الدخول بكلمة المرور بدلًا من الرقم السري'
                        : 'الدخول بالرقم السري بدلًا من كلمة المرور'}
                    </button>
                  )}
                </>
              ) : (
                <>
                  <h2 className="text-lg font-extrabold">
                    {mode === 'activate' ? 'كود تفعيل الشركة' : mode === 'server' ? 'عنوان خادم الشركة' : mode === 'login' ? 'الدخول بحساب آخر' : mode === 'restore' ? 'استعادة البيانات من النسخة الاحتياطية' : 'إنشاء محل جديد'}
                  </h2>
                  <div className="mt-4 space-y-4">
                    {mode === 'register' && (
                      <div>
                        <label className="mb-1.5 block font-bold" htmlFor="auth-company">
                          اسم المحل
                        </label>
                        <input
                          id="auth-company"
                          className="input !py-3"
                          value={companyName}
                          onChange={(e) => setCompanyName(e.target.value)}
                          placeholder="مثال: سوبر ماركت النور"
                          required
                        />
                      </div>
                    )}
                    {mode === 'activate' ? (
                      <>
                        <div>
                          <input
                            id="auth-activation-code" aria-label="كود تفعيل الشركة"
                            className="input !py-3 text-center text-lg font-extrabold tracking-widest"
                            dir="ltr"
                            autoCapitalize="characters"
                            autoCorrect="off"
                            autoComplete="off"
                            value={activationCode}
                            onChange={(e) => setActivationCode(formatActivationCode(e.target.value))}
                            placeholder="XXXX-XXXX-XXXX"
                            required
                            autoFocus
                          />
                        </div>
                        <button type="button" className="text-sm font-bold text-stone-400 underline" onClick={() => { setServerUrlInput(storedServerUrl()); setMode('server'); setError(null); }}>
                          عنوان الخادم يدويًا
                        </button>
                      </>
                    ) : mode === 'server' ? (
                      <>
                        <div>
                          <label className="mb-1.5 block font-bold" htmlFor="auth-server-url">
                            عنوان خادم الشركة
                          </label>
                          <input
                            id="auth-server-url"
                            className="input !py-3"
                            dir="ltr"
                            inputMode="url"
                            autoCapitalize="none"
                            autoCorrect="off"
                            value={serverUrl}
                            onChange={(e) => setServerUrlInput(e.target.value)}
                            placeholder="company.example.com"
                            required
                            autoFocus
                          />
                        </div>
                      </>
                    ) : mode === 'restore' ? (
                      <>
                        <div>
                          <label className="mb-1.5 block font-bold" htmlFor="auth-restore-url">
                            رابط الخادم
                          </label>
                          <input
                            id="auth-restore-url"
                            className="input !py-3"
                            dir="ltr"
                            value={restoreUrl}
                            onChange={(e) => setRestoreUrl(e.target.value)}
                            placeholder="https://company.example.com"
                            required
                          />
                        </div>
                        <div>
                          <label className="mb-1.5 block font-bold" htmlFor="auth-restore-key">
                            مفتاح المزامنة
                          </label>
                          <input
                            id="auth-restore-key"
                            className="input !py-3"
                            dir="ltr"
                            value={restoreKey}
                            onChange={(e) => setRestoreKey(e.target.value)}
                            placeholder="المفتاح الذي ضبطته في إعدادات المزامنة"
                            required
                          />
                        </div>
                      </>
                    ) : (
                      <>
                    <div>
                      <label className="mb-1.5 block font-bold" htmlFor="auth-email">
                        البريد الإلكتروني
                      </label>
                      <input
                        id="auth-email"
                        className="input !py-3"
                        type="email"
                        dir="ltr"
                        value={email}
                        onChange={(e) => setEmail(e.target.value)}
                        placeholder="you@shop.com"
                        required
                        autoComplete="email"
                        autoFocus
                      />
                    </div>
                    <div>
                      <label className="mb-1.5 block font-bold" htmlFor="auth-password">
                        كلمة المرور
                      </label>
                      <input
                        id="auth-password"
                        className="input !py-3"
                        type="password"
                        dir="ltr"
                        value={password}
                        onChange={(e) => setPassword(e.target.value)}
                        placeholder="••••••••"
                        required
                        autoComplete={mode === 'register' ? 'new-password' : 'current-password'}
                      />
                    </div>
                      </>
                    )}
                  </div>
                  {accounts.length > 0 && (
                    <button
                      type="button"
                      className="btn-ghost mt-4 text-sm"
                      onClick={() => {
                        setMode('accounts');
                        setError(null);
                      }}
                    >
                      الرجوع إلى قائمة المستخدمين
                    </button>
                  )}
                </>
              )}
            </section>

            <button
              type="submit"
              disabled={busy || !secretReady}
              className="flex min-h-[52px] items-center justify-center gap-2 self-start rounded-2xl bg-[#0f766e] px-6 py-3 text-white shadow-card transition hover:bg-[#115e59] active:scale-[0.99] disabled:cursor-not-allowed disabled:opacity-75"
            >
              <LockOpen size={20} strokeWidth={2} />
              <span className="text-lg font-extrabold">{busy ? 'جارٍ التنفيذ…' : mode === 'activate' ? 'تفعيل' : mode === 'server' ? 'التحقق والحفظ' : mode === 'restore' ? 'استعادة البيانات' : 'دخول النظام'}</span>
            </button>
          </div>
        </form>
      </main>

      <footer className="bg-brand-700 px-4 py-3 text-white sm:px-6">
        <div className="mx-auto flex max-w-5xl flex-wrap items-center gap-2">
          {mode !== 'server' && mode !== 'activate' && (
          <button
            type="button"
            className="flex items-center gap-2 rounded-xl bg-white px-5 py-2.5 font-extrabold text-brand-800 transition hover:bg-brand-50"
            onClick={() => {
              setMode('login');
              setEmail('');
              setPassword('');
              setError(null);
            }}
          >
            <Mail size={17} />
            حساب آخر
          </button>
          )}
          {NEEDS_SERVER_ADDRESS && mode !== 'server' && mode !== 'activate' && (
            <button
              type="button"
              className="flex items-center gap-2 rounded-xl bg-white/15 px-5 py-2.5 font-extrabold text-white transition hover:bg-white/25"
              onClick={() => {
                setActivationCode('');
                setMode('activate');
                setError(null);
              }}
            >
              تفعيل شركة أخرى
            </button>
          )}
          {accounts.length === 0 && mode !== 'restore' && mode !== 'server' && mode !== 'activate' && !NEEDS_SERVER_ADDRESS && (
            <button
              type="button"
              className="flex items-center gap-2 rounded-xl bg-white/15 px-5 py-2.5 font-extrabold text-white transition hover:bg-white/25"
              onClick={() => {
                setMode('restore');
                setError(null);
              }}
            >
              استعادة من النسخة الاحتياطية
            </button>
          )}
          {accounts.length === 0 && mode !== 'register' && mode !== 'server' && mode !== 'activate' && !NEEDS_SERVER_ADDRESS && (
            <button
              type="button"
              className="flex items-center gap-2 rounded-xl bg-[#0f766e] px-5 py-2.5 font-extrabold text-white transition hover:bg-[#115e59]"
              onClick={() => {
                setMode('register');
                setError(null);
              }}
            >
              إنشاء محل جديد
            </button>
          )}
        </div>
      </footer>
    </div>
  );
}
