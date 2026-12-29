-- Free-text note on every invoice, searchable from invoice history.
ALTER TABLE invoices ADD COLUMN note TEXT NOT NULL DEFAULT '';
CREATE INDEX invoices_company_note_idx ON invoices (company_id, note);
