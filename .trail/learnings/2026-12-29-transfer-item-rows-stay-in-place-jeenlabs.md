---
title: Transfer item rows stay in place after a save
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-inventory-22fb
id: l-dd0465be
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/inventory.rs
  - src/lib.rs
  - src/locales/en.json
  - styles/admin.css
---

## Decided
- Saving transfer items only advances the saved baseline in `ItemsForm`. The rows are keyed by variant id, so replacing them with new signals would leave the rendered inputs bound to the old ones. Inputs stay disabled while a write runs, so the rows already match what was saved.
- Mark in transit saves unsaved items first and ships only after that save succeeds. A failed shipment keeps the advanced baseline, so a retry does not save the items again.
- A transfer started from a stock level opens `transfers?new&variant_id=…&stock_location_id=…` and creates the draft with one unit of that variant.
## Watch out
- A cart holds stock only once it has an email or a shipping address, so browser tests that need a cart reservation patch the cart first.

In the code: `src/transfers.rs`, `src/inventory.rs`, `e2e/admin.e2e.mjs`.
