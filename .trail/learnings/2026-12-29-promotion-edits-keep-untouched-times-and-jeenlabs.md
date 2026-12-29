---
title: Promotion edits keep untouched times and the rules and actions the form cannot edit
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-promotions-and-taxes-22fb
id: l-06f7b1a0
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/locales/en.json
  - src/orders.rs
  - src/ui.rs
  - tests/orders.rs
  - src/promotions.rs
  - src/settings_taxes.rs
  - src/product_form.rs
---

## Decided
- `PromotionForm` in `src/promotions.rs` sends back the stored timestamp when a start or end is unchanged, because the `datetime-local` input drops seconds. Rules other than `item_total` and actions other than the first order discount are sent back as they were, since a PATCH replaces both lists.
- `fraction` in `src/settings_taxes.rs` accepts tax percentages with at most two decimals, because the kernel reads a rate fraction with at most four decimals.
- `save_errors` in `src/product_form.rs` treats any `price` field error like `invalid_price`, because product and variant routes report an oversized price as `validation_error` on `price`.
- `Totals` in `src/ui.rs` falls back to the aggregate discount, fee, and tax amounts only when an order has no typed lines of that kind, so older orders still add up.
## Watch out
- The kernel applies only the best order discount, so an order shows one promotion discount.
In the code: `src/promotions.rs`, `src/settings_taxes.rs`, `src/product_form.rs`, `src/ui.rs`.
