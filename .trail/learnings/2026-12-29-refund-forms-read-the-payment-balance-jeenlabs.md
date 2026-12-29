---
title: Refund forms read the payment balance once when they open
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-payment-actions-22fb
id: l-28e6dec9
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/locales/en.json
  - src/orders.rs
  - tests/orders.rs
---

## Decided
- `Billing::refund_form` in `src/orders.rs` reads the refundable balance through a page-level `Load` started by `Billing::open`. Creating that load inside the form would refetch and flash its skeleton whenever the order is refreshed, and would hide the error kept after a refused refund.
- Issue refund follows a positive `refundable_amount`, which the kernel reports only for captured payments, including one whose abandoned void claim still reads `processing`.
- The refund amount starts blank, so staff choose how much to return.
In the code: `src/orders.rs` `Billing::refund_form`, `Payment::actions`, `AmountForm`.
