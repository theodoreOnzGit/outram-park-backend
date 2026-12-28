//! KOVAN-NOTES: the notes and library layer of the kovan family (GitHub
//! #2098): a kovan library on disk (its root, entities, papers and their
//! notes sessions, artifacts, relations, concepts, the knowledge index, the
//! literature corpus tiers, ingest and Zotero import) and its git storage
//! (save, push, the advanced git view's operations).
//!
//! Moved here unchanged from `kovan` on 2026-12-15, one module per former
//! `kovan::<module>`; `kovan` re-exports each, so `kovan::root`,
//! `kovan::session` and the rest still name the same items. The pure domain
//! logic (identities, the artifact model, `ResearchCommand`) lives below
//! this crate, in the `no_std` `kovan-core`; the front ends (GUI, TUI, CLI)
//! and code review live above it, in `kovan`.
//!
//! **`no_std` in form only** (maintainer decision, 2026-12-15): the root is
//! `no_std` + `alloc` with a default `std` feature, as every new crate is,
//! but everything here reads and writes files and git, so every module is
//! behind `std`. Without it the crate is empty; the portable part is
//! `kovan-core`.

#![cfg_attr(not(any(feature = "std", test)), no_std)]

extern crate alloc;

/// Fuzzy matching, re-exported as `kovan` does (`kovan_common::fuzzy`).
#[cfg(feature = "std")]
pub use kovan_common::fuzzy;
/// Research identities, re-exported as `kovan` does (`kovan_core::node_id`).
#[cfg(feature = "std")]
pub use kovan_core::node_id;
/// Small helpers the notes layer shares with the rest of kovan: the UTC
/// clock string and lower-case hex.
#[cfg(feature = "std")]
pub mod util;

#[cfg(feature = "std")]
pub mod advanced_git;
#[cfg(feature = "std")]
pub mod artifact;
#[cfg(feature = "std")]
pub mod autocomplete;
#[cfg(feature = "std")]
pub mod classify;
#[cfg(feature = "std")]
pub mod collection_picker;
#[cfg(feature = "std")]
pub mod concept_ops;
#[cfg(feature = "std")]
pub mod connections;
#[cfg(feature = "std")]
pub mod corpus;
#[cfg(feature = "std")]
pub mod corpus_citekeys;
#[cfg(feature = "std")]
pub mod corpus_repos;
#[cfg(feature = "std")]
pub mod corpus_tiers;
#[cfg(feature = "std")]
pub mod entity;
#[cfg(feature = "std")]
pub mod fingerprint;
#[cfg(feature = "std")]
pub mod graph;
#[cfg(feature = "std")]
pub mod index;
#[cfg(feature = "std")]
pub mod ingest;
#[cfg(feature = "std")]
pub mod web_citation;

/// Website records after saving: listing and attachments.
#[cfg(feature = "std")]
pub mod web_record;
#[cfg(feature = "std")]
pub mod interop;
#[cfg(feature = "std")]
pub mod session;
#[cfg(feature = "std")]
pub mod standard_corpus;
#[cfg(feature = "std")]
pub mod project;
#[cfg(feature = "std")]
pub mod relation;
/// The desktop adapter for kovan-core's research commands: load, apply,
/// persist (#2119 PR 6, #2095).
#[cfg(feature = "std")]
pub mod research_store;
/// Craft Report storage (#2105).
#[cfg(feature = "std")]
pub mod report;
#[cfg(feature = "std")]
pub mod equation;
#[cfg(feature = "std")]
pub mod repository;
#[cfg(feature = "std")]
pub mod research_record;
/// Recently opened papers — local, derived state in `.kovan/`, surfaced
/// in the map and the Wiki beside Unsorted. See [`recent`].
#[cfg(feature = "std")]
pub mod recent;
#[cfg(feature = "std")]
pub mod root;
#[cfg(feature = "std")]
pub mod save_push;
/// Every submodule a Kovan folder registers, and cloning the missing ones.
#[cfg(feature = "std")]
pub mod submodules;
#[cfg(feature = "std")]
pub mod sync;
/// Zotero import into a Kovan folder and export from it (GitHub #752,
/// epic #747); `kovan-cli zotero` is its front end.
#[cfg(feature = "std")]
pub mod zotero;

/// What this crate is for, in one line (the workspace's placeholder pattern).
pub const SCOPE: &str = "kovan's notes and library layer: a kovan library on disk and its git storage";

#[cfg(test)]
mod scope_tests {
    /// The scope line names what the crate is for.
    #[test]
    fn the_scope_names_the_library_layer() {
        assert!(super::SCOPE.contains("library layer"));
    }
}
