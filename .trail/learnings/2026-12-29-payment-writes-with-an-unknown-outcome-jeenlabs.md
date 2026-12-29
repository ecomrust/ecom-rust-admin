---
title: Payment writes with an unknown outcome keep their idempotency key
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-payment-actions-22fb
id: l-67650556
scope: repo
status: active
src: agent
touches:
  - Cargo.lock
  - Cargo.toml
  - e2e/admin.e2e.mjs
  - e2e/harness.mjs
  - src/api.rs
  - src/orders.rs
  - tests/common/mod.rs
  - tests/orders.rs
---

## Decided
- `Retries` in `src/api.rs` holds each payment write whose outcome is unknown with the key that sent it, and reuses that key for the identical request. A fresh key after a lost refund response would refund the customer twice.
- The held writes live on the page in `Billing`, so closing and reopening the form keeps them.
- A retry of a held refund skips the client's balance check, because the first refund may already have lowered the balance.
- `provider_unavailable` and `plugin_unavailable` drop the key, since the kernel would replay that refusal. `idempotency_key_in_progress` and `idempotency_outcome_unknown` keep it, and so does a retry turned away with 401, 403, or 429 before the kernel reads the key.
In the code: `src/api.rs` `Retries`, `unsettled`; `src/orders.rs` `AmountForm::check_with`; `e2e/harness.mjs` `losing`.
