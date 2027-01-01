---
title: Plugin table labels stay owned for the render
author: JeenLabs
date: 2027-01-01
branch: cursor/admin-plugins-page-22fb
id: l-b2e4f82e
scope: repo
status: active
src: agent
touches:
  - src/plugin_ui.rs
  - tests/plugins.rs
---

## Decided
- Plugin table headers keep owned labels for the render. The pinned `ecom_ui::Table` takes `&'static str` columns, and leaking each plugin label would keep those strings for the life of the admin session.

## Tried and ruled out
- Passing plugin labels to `ecom_ui::Table` with `Box::leak`. That leak blocks merge, and the admin pin cannot move to a kernel change in this round.

## In the code
- `src/plugin_ui.rs` `table_rows`
- `tests/plugins.rs` `plugin_table_uses_admin_table`
