-- Cheques and installment plans allocate against open invoices like
-- payment vouchers do, so remaining_amount cannot be collected twice.
CREATE TABLE document_allocations (
    id UUID PRIMARY KEY,
    company_id UUID NOT NULL,
    source_type TEXT NOT NULL CHECK (source_type IN ('cheque', 'installment_plan')),
    source_id UUID NOT NULL,
    invoice_id UUID NOT NULL,
    amount NUMERIC(14,2) NOT NULL CHECK (amount > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, source_type, source_id, invoice_id)
);
CREATE INDEX document_allocations_invoice_idx
    ON document_allocations (company_id, invoice_id);

-- Idempotency keys for money documents: a double click or a retry
-- after a timeout returns the original instead of booking twice.
ALTER TABLE payments ADD COLUMN client_uuid UUID;
ALTER TABLE expenses ADD COLUMN client_uuid UUID;
ALTER TABLE drawer_movements ADD COLUMN client_uuid UUID;
ALTER TABLE installments ADD COLUMN last_payment_uuid UUID;
CREATE UNIQUE INDEX payments_client_uuid_idx
    ON payments (company_id, client_uuid) WHERE client_uuid IS NOT NULL;
CREATE UNIQUE INDEX expenses_client_uuid_idx
    ON expenses (company_id, client_uuid) WHERE client_uuid IS NOT NULL;
CREATE UNIQUE INDEX drawer_movements_client_uuid_idx
    ON drawer_movements (company_id, client_uuid) WHERE client_uuid IS NOT NULL;

-- Opening import batches by content hash: re-importing the same file
-- after a dropped connection must not double stock or balances.
CREATE TABLE import_batches (
    id UUID PRIMARY KEY,
    company_id UUID NOT NULL,
    kind TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, kind, content_hash)
);
