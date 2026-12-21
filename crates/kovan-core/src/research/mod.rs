//! Research operations on a workspace's documents (GitHub #2119): the logic
//! behind each [`crate::command::ResearchCommand`] variant, moved from
//! `kovan` one writer at a time.

use alloc::string::String;

pub mod concepts;
#[cfg(feature = "std")]
pub mod equation;
pub mod links;
#[cfg(feature = "std")]
pub mod relation_ops;
#[cfg(feature = "std")]
pub mod report;
pub mod sections;

/// One user-authored relation between two graph nodes, in memory.
///
/// Moved from `kovan::relation::UserRelation` on 2026-12-15 (#2119 PR 6);
/// `kovan::relation` re-exports it. Only the `[relation]` table of the
/// relation's artifact is written to disk (`kovan::relation`'s module docs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRelation {
    /// Stable id, unique within the library, generated once when the
    /// relation is added and never recomputed.
    pub id: String,
    /// The node the relation starts at: `artifact:<citekey>#<id>` or
    /// `paper:<citekey>` (a node that belongs to a paper).
    pub source: String,
    /// The node it points at: any node identity string.
    pub target: String,
    /// What kind of relationship this is.
    pub kind: crate::artifact::relation::RelationKind,
}
