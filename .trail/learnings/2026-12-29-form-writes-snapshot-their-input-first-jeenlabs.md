---
title: Form writes snapshot their input first and finish even after navigation
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-portal-22fb
id: l-07f1e18f
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - e2e/harness.mjs
  - src/auth.rs
  - src/catalog.rs
  - src/editor.rs
  - src/locales/en.json
  - src/orders.rs
  - src/product_form.rs
  - src/ui.rs
  - styles/admin.css
---

## Decided
- Start writes with `spawn_write` in `src/ui.rs`, which polls the future once so it reads form state before a navigation can dispose it. `ProductForm::save` copies every pending change into plain values and keeps sending them after the page closes, touching signals only through `try_` methods or while they are alive.
- Load data through `Load::start`, so only the newest run of a page load stores its answer.
## Watch out
- The browser test's `fits()` compares against the requested viewport width, because mobile Chrome widens `window.innerWidth` with overflowing content.

In the code: `src/ui.rs`, `src/product_form.rs`, `e2e/harness.mjs`.
