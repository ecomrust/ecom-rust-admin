---
title: Stock screens check for an existing level before upserting and sign movements by counter
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-inventory-22fb
id: l-39a57eba
scope: repo
status: active
src: agent
touches:
  - src/api.rs
  - src/editor.rs
  - src/lib.rs
  - src/locales/en.json
  - src/ui.rs
  - styles/admin.css
---

## Decided
- Adding a stock level first pages through `GET /stock_levels` at that location, narrowed by product name, and refuses a pair that already exists. `POST /stock_levels/bulk_upsert` would otherwise overwrite the existing count, and the list has no variant filter.
- The movement ledger signs each quantity by its effect on the counter it changes: `allocated` and `reserved` are positive, `released`, `unreserved` and `shipped` are negative. The kernel stores those kinds as positive magnitudes.
- Order allocations show no expiry, because the kernel ignores `expires_at` on those rows.
- New screens load through `Load::view_as` or `Load::record_as` with their own loading and error copy. `Load::view` keeps the original shared copy for the older pages.

In the code: `existing_level` and `Movement::signed` in `src/inventory.rs`, `Load` in `src/ui.rs`.
