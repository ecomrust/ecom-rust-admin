---
title: CSV mapping selects stay on the page owner
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-csv-22fb
id: l-ffef5fe1
scope: repo
status: active
src: agent
touches:
  - README.md
  - e2e/admin.e2e.mjs
  - src/customers.rs
  - src/lib.rs
  - src/locales/en.json
  - src/products.rs
  - src/settings_delivery.rs
---

## Decided
- Column mapping selects in `src/settings_imports.rs` are created with `Rows::here()`, so the signals belong to the imports page. Creating them inside the load `Effect` disposed them on the next run and the wasm view panicked while reading the select.
- `ListCsvActions` sits under the product and customer headers, not inside the header's reactive children. A list reload remounted `ExportBar` and dropped the finished export before Download CSV appeared.
- CSV upload uses `StoreClient::upload_to` on `/imports/upload`. The browser only checks the `.csv` name and the 100 MiB size; the kernel parses the file.

## Watch out
- `Route::Imports` is allowed for `write_products` or `write_customers`. A staff member with only `write_customers` now sees Imports and exports on the settings index.

In the code: `src/settings_imports.rs` `import_detail`, `ListCsvActions`, `start_import`; `src/products.rs` `products_page`; `src/customers.rs` `customers_page`.
