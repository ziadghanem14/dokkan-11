CREATE TABLE IF NOT EXISTS mirror_state (
    company_id UUID PRIMARY KEY,
    last_generated_at TIMESTAMPTZ NOT NULL
);
ALTER TABLE invoices DROP CONSTRAINT IF EXISTS invoices_invoice_type_check;
ALTER TABLE invoices ADD CONSTRAINT invoices_invoice_type_check
    CHECK (invoice_type IN ('sale', 'purchase', 'sale_return', 'purchase_return', 'opening_balance', 'expense'));
