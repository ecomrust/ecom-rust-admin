---
title: Pickup methods offer only open pickup locations
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-digital-and-pickup-22fb
id: l-08dd2a96
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/lib.rs
  - src/locales/en.json
  - src/orders.rs
  - src/settings_delivery.rs
  - tests/delivery.rs
  - tests/digital.rs
---

## Decided
- The pickup location choices in `MethodForm` of `src/settings_delivery.rs` list active locations that offer pickup, plus any location the method already uses. The kernel accepts other locations but never offers them to shoppers, and hiding a used one would drop it silently.
- Without `read_stock`, a pickup method keeps and resends its stored locations, because listing stock locations needs `read_stock`.
- `LocationForm` in `src/settings_locations.rs` sends only changed fields on an edit and leaves an unchanged name alone, since the seeded default location can carry a store name longer than 255 characters.
- Pickup instructions are sent only while Offer pickup is on, so turning pickup off keeps the stored text.
In the code: `src/settings_delivery.rs` `MethodForm::places`; `src/settings_locations.rs` `LocationForm::call`.
