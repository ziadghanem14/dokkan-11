import { createContext, useContext } from 'react';
import type { Branch, Me, Warehouse } from './api';

export type Page =
  | 'dashboard'
  | 'pos'
  | 'purchase'
  | 'sale_return'
  | 'purchase_return'
  | 'items'
  | 'parties'
  | 'payments'
  | 'expenses'
  | 'cheques'
  | 'installments'
  | 'sales_history'
  | 'shift'
  | 'stock'
  | 'reports'
  | 'import'
  | 'audit_log'
  | 'settings'
  | 'goods'
  | 'money';

export interface Session {
  me: Me;
  branches: Branch[];
  warehouses: Warehouse[];
  branchId: string;
  warehouseId: string;
  setBranchId: (id: string) => void;
  setWarehouseId: (id: string) => void;
  refreshOrg: () => Promise<void>;
  navigate: (page: Page) => void;
  /** Advanced mode shows rarely-used features (cheques, installments,
   * wholesale prices, branches, accountant reports). Default off. */
  advanced: boolean;
  setAdvanced: (advanced: boolean) => void;
  toast: (message: string, kind?: 'success' | 'error') => void;
  /** Auto-lock overlay is up: keyboard shortcuts must not act behind it. */
  locked: boolean;
}

export const SessionContext = createContext<Session | null>(null);

export function useSession(): Session {
  const session = useContext(SessionContext);
  if (!session) throw new Error('useSession outside SessionContext');
  return session;
}
