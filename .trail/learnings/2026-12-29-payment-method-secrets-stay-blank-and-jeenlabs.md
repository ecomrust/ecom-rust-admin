---
title: Payment method secrets stay blank and new webhook methods open their editor
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-payment-methods-22fb
id: l-96ce0587
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - e2e/harness.mjs
  - src/locales/en.json
  - src/settings_payments.rs
  - tests/payments.rs
---

## Decided
- Secret inputs in `MethodForm` always start empty and blank ones are left out of the request, because the kernel keeps a stored secret when none is sent and only returns a masked hint.
- Creating a method that has a `webhook_url` opens its editor, because the provider issues the webhook signing secret only after that URL exists.
- The browser test always points `api.stripe.com` at a local address, so no test can reach the real Stripe API.
## Watch out
- The kernel reports every secret error under the `secrets` field with the key name first, so `MethodForm::submit` moves it onto that input.
In the code: `src/settings_payments.rs` `MethodForm`, `Payments::form`; `e2e/harness.mjs` `startStripeMock`.
