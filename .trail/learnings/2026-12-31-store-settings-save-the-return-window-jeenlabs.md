---
title: Store settings save the return window on the default market
author: JeenLabs
date: 2026-12-31
branch: cursor/admin-settings-22fb
id: l-9d7cb272
scope: repo
status: active
src: agent
touches:
  - src/settings_store.rs
  - src/settings.rs
  - e2e/admin.e2e.mjs
---

## Decided
- `StoreForm` in `src/settings_store.rs` loads `GET /store` and `GET /markets`, then saves store fields with `PATCH /store` and `lock_version`, and writes `return_window_days` with `PATCH /markets/{id}` on the default market. A blank window is sent as null so returns stay unlimited.
- A blank return window is stored on the market, not in `stores.settings`, because that is where the kernel keeps `return_window_days`.
## Tried and ruled out
- Sending `return_window_days` only on `PATCH /store`: the kernel accepts it, but the settings contract saves the window on the default market.
## Watch out
- After a permission rewrite in the live browser test, call `page.goto` so the shell refetches `/me`. Clearing the rewrite alone leaves the previous keys on screen.

In the code: `src/settings_store.rs`, `src/settings.rs`, `e2e/admin.e2e.mjs`.
