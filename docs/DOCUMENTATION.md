# Dokkan — Complete Project Documentation

**Product:** Dokkan (دكان) — inventory, accounting, and point-of-sale software for Egyptian shops
**Current build:** 2026-12-25.27
**Repository:** https://github.com/ziadghanem14/dokkan-11 (public, by the owner's decision)
**Cloud host:** https://mvp-dokkan.spaincentral.cloudapp.azure.com
**Last updated:** 2026-12-27

---

## 1. What Dokkan is

Dokkan is a complete shop-management program built for small Egyptian shops and
distributors. It runs **locally on the shop PC** as the master copy — selling
never depends on the internet — and optionally mirrors its data to a cloud
server every few minutes for viewing and follow-up from a phone or browser.

It covers:

- Point of sale (POS) for goods, with multiple open invoices at once
- Purchases, sale returns, and purchase returns
- Inventory with moving-average cost, stock counts, transfers, and shortages
- Customers and suppliers with balances, statements, credit limits, and aging
- Receipt/payment vouchers, expenses, cheques, and installment plans
- Cashier shifts with blind cash counting and drawer reconciliation
- Double-entry accounting underneath everything, with reports
- Users, roles, and per-user permissions controlled by the owner
- Offline selling that syncs when the connection returns
- Automatic signed self-updates from the cloud host
- Arabic RTL interface in correct Fusha throughout

**Explicit scope boundary:** Dokkan is the *goods cashier* only. It deliberately
does not contain gaming sessions, stations, time packages, or tabs, even though
its first shop is a gaming center. A separate app (MVP Closing) handles that
shop's daily closing, cleanliness, and maintenance.

**Tax position:** there is no tax on the shop surface. The program is currently
suitable for small unregistered shops. Egyptian Tax Authority (ETA)
e-invoicing is a future phase that needs external accreditation.

---

## 2. Architecture

```
┌──────────────────────────── Shop PC (master) ────────────────────────────┐
│  Tauri desktop app (React UI)                                            │
│        │                                                                 │
│  dokkan-standalone supervisor                                            │
│        ├── dokkan-server (Axum API, 127.0.0.1/0.0.0.0:18080)            │
│        └── embedded PostgreSQL 16 (127.0.0.1:15432, loopback only)      │
│  Data: %APPDATA%\com.dokkan.app\data                                     │
└──────────────────────────────────┬───────────────────────────────────────┘
                                   │ full snapshot every 5 min (HTTPS, sync key)
                                   ▼
┌──────────────────────── Azure VM (Spain Central) ────────────────────────┐
│  Caddy (auto-HTTPS) → dokkan-server (read-only mirror) → PostgreSQL 16   │
│  Serves: cloud UI, signed update files, daily backup uploads             │
│  Also hosts the separate MVP Closing app under /mvp-closing/             │
└──────────────────────────────────────────────────────────────────────────┘
```

### Stack

| Layer | Technology |
|---|---|
| Business core | Rust crate `dokkan-core` — pure logic, no I/O |
| Database layer | Rust crate `dokkan-db` — sqlx, PostgreSQL |
| API server | Rust crate `dokkan-server` — Axum |
| Desktop supervisor | Rust crate `dokkan-standalone` |
| Desktop shell | Tauri v2 (Windows NSIS installer; Android APK from the same code) |
| Frontend | React 19 + TypeScript + Vite + Tailwind, Arabic RTL |
| Database | PostgreSQL 16 (embedded on the shop PC, container in the cloud) |
| CI/CD | GitHub Actions: test gate → Windows installer → signed publish to Azure |

### Design principles

- **Money is `Decimal`, never float.** Amounts are 2 decimal places, unit
  costs 4, rounding half-away-from-zero, line-level rounding.
- **Append-only stock.** Every stock change is a movement row; positions are
  derived and replayable.
- **Balanced by construction.** Journal entries are built in the core so they
  cannot be unbalanced, and a deferred database constraint trigger rejects
  unbalanced entries at commit as a second line of defense.
- **Atomic posting.** An invoice, its lines, stock movements, journal entry,
  numbering, and allocations commit in one transaction or not at all.
- **Deterministic locking.** Stock rows are locked in a fixed order to avoid
  deadlocks; party rows are locked during credit sales.
- **The server enforces permissions on every request.** The UI hiding a button
  is never the security boundary.
- **Nothing fake.** Every button is wired to a real API or does not exist.
  No demo numbers anywhere.

---

## 3. Accounting model

### Chart of accounts

| Code | Account | Code | Account |
|---|---|---|---|
| 101 | Cash (drawer) | 205 | Deferred installment interest |
| 102 | Receivables | 301 | Opening-balance equity |
| 103 | Inventory | 302 | Owner drawings |
| 201 | Payables | 401 | Sales revenue |
| 202 | Output VAT (historical) | 402 | Sales returns |
| 203 | Notes payable | 403 | Other income |
| 204 | Table tax payable (historical) | 501 | Cost of goods sold |
| 105 | Notes receivable | 502 | Rounding difference |
| 106 | Bank and wallets | 503 | Operating expenses |
|  |  | 504 | Inventory adjustment |

### How money moves

- **Cash sale:** Dr Cash (or Bank for wallet/bank payment) / Cr Sales revenue;
  Dr COGS / Cr Inventory at moving-average cost.
- **Credit sale:** Dr Receivables instead of Cash; the invoice carries a
  remaining amount that vouchers, cheques, installment plans, and credit
  returns all reduce through allocations.
- **Purchase:** Dr Inventory / Cr Cash, Bank, or Payables.
- **Sale return:** reverses revenue and COGS. When linked to the original
  invoice, goods re-enter stock at the *original* invoice cost, not today's
  average. A credit return reduces the original invoice's remaining amount;
  a cash refund leaves the debt untouched, by design.
- **Purchase return:** credits Inventory at stock value; any difference from
  the invoice value goes to Inventory Adjustment, so the general ledger
  always matches the stock subledger.
- **Cheques:** received → deposited → cleared/bounced; issued → cleared/
  bounced. Clearing moves money through the **Bank** account, never the
  drawer. Creating a cheque allocates it against the party's oldest open
  invoices; bouncing releases the allocation.
- **Installments:** a plan can only schedule debt the customer actually owes
  (validated against the journal). Interest is **deferred** (account 205) and
  recognized proportionally as installments are paid, not booked as income
  upfront.
- **Expenses:** cash from the drawer, or credit to a supplier — a credit
  expense creates an open item so supplier aging and voucher allocation see it.
- **Drawer in/out:** Owner Drawings vs Cash; included in shift expectations.
- **Shift close:** the counted-vs-expected difference is journaled against
  Owner Drawings, so the book drawer equals counted cash after every close.
- **Stock count differences** (owner's rule): a shortage automatically posts a
  cash sale at the item's selling price; a surplus posts a cash sale-return.
  Both happen in the background with only a toast showing the invoice number.
- **Opening balances/stock** go through equity (301), never through sales.
  Re-importing the same opening file is detected by content hash and refused.

### Reports

Profit & loss, sales/purchase analysis (returns netted), per-item profit,
best sellers, sales by hour, item movement, customer/supplier statements,
aging reconciled to the journal party balance, trial balance, shortages with
WhatsApp reorder link, and Excel export for items and per-item profit.

---

## 4. Point of sale

- Café-style tap tiles: name centered, SKU chip, in-cart badge, price and
  stock below, category color bar, best-seller badge on the top 8.
- **Multiple open invoices** in tabs (max 6), each preserving its cart;
  F4 new tab, Ctrl+Tab cycles, F2 search, F9 submit — shortcuts act only on
  the active tab and never behind the lock screen.
- Fits the screen with **no page scroll** at desktop sizes; the item grid and
  cart lines scroll internally.
- Barcode/SKU quick entry with Enter; Arabic-insensitive search
  (ة/ه, إ/ا, ى/ي, Arabic-Indic digits all normalized).
- Payment methods: cash, wallet, bank — wallet/bank money goes to the Bank
  account and is excluded from drawer expectations.
- Customer change calculator with quick amounts; underpayment is blocked.
- **Price lock:** a cashier without the `price_override` permission sells only
  at system prices — no unit-price editing, no discounts, no free lines.
  The same guard applies to offline-synced sales.
- Below-cost guard: selling under average cost needs the `below_cost`
  permission.
- No receipt by default (the first shop does not print); a success popup
  auto-dismisses and offers optional 80mm thermal receipt printing.
- Previous-invoices browser with detail, previous/next, and repeat-into-cart.
- Cart persistence across navigation and restarts.
- After each sale the context resets (customer, settlement, rep, dates), so a
  walk-in cash sale can never book to the previous customer on credit.

## 5. Inventory

- Items with categories, min-stock levels, active/inactive, and multiple units
  of measure (piece/dozen/carton), each unit with its own barcode and price;
  stock is kept in the base unit.
- Moving-average cost that can never go negative after an offline oversell
  is covered by a cheap purchase.
- Stock count with automatic difference invoices (above), warehouse transfers
  at source average cost, shortages report.
- Barcode label printing (CODE128, copies per item).
- Bulk price adjustment by percentage, optionally per category.
- CSV and Excel (.xlsx/.xls) import for items, parties, opening stock, and
  opening balances; per-row errors, duplicate-safe.

## 6. Users, roles, and permissions

Roles: **owner** (everything, cannot be restricted), **admin** (everything
except user management), **cashier**, **accountant**. The owner can override
any permission per user; changes apply immediately, including to open sessions.

Permission keys: `sell, purchase, returns, items, parties, payments,
expenses, cheques, installments, shift, stock, reports, import, settings,
backup, period_lock, sales_history, void_invoice, stock_adjust, drawer,
below_cost, price_override, party_credit, users`. The `users` permission is
never grantable to non-owners, which makes the audit log and restore
owner-only by construction.

Sign-in:

- Sahl-style sign-in screen: saved-account list, big amber "دخول النظام"
  button, email+password for new accounts.
- **PIN quick sign-in** (4–6 digits) per user, set by each user for
  themselves with their current password; 5 failures lock PIN for 15 minutes;
  Arabic-Indic digits are normalized; PIN is disabled on the cloud mirror.
- The desktop app **starts signed out on every launch**.
- Auto-lock after inactivity with PIN pad (physical keyboard supported).
- Each user can change their own password from Settings.
- Login throttling and timing-safe unknown-email handling.
- Registration is **single-company**: the first company registers on a fresh
  install; after that, registration is refused atomically. A fresh install
  shows an "إنشاء محل جديد" entry point.

## 7. Offline behavior

Two different things are both called "sync"; they are separate:

1. **Browser → local server (offline selling).** If the local server is
   unreachable, sales queue in a local outbox with an `OFF-…` number and a
   `client_uuid` generated *before* the first attempt, so a lost response can
   never duplicate an invoice. On reconnect the queue pushes idempotently;
   sales queued during a sync are never lost. A physically happened sale is
   never rejected for insufficient stock, but price/cost guards follow the
   syncing user's permissions. Sales only — purchases, returns, and reports
   need the local server.
2. **Shop PC → cloud mirror.** A full consistent snapshot (REPEATABLE READ)
   is pushed every 5 minutes (configurable 1–60) with a sync key. The cloud
   copy is read-only: writes are refused except auth and the mirror/backup
   endpoints. Stale snapshots are rejected. Deletes do not propagate; the
   domain uses deactivation and voiding instead.

Idempotency (`client_uuid`) also covers payments, expenses, drawer movements,
installment payments, cheques, and installment plans — double-clicks and
retries cannot duplicate money operations.

## 8. Updates and releases

- The app checks for updates from Settings and installs silently; data in
  `%APPDATA%\com.dokkan.app\data` is preserved and migrations run on start.
- **Trust model:** the update host is pinned at build time (not configurable),
  the manifest is **Ed25519-signed** (public key compiled into the binary,
  private key only in CI secrets), and the installer SHA-256 is verified
  before running. Unsigned or tampered manifests are refused.
- Release flow: bump `web/src/build.ts`, push to `main`. GitHub Actions runs
  the full test suite against a real PostgreSQL service plus clippy with
  `-D warnings` and the frontend tests; only then builds the Windows
  installer, signs the manifest, and publishes installer + manifest +
  signature to the Azure host.
- The build stamp is visible in the sidebar footer so the shop can always
  say which version is actually installed.
- Migration files are pinned to LF line endings (`.gitattributes`); a CRLF
  conversion once changed sqlx checksums and stopped the local server after
  an update — data was intact, and the fix is permanent.

## 9. Backup

- One-click backup/restore (restore is owner-only) using bundled
  `pg_dump`/`pg_restore`.
- **Daily automatic backup** on the shop PC, keeping the newest 14.
- **Off-device copy:** the daily dump is uploaded to the cloud host
  (`POST /sync/backup`, same sync key), keeping the newest 14 there, so a
  dead disk or stolen PC does not take the only copy. The cloud mirror is
  for viewing and is *not* a substitute for these backups.

## 10. Phone access

- **PWA** from the cloud URL: installable, bottom navigation, monitoring and
  reports. Read-only, because the cloud is a mirror.
- **Android APK** built with Rust/Tauri from the same codebase (currently a
  debug-signed ~120 MB arm64 build; a release keystore is the next step).
- Same-Wi-Fi/Tailscale browser access to the shop PC is also supported;
  the local API binds `0.0.0.0:18080` for this, PostgreSQL stays loopback.
  Never port-forward the local API to the public internet.

## 11. Interface and identity

- Product name **دكان** with a shop-awning logo (deep teal `#0C5B4C`, warm
  paper `#F7F3EA`, amber `#D98E1B`), used as the default everywhere:
  sign-in, sidebar, desktop/PWA/Android icons, window title.
- Each shop can set its own name and logo in Settings; the logo is
  downscaled before storage (a full-size phone photo once choked the
  webview and looked like a lost connection).
- Seven pages: Dashboard, POS, Goods, Purchases, Money, Reports, Settings —
  consolidated from eighteen, with an off-by-default advanced mode hiding
  rarely used surfaces. Features a role is permitted to use (cheques,
  installments, period lock, aging, trial balance) are never hidden behind
  advanced mode.
- Dark mode, touch mode, optional sale sound, Ctrl+K command palette,
  alert strip (shortages, no open shift, stale sync), hourly sales chart.
- All user-facing Arabic is Fusha, reviewed end to end; chat with the owner
  is Egyptian dialect, program text is not.

## 12. Security summary

- Argon2id passwords, 15-minute JWT access tokens, hashed rotating 30-day
  refresh tokens with atomic rotation.
- Single-company registration; pinned + signed updates (above).
- Server-side permission enforcement per request; read endpoints are gated
  too, and average cost is hidden from roles without stock/reports.
- Blind shift counting: expected cash is hidden until close for
  non-reports users.
- Return fraud guards: returns must link to the original invoice (or need
  price-override), quantities cannot exceed what was sold, free lines cannot
  bypass the price lock, client-sent tax fields are zeroed server-side.
- Stock counts are serialized with an advisory lock; count surplus cannot be
  booked by the accountant role by default.
- Known deferred items: tokens in `localStorage` (httpOnly-cookie migration
  is a larger change), incremental mirror sync, splitting the largest files.

## 13. Development history

Built phase by phase at the owner's direction, each phase delivered with
passing tests and a report before the next began:

1. **Phase 1 — business core:** money, stock, journal, returns, vouchers,
   cheques, installments, pricing, units, aging, credit limits, numbering,
   period locks. 66 tests.
2. **Phase 2 — PostgreSQL + Axum API:** atomic posting, multi-tenancy schema
   (effectively single-shop since single-company registration), JWT auth.
3. **Phase 3 — desktop UI + Tauri:** Arabic RTL interface, café tiles,
   standalone installer with embedded PostgreSQL.
4. **Phase 4 — reports and import.**
5. **Phase 5 — offline-first sync.**
6. **Phase 6 — ETA e-invoicing:** not started; needs accreditation.
7. **Phase 7 — Egyptian-market features:** expenses, cheques, shifts,
   installments, WhatsApp links, sales reps.
8. **Phases 8–9 — beta and launch:** the friendly-shop trial is the beta.

After the phases, the program was hardened in audited rounds driven by the
owner's rule — *no mistake in the money*:

- Security round: single-company registration, pinned/signed updates, atomic
  refresh, consistent mirror snapshot, streamed update files, CI test gate.
- Offline/money round: outbox race, pre-generated `client_uuid`, sync
  permission guards, no client oversell, batched snapshot, logout cache clear.
- Full audit rounds: F9 submitting all tabs, sale-context reset, price-lock
  bypasses, return-to-original linking, count atomicity, bank account,
  document allocations, idempotency, import dedup, shift-close journaling,
  returns netting, aging reconciliation, deferred interest, original-cost
  returns, stale-mirror rejection, one-request POS loading, cart persistence,
  Arabic search normalization, dead-code removal.
- Finish rounds: configurable shop identity, thermal receipts, daily
  auto-backup, POS payment methods, barcode labels, Excel import/export,
  bulk prices, per-item profit, Arabic user guide, product identity,
  sign-out on launch, first-run registration fix, off-device backup upload,
  cheque/plan idempotency, full Arabic review, role-reachability audit
  (accountant sales history, own password change, ungated permitted
  features, gated dashboard actions).

## 14. Operations

- **Shop PC:** source at `C:\Users\MVP\Downloads\dokkan-source (2)\dokkan`
  (manual-build fallback), data/logs/backups under
  `%APPDATA%\com.dokkan.app\data` (server log at `data\logs\server.log`),
  health at `http://127.0.0.1:18080/health`. Manual update fallback: stop
  Dokkan/dokkan-server/dokkan-standalone/postgres, extract the new source,
  run `build-windows.ps1` in **PowerShell** (not cmd), reinstall.
- **Cloud VM:** `dokkan-server`, resource group `dokkan-rg`, Spain Central,
  Standard_B2ts_v2 (2 vCPU, 1 GiB), Ubuntu 24.04, static IP with DNS label
  `mvp-dokkan`. Azure for Students credit (~$100, expires 2027-03-08) covers
  roughly $8.32/month compute plus disk/IP; plan migration before exhaustion.
- **Cloud redeploy:** upload a source tarball excluding `deploy/.env` and
  `deploy/Caddyfile` (the Caddyfile also routes the MVP Closing app —
  overwriting it breaks that app), verify the hash on the VM, then build
  Docker targets **sequentially** (`--target server`, then `--target web`,
  then compose) — parallel stages thrash swap on the 1 GiB VM. Verify health,
  manifest + 64-byte signature, closing-app health, and registration refusal.
- **Secrets:** GitHub fine-grained token scoped to the Dokkan repo only
  (never the graduation-project organization), update-signing private key,
  Azure SSH key, and the cloud sync key are stored outside the repo and are
  never committed or repeated. Losing both copies of the signing key breaks
  signed updates until a manually installed build carries a new public key.

## 15. Known limitations and open items

- Drawer balance vs the shop's old system differed by ~14 EGP at last
  comparison (not measured in the same moment); cause not yet confirmed —
  no balancing figure should be booked before a simultaneous comparison.
- No tax/ETA yet; small unregistered shops only.
- Installer is unsigned (SmartScreen warning on manual install); Android APK
  is debug-signed.
- No delete/reversal UI for expenses, cheques, drawer movements, or
  installments; corrections use reversing entries.
- Receipt and barcode-label printing not yet verified on a real printer.
- Clean-install test on a stranger's Windows machine not yet done.
- Per-shop cloud provisioning, licensing, and pricing model not yet decided;
  the recommended path is one friendly shop on a free 3–4 week parallel
  trial before pricing.
- Accountant review of journal assumptions and test-coverage measurement
  remain open.
- Deferred engineering: outbox to IndexedDB, httpOnly cookies, incremental
  mirror sync, splitting `crates/server/src/lib.rs` (~2,700 lines),
  `post_invoice`, `phase7.rs`, `App.tsx`, `InvoiceBuilder.tsx`, and updating
  the hand-maintained OpenAPI document.

## 16. Companion app: MVP Closing

A completely separate app (own login, database, and link) on the same Azure
VM at `/mvp-closing/`, digitizing the shop's paper daily-closing sheet:
three shift admin names, closing amount, transfers (bank / Vodafone Cash /
InstaPay, aggregated by person and method), manual expense categories
aggregated at month end, increases, morning/evening joker,
net = closing + increases − transfers − expenses, a 10-item cleanliness
checklist, maintenance log, and bank-statement-style Excel exports for the
accountant. It has autosave with draft recovery, review-before-lock,
undo-delete, staff name management that propagates renames through history,
and hardened sessions (PBKDF2 600k, CSRF origin checks, security headers,
login throttling). It is intentionally not part of Dokkan.
