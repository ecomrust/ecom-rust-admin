---
title: Plugin nav cache must not redraw the open admin page
author: JeenLabs
date: 2027-01-01
branch: cursor/admin-plugins-page-22fb
id: l-c5ffa3be
scope: repo
status: active
replaces: l-b899ecc7
src: agent
touches:
  - Cargo.toml
  - src/plugin_ui.rs
  - tests/plugins.rs
  - e2e/admin.e2e.mjs
---

## Decided
- `shell_plugin_nav` reads the cached `plugin_ui` without tracking it. A tracked read makes the store shell redraw, which restarts the open page. Export detail then starts a second 2-second poll loop, and the held-export live check counts about 18 polls in 20 seconds.
- When a new `plugin_ui` answer arrives, parented plugin rows are painted into the existing sidebar under the core nav path, using the runtime label and path. The open page stays mounted.

## Tried and ruled out
- Waiting for `plugin_ui` and the busy shell after each full page load. Independent live runs still failed the 7 to 14 poll bound before Plugins.
- Tracking the cache signal so the shell redraws the sidebar. That redraw is what restarted the export page.

## In the code
- `src/plugin_ui.rs` `shell_plugin_nav`, `paint_plugin_nav`, `core_nav_path`
- `tests/plugins.rs` `plugin_parent_nav_nests_under_categories`
- `e2e/admin.e2e.mjs` held export poll bound and plugins sidebar check
