---
title: Promotion and tax edits send only what the form changed
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-promotions-and-taxes-22fb
id: l-586febcd
scope: repo
status: active
replaces: l-06f7b1a0
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/editor.rs
  - src/locales/en.json
  - src/promotions.rs
  - src/settings_taxes.rs
  - tests/promotions.rs
  - tests/taxes.rs
  - src/product_form.rs
  - src/ui.rs
---

## Decided
- `PromotionForm` in `src/promotions.rs` leaves `rules` and `actions` out of a PATCH unless the minimum or discount changed. Resending them rewrote a `gt` minimum and failed when a hidden product rule named a deleted product. A changed minimum keeps the stored operator and maximum, and clearing it keeps a maximum with a zero minimum.
- `PartialField` writes to its input only when the value differs, so `validity.badInput` survives until submit. `TextField` rewrites the value on every input and clears that flag.
- `CategoryForm` and `RateForm` in `src/settings_taxes.rs` send only changed fields on an edit, so a rename cannot undo another staff member's change.
- `fraction` accepts tax percentages with at most two decimals, because the kernel reads a rate fraction with at most four decimals.
- `save_errors` in `src/product_form.rs` treats any `price` field error like `invalid_price`, because product and variant routes report an oversized price as `validation_error` on `price`.
- `Totals` in `src/ui.rs` falls back to the aggregate amounts only when an order has no typed lines of that kind.
## Tried and ruled out
- Remembering `badInput` from the input event: clearing the remaining segments of a date input fires no further input event, so the flag stayed set.
## Watch out
- The kernel applies only the best order discount, so an order shows one promotion discount.
In the code: `src/promotions.rs`, `src/settings_taxes.rs`, `src/product_form.rs`, `src/ui.rs`.
