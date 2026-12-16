// SPDX-License-Identifier: AGPL-3.0-only
//! # kovan-review
//!
//! **KOVAN-REVIEW**: Knowledge Oriented V&V Analysis for Nuclear sciences,
//! REVIEW. The kovan family's code review and analysis layer (GitHub #2098,
//! step 2): signed review stamps, the workspace call graph and its index,
//! SCIP, the code map, code walks and the Code Review data. It reads a Cargo
//! workspace and its Git history; it has no GUI. Every module here moved
//! unchanged from `kovan` on 2026-12-15, and `kovan` re-exports each under
//! its old path (`kovan::stamping`, `kovan::commands::index`, …).
//!
//! `no_std` in form, as every new crate must be: every module reads files,
//! Git or runs rust-analyzer, so all of them sit behind the default `std`
//! feature. Without it the crate holds only [`SCOPE`].

#![cfg_attr(not(any(feature = "std", test)), no_std)]

extern crate alloc;

// The notes layer's modules, under the `crate::` paths the moved code
// already uses (`crate::root`, `crate::research_store`, …).
#[cfg(feature = "std")]
#[allow(unused_imports)]
pub(crate) use kovan_notes::*;
/// The workspace call graph, crate → module → function (GitHub #737), in
/// the wasm-clean `kovan-common`; under the `crate::` path the moved code
/// uses.
#[cfg(feature = "std")]
pub(crate) use kovan_common::call_graph;

/// Bookmarks of pages, PDF pages and functions, per user in the Kovan
/// folder (GitHub #1210). GUI-free; see [`bookmarks`].
#[cfg(feature = "std")]
pub mod bookmarks;
/// The code map of a Cargo workspace from its `[package.metadata.kovan]`
/// tags (GitHub #734): model, layout and SVG. GUI-free; see [`code_map`].
#[cfg(feature = "std")]
pub mod code_map;
/// The data folder the app's Code Review view reads, built from a
/// workspace's saved SCIP index (GitHub #820). GUI-free.
#[cfg(feature = "std")]
pub mod code_review_data;
#[cfg(feature = "std")]
pub mod code_connections;
/// The analysis half of `kovan-cli`'s commands: the index, call graph, code
/// walks, MIR calls, SCIP stack and review IV&V. The command-line glue and
/// the notes commands stay in `kovan::commands`, which re-exports these.
#[cfg(feature = "std")]
pub mod commands;
#[cfg(feature = "std")]
pub mod index_fresh;
#[cfg(feature = "std")]
pub mod repo_management;
/// Is rust-analyzer installed, and installing it with rustup (GitHub #820):
/// the Code Map view's check before "Index fresh". GUI-free.
#[cfg(feature = "std")]
pub mod rust_analyzer_setup;
#[cfg(feature = "std")]
pub mod scip;
/// Signed review stamps for desktop kovan's stamp dialog (GitHub #770,
/// #762, #765): draft, write `review.md`, register keys, per-function
/// states from `review.md`. GUI-free. See [`stamping`].
#[cfg(feature = "std")]
pub mod stamping;

/// What this crate is for, in one line.
pub const SCOPE: &str =
    "kovan's code review and analysis layer: review stamps, call graph, index, code walks";

#[cfg(test)]
mod scope_tests {
    use super::SCOPE;

    #[test]
    fn the_scope_names_the_review_layer() {
        assert!(SCOPE.contains("review") && SCOPE.contains("call graph"));
    }
}
