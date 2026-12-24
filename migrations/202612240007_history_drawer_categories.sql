-- Sales history voiding, drawer cash in/out, item categories.

ALTER TABLE items ADD COLUMN category TEXT NOT NULL DEFAULT '';

ALTER TABLE invoices ADD COLUMN void_reason TEXT;
ALTER TABLE invoices ADD COLUMN voided_at TIMESTAMPTZ;
ALTER TABLE invoices ADD COLUMN voided_by UUID;

CREATE TABLE drawer_movements (
    id            UUID PRIMARY KEY,
    company_id    UUID NOT NULL,
    branch_id     UUID NOT NULL,
    direction     TEXT NOT NULL CHECK (direction IN ('in', 'out')),
    amount        NUMERIC(14, 2) NOT NULL CHECK (amount > 0),
    reason        TEXT NOT NULL DEFAULT '',
    note          TEXT NOT NULL DEFAULT '',
    business_date DATE NOT NULL,
    created_by    UUID,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id)
);
CREATE INDEX drawer_movements_company_date_idx
    ON drawer_movements (company_id, business_date DESC);
