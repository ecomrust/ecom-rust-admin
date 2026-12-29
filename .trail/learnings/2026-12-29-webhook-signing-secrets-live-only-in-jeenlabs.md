---
title: Webhook signing secrets live only in the page that received them
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-webhooks-22fb
id: l-2a31ac92
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - e2e/harness.mjs
  - src/lib.rs
  - src/locales/en.json
  - src/settings_webhooks.rs
  - tests/webhooks.rs
---

## Decided
- `Endpoint` in `src/settings_webhooks.rs` has no secret field. Only `Issued`, the create or rotate answer, carries it, and the page keeps it in a signal that Hide secret, a new form, or leaving the page clears. The kernel returns the secret once, so later reads must not be able to show it.
- After creating a webhook the secret panel shows on the list page, because carrying the secret to the detail page would need storage outside the page.
- `WebhookForm` leaves the address check to the kernel, since development servers may allow plain HTTP hosts.
- Webhook edits send only changed fields and keep subscriptions outside the six offered groups, because a PATCH replaces the whole list.
- After a test event or redelivery, `Detail::follow` rereads deliveries a few times while one is pending. The kernel only queues the delivery, so the first read shows it pending.
- The browser test allows `127.0.0.1` for webhooks and uses its own local receiver, so no webhook leaves the machine.
## Watch out
- A delivery fails only after five attempts, so the browser test shows a delivery as failed by rewriting the list response and then redelivers it through the kernel.
- The kernel treats a repeated shipment without tracking as the same shipment, so a stale fulfillment check in the browser test sends different tracking.
In the code: `src/settings_webhooks.rs` `Issued`, `WebhookForm`, `Detail::follow`; `e2e/harness.mjs`; `e2e/admin.e2e.mjs` `receiver`.
