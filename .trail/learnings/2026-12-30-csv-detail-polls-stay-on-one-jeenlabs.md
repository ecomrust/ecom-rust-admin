---
title: CSV detail polls stay on one timer
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-csv-22fb
id: l-9b7e8eb9
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/settings_imports.rs
---

## Decided
- Export detail in `src/settings_imports.rs` keeps one poll in flight. The poll count lives in the timer loop, so reading it does not retrigger the Effect. The next poll is scheduled only after that 2-second pause, and the loop stops after 150 of those polls.
- Import detail had the same overlap: each finished poll updated `tick` and the Effect started another GET. It now uses the same one-poll loop, and a failed GET still schedules the next poll.

## Tried and ruled out
- Reading the poll count with `get_untracked` while the Effect still tracked `tick` and the detail record. Each finished poll still restarted the Effect and launched overlapping GETs.

## Watch out
- A held pending export should keep polling about every 2 seconds for longer than 16 seconds, then show Download CSV on the open page after the export completes.

In the code: `src/settings_imports.rs` `export_detail`, `import_detail`; `e2e/admin.e2e.mjs` held export check.
