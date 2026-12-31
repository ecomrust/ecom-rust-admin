---
title: Store settings clear blank fields and save the window in one store write
author: JeenLabs
date: 2026-12-31
branch: cursor/admin-settings-22fb
id: l-7e431250
scope: repo
status: active
replaces: l-9d7cb272
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/settings_store.rs
  - tests/store.rs
---

## Decided
- `StoreForm` in `src/settings_store.rs` sends `""` for a blank storefront URL, sender email, and support email. The kernel treats JSON `null` as leave the stored value, so `null` cannot clear those fields.
- One save is a single `PATCH /store` with `lock_version` and `return_window_days`. The kernel writes the default market window in that same transaction. A blank window is still JSON `null`.
- The storefront URL scheme is compared without caring about case, because the kernel accepts `HTTPS://`.
## Tried and ruled out
- A second `PATCH /markets/{id}` after `PATCH /store`: a failed market write left the new store fields and a bumped `lock_version` while the banner said the save failed.
## Watch out
- After a permission rewrite in the live browser test, call `page.goto` so the shell refetches `/me`.

In the code: `src/settings_store.rs`, `tests/store.rs`, `e2e/admin.e2e.mjs`.
