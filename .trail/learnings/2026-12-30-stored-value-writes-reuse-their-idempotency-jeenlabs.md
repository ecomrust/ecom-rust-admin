---
title: Stored-value writes reuse their idempotency key and a blank profile save rereads the customer
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-gift-cards-22fb
id: l-2c7bc0a3
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/customers.rs
  - src/lib.rs
  - src/locales/en.json
  - src/ui.rs
  - tests/customers.rs
  - tests/orders.rs
  - src/api.rs
---

## Decided
- Gift card and store credit writes go through `Retries` in `src/api.rs`, so a retry after a lost response reuses its Idempotency-Key. A second issue with a fresh key would create a second balance.
- A gift card is treated as unused only while `amount_used` is zero and its usage list is empty. An open hold leaves the amount unused but the kernel refuses edit and cancel.
- When a customer profile save has nothing left to send, `CustomerForm::save` rereads the customer. Returning the form's starting record showed the profile from before a save that had already landed.
- Gift card success notices stay on the page signal. The list and detail share one route, so a `created` query flag is dropped before the same page can show it.

In the code: `src/loyalty.rs`, `src/customers.rs` `CustomerForm::save`, `src/ui.rs` `Totals`.
