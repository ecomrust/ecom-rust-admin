---
title: The host binary prints the shared stylesheet for the portal build
author: JeenLabs
date: 2026-12-29
branch: cursor/admin-portal-22fb
id: l-c35e1d55
scope: repo
status: active
src: agent
touches:
  - README.md
  - src/catalog.rs
  - src/editor.rs
  - src/lib.rs
  - src/locales/en.json
  - src/ui.rs
  - styles/admin.css
  - tests/common/mod.rs
  - tests/products.rs
---

## Decided
- `src/main.rs` prints `ecom_ui::STYLES` when built for the host, and `build.sh` writes that into `styles/.generated/tokens.css`. This reuses the same dependency build instead of compiling Leptos again as a build dependency in `build.rs`.
- `build.sh` moves Trunk's inline startup module into `dist/assets/boot.js`, because the kernel's content security policy only allows external scripts.

In the code: `build.sh`, `src/main.rs`, `Trunk.toml`.
