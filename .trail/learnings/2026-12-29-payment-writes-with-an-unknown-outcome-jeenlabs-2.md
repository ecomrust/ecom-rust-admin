---
title: Payment writes with an unknown outcome keep their idempotency key
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-payment-actions-22fb
id: l-c57c782a
scope: repo
status: active
replaces: l-67650556
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/api.rs
  - src/locales/en.json
  - src/orders.rs
  - tests/orders.rs
  - e2e/harness.mjs
---

## Decided
- `Retries` in `src/api.rs` holds each payment write whose outcome is unknown with the key that sent it, and reuses that key for the identical request. A fresh key after a lost refund response would refund the customer twice.
- A held key is dropped only after success or a refusal from the payment handler listed in `refused`. Session refresh, access, and other failures can happen before the kernel reads the key, so they settle nothing.
- `Billing::held` shows a retry button for each held write on its payment, even when the action is no longer offered, because the lost write may already have spent the balance.
- A retry of a held refund skips the client's balance check, because the first refund may already have lowered the balance.
- `provider_unavailable` drops the key, since the kernel would replay that refusal.
## Watch out
- `validation_error` counts as a refusal only when it names `amount` or `tax_amount`, because session refresh can also return it.
In the code: `src/api.rs` `Retries`, `unsettled`, `refused`; `src/orders.rs` `Billing::held`, `AmountForm::check_with`; `e2e/harness.mjs` `losing`.
