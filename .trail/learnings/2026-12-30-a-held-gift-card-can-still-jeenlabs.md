---
title: A held gift card can still be canceled
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-gift-cards-22fb
id: l-79c5b952
scope: repo
status: active
replaces: l-2c7bc0a3
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/locales/en.json
  - src/loyalty.rs
  - tests/loyalty.rs
  - src/api.rs
  - src/customers.rs
---

## Decided
- Gift card and store credit writes go through `Retries` in `src/api.rs`, so a retry after a lost response reuses its Idempotency-Key. A second issue with a fresh key would create a second balance.
- Edit stays hidden unless `amount_used` is zero and the usage list is empty. Cancel stays available for an active card with `can_be_deleted`, including a card whose only use is an open hold, because the kernel releases that hold and then cancels.
- Issue store credit with `?customer=` shows the customer load error and Close form when that customer cannot be loaded. The loading copy stays only while the request is running.
- When a customer profile save has nothing left to send, `CustomerForm::save` rereads the customer.
- Gift card success notices stay on the page signal, because the list and detail share one route.

In the code: `src/loyalty.rs` `GiftCard::can_cancel`, `store_credits_page`; `src/customers.rs` `CustomerForm::save`.
