---
title: Payment write errors go on the amount form only when that form is open
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-payment-actions-22fb
id: l-13caa436
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - e2e/harness.mjs
  - src/orders.rs
  - tests/orders.rs
---

## Decided
- `AmountForm::refuse` in `src/orders.rs` shows an amount refusal on the form only when the same action and payment's form is open. Otherwise the message goes on the Payment card, because a held retry can be sent with no form on screen.
- `Page.rewrite` in `e2e/harness.mjs` keeps the rewriter it started with, since a test may turn interception off while a response is still being read.
In the code: `src/orders.rs` `AmountForm::refuse`, `Billing::send`; `e2e/harness.mjs` `rewrite`.
