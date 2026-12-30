---
title: A failed return-reason load fails the create-return form
author: JeenLabs
date: 2026-12-30
branch: cursor/admin-returns-22fb
id: l-8e34e483
scope: repo
status: active
src: agent
touches:
  - e2e/admin.e2e.mjs
  - src/orders.rs
---

## Decided
- Create return fails the form load when `GET /return_reasons` fails. Hiding Reason (optional) after that failure let staff create a return with no reason and no message, even on a store that has reasons the caller can read.
- Callers without `read_settings` still skip the reason request. An empty reason list after a successful load still hides the select.
## Tried and ruled out
- Swallowing a failed reason load with an empty list: the form opened without Reason (optional) and showed no error.
In the code: `Returns::create_form` in `src/orders.rs` loads `/return_reasons` with `?`. The live returns test fails that GET and expects the create-form error and Retry load.
