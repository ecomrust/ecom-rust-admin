---
title: "Payment actions follow the kernel's flags rather than the payment status"
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-payment-actions-22fb
id: l-2250aae4
scope: repo
status: active
src: agent
touches:
  - src/locales/en.json
  - src/orders.rs
  - tests/orders.rs
---

## Decided
- `Payment::actions` in `src/orders.rs` offers capture and void from `can_capture` and `can_void` even when the status reads `processing`. The kernel reports those flags for an abandoned, unsent claim that the next action releases, and a payment that is really processing has both flags off. Only `outcome_unknown` hides actions regardless of the flags.
- Every payment write rereads the order and its payments, including after a failure, because a refused or unanswered capture or void may still have changed the payment.
- The capture form accepts only the full amount, since the kernel refuses partial captures.
## Watch out
- The open payment form's amount lives on the page in `Billing`, so a refresh of the order keeps what was typed.
In the code: `src/orders.rs` `Payment::actions`, `AmountForm`, `Billing`.
