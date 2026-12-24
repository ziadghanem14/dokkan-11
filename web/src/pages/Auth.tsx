import logo from '../assets/logo.png';
import { useState } from 'react';
import { post, storeTokens, type Tokens } from '../api';
import { Field } from '../components/ui';

export default function Auth({ onAuthenticated }: { onAuthenticated: () => void }) {
  const [mode, setMode] = useState<'login' | 'register'>('login');
  const [companyName, setCompanyName] = useState('');
  const [email, setEmail] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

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
      storeTokens(tokens);
      onAuthenticated();
    } catch (err) {
      setError(err instanceof Error ? err.message : 'حصلت مشكلة، حاول تاني');
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="flex min-h-full">
      {/* Identity panel */}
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
            مخزنك وحساباتك
            <br />
            في مكان واحد
          </p>
          <p className="mt-4 max-w-md leading-relaxed text-brand-100/85">
            بيع واشتري وتابع الآجل والمخزون، بقيود محاسبية صحيحة شغالة
            تحت واجهة بسيطة، وتعرف ربحك الحقيقي في أي وقت.
          </p>
          <div className="mt-8 flex gap-6 border-t border-white/15 pt-6 text-sm">
            <div>
              <p className="text-xl font-bold text-amber2">متوسط متحرك</p>
              <p className="mt-0.5 text-brand-100/75">تكلفة وربح محسوبين صح</p>
            </div>
            <div>
              <p className="text-xl font-bold text-amber2">قيد مزدوج</p>
              <p className="mt-0.5 text-brand-100/75">ميزان مراجعة بيقفل دايمًا</p>
            </div>
            <div>
              <p className="text-xl font-bold text-amber2">عربي</p>
              <p className="mt-0.5 text-brand-100/75">واجهة RTL من أول شاشة</p>
            </div>
          </div>
        </div>
        <p className="text-sm text-brand-100/60">MVP Gaming Center — إدارة المحل والمخزن والحسابات</p>
        <div
          aria-hidden
          className="pointer-events-none absolute -bottom-32 -left-32 h-80 w-80 rounded-full border-[28px] border-white/5"
        />
      </aside>

      {/* Form panel */}
      <main className="flex flex-1 items-center justify-center p-6">
        <div className="w-full max-w-md">
          <div className="mb-8 flex items-center gap-3 lg:hidden">
            <img src={logo} alt="MVP Gaming Center" className="h-14 w-14 rounded-2xl bg-white object-contain p-1 shadow-card" />
            <span className="leading-tight">
              <span className="block text-2xl font-extrabold tracking-wide" dir="ltr">MVP</span>
              <span className="block text-xs font-semibold text-stone-500" dir="ltr">GAMING CENTER</span>
            </span>
          </div>

          <h1 className="text-2xl font-bold">
            {mode === 'login' ? 'أهلًا بيك تاني' : 'ابدأ إعداد المحل'}
          </h1>
          <p className="mt-1.5 text-sm text-stone-500">
            {mode === 'login'
              ? 'سجل دخولك عشان تكمل شغلك'
              : 'هنعملك الشركة والفرع والمخزن الرئيسي وحساب المالك مرة واحدة'}
          </p>

          <div className="mt-6 grid grid-cols-2 rounded-xl bg-stone-200/60 p-1 text-sm font-semibold">
            <button
              type="button"
              onClick={() => setMode('login')}
              className={`rounded-lg py-2 transition-colors ${mode === 'login' ? 'bg-white shadow-card' : 'text-stone-500'}`}
            >
              تسجيل دخول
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
            <Field label="كلمة السر">
              <input
                className="input"
                type="password"
                dir="ltr"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder="٨ حروف على الأقل"
                required
                minLength={8}
                autoComplete={mode === 'login' ? 'current-password' : 'new-password'}
              />
            </Field>

            {error && (
              <p className="rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">
                {error}
              </p>
            )}

            <button type="submit" className="btn-amber w-full !py-3 text-base" disabled={busy}>
              {busy ? 'جاري التنفيذ…' : mode === 'login' ? 'دخول' : 'إنشاء الشركة والدخول'}
            </button>
          </form>
        </div>
      </main>
    </div>
  );
}
