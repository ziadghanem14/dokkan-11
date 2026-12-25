import { useState, type ReactNode } from 'react';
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
        مفيش حاجة متاحة هنا بصلاحياتك الحالية، أو الحاجة اللي بتدور عليها في الوضع المتقدم
        (الإعدادات ← النسخ والمزامنة والتحديثات).
      </p>
    );
  }
  return (
    <div>
      {visible.length > 1 && (
        <div className="mb-5 flex flex-wrap gap-1 rounded-2xl bg-stone-200/60 p-1 text-sm font-semibold sm:inline-flex">
          {visible.map((tab) => (
            <button
              key={tab.id}
              onClick={() => setActive(tab.id)}
              className={`rounded-xl px-4 py-2 transition-colors ${current.id === tab.id ? 'bg-white shadow-card' : 'text-stone-500'}`}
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
        { id: 'sale', label: 'بيع', visible: has('sell'), content: <InvoiceBuilder kind="sale" /> },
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
  const session = useSession();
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
          label: 'العملاء والموردين',
          visible: has('parties'),
          content: <Parties />,
        },
        {
          id: 'cheques',
          label: 'الشيكات',
          visible: session.advanced && has('cheques'),
          content: <Cheques />,
        },
        {
          id: 'installments',
          label: 'الأقساط',
          visible: session.advanced && has('installments'),
          content: <Installments />,
        },
      ]}
    />
  );
}
