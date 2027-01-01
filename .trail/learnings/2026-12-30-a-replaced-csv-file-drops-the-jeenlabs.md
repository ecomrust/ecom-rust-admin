---
title: A replaced CSV file drops the held upload
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-csv-22fb
id: l-f004117c
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/customers.rs
  - src/settings_imports.rs
  - tests/imports.rs
---

## Decided
- `start_import` uploads whenever the file input has a name, and reuses the held file id only when that input is empty. A retry after a failed create must not import the previous file if staff chose another one.
- A failed import or export progress poll still schedules the next poll, so a short network error does not leave the detail on Queued.
- Customer CSV actions stay mounted while Create customer is open, so a ready Download CSV survives closing that form.

## Watch out
- The pinned dashboard client `upload_to` always mints a new Idempotency-Key. Admin cannot hold the CSV upload key until that helper accepts one.

In the code: `src/settings_imports.rs` `start_import`, `import_detail`, `export_detail`; `src/customers.rs` `customers_page`.
