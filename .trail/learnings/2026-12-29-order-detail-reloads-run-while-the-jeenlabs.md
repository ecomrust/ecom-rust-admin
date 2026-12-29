---
title: Order detail reloads run while the page is busy
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-payment-methods-22fb
id: l-8f7f005d
scope: repo
status: active
replaces: l-3a445d06
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/orders.rs
  - src/ui.rs
  - tests/orders.rs
  - src/settings_payments.rs
---

## Decided
- Every reload on order detail runs while `busy` is set and then shows its answers with `Load::replace`. Swapping in a skeleton moved the page under the pointer, and a background reload could overwrite a newer write or reset what staff had typed.
- A failed order read after a change is retried once by `reread_order` before `busy` clears.
- Delete failures on the payment method form show beside the Delete payment method button, because the top of that form is off-screen on phones.
## Tried and ruled out
- A background `Load::refresh` that kept the old order usable: its late answer undid a newer refund status and reset a typed tracking number.
In the code: `src/ui.rs` `Load::replace`; `src/orders.rs` `show_order`, `reread_order`, `resync`; `src/settings_payments.rs` `Payments::form`.
