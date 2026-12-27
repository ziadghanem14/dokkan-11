-- Purchases entered on the cloud mirror (e.g. from home) wait here
-- until the shop PC pulls and posts them locally. The shop stays the
-- master; this table is never part of the mirror snapshot.
CREATE TABLE pending_purchases (
    id UUID PRIMARY KEY,
    company_id UUID NOT NULL,
    payload JSONB NOT NULL,
    created_by UUID,
    status TEXT NOT NULL DEFAULT 'pending',
    error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    processed_at TIMESTAMPTZ
);
CREATE INDEX pending_purchases_status_idx
    ON pending_purchases (company_id, status, created_at);
