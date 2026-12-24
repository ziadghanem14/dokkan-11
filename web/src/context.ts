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
  | 'settings';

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
  toast: (message: string, kind?: 'success' | 'error') => void;
}

export const SessionContext = createContext<Session | null>(null);

export function useSession(): Session {
  const session = useContext(SessionContext);
  if (!session) throw new Error('useSession outside SessionContext');
  return session;
}
