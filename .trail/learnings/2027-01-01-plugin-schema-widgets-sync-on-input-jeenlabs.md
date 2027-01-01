---
title: Plugin schema widgets sync on input so host tests can render them
author: JeenLabs
date: 2027-01-01
branch: cursor/admin-plugins-page-22fb
id: l-af75d4e5
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/inventory.rs
  - src/locales/en.json
  - src/loyalty.rs
  - src/orders.rs
  - src/plugin_ui.rs
  - src/promotions.rs
  - src/settings.rs
  - src/settings_delivery.rs
  - src/settings_locations.rs
---

## Decided
- Schema `TextField`, `Select`, `Checkbox`, and `Choices` keep a field signal and copy the value into the save map from the bubbled `input` or `change` event. Host tests render these forms with `to_html` and never start a Leptos executor, so `Effect::new` panics there.
- `Choices` takes owned strings so a plugin radio enum can use the same helper as the core forms.

## Tried and ruled out
- Syncing the save map with `Effect::new`. The plugins host tests failed with `Executor::spawn_local()` before a global executor was initialized.

## In the code
- `src/settings_plugins.rs` `schema_widget`, `field_signal`
- `src/ui.rs` `Choices`
- `tests/plugins.rs`
