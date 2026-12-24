-- Owner-controlled permissions, installment plans, sales rep tag.

ALTER TABLE users ADD COLUMN name TEXT NOT NULL DEFAULT '';
-- Per-user permission overrides on top of role defaults: {"sell": false}.
ALTER TABLE users ADD COLUMN permissions JSONB NOT NULL DEFAULT '{}'::jsonb;

ALTER TABLE invoices ADD COLUMN sales_rep TEXT;

CREATE TABLE installment_plans (
    id               UUID PRIMARY KEY,
    company_id       UUID NOT NULL,
    party_id         UUID NOT NULL,
    total            NUMERIC(14, 2) NOT NULL CHECK (total > 0),
    down_payment     NUMERIC(14, 2) NOT NULL DEFAULT 0 CHECK (down_payment >= 0),
    interest_percent NUMERIC(8, 2) NOT NULL DEFAULT 0 CHECK (interest_percent >= 0),
    interest_amount  NUMERIC(14, 2) NOT NULL DEFAULT 0,
    note             TEXT NOT NULL DEFAULT '',
    business_date    DATE NOT NULL,
    created_by       UUID,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, party_id) REFERENCES parties (company_id, id)
);

CREATE TABLE installments (
    id          UUID PRIMARY KEY,
    company_id  UUID NOT NULL,
    plan_id     UUID NOT NULL,
    sequence    INTEGER NOT NULL,
    due_date    DATE NOT NULL,
    amount      NUMERIC(14, 2) NOT NULL CHECK (amount > 0),
    paid_amount NUMERIC(14, 2) NOT NULL DEFAULT 0 CHECK (paid_amount >= 0),
    paid_at     TIMESTAMPTZ,
    UNIQUE (company_id, id),
    UNIQUE (company_id, plan_id, sequence),
    FOREIGN KEY (company_id, plan_id) REFERENCES installment_plans (company_id, id)
);
CREATE INDEX installments_company_due_idx ON installments (company_id, due_date);
