# Batch 2026-12-24 — returns, party edit, disable item, min stock, backup

Requested by Ziad after first real use of the standalone exe.

## Decisions
- **Returns** are first-class documents (`sale_return` SRET, `purchase_return`
  PRET) posted through the same atomic path as invoices. Cash return = money
  refunded now; credit return = reduces the party balance through the journal
  (remaining_amount 0, not allocatable). Sale-return goods re-enter stock at
  current average cost, else last inbound cost, else 0 — COGS reversal uses
  that value. Purchase-return goods leave at average cost; the journal credits
  inventory at returned net + table tax (core assumption: return at original
  purchase price; accountant to confirm drift handling). VAT report now
  includes returns (output/input tax net of returns).
- **Party edit**: name/phone/tax id/credit limit/policy; kind immutable.
- **Disable item**: existing `items.is_active`; inactive items are hidden from
  sale/purchase pickers and rejected by posting, but returns still accept them
  (goods can come back after an item is retired). No hard delete — history.
- **Min stock**: `items.min_stock` (base units, 0 = no alert). Shortages =
  active tracked items with position quantity <= min_stock in a warehouse.
- **Backup**: server runs the bundled `pg_dump -Fc` into
  `$DOKKAN_HOME/backups/` (supervisor passes DOKKAN_HOME + DOKKAN_PG_BIN);
  restore runs `pg_restore --clean --if-exists` on a chosen file in that
  folder, owner/admin only, explicit UI confirmation. Restore replaces ALL
  current data. Outside standalone (no DOKKAN_HOME) backups go to
  `./dokkan-backups` and pg_dump/pg_restore must be on PATH.
