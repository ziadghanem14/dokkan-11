-- The shop does not charge tax: zero every item's rate so existing
-- goods sell at their shelf price. Historical invoices keep the tax
-- they were posted with; new ones carry none.
UPDATE items SET tax_rate_percent = 0, price_includes_tax = false
WHERE tax_rate_percent <> 0 OR price_includes_tax;
