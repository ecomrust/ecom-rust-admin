---
title: List header actions wait for the list and fulfillment writes refresh the order
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-fulfillment-22fb
id: l-be91a76e
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/inventory.rs
  - src/locales/en.json
  - src/orders.rs
  - src/products.rs
  - tests/delivery.rs
  - tests/orders.rs
  - src/settings_delivery.rs
---

## Decided
- `header_action` in `src/products.rs` and `list_action` in `src/inventory.rs` hide the header's create action until the list has loaded. Showing it during the load moved it into the empty state a moment later, so a click aimed at the header missed, and the browser test timed out opening the product editor under load.
- Fulfillment state lives outside the order detail view in `src/orders.rs`, because every fulfillment write replaces the order and rebuilds that view. After a write, or a refusal that means the fulfillment changed, both the order and its fulfillments are read again, since a partial shipment creates a new fulfillment for the remainder.
- Fulfillment quantities are grouped by order line, because one line can appear twice in a fulfillment and the kernel takes one quantity per line.
- Delivery method writes omit the calculator currency, so the kernel applies the store currency.
## Watch out
- A `backorder` fulfillment status can hide a partial shipment, so Cancel order also checks the loaded fulfillments for shipped units.

In the code: `src/products.rs`, `src/inventory.rs`, `src/orders.rs`, `src/settings_delivery.rs`.
