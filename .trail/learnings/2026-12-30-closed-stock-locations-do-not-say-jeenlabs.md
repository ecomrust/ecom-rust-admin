---
title: Closed stock locations do not say pickup is offered
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-digital-and-pickup-22fb
id: l-2298850e
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/settings_locations.rs
  - tests/locations.rs
---

## Decided
- `pickup_label` in `src/settings_locations.rs` uses `Location::offers_pickup`, so an inactive location that still has Offer pickup checked reads Not offered. Shoppers cannot collect there, and the pickup method form already hides those locations.
In the code: `src/settings_locations.rs` `pickup_label`; `tests/locations.rs` `closed_locations_do_not_offer_pickup`.
