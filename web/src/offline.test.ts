import { describe, expect, it } from 'vitest';
import { mergeSyncResults, type OutboxOperation, type SyncResult } from './offline';

const op = (uuid: string): OutboxOperation => ({
  client_uuid: uuid,
  type: 'sale_invoice',
  payload: {},
  local_number: `OFF-${uuid}`,
  queued_at: '2026-12-26T00:00:00Z',
});
const result = (uuid: string, status: SyncResult['status']): SyncResult => ({
  client_uuid: uuid,
  status,
  document_number: status === 'error' ? null : 'SALE-1',
  credit_warning: false,
  negative_stock_items: [],
  error: status === 'error' ? 'مرفوض' : null,
});

describe('mergeSyncResults', () => {
  it('keeps a sale queued while the sync was in flight', () => {
    // The bug: syncOutbox wrote back a snapshot taken before the
    // request, deleting anything queued during it.
    const current = [op('a'), op('queued-during-sync')];
    const remaining = mergeSyncResults(current, [result('a', 'posted')]);
    expect(remaining.map((o) => o.client_uuid)).toEqual(['queued-during-sync']);
  });

  it('removes posted and duplicate, keeps failed with its error', () => {
    const current = [op('a'), op('b'), op('c')];
    const remaining = mergeSyncResults(current, [
      result('a', 'posted'),
      result('b', 'duplicate'),
      result('c', 'error'),
    ]);
    expect(remaining).toHaveLength(1);
    expect(remaining[0].client_uuid).toBe('c');
    expect(remaining[0].last_error).toBe('مرفوض');
  });
});
