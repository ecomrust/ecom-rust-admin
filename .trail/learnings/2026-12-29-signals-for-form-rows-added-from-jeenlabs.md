---
title: "Signals for form rows added from click handlers belong to the form's owner"
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-portal-22fb
id: l-d270c01a
scope: repo
status: active
src: agent
touches:
  - Cargo.lock
  - Cargo.toml
  - src/api.rs
  - src/lib.rs
  - src/locale.rs
  - src/locales/en.json
  - src/ui.rs
  - styles/admin.css
---

## Decided
- Create per-row form signals under the reactive owner that created the form, using `Rows` from `src/ui.rs`. Leptos runs click handlers inside the clicked control's owner, and a control that hides itself when clicked would otherwise dispose the new rows, which crashes the page with an unreachable error on the next read.

In the code: `OptionForm::row` in `src/catalog.rs` and the variant and media rows in `src/product_form.rs`.
