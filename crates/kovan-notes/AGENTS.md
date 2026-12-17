# AGENTS.md — kovan-notes

**KOVAN-NOTES — Knowledge Oriented V&V Analysis for Nuclear sciences, NOTES.**
The kovan family's library layer: the research notes model and its Git
storage (GitHub #2098, step 1).

The workspace root `CLAUDE.md` binds here in full, and so do the rules in
[`../kovan/AGENTS.md`](../kovan/AGENTS.md), where every module in this crate
lived until 2026-12-15. This file adds only what is specific to this crate.

## Rules
- **Moves, not copies.** Every module arrived here by `git mv` from `kovan`,
  which keeps the old path (`kovan::research_store`, `kovan::zotero`, …) as a
  re-export. A second copy of a module is a defect.
- **No GUI.** No `egui`, `eframe` or window code. A module that needs GUI
  state stays in `kovan`. Front ends (desktop GUI, CLI, TUI) live in `kovan`.
- **Research data is authoritative.** The rules in `kovan/AGENTS.md` and
  `kovan-core/AGENTS.md` apply unchanged: never change an on-disk byte
  without an explicit maintainer decision; a schema change is additive, with
  a load-old-data test; authored-data changes go through `ResearchCommand`.
- **`no_std` in form.** The crate root is `no_std` + `alloc` with a default
  `std` feature, as every new crate must be. Every module needs a
  filesystem or Git, so every module is behind `std`; without it the crate
  holds only `SCOPE`. Portable logic belongs in `kovan-core`, not here.

## Status
See `README.md`.
