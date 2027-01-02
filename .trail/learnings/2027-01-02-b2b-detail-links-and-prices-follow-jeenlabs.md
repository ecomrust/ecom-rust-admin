---
title: B2B detail links and prices follow the store path and currency
author: JeenLabs
date: 2027-01-02
branch: cursor/admin-b2b-screens-22fb
id: l-b34828f2
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/b2b.rs
  - src/companies.rs
  - src/customers.rs
  - src/groups.rs
---

## Decided
- Open price list, Open catalog, and company-tree names use `store_href`, the same way list rows already do. A relative href resolves against the current detail path and opens a missing page.
- Catalog product reads and quantity-break saves use `dashboard_context.default_currency`. A store whose currency is not USD hides the catalog price and refuses a USD list price.
- The catalog assign form stays hidden while an assignment exists. Removing that assignment shows the form again. The kernel accepts a second assignment, so the screen is what keeps one audience.
- Group and company customer pickers follow the customer-list cursor until the last page. The Select helper stays.
- The price-list Catalog column shows the catalog name. A list with no catalog still says Standalone.
- Live coverage starts a second kernel for a Germany store, because first-run setup creates one store. Localhost cookies are shared across ports, so that store is checked after the first store signs out.

## Tried and ruled out
- Loading only the first 25 customers. A customer on the next page cannot be selected.
- Waiting for "Product saved." after a Germany product save. The saved editor can already be showing after that notice leaves.

## Watch out
- `trail check` still flags the locale text "Customer group". These screens never read orders.

In the code:
- `src/b2b.rs`, `src/companies.rs`, `src/groups.rs`, `src/customers.rs`
- `e2e/admin.e2e.mjs`
