-- Phase 5: offline sync idempotency. A sale created offline carries a
-- client-generated UUID; the unique index makes re-pushing the same
-- outbox operation return the already-posted invoice instead of
-- posting it twice.
ALTER TABLE invoices ADD COLUMN client_uuid UUID;
CREATE UNIQUE INDEX invoices_company_client_uuid_idx
    ON invoices (company_id, client_uuid)
    WHERE client_uuid IS NOT NULL;
