---
title: Admin CI linker bus errors need one link job and free disk
author: JeenLabs
date: 2027-01-02
branch: cursor/admin-ci-runner-resources-22fb
id: l-b26aa614
scope: repo
status: active
src: agent
touches:
  - ".github/workflows/ci.yml"
---

## Decided
- Hosted admin `cargo test --locked` in `.github/workflows/ci.yml` failed twice while linking large test binaries. `ld` died with signal 7 and no test ran. The same tree linked and passed locally.
- The workflow now frees unused runner toolchains before the Rust build, builds with one Cargo job, and turns debug info off.

## Tried and ruled out
- Pushing another empty retrigger after the second linker crash. The next run failed the same way on different test binaries.

## Watch out
- A linker bus error with no test assertion is a runner resource crash, not a product failure.
