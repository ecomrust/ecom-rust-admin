---
title: Customer address edits resend the state when the country changes
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-customers-22fb
id: l-61de825b
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/customers.rs
  - src/locales/en.json
  - tests/customers.rs
---

## Decided
- `AddressForm` in `src/customers.rs` resends `state_code` whenever an edit changes `country_code`, because the kernel clears the stored state on a country change unless the request names one.
- Address edits send both default flags only when the Default address checkbox changed, so an address that is only the shipping or only the billing default keeps that split.
- `Inputs::body` checks and sends only changed values on an edit. A stored address without a postal code can still be edited, while new addresses require the same fields as storefront checkout.
- The address form offers the checkout address fields plus a label. `company`, `phone`, and `state_name` are shown when stored and never sent.
- Delete customer follows the kernel's `can_be_deleted`, since `orders_count` is refreshed later by a job and a live checkout also blocks deletion.
## Watch out
- The kernel makes a customer's first address the default whatever flags are sent, so the form shows that checkbox checked and disabled.
In the code: `src/customers.rs` `AddressForm`, `Inputs::body`, `Customer::can_delete`.
