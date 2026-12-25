import logo from '../assets/logo.png';
import { Delete, KeyRound, Mail, X } from 'lucide-react';
import { useState } from 'react';
import {
  forgetAccount,
  post,
  savedAccounts,
  storeTokens,
  type SavedAccount,
  type Tokens,
} from '../api';
import { Field } from '../components/ui';

const roleLabel: Record<string, string> = {
  owner: 'المالك',
  admin: 'مدير',
  cashier: 'أمين الصندوق',
  accountant: 'محاسب',
};

export default function Auth({ onAuthenticated }: { onAuthenticated: () => void }) {
  const [accounts, setAccounts] = useState<SavedAccount[]>(() => savedAccounts());
  const [selected, setSelected] = useState<SavedAccount | null>(null);
  const [mode, setMode] = useState<'accounts' | 'login' | 'register'>(
    accounts.length > 0 ? 'accounts' : 'login',
  );
  const [companyName, setCompanyName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [pin, setPin] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function finish(tokens: Tokens) {
    storeTokens(tokens);
    onAuthenticated();
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const tokens =
        mode === 'login'
          ? await post<Tokens>('/auth/login', { email, password })
          : await post<Tokens>('/auth/register-company', {
              company_name: companyName,
              email,
              password,
            });
      await finish(tokens);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'حدثت مشكلة، حاول مرة أخرى');
    } finally {
      setBusy(false);
    }
  }

  async function submitPin(value: string) {
    if (!selected || value.length < 4) return;
    setBusy(true);
    setError(null);
    try {
      const tokens = await post<Tokens>('/auth/pin-login', {
        email: selected.email,
        pin: value,
      });
      await finish(tokens);
    } catch (err) {
      setPin('');
      setError(err instanceof Error ? err.message : 'حدثت مشكلة، حاول مرة أخرى');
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

  function pickAccount(account: SavedAccount) {
    setError(null);
    setPin('');
    if (account.has_pin) {
      setSelected(account);
    } else {
      setEmail(account.email);
      setMode('login');
    }
  }

  return (
    <div className="flex min-h-full">
      <aside className="relative hidden w-[42%] flex-col justify-between overflow-hidden bg-brand-800 p-10 text-white lg:flex">
        <div className="flex items-center gap-3">
          <img src={logo} alt="MVP Gaming Center" className="h-14 w-14 rounded-2xl bg-white object-contain p-1" />
          <span className="leading-tight">
            <span className="block text-2xl font-extrabold tracking-wide" dir="ltr">MVP</span>
            <span className="block text-xs font-semibold text-brand-100/70" dir="ltr">GAMING CENTER</span>
          </span>
        </div>
        <div>
          <p className="text-4xl font-bold leading-snug">
            مخزونك وحساباتك
            <br />
            في مكان واحد
          </p>
          <p className="mt-4 max-w-md leading-relaxed text-brand-100/85">
            بِع واشترِ وتابِع البيع الآجل والمخزون، بقيود محاسبية صحيحة تعمل
            خلف واجهة بسيطة، واعرف ربحك الحقيقي في أي وقت.
          </p>
          <div className="mt-8 flex gap-6 border-t border-white/15 pt-6 text-sm">
            <div>
              <p className="text-xl font-bold text-amber2">متوسط متحرك</p>
              <p className="mt-0.5 text-brand-100/75">تكلفة وربح محسوبان بدقة</p>
            </div>
            <div>
              <p className="text-xl font-bold text-amber2">قيد مزدوج</p>
              <p className="mt-0.5 text-brand-100/75">ميزان مراجعة متوازن دائمًا</p>
            </div>
            <div>
              <p className="text-xl font-bold text-amber2">عربي</p>
              <p className="mt-0.5 text-brand-100/75">واجهة عربية من أول شاشة</p>
            </div>
          </div>
        </div>
        <p className="text-sm text-brand-100/60">MVP Gaming Center — إدارة المحل والمخزون والحسابات</p>
        <div
          aria-hidden
          className="pointer-events-none absolute -bottom-32 -left-32 h-80 w-80 rounded-full border-[28px] border-white/5"
        />
      </aside>

      <main className="flex flex-1 items-center justify-center p-6">
        <div className="w-full max-w-md">
          <div className="mb-8 flex items-center gap-3 lg:hidden">
            <img src={logo} alt="MVP Gaming Center" className="h-14 w-14 rounded-2xl bg-white object-contain p-1 shadow-card" />
            <span className="leading-tight">
              <span className="block text-2xl font-extrabold tracking-wide" dir="ltr">MVP</span>
              <span className="block text-xs font-semibold text-stone-500" dir="ltr">GAMING CENTER</span>
            </span>
          </div>

          {mode === 'accounts' && !selected && (
            <>
              <h1 className="text-2xl font-bold">من يعمل الآن؟</h1>
              <p className="mt-1.5 text-sm text-stone-500">
                اختر حسابك، وإن كنت قد فعّلت الرقم السري فلن تحتاج إلا إليه.
              </p>
              <div className="mt-6 space-y-3">
                {accounts.map((account) => (
                  <div
                    key={account.email}
                    className="flex items-center gap-3 rounded-2xl border border-stone-200 bg-white p-3 shadow-card transition-colors hover:border-brand-500"
                  >
                    <button
                      onClick={() => pickAccount(account)}
                      className="flex flex-1 items-center gap-3 text-right"
                    >
                      <span className="flex h-12 w-12 shrink-0 items-center justify-center rounded-full bg-brand-700 text-lg font-extrabold text-white">
                        {(account.name || account.email).trim().charAt(0).toUpperCase()}
                      </span>
                      <span className="min-w-0">
                        <span className="block truncate font-bold">{account.name}</span>
                        <span className="block text-[13px] text-stone-500">
                          {roleLabel[account.role] ?? account.role}
                          {account.has_pin ? ' · دخول بالرقم السري' : ' · دخول بكلمة المرور'}
                        </span>
                      </span>
                    </button>
                    <button
                      aria-label={`إزالة حساب ${account.name} من هذا الجهاز`}
                      title="إزالة من هذا الجهاز"
                      className="text-stone-300 hover:text-brick"
                      onClick={() => {
                        forgetAccount(account.email);
                        const next = savedAccounts();
                        setAccounts(next);
                        if (next.length === 0) setMode('login');
                      }}
                    >
                      <X size={17} />
                    </button>
                  </div>
                ))}
              </div>
              <button
                className="btn-ghost mt-5 w-full"
                onClick={() => {
                  setEmail('');
                  setMode('login');
                }}
              >
                <Mail size={16} />
                الدخول بحساب آخر
              </button>
            </>
          )}

          {mode === 'accounts' && selected && (
            <>
              <div className="flex flex-col items-center text-center">
                <span className="flex h-16 w-16 items-center justify-center rounded-full bg-brand-700 text-2xl font-extrabold text-white">
                  {(selected.name || selected.email).trim().charAt(0).toUpperCase()}
                </span>
                <h1 className="mt-3 text-2xl font-bold">{selected.name}</h1>
                <p className="mt-1 text-sm text-stone-500">أدخل الرقم السري المكوّن من 4 إلى 6 أرقام</p>
                <div className="mt-5 flex gap-2" dir="ltr" aria-label={`أدخلت ${pin.length} أرقام`}>
                  {[0, 1, 2, 3, 4, 5].map((i) => (
                    <span
                      key={i}
                      className={`h-3.5 w-3.5 rounded-full border-2 ${
                        i < pin.length ? 'border-brand-700 bg-brand-700' : 'border-stone-300'
                      } ${i >= 4 && pin.length <= i ? 'opacity-40' : ''}`}
                    />
                  ))}
                </div>
              </div>
              {error && (
                <p className="mt-5 rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-center text-sm font-medium text-brick">
                  {error}
                </p>
              )}
              <div className="mx-auto mt-6 grid max-w-[260px] grid-cols-3 gap-2" dir="ltr">
                {['1', '2', '3', '4', '5', '6', '7', '8', '9'].map((digit) => (
                  <button
                    key={digit}
                    onClick={() => pressDigit(digit)}
                    disabled={busy}
                    className="rounded-2xl border border-stone-200 bg-white py-3.5 text-xl font-bold shadow-card transition-colors hover:border-brand-500 active:bg-brand-50 disabled:opacity-50"
                  >
                    {digit}
                  </button>
                ))}
                <button
                  onClick={() => setPin((current) => current.slice(0, -1))}
                  disabled={busy || pin.length === 0}
                  aria-label="حذف آخر رقم"
                  className="flex items-center justify-center rounded-2xl border border-stone-200 bg-white py-3.5 shadow-card transition-colors hover:border-brand-500 disabled:opacity-40"
                >
                  <Delete size={20} />
                </button>
                <button
                  onClick={() => pressDigit('0')}
                  disabled={busy}
                  className="rounded-2xl border border-stone-200 bg-white py-3.5 text-xl font-bold shadow-card transition-colors hover:border-brand-500 active:bg-brand-50 disabled:opacity-50"
                >
                  0
                </button>
                <button
                  onClick={() => void submitPin(pin)}
                  disabled={busy || pin.length < 4}
                  className="rounded-2xl bg-brand-700 py-3.5 text-base font-bold text-white shadow-card transition-colors hover:bg-brand-800 disabled:opacity-40"
                >
                  {busy ? '…' : 'دخول'}
                </button>
              </div>
              <div className="mt-6 flex flex-col items-center gap-1">
                <button
                  className="btn-ghost text-sm"
                  onClick={() => {
                    setEmail(selected.email);
                    setSelected(null);
                    setMode('login');
                  }}
                >
                  <KeyRound size={15} />
                  الدخول بكلمة المرور بدلًا من الرقم السري
                </button>
                <button
                  className="btn-ghost text-sm"
                  onClick={() => {
                    setSelected(null);
                    setPin('');
                    setError(null);
                  }}
                >
                  اختيار حساب آخر
                </button>
              </div>
            </>
          )}

          {mode !== 'accounts' && (
            <>
              <h1 className="text-2xl font-bold">
                {mode === 'login' ? 'مرحبًا بعودتك' : 'ابدأ إعداد المحل'}
              </h1>
              <p className="mt-1.5 text-sm text-stone-500">
                {mode === 'login'
                  ? 'سجّل الدخول لمتابعة عملك، وستبقى مسجلًا على هذا الجهاز.'
                  : 'سننشئ الشركة والفرع والمخزن الرئيسي وحساب المالك مرة واحدة.'}
              </p>

              <div className="mt-6 grid grid-cols-2 rounded-xl bg-stone-200/60 p-1 text-sm font-semibold">
                <button
                  type="button"
                  onClick={() => setMode('login')}
                  className={`rounded-lg py-2 transition-colors ${mode === 'login' ? 'bg-white shadow-card' : 'text-stone-500'}`}
                >
                  تسجيل الدخول
                </button>
                <button
                  type="button"
                  onClick={() => setMode('register')}
                  className={`rounded-lg py-2 transition-colors ${mode === 'register' ? 'bg-white shadow-card' : 'text-stone-500'}`}
                >
                  شركة جديدة
                </button>
              </div>

              <form onSubmit={submit} className="mt-6 space-y-4">
                {mode === 'register' && (
                  <Field label="اسم الشركة / المحل">
                    <input
                      className="input"
                      value={companyName}
                      onChange={(e) => setCompanyName(e.target.value)}
                      placeholder="مثال: سوبر ماركت النور"
                      required
                    />
                  </Field>
                )}
                <Field label="البريد الإلكتروني">
                  <input
                    className="input"
                    type="email"
                    dir="ltr"
                    value={email}
                    onChange={(e) => setEmail(e.target.value)}
                    placeholder="you@shop.com"
                    required
                    autoComplete="email"
                  />
                </Field>
                <Field label="كلمة المرور">
                  <input
                    className="input"
                    type="password"
                    dir="ltr"
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    placeholder="8 أحرف على الأقل"
                    required
                    minLength={8}
                    autoComplete={mode === 'login' ? 'current-password' : 'new-password'}
                    autoFocus={Boolean(email)}
                  />
                </Field>

                {error && (
                  <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">
                    {error}
                  </p>
                )}

                <button type="submit" className="btn-amber w-full !py-3 text-base" disabled={busy}>
                  {busy ? 'جارٍ التنفيذ…' : mode === 'login' ? 'دخول' : 'إنشاء الشركة والدخول'}
                </button>
              </form>
              {accounts.length > 0 && (
                <button className="btn-ghost mt-4 w-full" onClick={() => setMode('accounts')}>
                  العودة إلى الحسابات المحفوظة على هذا الجهاز
                </button>
              )}
            </>
          )}
        </div>
      </main>
    </div>
  );
}
