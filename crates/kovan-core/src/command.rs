//! The one interface every authored-data change goes through:
//! [`ResearchCommand`] and [`apply`] (GitHub #2119, PR 6; #2095 for the
//! relation writers).
//!
//! `apply` edits the documents of a [`ResearchWorkspace`] in memory and
//! returns the [`ChangeSet`] for an adapter to persist. It never reads a
//! clock or a random source: a new relation's id and the timestamp come in
//! the command, from the adapter. When a command needs a document the
//! workspace does not hold, `apply` changes nothing and answers
//! [`ApplyError::Missing`]; the adapter loads it and calls again.
//!
//! Variants are added as kovan's writers move here, one at a time; today
//! only relations (`kovan::relation`'s add, edit, delete and
//! delete-incident).
//!
//! Needs the `std` feature: the relation operations read artifacts with
//! [`crate::artifact::literature::parse_document`], which needs
//! `pulldown-cmark` (design question 7, #2119).

use alloc::string::String;

use crate::artifact::relation::RelationKind;
use crate::research::relation_ops;
use crate::research::UserRelation;
use crate::workspace::{ChangeSet, DocKey, ResearchWorkspace};

/// A change to authored research data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResearchCommand {
    /// Add, edit or delete user relations.
    Relation(RelationCommand),
}

/// The relation operations of `kovan::relation`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelationCommand {
    /// Record a relation from `source` to `target`, as an artifact in the
    /// mindmap document, with back-pointers in both endpoints' artifacts.
    Add {
        id: String,
        source: String,
        target: String,
        kind: RelationKind,
        /// RFC 3339 time written as `created`/`modified`.
        now: String,
    },
    /// Change relation `id`'s target, its kind, or both.
    Edit {
        id: String,
        target: Option<String>,
        kind: Option<RelationKind>,
        now: String,
    },
    /// Delete relation `id` and its back-pointers.
    Delete { id: String, now: String },
    /// Delete every relation with `node` at either end.
    DeleteIncident { node: String, now: String },
}

/// What a command produced besides its changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The relation added or edited.
    Relation(UserRelation),
    /// A delete that removed one relation.
    Deleted,
    /// How many relations a delete-incident removed.
    Removed(usize),
}

/// The changes a command made, and its reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub changes: ChangeSet,
    pub reply: Reply,
}

/// Why a command was not applied. Nothing in the workspace changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    /// The command needs this document; load it (as [`crate::workspace::Slot::Absent`]
    /// if storage has none) and apply again.
    Missing(DocKey),
    /// A relation from a node to itself.
    SelfRelation(String),
    /// A relation source that does not belong to a paper.
    SourceNotArtifact(String),
    /// No relation with this id.
    RelationNotFound(String),
    /// Writing an artifact's TOML failed.
    Render(String),
}

/// Apply `command` to `workspace`: on success its documents hold the
/// edits (unsaved) and the returned [`ChangeSet`] lists them for an
/// adapter to persist; on error nothing changed.
pub fn apply(workspace: &mut ResearchWorkspace, command: &ResearchCommand) -> Result<Applied, ApplyError> {
    let result = match command {
        ResearchCommand::Relation(c) => relation_ops::apply(workspace, c),
    };
    match result {
        Ok(applied) => {
            workspace.stage(&applied.changes);
            Ok(applied)
        }
        Err(e) => Err(e),
    }
}
