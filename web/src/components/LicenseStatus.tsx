import { useEffect, useState } from 'react';
import { get, post } from '../api';

export interface LicenseInfo {
  configured: boolean;
  status: 'active' | 'trial' | 'grace' | 'read_only';
  plan?: string;
  end_date?: string | null;
  grace_end?: string | null;
}

const LABEL: Record<LicenseInfo['status'], string> = {
  active: 'الاشتراك نشط',
  trial: 'تجربة',
  grace: 'فترة سماح',
  read_only: 'قراءة فقط',
};

export function useLicense() {
  const [license, setLicense] = useState<LicenseInfo | null>(null);
  useEffect(() => {
    get<LicenseInfo>('/license/status').then(setLicense).catch(() => setLicense(null));
  }, []);
  return { license, setLicense };
}

/** Small strip shown only in grace / read-only. */
export function LicenseBanner() {
  const { license } = useLicense();
  if (!license?.configured || (license.status !== 'grace' && license.status !== 'read_only')) {
    return null;
  }
  return (
    <div className="mx-auto max-w-[1600px] px-4 pt-3 lg:px-8" role="alert">
      <div className="rounded-xl border border-amber-500/40 bg-amber-500/10 px-4 py-2.5 text-sm font-bold">
        {license.status === 'grace'
          ? `انتهى الاشتراك، فترة سماح حتى ${license.grace_end ?? ''}`
          : 'انتهى الاشتراك، قراءة وتقارير فقط حتى التجديد'}
      </div>
    </div>
  );
}

export function LicenseSection() {
  const { license, setLicense } = useLicense();
  const [busy, setBusy] = useState(false);
  if (!license?.configured) return null;
  const refresh = async () => {
    setBusy(true);
    try {
      setLicense(await post<LicenseInfo>('/license/refresh', {}));
    } catch {
      // keep last known status
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="card p-5">
      <h2 className="mb-3 font-bold">الاشتراك</h2>
      <div className="flex flex-wrap items-center gap-3">
        <span className="badge">{LABEL[license.status]}</span>
        {license.end_date && (
          <span className="text-sm text-stone-500">
            {license.status === 'grace'
              ? `فترة سماح حتى ${license.grace_end ?? ''}`
              : `حتى ${license.end_date}`}
          </span>
        )}
        <button className="btn-outline !py-1.5 text-[13px]" disabled={busy} onClick={() => void refresh()}>
          تحديث الحالة
        </button>
      </div>
    </section>
  );
}
