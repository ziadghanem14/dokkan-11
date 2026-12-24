-- Phase 4: opening-balance documents migrated from a previous system.
-- They are open items (allocatable, aged, in statements) but not sales
-- or purchases, so sales/VAT reports exclude them by invoice_type.
ALTER TABLE invoices DROP CONSTRAINT invoices_invoice_type_check;
ALTER TABLE invoices ADD CONSTRAINT invoices_invoice_type_check
    CHECK (invoice_type IN ('sale', 'purchase', 'sale_return', 'purchase_return', 'opening_balance'));
