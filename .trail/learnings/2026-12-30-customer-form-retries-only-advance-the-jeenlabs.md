---
title: Customer form retries only advance the fields they sent
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-customers-22fb
id: l-e2949158
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/customers.rs
  - tests/customers.rs
---

## Decided
- After a customer or address edit whose outcome is unknown, `CustomerForm::save` and `AddressForm::submit` move the baseline forward only for the fields that request sent. Replacing the whole baseline made a retry overwrite changes someone else made meanwhile.
- Adding an address sends the default flags only when Default address is checked. The kernel reuses an identical saved address and applies the flags, so sending false cleared an existing default.
- An address edit that sends `state_code` clears a stored `state_name`, so the two cannot disagree.
- Only one address form is open at a time, so opening another cannot discard unsaved input.
- A failed Delete customer that finds the customer missing returns to the list, because the delete may have gone through before its answer was lost.
In the code: `src/customers.rs` `CustomerForm::save`, `AddressForm`, `Address::advance`, `Detail::delete`, `Detail::open`.
