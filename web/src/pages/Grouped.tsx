import { Plus, X } from 'lucide-react';
import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { money } from '../format';
import { useSession } from '../context';
import Cheques from './Cheques';
import Expenses from './Expenses';
import Installments from './Installments';
import InvoiceBuilder from './InvoiceBuilder';
import Items from './Items';
import Parties from './Parties';
import Payments from './Payments';
import { ItemMovementTab } from './Reports';
import SalesHistory from './SalesHistory';
import Shift from './Shift';
import Stock from './Stock';

export interface TabDef {
  id: string;
  label: string;
  visible: boolean;
  content: ReactNode;
}

/** Tab bar in the same style as Reports, wrapping on small screens. */
export function Tabs({ tabs, initialTab }: { tabs: TabDef[]; initialTab?: string }) {
  const visible = tabs.filter((tab) => tab.visible);
  const [active, setActive] = useState(initialTab ?? '');
  // If the active tab disappears (permission revoked, advanced mode
  // turned off), fall back to the first visible tab instead of a blank.
  const current = visible.find((tab) => tab.id === active) ?? visible[0];
  if (!current) {
    return (
      <p className="card p-5 text-sm text-stone-500">
        لا يوجد شيء متاح هنا بصلاحياتك الحالية، أو أن ما تبحث عنه في الوضع المتقدم
        (الإعدادات ← النسخ والمزامنة والتحديثات).
      </p>
    );
  }
  return (
    <div>
      {visible.length > 1 && (
        <div className="tab-bar mb-3 flex lg:mb-1.5 flex-wrap gap-1 rounded-2xl bg-stone-200/60 p-1 text-sm font-semibold sm:inline-flex lg:rounded-full lg:bg-transparent lg:p-0 lg:text-[13px]">
          {visible.map((tab) => (
            <button
              key={tab.id}
              onClick={() => setActive(tab.id)}
              className={`tab-btn rounded-xl px-4 py-1.5 transition-colors lg:rounded-full lg:px-3.5 lg:py-1 ${current.id === tab.id ? 'tab-active bg-white shadow-card' : 'text-stone-500 lg:hover:bg-stone-100'}`}
              aria-current={current.id === tab.id ? 'page' : undefined}
            >
              {tab.label}
            </button>
          ))}
        </div>
      )}
      {current.content}
    </div>
  );
}

function useHasPermission() {
  const session = useSession();
  const permissions = session.me.permissions;
  return (...keys: string[]) => !permissions || keys.some((key) => permissions.includes(key));
}

export function PosPage({ initialTab }: { initialTab?: string }) {
  const has = useHasPermission();
  return (
    <Tabs
      initialTab={initialTab}
      tabs={[
        { id: 'sale', label: 'بيع', visible: has('sell'), content: <MultiInvoice kind="sale" /> },
        {
          id: 'history',
          label: 'سجل المبيعات',
          visible: has('sales_history'),
          content: <SalesHistory />,
        },
      ]}
    />
  );
}

export function GoodsPage({ initialTab }: { initialTab?: string }) {
  const has = useHasPermission();
  return (
    <Tabs
      initialTab={initialTab}
      tabs={[
        { id: 'items', label: 'الأصناف', visible: has('items'), content: <Items /> },
        { id: 'stock', label: 'المخزون والجرد', visible: has('stock'), content: <Stock /> },
        {
          id: 'movement',
          label: 'حركة صنف',
          visible: has('reports', 'stock'),
          content: <ItemMovementTab />,
        },
      ]}
    />
  );
}

export function MoneyPage({ initialTab }: { initialTab?: string }) {
  const has = useHasPermission();
  return (
    <Tabs
      initialTab={initialTab}
      tabs={[
        { id: 'shift', label: 'الوردية والدرج', visible: has('shift'), content: <Shift /> },
        { id: 'expenses', label: 'المصروفات', visible: has('expenses'), content: <Expenses /> },
        {
          id: 'payments',
          label: 'سندات قبض وصرف',
          visible: has('payments'),
          content: <Payments />,
        },
        {
          id: 'parties',
          label: 'العملاء والموردون',
          visible: has('parties'),
          content: <Parties />,
        },
        {
          id: 'cheques',
          label: 'الشيكات',
          visible: has('cheques'),
          content: <Cheques />,
        },
        {
          id: 'installments',
          label: 'الأقساط',
          visible: has('installments'),
          content: <Installments />,
        },
      ]}
    />
  );
}



/** Pastel tints for held-invoice cards on desktop, one per invoice. */
const HELD_TINTS = [
  { bg: '#ecfdf5', border: '#a7f3d0', dot: '#059669', bgDark: '#122a22', borderDark: '#1d4034' },
  { bg: '#fff7ed', border: '#fed7aa', dot: '#ea580c', bgDark: '#2b2118', borderDark: '#4a3421' },
  { bg: '#f5f3ff', border: '#ddd6fe', dot: '#7c3aed', bgDark: '#221d33', borderDark: '#372e52' },
  { bg: '#eff6ff', border: '#bfdbfe', dot: '#2563eb', bgDark: '#16222f', borderDark: '#24384d' },
  { bg: '#fdf2f8', border: '#fbcfe8', dot: '#db2777', bgDark: '#2b1a24', borderDark: '#472a3a' },
  { bg: '#fefce8', border: '#fde68a', dot: '#ca8a04', bgDark: '#2a2513', borderDark: '#453d1e' },
];

interface OpenInvoice {
  id: number;
  count: number;
  total: string;
}

/**
 * Several invoices open at once (a customer deciding while another is
 * being served): each tab keeps its own cart mounted, switching never
 * loses a line. A submitted invoice closes its tab after the success
 * popup; the last remaining tab just clears for the next sale.
 */
export function MultiInvoice({ kind }: { kind: 'sale' | 'purchase' }) {
  const nextId = useRef(2);
  const [tabs, setTabs] = useState<OpenInvoice[]>([{ id: 1, count: 0, total: '0' }]);
  const [active, setActive] = useState(1);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key === 'F4') {
        event.preventDefault();
        addTabRef.current();
      } else if (event.ctrlKey && event.key === 'Tab') {
        event.preventDefault();
        cycleRef.current(event.shiftKey ? -1 : 1);
      }
    }
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  function addTab() {
    if (tabs.length >= 6) return;
    const id = nextId.current++;
    setTabs((current) => [...current, { id, count: 0, total: '0' }]);
    setActive(id);
  }

  const addTabRef = useRef(addTab);
  addTabRef.current = addTab;
  const cycleRef = useRef((_dir: number) => {});
  cycleRef.current = (dir: number) => {
    const index = tabs.findIndex((t) => t.id === active);
    const next = tabs[(index + dir + tabs.length) % tabs.length];
    if (next) setActive(next.id);
  };

  function closeTab(id: number, confirmFirst: boolean) {
    const tab = tabs.find((t) => t.id === id);
    if (confirmFirst && tab && tab.count > 0) {
      if (!window.confirm('هذه الفاتورة فيها أصناف لم تُسجَّل بعد. هل تريد إغلاقها وحذف ما فيها؟')) return;
    }
    setTabs((current) => {
      const next = current.filter((t) => t.id !== id);
      return next.length > 0 ? next : [{ id: nextId.current++, count: 0, total: '0' }];
    });
    if (active === id) {
      const remaining = tabs.filter((t) => t.id !== id);
      if (remaining.length > 0) setActive(remaining[remaining.length - 1].id);
    }
  }

  return (
    <div>
      <div className="mb-3 flex flex-wrap items-center gap-2 lg:mb-2 lg:items-center lg:gap-2">
        {tabs.map((tab, index) => {
          const tint = HELD_TINTS[index % HELD_TINTS.length];
          const isActive = active === tab.id;
          return (
          <div
            key={tab.id}
            style={
              {
                '--held-bg': tint.bg,
                '--held-border': tint.border,
                '--held-dot': tint.dot,
                '--held-bg-dark': tint.bgDark,
                '--held-border-dark': tint.borderDark,
              } as CSSProperties
            }
            className={`held-invoice relative flex items-center gap-2 rounded-xl border px-3 py-1.5 text-sm font-bold transition-colors lg:rounded-full lg:px-3 lg:py-1.5 lg:text-[13px] ${
              isActive
                ? 'held-invoice-active border-brand-700 bg-brand-700 text-white'
                : 'border-stone-300 bg-white text-stone-600 hover:border-brand-500'
            }`}
          >
            <button
              onClick={() => setActive(tab.id)}
              aria-current={isActive ? 'true' : undefined}
              className="flex items-center gap-2 text-start lg:gap-1.5"
            >
              <span className="flex items-center gap-1.5">
                <span aria-hidden className="held-invoice-dot hidden h-2 w-2 shrink-0 rounded-full lg:block" />
                فاتورة {index + 1}
                <span className="hidden text-[11px] font-semibold text-stone-500 lg:inline">
                  {isActive ? 'الحالية' : tab.count > 0 ? 'معلقة' : 'فارغة'}
                </span>
              </span>
              {tab.count > 0 ? (
                <span
                  className={`rounded-full px-2 py-0.5 text-xs tabular-nums lg:bg-transparent lg:p-0 lg:text-[13px] lg:font-extrabold lg:text-stone-600 ${
                    isActive ? 'bg-white/20' : 'bg-brand-50 text-brand-800'
                  }`}
                >
                  {tab.count}<span className="hidden lg:inline"> سطر</span> · {money(tab.total)}
                </span>
              ) : (
                <span className="hidden text-[12px] font-semibold text-stone-400 lg:inline">فارغة</span>
              )}
            </button>
            {tabs.length > 1 && (
              <button
                onClick={() => closeTab(tab.id, true)}
                aria-label={`إغلاق فاتورة ${index + 1}`}
                className={`lg:absolute lg:end-2 lg:top-2 lg:rounded-full lg:p-0.5 lg:text-stone-400 lg:hover:bg-white/70 lg:hover:text-brick ${isActive ? 'text-white/80 hover:text-white' : 'text-stone-400 hover:text-brick'}`}
              >
                <X size={15} />
              </button>
            )}
          </div>
          );
        })}
        <button
          onClick={addTab}
          disabled={tabs.length >= 6}
          className="btn-outline !py-2 text-sm disabled:opacity-40 lg:rounded-full lg:border-dashed lg:px-3 lg:!py-1.5 lg:text-[13px]"
          title={tabs.length >= 6 ? 'الحد الأقصى 6 فواتير غير مسدَّدة' : undefined}
        >
          <Plus size={16} />
          فاتورة جديدة
        </button>
      </div>
      {tabs.map((tab) => (
        <div key={tab.id} className={active === tab.id ? '' : 'hidden'}>
          <InvoiceBuilder
            kind={kind}
            active={active === tab.id}
            onCartSummary={(count, total) =>
              setTabs((current) =>
                current.map((t) => (t.id === tab.id && (t.count !== count || t.total !== total) ? { ...t, count, total } : t)),
              )
            }
            onSubmitted={() => {
              if (tabs.length > 1) {
                window.setTimeout(() => closeTab(tab.id, false), 2300);
              }
            }}
          />
        </div>
      ))}
    </div>
  );
}
