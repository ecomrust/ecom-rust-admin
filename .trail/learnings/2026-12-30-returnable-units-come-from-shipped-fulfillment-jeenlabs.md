---
title: Returnable units come from shipped fulfillment items minus open returns
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-returns-22fb
id: l-e66c350c
scope: repo
status: active
src: agent
touches:
  - README.md
  - src/locales/en.json
  - src/orders.rs
  - tests/orders.rs
---

## Decided
- Admin order detail computes returnable quantity as a shipped or returned fulfillment item's quantity minus units on returns that are not canceled. The kernel rechecks that quantity on create.
- Store credit is offered on a return refund only when the order belongs to a customer. The admin order payload has no customer id, so the portal matches the order email to a customer and checks that customer's orders.
- Receive items stays available after a partial receipt, because the kernel marks the return received as soon as any units arrive.
## Tried and ruled out
- Reading customer id from the admin order: that field is not in the order JSON.
In the code: `returnable`, `order_has_customer`, and `OrderReturn::open_receive` in `src/orders.rs`.
