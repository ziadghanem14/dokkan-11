-- Dokkan Phase 2 schema.
-- Multi-tenancy: every business table carries company_id and foreign keys
-- are composite (company_id, id), so a reference into another company is
-- impossible at the database level, not just by application filtering.
-- Money is numeric(14,2), unit cost numeric(14,4), quantity numeric(14,4).

CREATE TABLE companies (
    id         UUID PRIMARY KEY,
    name       TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE branches (
    id         UUID PRIMARY KEY,
    company_id UUID NOT NULL REFERENCES companies (id),
    name       TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id),
    UNIQUE (company_id, name)
);

CREATE TABLE warehouses (
    id         UUID PRIMARY KEY,
    company_id UUID NOT NULL,
    branch_id  UUID NOT NULL,
    name       TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id),
    UNIQUE (company_id, branch_id, name),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id)
);

CREATE TABLE users (
    id            UUID PRIMARY KEY,
    company_id    UUID NOT NULL REFERENCES companies (id),
    email         TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    role          TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'cashier', 'accountant')),
    is_active     BOOLEAN NOT NULL DEFAULT TRUE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id)
);
CREATE UNIQUE INDEX users_email_unique ON users (lower(email));

CREATE TABLE refresh_tokens (
    id         UUID PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE parties (
    id            UUID PRIMARY KEY,
    company_id    UUID NOT NULL REFERENCES companies (id),
    kind          TEXT NOT NULL CHECK (kind IN ('customer', 'supplier')),
    name          TEXT NOT NULL,
    phone         TEXT,
    tax_id        TEXT,
    credit_limit  NUMERIC(14, 2) CHECK (credit_limit IS NULL OR credit_limit >= 0),
    credit_policy TEXT NOT NULL DEFAULT 'warn' CHECK (credit_policy IN ('warn', 'block')),
    is_active     BOOLEAN NOT NULL DEFAULT TRUE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id)
);
CREATE INDEX parties_company_kind_idx ON parties (company_id, kind);

CREATE TABLE items (
    id                 UUID PRIMARY KEY,
    company_id         UUID NOT NULL REFERENCES companies (id),
    sku                TEXT NOT NULL,
    name               TEXT NOT NULL,
    base_unit_name     TEXT NOT NULL DEFAULT 'قطعة',
    tax_rate_percent   NUMERIC(6, 3) NOT NULL DEFAULT 14 CHECK (tax_rate_percent >= 0),
    price_includes_tax BOOLEAN NOT NULL DEFAULT FALSE,
    track_stock        BOOLEAN NOT NULL DEFAULT TRUE,
    is_active          BOOLEAN NOT NULL DEFAULT TRUE,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id),
    UNIQUE (company_id, sku)
);

CREATE TABLE item_units (
    id             UUID PRIMARY KEY,
    company_id     UUID NOT NULL,
    item_id        UUID NOT NULL,
    name           TEXT NOT NULL,
    factor_to_base NUMERIC(14, 4) NOT NULL CHECK (factor_to_base > 0),
    barcode        TEXT,
    selling_price  NUMERIC(14, 2) CHECK (selling_price IS NULL OR selling_price >= 0),
    is_base        BOOLEAN NOT NULL DEFAULT FALSE,
    UNIQUE (company_id, id),
    UNIQUE (company_id, item_id, name),
    CHECK (NOT is_base OR factor_to_base = 1),
    FOREIGN KEY (company_id, item_id) REFERENCES items (company_id, id)
);
CREATE UNIQUE INDEX item_units_barcode_unique
    ON item_units (company_id, barcode) WHERE barcode IS NOT NULL;
CREATE UNIQUE INDEX item_units_one_base
    ON item_units (company_id, item_id) WHERE is_base;

CREATE TABLE item_prices (
    company_id UUID NOT NULL,
    item_id    UUID NOT NULL,
    list_type  TEXT NOT NULL CHECK (list_type IN ('retail', 'wholesale', 'half_wholesale')),
    price      NUMERIC(14, 2) NOT NULL CHECK (price >= 0),
    PRIMARY KEY (company_id, item_id, list_type),
    FOREIGN KEY (company_id, item_id) REFERENCES items (company_id, id)
);

CREATE TABLE customer_prices (
    company_id UUID NOT NULL,
    item_id    UUID NOT NULL,
    party_id   UUID NOT NULL,
    price      NUMERIC(14, 2) NOT NULL CHECK (price >= 0),
    PRIMARY KEY (company_id, item_id, party_id),
    FOREIGN KEY (company_id, item_id) REFERENCES items (company_id, id),
    FOREIGN KEY (company_id, party_id) REFERENCES parties (company_id, id)
);

CREATE TABLE stock_positions (
    company_id   UUID NOT NULL,
    warehouse_id UUID NOT NULL,
    item_id      UUID NOT NULL,
    quantity     NUMERIC(14, 4) NOT NULL DEFAULT 0,
    average_cost NUMERIC(14, 4) NOT NULL DEFAULT 0 CHECK (average_cost >= 0),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (company_id, warehouse_id, item_id),
    FOREIGN KEY (company_id, warehouse_id) REFERENCES warehouses (company_id, id),
    FOREIGN KEY (company_id, item_id) REFERENCES items (company_id, id)
);

CREATE TABLE invoices (
    id               UUID PRIMARY KEY,
    company_id       UUID NOT NULL,
    branch_id        UUID NOT NULL,
    warehouse_id     UUID NOT NULL,
    party_id         UUID,
    invoice_type     TEXT NOT NULL CHECK (invoice_type IN ('sale', 'purchase', 'sale_return', 'purchase_return')),
    device_id        TEXT NOT NULL,
    sequence         BIGINT NOT NULL CHECK (sequence > 0),
    document_number  TEXT NOT NULL,
    business_date    DATE NOT NULL,
    due_date         DATE,
    settlement       TEXT NOT NULL CHECK (settlement IN ('cash', 'credit')),
    gross            NUMERIC(14, 2) NOT NULL DEFAULT 0,
    discount         NUMERIC(14, 2) NOT NULL DEFAULT 0,
    invoice_discount NUMERIC(14, 2) NOT NULL DEFAULT 0,
    net              NUMERIC(14, 2) NOT NULL DEFAULT 0,
    tax              NUMERIC(14, 2) NOT NULL DEFAULT 0,
    table_tax        NUMERIC(14, 2) NOT NULL DEFAULT 0,
    total            NUMERIC(14, 2) NOT NULL DEFAULT 0,
    cogs_total       NUMERIC(14, 2) NOT NULL DEFAULT 0,
    remaining_amount NUMERIC(14, 2) NOT NULL DEFAULT 0,
    status           TEXT NOT NULL DEFAULT 'posted' CHECK (status IN ('posted', 'void')),
    created_by       UUID,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id),
    UNIQUE (company_id, branch_id, device_id, invoice_type, sequence),
    CHECK (total = net + tax + table_tax),
    CHECK (remaining_amount >= 0 AND remaining_amount <= total),
    CHECK (settlement = 'cash' OR party_id IS NOT NULL),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, warehouse_id) REFERENCES warehouses (company_id, id),
    FOREIGN KEY (company_id, party_id) REFERENCES parties (company_id, id)
);
CREATE INDEX invoices_company_date_idx ON invoices (company_id, business_date);
CREATE INDEX invoices_party_open_idx
    ON invoices (company_id, party_id) WHERE remaining_amount > 0;

CREATE TABLE invoice_lines (
    id                 UUID PRIMARY KEY,
    company_id         UUID NOT NULL,
    invoice_id         UUID NOT NULL,
    line_no            INTEGER NOT NULL CHECK (line_no > 0),
    item_id            UUID,
    description        TEXT NOT NULL,
    unit_name          TEXT NOT NULL,
    quantity_in_unit   NUMERIC(14, 4) NOT NULL CHECK (quantity_in_unit > 0),
    quantity_base      NUMERIC(14, 4) NOT NULL CHECK (quantity_base > 0),
    unit_price         NUMERIC(14, 4) NOT NULL CHECK (unit_price >= 0),
    discount_type      TEXT NOT NULL DEFAULT 'none' CHECK (discount_type IN ('none', 'percent', 'amount')),
    discount_value     NUMERIC(14, 4) NOT NULL DEFAULT 0,
    tax_rate_percent   NUMERIC(6, 3) NOT NULL DEFAULT 14 CHECK (tax_rate_percent >= 0),
    price_includes_tax BOOLEAN NOT NULL DEFAULT FALSE,
    gross              NUMERIC(14, 2) NOT NULL,
    discount           NUMERIC(14, 2) NOT NULL DEFAULT 0,
    net                NUMERIC(14, 2) NOT NULL,
    tax                NUMERIC(14, 2) NOT NULL DEFAULT 0,
    total              NUMERIC(14, 2) NOT NULL,
    unit_cost_applied  NUMERIC(14, 4),
    UNIQUE (company_id, invoice_id, line_no),
    FOREIGN KEY (company_id, invoice_id) REFERENCES invoices (company_id, id),
    FOREIGN KEY (company_id, item_id) REFERENCES items (company_id, id)
);

CREATE TABLE stock_movements (
    id            UUID PRIMARY KEY,
    company_id    UUID NOT NULL,
    warehouse_id  UUID NOT NULL,
    item_id       UUID NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('inbound', 'outbound')),
    quantity      NUMERIC(14, 4) NOT NULL CHECK (quantity > 0),
    unit_cost     NUMERIC(14, 4) NOT NULL CHECK (unit_cost >= 0),
    total_cost    NUMERIC(14, 2) NOT NULL,
    document_type TEXT NOT NULL,
    document_id   UUID NOT NULL,
    business_date DATE NOT NULL,
    created_by    UUID,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (company_id, warehouse_id) REFERENCES warehouses (company_id, id),
    FOREIGN KEY (company_id, item_id) REFERENCES items (company_id, id)
);
CREATE INDEX stock_movements_item_idx
    ON stock_movements (company_id, warehouse_id, item_id, business_date);

CREATE TABLE journal_entries (
    id            UUID PRIMARY KEY,
    company_id    UUID NOT NULL REFERENCES companies (id),
    business_date DATE NOT NULL,
    memo          TEXT NOT NULL DEFAULT '',
    document_type TEXT,
    document_id   UUID,
    created_by    UUID,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id)
);
CREATE INDEX journal_entries_company_date_idx ON journal_entries (company_id, business_date);

CREATE TABLE journal_lines (
    id           UUID PRIMARY KEY,
    company_id   UUID NOT NULL,
    entry_id     UUID NOT NULL,
    account_code TEXT NOT NULL,
    party_id     UUID,
    debit        NUMERIC(14, 2) NOT NULL DEFAULT 0 CHECK (debit >= 0),
    credit       NUMERIC(14, 2) NOT NULL DEFAULT 0 CHECK (credit >= 0),
    CHECK ((debit > 0 AND credit = 0) OR (credit > 0 AND debit = 0)),
    FOREIGN KEY (company_id, entry_id) REFERENCES journal_entries (company_id, id),
    FOREIGN KEY (company_id, party_id) REFERENCES parties (company_id, id)
);
CREATE INDEX journal_lines_account_idx ON journal_lines (company_id, account_code);
CREATE INDEX journal_lines_party_idx ON journal_lines (company_id, party_id) WHERE party_id IS NOT NULL;

-- A journal entry must balance, enforced at commit time even if application
-- code changes: core builds balanced entries, the database refuses the rest.
CREATE FUNCTION check_journal_entry_balanced() RETURNS trigger AS $$
DECLARE
    target_entry UUID;
    target_company UUID;
    total_debit NUMERIC;
    total_credit NUMERIC;
BEGIN
    target_entry := COALESCE(NEW.entry_id, OLD.entry_id);
    target_company := COALESCE(NEW.company_id, OLD.company_id);
    IF NOT EXISTS (
        SELECT 1 FROM journal_entries
        WHERE company_id = target_company AND id = target_entry
    ) THEN
        RETURN NULL;
    END IF;
    SELECT COALESCE(SUM(debit), 0), COALESCE(SUM(credit), 0)
      INTO total_debit, total_credit
      FROM journal_lines
     WHERE company_id = target_company AND entry_id = target_entry;
    IF total_debit <> total_credit OR total_debit = 0 THEN
        RAISE EXCEPTION 'journal entry % is unbalanced: debits % credits %',
            target_entry, total_debit, total_credit;
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE CONSTRAINT TRIGGER journal_lines_balanced
    AFTER INSERT OR UPDATE OR DELETE ON journal_lines
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION check_journal_entry_balanced();

CREATE TABLE document_series (
    company_id    UUID NOT NULL,
    branch_id     UUID NOT NULL,
    device_id     TEXT NOT NULL,
    document_type TEXT NOT NULL,
    last_sequence BIGINT NOT NULL DEFAULT 0 CHECK (last_sequence >= 0),
    PRIMARY KEY (company_id, branch_id, device_id, document_type),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id)
);

CREATE TABLE period_locks (
    company_id          UUID PRIMARY KEY REFERENCES companies (id),
    locked_through_date DATE NOT NULL
);

CREATE TABLE payments (
    id              UUID PRIMARY KEY,
    company_id      UUID NOT NULL,
    branch_id       UUID NOT NULL,
    party_id        UUID NOT NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('receipt', 'payment')),
    amount          NUMERIC(14, 2) NOT NULL CHECK (amount > 0),
    business_date   DATE NOT NULL,
    method          TEXT NOT NULL DEFAULT 'cash' CHECK (method IN ('cash', 'bank', 'cheque')),
    device_id       TEXT NOT NULL,
    sequence        BIGINT NOT NULL CHECK (sequence > 0),
    document_number TEXT NOT NULL,
    created_by      UUID,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (company_id, id),
    UNIQUE (company_id, branch_id, device_id, kind, sequence),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, party_id) REFERENCES parties (company_id, id)
);

CREATE TABLE payment_allocations (
    company_id UUID NOT NULL,
    payment_id UUID NOT NULL,
    invoice_id UUID NOT NULL,
    amount     NUMERIC(14, 2) NOT NULL CHECK (amount > 0),
    PRIMARY KEY (company_id, payment_id, invoice_id),
    FOREIGN KEY (company_id, payment_id) REFERENCES payments (company_id, id),
    FOREIGN KEY (company_id, invoice_id) REFERENCES invoices (company_id, id)
);

CREATE TABLE audit_log (
    id          UUID PRIMARY KEY,
    company_id  UUID NOT NULL REFERENCES companies (id),
    user_id     UUID,
    action      TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id   UUID,
    details     JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX audit_log_company_idx ON audit_log (company_id, created_at);
