---
title: B2B admin screens follow the kernel routes and reject named format captures in view
author: Cursor
date: 2027-01-01
branch: cursor/admin-b2b-screens-22fb
id: l-58eaf546
scope: repo
status: active
src: agent
touches:
  - Cargo.lock
  - Cargo.toml
  - e2e/admin.e2e.mjs
  - src/b2b.rs
  - src/companies.rs
  - src/groups.rs
  - src/lib.rs
  - src/locales/en.json
  - tests/b2b.rs
  - tests/orders.rs
---

## Decided
- Catalog, price-list, customer-group, and company pages register the dashboard routes added with the B2B Admin APIs. Catalog create opens the detail page, where the name sits in an input, so the live check waits for "Open price list".
- A catalog-owned price list can already be active after quantity breaks. Activate only when that button is present. A new standalone list stays draft until it has a price.
## Tried and ruled out
- Named captures such as `{path}` inside a `format!` string that sits in `view!`. The macro treats `{path}` as a view node and the file does not parse.
- Closing a multiline `Callback::new` and the button tag on one line as `})}>`. Split the callback close from the tag.
## Watch out
- `trail check` flags the locale text "Customer group" against a learning about reading a customer id from admin order JSON. These screens never read orders.
