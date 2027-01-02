import { useEffect, useState } from 'react';
import { currentLang, setLang, type Lang } from '../i18n';

export default function LanguageToggle({ className = '' }: { className?: string }) {
  const [lang, setLocal] = useState<Lang>(() => currentLang());
  useEffect(() => {
    const on = () => setLocal(currentLang());
    window.addEventListener('cashier:lang', on);
    return () => window.removeEventListener('cashier:lang', on);
  }, []);
  return (
    <div className={`inline-flex overflow-hidden rounded-full border border-current/30 text-sm font-bold ${className}`} role="group" aria-label="Language / اللغة">
      {(['ar', 'en'] as Lang[]).map((l) => (
        <button
          key={l}
          type="button"
          aria-pressed={lang === l}
          onClick={() => setLang(l)}
          className={`px-3 py-1.5 ${lang === l ? 'bg-brand-700 text-white' : 'opacity-70'}`}
        >
          {l === 'ar' ? 'العربية' : 'English'}
        </button>
      ))}
    </div>
  );
}
