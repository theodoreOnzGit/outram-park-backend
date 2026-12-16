# AGENTS.md — kovan-review

**KOVAN-REVIEW — Knowledge Oriented V&V Analysis for Nuclear sciences,
REVIEW.** The kovan family's code review and analysis layer (GitHub #2098,
step 2).

The workspace root `CLAUDE.md` binds here in full, and so do the rules in
[`../kovan/AGENTS.md`](../kovan/AGENTS.md), where every module in this crate
lived until 2026-12-15. This file adds only what is specific to this crate.

## Rules
- **Kovan-reviewed functions are closed to modification.** This is the
  crate that writes the review stamps; the root rule applies to its own
  functions as to any other.
- **Moves, not copies.** Every module arrived here by `git mv` from `kovan`,
  which keeps the old path (`kovan::stamping`, `kovan::commands::index`, …)
  as a re-export. A second copy of a module is a defect.
- **No GUI.** No `egui`, `eframe` or window code. Drawing lives in `kovan`
  (`app/review_mode_panel.rs`, `app/need_you_view.rs`, …); the state and
  workers it draws live here.
- **Depends on `kovan-notes`, never the other way.** The notes layer knows
  nothing of reviews. `crate::root`, `crate::research_store` and the other
  notes modules resolve here through a crate-private re-export of
  `kovan-notes`.
- **`test-support` is for tests only.** It makes the test hooks and shared
  fixtures that `kovan`'s tests use visible outside this crate's own tests,
  and is enabled only by `kovan`'s dev-dependency. A hook that only this
  crate's tests call stays `#[cfg(test)]`.
- **`no_std` in form.** The crate root is `no_std` + `alloc` with a default
  `std` feature; every module is behind `std`.

## Status
See `README.md`.
