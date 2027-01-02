// Offline outbox for POS sales. A sale made while the connection is
// down is queued locally with a client UUID and pushed to /sync/push
// when the connection returns; the server deduplicates by that UUID,
// so retrying a half-finished sync never posts a sale twice.

import { post, storageScope } from './api';

export interface OutboxOperation {
  client_uuid: string;
  type: 'sale_invoice';
  payload: Record<string, unknown>;
  local_number: string;
  queued_at: string;
  last_error?: string;
}

const outboxKey = () => `cashier.outbox${storageScope()}`;
const DEVICE_KEY = 'cashier.device_id';
const SEQUENCE_KEY = 'cashier.offline_sequence';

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
    return JSON.parse(localStorage.getItem(outboxKey()) ?? '[]') as OutboxOperation[];
  } catch {
    return [];
  }
}

function saveOperations(operations: OutboxOperation[]) {
  localStorage.setItem(outboxKey(), JSON.stringify(operations));
  window.dispatchEvent(new CustomEvent('cashier:outbox-changed'));
}

export function queueSale(payload: Record<string, unknown>): OutboxOperation {
  const sequence = Number(localStorage.getItem(SEQUENCE_KEY) ?? '0') + 1;
  localStorage.setItem(SEQUENCE_KEY, String(sequence));
  const operation: OutboxOperation = {
    // Reuse the UUID the online attempt already carried: if the server
    // saved that sale but the response was lost, sync deduplicates by
    // this UUID instead of posting the invoice twice.
    client_uuid:
      typeof payload.client_uuid === 'string'
        ? payload.client_uuid
        : crypto.randomUUID(),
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

export interface SyncResult {
  client_uuid: string;
  status: 'posted' | 'duplicate' | 'error';
  document_number: string | null;
  credit_warning: boolean;
  negative_stock_items: string[];
  error: string | null;
}

/** Apply sync results to the CURRENT queue: confirmed operations
 *  leave, failed ones stay with their error, and anything queued
 *  during the sync (unknown to the results) is untouched. */
export function mergeSyncResults(
  current: OutboxOperation[],
  results: SyncResult[],
): OutboxOperation[] {
  const byUuid = new Map(results.map((r) => [r.client_uuid, r]));
  const remaining: OutboxOperation[] = [];
  for (const operation of current) {
    const result = byUuid.get(operation.client_uuid);
    if (!result) {
      remaining.push(operation);
    } else if (result.status === 'error') {
      remaining.push({
        ...operation,
        last_error: result.error ?? 'لا توجد نتيجة من الخادم',
      });
    }
  }
  return remaining;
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
    const summary: SyncSummary = { posted: 0, duplicates: 0, failed: 0, warnings: [] };
    for (const operation of operations) {
      const result = results.find((r) => r.client_uuid === operation.client_uuid);
      if (!result || result.status === 'error') {
        summary.failed += 1;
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
    // Re-read the queue before writing: sales queued while this sync
    // was in flight are not in `operations`, and writing a snapshot
    // taken earlier would silently delete them. Only the UUIDs the
    // server confirmed leave; failures stay with their error.
    saveOperations(mergeSyncResults(pendingOperations(), results));
    return summary;
  } finally {
    syncing = false;
  }
}
