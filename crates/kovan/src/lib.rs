//! # kovan (library)
//!
//! Shared modules behind KOVAN's three front ends, which live as separate
//! binaries in this same crate — exactly three, per the final interface spec
//! on GitHub issue #30 (2026-08-21):
//!
//! - **`kovan`** (human-facing GUI, [`digitiser::gui`]) — a thin wrapper
//!   around the egui digitiser window, KOVAN's one GUI surface. Desktop-only:
//!   the `gui` feature (default everywhere except Android) target-gates its
//!   egui/eframe dependencies off Android, and [`digitiser::gui::run`]
//!   branches internally to a redirect message there.
//! - **`kovan-cli`** (agent-facing CLI, [`commands`]) — deterministic,
//!   line-oriented subcommands for a coding agent, including `digitise`
//!   (the automatic-only path over [`digitiser::frontend::AutoArgs`]).
//! - **`kovan-tui`** (human-facing terminal UI, [`tui`]) — a `ratatui`
//!   browser over the same sibling `kovan-*` crates, plus interactive
//!   literature ingestion (Ingest tab) and interactive graph digitisation
//!   (Digitiser tab, over the same [`digitiser`] engine `kovan-cli digitise`
//!   uses). Genuinely Android/Termux-usable, not just buildable — see
//!   `src/bin/kovan-tui.rs`.
//!
//! This crate was consolidated from the former separate `kovan-cli` and
//! `kovan-tui` crates on 2026-08-21 so one crate carries all three interfaces
//! over the same knowledge-layer libraries — see `DECISIONS.md` for the
//! merge rationale and each front end's original design history. The
//! [`digitiser`] module joined the same day, moved here from
//! `kovan-literature` so it can depend on `kopitiam-pdf` (this crate's own
//! AGPL-3.0-only relicense, see `NOTICE`) without dragging
//! `kovan-literature` — used well beyond the GUI — into that relicense too.
//! The binaries were briefly five (`kovan`, `kovan-tui`, `kovan-gui`,
//! `kovan-digitise`, `kovan-digitise-tui`) before collapsing to the three
//! above later the same day, per GitHub issue #30's final spec — see
//! `NOTICE` and `src/tui/digitiser.rs`.

pub use kovan_notes::advanced_git;
/// The KOVAN application shell (GH issue #35 checkpoint §22, `op-1arj`) —
/// [`app::DigitiseApp`] and its view panels (Wiki, Mindmap, PDF Reader,
/// kvim editor, Bibliography, Save Repository, …), moved here from
/// `digitiser::gui::desktop` 2026-09-01. It previously lived nested under
/// the graph digitiser, which was backwards: the digitiser is one panel
/// *of* the app shell, not its owner — op-9vo6's own scoping-pass finding
/// #1. Desktop-only, mirroring `digitiser::gui`'s own gating: behind this
/// crate's `gui` feature (default everywhere except Android) and belt-
/// and-suspenders target-gated off Android directly, same as the module it
/// replaces was.
///
/// This pass is the module-path relocation only — a pure move, no
/// behaviour change, and (per grep) touched no reference outside this
/// crate's own doc comments. Renaming `DigitiseApp` itself to a name that
/// reflects shell (not digitiser) ownership is a separate, deliberately
/// deferred follow-up.
#[cfg(all(feature = "gui", not(target_os = "android")))]
pub mod app;
pub use kovan_notes::artifact;
pub use kovan_notes::autocomplete;
/// Bookmarks of pages, PDF pages and functions, per user in the Kovan
/// folder (GitHub #1210). GUI-free; see [`bookmarks`].
pub mod bookmarks;
/// The workspace call graph, crate → module → function, with function
/// source (GitHub #737). Moved 2026-10-06 to the wasm-clean
/// [`kovan_common::call_graph`] for web-kovan (#736); re-exported here.
pub use kovan_common::call_graph;
pub use kovan_notes::classify;
/// The code map of a Cargo workspace from its `[package.metadata.kovan]`
/// tags (GitHub #734): model, layout and SVG. GUI-free; see [`code_map`].
pub mod code_map;
/// The data folder the app's Code Review view reads, built from a
/// workspace's saved SCIP index (GitHub #820). GUI-free.
pub mod code_review_data;
pub(crate) use kovan_notes::collection_picker;
pub use kovan_notes::concept_ops;
pub mod commands;
pub mod code_connections;
pub mod code_review_artifacts;
pub use kovan_notes::connections;
pub use kovan_notes::corpus;
pub use kovan_notes::corpus_citekeys;
pub use kovan_notes::corpus_repos;
pub use kovan_notes::corpus_tiers;
pub mod digitiser;
pub use kovan_notes::entity;
pub use kovan_notes::fingerprint;
/// Moved 2026-10-06 to the wasm-clean [`kovan_common::fuzzy`] (web-kovan's
/// search bar, #736); re-exported here under its old path.
pub use kovan_common::fuzzy;
pub use kovan_notes::graph;
pub use kovan_notes::index;
pub mod index_fresh;
pub mod mindmap;
pub mod mindmap_layout;
pub mod mindmap_model;
/// Moved 2026-10-06 to the wasm-clean [`kovan_common::mindmap_view`] for
/// web-kovan (#736); re-exported here under its old path.
pub use kovan_common::mindmap_view;
pub mod navigation;
// Moved to kovan-core on 2026-12-15 (GitHub #2119, PR 1); the old path stays.
pub use kovan_core::node_id;
pub mod page_rotation;
pub use kovan_notes::ingest;
pub use kovan_notes::interop;
/// The network behind identifier lookup (GitHub #756), opt-in.
pub mod lookup_net;
pub use kovan_notes::session;
/// Full-text search over the built Pages site (gh:#876 item 8).
pub mod site_search;
pub use kovan_notes::standard_corpus;
pub use kovan_notes::project;
pub use kovan_notes::relation;
/// Moved to `kovan-notes` on 2026-12-15 (#2098); see its documentation there.
pub use kovan_notes::research_store;
pub mod repo_management;
pub use kovan_notes::repository;
pub use kovan_notes::research_record;
/// Moved to `kovan-notes` on 2026-12-15 (#2098); see its documentation there.
pub use kovan_notes::recent;
pub use kovan_notes::root;
pub mod runtime_graph;
/// Is rust-analyzer installed, and installing it with rustup (GitHub #820):
/// the Code Map view's check before "Index fresh". GUI-free.
pub mod rust_analyzer_setup;
pub use kovan_notes::save_push;
pub mod scip;
/// Signed review stamps for desktop kovan's stamp dialog (GitHub #770,
/// #762, #765): draft, write `review.md`, register keys, per-function
/// states from `review.md`. GUI-free. See [`stamping`].
pub mod stamping;
pub use kovan_notes::sync;
pub mod tui;
/// Moved to `kovan-notes` on 2026-12-15 (#2098); see its documentation there.
pub use kovan_notes::zotero;
