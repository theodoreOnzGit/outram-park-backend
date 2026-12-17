# kovan-review

**KOVAN-REVIEW**: **K**nowledge **O**riented **V**&V **A**nalysis for
**N**uclear sciences, **REVIEW**. The kovan family's code review and
analysis layer.

> ⚠️ **Research, education and V&V only.** Not for nuclear facility operation,
> reactor control, licensing decisions, safety-critical decision-making,
> emergency response, safeguards- or security-sensitive analysis, real-time
> plant monitoring or operational digital-twin deployment. See the workspace's
> `RESPONSIBLE_USE.md`.

## Scope
**The one question it answers:** *what does this workspace's code contain,
how does it call itself, and which of its functions has a human reviewed?*

It holds:
- signed review stamps, keys, organisations, the review queue and review
  mode (`stamping`), and the review IV&V report (`commands::review_ivv`);
- the workspace index and call graph (`commands::index`,
  `commands::call_graph`, `commands::index_partition`,
  `commands::derived_cache`, `index_fresh`), from SCIP (`scip`,
  `commands::scip_stack`), rust-analyzer (`commands::lsp_daemon`,
  `commands::semq`, `rust_analyzer_setup`) and MIR (`commands::mir_calls`);
- code walks (`commands::code_walk`), the code map (`code_map`) and the data
  the Code Review view reads (`code_review_data`);
- links from code to research notes (`code_connections`), bookmarks
  (`bookmarks`) and the repositories a Kovan folder mounts
  (`repo_management`).

It builds on `kovan-notes` and has no GUI. The desktop app, CLI and TUI are
in `kovan`, which re-exports every module here under its old path
(`kovan::stamping`, `kovan::commands::index` and so on).

## Status (2026-12-15)
- **Implemented:** the modules above, moved unchanged from `kovan` (GitHub
  #2098, step 2), with their tests. Nothing was rewritten; only paths
  changed. Test-only hooks and fixtures that `kovan`'s tests use are behind
  the `test-support` feature.
- **`no_std` in form only:** without the default `std` feature the crate
  holds only `SCOPE`, because every module reads files, Git or runs
  rust-analyzer.

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping
> pass" command). A crate is **complete** only once the maintainer has
> personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |
