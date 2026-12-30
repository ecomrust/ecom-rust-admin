---
title: CSV upload retries keep one Idempotency-Key
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-csv-22fb
id: l-5e1024da
scope: repo
status: active
replaces: l-f004117c
src: agent
touches:
  - Cargo.lock
  - Cargo.toml
  - src/settings_imports.rs
  - tests/imports.rs
---

## Decided
- A CSV upload holds one Idempotency-Key for the chosen file name and bytes. Retrying that same file calls `StoreClient::upload_to_with_key` with the held key, so the dashboard client rebuilds the same multipart boundary. A different name or bytes mints a new key. The helper lives in `held_upload_key` in `src/settings_imports.rs`.
- `start_import` still uploads whenever the file input has a name, and reuses the held file id only when that input is empty. A retry after a failed create must not import the previous file if staff chose another one.
- A failed import or export progress poll still schedules the next poll, so a short network error does not leave the detail on Queued.
- Customer CSV actions stay mounted while Create customer is open, so a ready Download CSV survives closing that form.

## Watch out
- Holding the upload key needs `upload_to_with_key` from the dashboard crates pinned at `f76ba983ec738856d620dd43c3674362acc3cee9`. The older `ce13f83` pin's `upload_to` always minted a new Idempotency-Key.

In the code: `src/settings_imports.rs` `held_upload_key`, `start_import`, `upload_panel`; `Cargo.toml` and `Cargo.lock` git pins; `tests/imports.rs`.
