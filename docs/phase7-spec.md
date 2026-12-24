# Phase 7 (subset) — expenses, shift close, cheques

Chosen by Ziad 2026-12-24 over ETA. Installments/WhatsApp/reps deferred.

## Expenses
- `expenses` table; category free text (UI presets: rent, utilities,
  salaries, transport, maintenance, marketing, other), amount > 0,
  settlement cash (Dr 503 / Cr 101) or credit to a supplier
  (Dr 503 / Cr 201 with party). Journal via core `expense_entry`, so P&L
  (503) and supplier balance move immediately. No delete: accounting
  documents are not erased; reversal is a future feature.

## Cheques
- `cheques` table, direction in/out, party, number, bank, amount, due
  date, state. Transitions run through the core state machines and post
  their journal in the same transaction:
  - Incoming: receive Dr105/Cr102(party) → deposit (no journal) →
    clear Dr101/Cr105, or bounce Dr102(party)/Cr105; postpone changes
    due date from received/deposited.
  - Outgoing: issue Dr201(party)/Cr203 → pay Dr203/Cr101, or bounce
    Dr203/Cr201(party).
- Invalid transitions are validation errors, never silent.

## Shift close (إقفال وردية)
- One open shift per branch. Open with opening cash; close with counted
  cash. Expected cash = opening + net movement of the Cash account (101)
  in journal entries created while the shift was open — this covers cash
  sales/returns, vouchers, cash expenses/purchases and cleared/paid
  cheques with no per-document bookkeeping. Breakdown grouped by
  document type for the close screen. Difference = counted − expected,
  stored with the shift; no journal is posted for the difference
  (owner decides how to treat shortages).
