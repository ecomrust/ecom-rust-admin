---
title: One-time success flags leave the address after they are shown
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-inventory-22fb
id: l-5c49839d
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/inventory.rs
  - src/locales/en.json
  - src/transfers.rs
  - src/ui.rs
  - tests/inventory.rs
  - tests/transfers.rs
---

## Decided
- `take_flag` in `src/transfers.rs` reads `?created` or `?deleted` once and replaces the address without it, so a reload or the back button does not show the old success message again.
- `VariantPicker` pages through matches with `Pager` and resets its cursor from the wrapper's input event. Resetting inside the load effect would start a second request.
- After a stock change the ledger reloads through `Load::restart`, so the newest movement is on screen.

In the code: `src/transfers.rs`, `src/inventory.rs`, `src/ui.rs`.
