---
title: Order detail writes fetch their lists before finishing
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-payment-methods-22fb
id: l-3a445d06
scope: repo
status: active
src: agent
touches:
  - README.md
  - e2e/admin.e2e.mjs
  - src/orders.rs
  - src/settings_payments.rs
  - src/ui.rs
  - tests/orders.rs
---

## Decided
- Fulfillment, payment, and cancel writes on order detail fetch the affected lists while still busy and then show them with `Load::replace`. Swapping in a skeleton moved the page under the pointer, and reloading in the background left stale actions clickable.
- Delete failures on the payment method form show beside the Delete payment method button, because the top of that form is off-screen on phones.
In the code: `src/ui.rs` `Load::replace`, `Load::refresh`; `src/orders.rs` `Shipping::send`, `Billing::send`, `order_page`; `src/settings_payments.rs` `Payments::form`.
