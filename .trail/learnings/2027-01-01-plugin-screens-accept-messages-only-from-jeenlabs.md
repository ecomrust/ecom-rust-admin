---
title: Plugin screens accept messages only from the screen frame
author: JeenLabs
date: 2027-01-01
branch: cursor/admin-plugins-page-22fb
id: l-aa3a6111
scope: repo
status: active
src: agent
touches:
  - Cargo.lock
  - Cargo.toml
  - e2e/admin.e2e.mjs
  - e2e/harness.mjs
  - src/editor.rs
  - src/lib.rs
  - src/locales/en.json
  - src/settings.rs
  - src/ui.rs
  - tests/plugins.rs
---

## Decided
- A plugin screen accepts a `postMessage` only when `event.origin` is the screen origin and `event.source` is that iframe. Any other message is ignored.
- A failed `GET /plugin_ui` logs the error and leaves the core admin shell with no plugin entries. The settings index still renders.
- Register the iframe message listener inside the screen view. Calling `window_event_listener` from `mount` before the dashboard owner exists left the shell with no navigation.

## Tried and ruled out
- Treating an empty plugin path as the only screen. The desk fixture screen id is `desk`, and the settings entry opens the panel id.

## In the code
- `src/plugin_ui.rs` `accept_bridge`, `contributions_or_empty`, `PluginFrame`
- `e2e/harness.mjs` loads `plugins.trusted_keys` for the live run only
