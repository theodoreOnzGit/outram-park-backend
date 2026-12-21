//! # KOVAN-CORE
//!
//! **K**nowledge **O**riented **V**&V **A**nalysis for **N**uclear sciences:
//! the **CORE** research engine. Research, education and V&V only.
//!
//! The portable heart of the kovan family's hexagonal architecture (GitHub
//! #2102, handover #2119): the canonical research model and the domain
//! operations that desktop kovan (`std`, egui, filesystem, Git) and the
//! browser (`kovan-web`, wasm, ZIP) share. It is `no_std` + `alloc` and
//! never touches a filesystem, Git, a browser or a GUI. Adapters hand it
//! data and persist what it returns.
//!
//! **What exists (2026-12-15):** [`node_id`], the typed research
//! identities, moved here from `kovan` (which re-exports it as
//! `kovan::node_id`, so every existing path keeps working); and
//! [`artifact`], the relation (anchor) records and the parser-free block
//! types and helpers, moved from `kovan_common::artifact` (re-exported
//! there). ~~The Markdown scanner itself stays in `kovan-common`, because
//! `pulldown-cmark` has no `no_std` build. Since PR 5, [`document`]: one
//! file's buffer and the SHA-256 revision it is based on, which
//! `kovan::session::PaperSession` wraps.~~ **CORRECTED 2026-12-15
//! (PR 4):** the scanner, the literature artifact schema, reader and writer
//! (formerly `kovan::artifact`) and [`classification`] moved here too. The
//! scanner and `parse_document` need the `std` feature, because
//! `pulldown-cmark` has no `no_std` build. Since #2133 (2026-12-17),
//! [`entity`]: the `kovan.toml` schema, moved from `kovan_notes::entity`,
//! with [`entity::EntityConfig::from_toml`] for the browser.
//!
//! **Planned, not implemented** (see `docs/hexagonal-architecture.md`):
//! the artifact schema and its Markdown splicing, document sessions with
//! revisions, `ResearchWorkspace`, and the one `ResearchCommand` interface
//! every authored-data change passes through.

// `no_std` + `alloc` without the default `std` feature. Unit tests always
// build with `std`.
#![cfg_attr(not(any(feature = "std", test)), no_std)]

extern crate alloc;
// serde without `std` under its own name (root Cargo.toml `serde-nostd`).
extern crate serde_nostd as serde;
// SHA-256 without `std` (root Cargo.toml `sha2-nostd`).
extern crate sha2_nostd as sha2;
extern crate unicode_normalization_nostd as unicode_normalization;

#[cfg(feature = "zip")]
pub mod archive;
pub mod artifact;
pub mod classification;
#[cfg(feature = "std")]
pub mod command;
pub mod document;
pub mod entity;
pub mod interop;
pub mod library;
pub mod research;
pub mod source_transaction;
pub mod workspace;
pub mod node_id;

/// What this crate is for, in one line (the workspace's placeholder pattern).
pub const SCOPE: &str = "kovan's portable research engine: identities, artifacts, sessions and research commands shared by desktop and web";

#[cfg(test)]
mod tests {
    /// The scope line names what the crate is for.
    #[test]
    fn the_scope_names_the_research_engine() {
        assert!(super::SCOPE.contains("research engine"));
    }
}
