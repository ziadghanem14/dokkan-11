-- Returns link to the invoice they reverse, so quantities can be
-- capped at what was actually sold/bought.
ALTER TABLE invoices ADD COLUMN original_invoice_id UUID;
CREATE INDEX invoices_original_idx
    ON invoices (company_id, original_invoice_id)
    WHERE original_invoice_id IS NOT NULL;
