// Offline outbox for POS sales. A sale made while the connection is
// down is queued locally with a client UUID and pushed to /sync/push
// when the connection returns; the server deduplicates by that UUID,
// so retrying a half-finished sync never posts a sale twice.

import { post } from './api';

export interface OutboxOperation {
  client_uuid: string;
  type: 'sale_invoice';
  payload: Record<string, unknown>;
  local_number: string;
  queued_at: string;
  last_error?: string;
}

const OUTBOX_KEY = 'dokkan.outbox';
const DEVICE_KEY = 'dokkan.device_id';
const SEQUENCE_KEY = 'dokkan.offline_sequence';

export function deviceId(): string {
  let id = localStorage.getItem(DEVICE_KEY);
  if (!id) {
    id = `device-${crypto.randomUUID().slice(0, 8)}`;
    localStorage.setItem(DEVICE_KEY, id);
  }
  return id;
}

export function pendingOperations(): OutboxOperation[] {
  try {
    return JSON.parse(localStorage.getItem(OUTBOX_KEY) ?? '[]') as OutboxOperation[];
  } catch {
    return [];
  }
}

function saveOperations(operations: OutboxOperation[]) {
  localStorage.setItem(OUTBOX_KEY, JSON.stringify(operations));
  window.dispatchEvent(new CustomEvent('dokkan:outbox-changed'));
}

export function queueSale(payload: Record<string, unknown>): OutboxOperation {
  const sequence = Number(localStorage.getItem(SEQUENCE_KEY) ?? '0') + 1;
  localStorage.setItem(SEQUENCE_KEY, String(sequence));
  const operation: OutboxOperation = {
    client_uuid: crypto.randomUUID(),
    type: 'sale_invoice',
    payload: { ...payload, device_id: deviceId() },
    local_number: `OFF-${String(sequence).padStart(4, '0')}`,
    queued_at: new Date().toISOString(),
  };
  saveOperations([...pendingOperations(), operation]);
  return operation;
}

export interface SyncSummary {
  posted: number;
  duplicates: number;
  failed: number;
  warnings: string[];
}

interface SyncResult {
  client_uuid: string;
  status: 'posted' | 'duplicate' | 'error';
  document_number: string | null;
  credit_warning: boolean;
  negative_stock_items: string[];
  error: string | null;
}

let syncing = false;

/** Push the whole outbox. Posted/duplicate operations leave the queue;
 *  errors stay with their message so nothing is silently lost. */
export async function syncOutbox(): Promise<SyncSummary | null> {
  const operations = pendingOperations();
  if (operations.length === 0 || syncing) return null;
  syncing = true;
  try {
    const results = await post<SyncResult[]>('/sync/push', {
      operations: operations.map(({ client_uuid, type, payload }) => ({
        client_uuid,
        type,
        payload,
      })),
    });
    const byUuid = new Map(results.map((r) => [r.client_uuid, r]));
    const remaining: OutboxOperation[] = [];
    const summary: SyncSummary = { posted: 0, duplicates: 0, failed: 0, warnings: [] };
    for (const operation of operations) {
      const result = byUuid.get(operation.client_uuid);
      if (!result || result.status === 'error') {
        summary.failed += 1;
        remaining.push({ ...operation, last_error: result?.error ?? 'لا توجد نتيجة من الخادم' });
        continue;
      }
      if (result.status === 'duplicate') summary.duplicates += 1;
      else summary.posted += 1;
      if (result.credit_warning) {
        summary.warnings.push(`فاتورة ${operation.local_number}: العميل تجاوز حد الائتمان`);
      }
      for (const item of result.negative_stock_items) {
        summary.warnings.push(`أصبح المخزون سالبًا في «${item}» بعد مزامنة ${operation.local_number} — يحتاج إلى جرد أو شراء`);
      }
    }
    saveOperations(remaining);
    return summary;
  } finally {
    syncing = false;
  }
}
