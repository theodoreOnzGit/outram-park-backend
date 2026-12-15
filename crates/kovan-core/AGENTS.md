# AGENTS.md — kovan-core

**KOVAN-CORE — Knowledge Oriented V&V Analysis for Nuclear sciences, CORE.**
The kovan family's portable research engine (GitHub #2102, #2119).

The workspace root `CLAUDE.md` binds here in full. This file adds only what is
specific to this crate.

## Rules (maintainer decisions, #2119)
- **`no_std` + `alloc`.** No mandatory `std` dependency. Every dependency
  builds without `std` and forwards its `std` from this crate's feature.
  `scripts/check-nostd.sh` checks it.
- **No filesystem, Git, browser or GUI.** The core never calls out. An
  adapter hands it data and persists the change set it returns. That is how
  the architecture needs no port traits.
- **Enums and plain functions, not traits.** No custom port traits, trait
  objects or dependency injection. Dispatch with `match` on small,
  responsibility-specific command enums.
- **One entry point for authored-data changes.** Once it exists,
  `ResearchCommand` is how every interface (desktop GUI, browser, CLI, TUI,
  agents) changes research data. Never add a second write path.
- **Moves, not copies.** Code arrives here by moving from `kovan` or
  `kovan-common`, which keep the old path as a re-export. A second copy of a
  schema or algorithm is a defect.
- **Research data is authoritative.** Never change an on-disk byte without
  an explicit maintainer decision. A schema change is additive, with a
  load-old-data test.

## Status
See `README.md` and `docs/hexagonal-architecture.md`.
