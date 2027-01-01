---
title: Plugin sidebar rows read an owner-free plugin_ui cache
author: JeenLabs
date: 2027-01-01
branch: cursor/admin-plugins-page-22fb
id: l-b899ecc7
scope: repo
status: active
src: agent
touches:
  - Cargo.lock
  - Cargo.toml
  - e2e/admin.e2e.mjs
  - e2e/harness.mjs
  - src/lib.rs
  - src/loyalty.rs
  - src/plugin_ui.rs
  - tests/plugins.rs
---

## Decided
- The admin shell calls `DashboardBuilder::plugin_nav` and maps `parent_nav` onto `PluginNavChild`, so a plugin entry with `parent` uses the runtime label and path, including nested keys such as Categories.
- The cached `plugin_ui` value lives in an `ArcRwSignal`. A plain `RwSignal` created while the shell draws is disposed with that owner and the next read crashes the page.
- A refresh writes the cache only when the loaded `plugin_ui` changed. Writing the same value rebuilds the shell and drops an open dialog or a one-shot rewritten response.

## Tried and ruled out
- Keeping a `RwSignal` in a thread local for the sidebar cache. Live e2e then failed on the products page with a wasm unreachable trap.

## Watch out
- The committed `acme.desk` archive still has no navigation `parent`. Live e2e rewrites `plugin_ui` to add parented rows under Products and Categories, then checks the runtime labels and paths in the sidebar.
- The shell rebuilds when that cache first arrives. Full page loads in live e2e wait for `plugin_ui` and for the busy shell to settle before the next click.

## In the code
- `src/lib.rs` `dashboard`
- `src/plugin_ui.rs` `shell_plugin_nav`, `parent_nav`
- `tests/plugins.rs` `plugin_parent_nav`, `plugin_parent_nav_nests_under_categories`
- `e2e/admin.e2e.mjs` plugins flow
- `e2e/harness.mjs` `waitPluginUi`
