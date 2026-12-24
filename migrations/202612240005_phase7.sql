-- Phase 7 subset: expenses, cheques, cashier shifts.

CREATE TABLE expenses (
    id            UUID PRIMARY KEY,
    company_id    UUID NOT NULL,
    branch_id     UUID NOT NULL,
    category      TEXT NOT NULL,
    amount        NUMERIC(14, 2) NOT NULL CHECK (amount > 0),
    settlement    TEXT NOT NULL CHECK (settlement IN ('cash', 'credit')),
    party_id      UUID,
    business_date DATE NOT NULL,
    note          TEXT NOT NULL DEFAULT '',
    created_by    UUID,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, party_id) REFERENCES parties (company_id, id),
    CHECK (settlement = 'cash' OR party_id IS NOT NULL)
);
CREATE INDEX expenses_company_date_idx ON expenses (company_id, business_date DESC);

CREATE TABLE cheques (
    id            UUID PRIMARY KEY,
    company_id    UUID NOT NULL,
    direction     TEXT NOT NULL CHECK (direction IN ('in', 'out')),
    party_id      UUID NOT NULL,
    cheque_number TEXT NOT NULL DEFAULT '',
    bank          TEXT NOT NULL DEFAULT '',
    amount        NUMERIC(14, 2) NOT NULL CHECK (amount > 0),
    due_date      DATE NOT NULL,
    state         TEXT NOT NULL,
    note          TEXT NOT NULL DEFAULT '',
    created_by    UUID,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, party_id) REFERENCES parties (company_id, id)
);
CREATE INDEX cheques_company_due_idx ON cheques (company_id, due_date);

CREATE TABLE shifts (
    id            UUID PRIMARY KEY,
    company_id    UUID NOT NULL,
    branch_id     UUID NOT NULL,
    status        TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed')),
    opening_cash  NUMERIC(14, 2) NOT NULL DEFAULT 0 CHECK (opening_cash >= 0),
    opened_by     UUID,
    opened_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    counted_cash  NUMERIC(14, 2),
    expected_cash NUMERIC(14, 2),
    difference    NUMERIC(14, 2),
    note          TEXT NOT NULL DEFAULT '',
    closed_by     UUID,
    closed_at     TIMESTAMPTZ,
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id)
);
-- One open shift per branch.
CREATE UNIQUE INDEX shifts_one_open_per_branch
    ON shifts (company_id, branch_id) WHERE status = 'open';
