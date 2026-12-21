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
//! Variants are added as kovan's writers move here, one at a time:
//! relations (`kovan::relation`), unowned mind-map links
//! (`kovan::connections`), project-folder sections (`kovan::project`), and
//! [`ResearchCommand::Rewrite`] for change sets planned outside the core
//! (`kovan::concept_ops`, whose planning reads the knowledge index and the
//! entity configs, which have not moved; #2102), and
//! [`ResearchCommand::Report`] for Craft Report and Give Peer Review
//! documents (#2105–#2118, planned in [`crate::research::report`]).
//!
//! Needs the `std` feature: the relation operations read artifacts with
//! [`crate::artifact::literature::parse_document`], which needs
//! `pulldown-cmark` (design question 7, #2119).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::artifact::relation::RelationKind;
use crate::node_id::NodeId;
use crate::research::equation::{self, EquationCommand, EquationError};
use crate::research::links::{self, Connection};
use crate::research::relation_ops;
use crate::research::report::{self, ReportCommand, ReportError};
use crate::research::sections::{self, SectionError};
use crate::research::UserRelation;
use crate::workspace::{BinaryChange, ChangeSet, DocKey, FileChange, ResearchWorkspace, Slot};

/// A change to authored research data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResearchCommand {
    /// Add, edit or delete user relations.
    Relation(RelationCommand),
    /// Delete an artifact.
    Artifact(ArtifactCommand),
    /// Add or remove an unowned mind-map link.
    Link(LinkCommand),
    /// Edit a project folder document's section.
    Section(SectionCommand),
    /// Write a change set an adapter planned itself, each file checked
    /// against its `base` when persisted like any other. For operations
    /// whose planning has not moved into the core yet (concept rename,
    /// move and delete).
    Rewrite(ChangeSet),
    /// Change a Craft Report or Give Peer Review document (#2105–#2118;
    /// [`crate::research::report`]).
    Report(ReportCommand),
    /// Create or edit a standalone equation folder (2026-12-21;
    /// [`crate::research::equation`]).
    Equation(EquationCommand),
}

/// Operations on a paper's artifacts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactCommand {
    /// Delete artifact `artifact_id` of paper `citekey` and every relation
    /// with it at either end (`kovan::classify::delete_artifact_cascade`),
    /// as one change set. Never the paper's own header.
    Delete { citekey: String, artifact_id: String, now: String },
}

/// The operations of `kovan::connections`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkCommand {
    /// Link `source` to `target`.
    Add { source: NodeId, target: NodeId },
    /// Remove the link between `a` and `b`, in either direction.
    Remove { a: NodeId, b: NodeId },
}

/// The section edits of `kovan::project`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionCommand {
    /// Replace section `name`'s body, if its range is still `expected`.
    Write { doc: DocKey, name: String, expected: [usize; 2], body: String },
    /// Append `block` to section `name`, creating the section if absent.
    Append { doc: DocKey, name: String, block: String },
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
    /// A link was added.
    Linked,
    /// Whether a link was there to remove.
    Unlinked(bool),
    /// A section was written.
    SectionWritten,
    /// A planned change set was staged.
    Rewritten,
    /// A report command was applied; the id of the item it added, if one.
    Report(Option<String>),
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
    /// A link from a node to itself.
    SelfLink(String),
    /// The two nodes are already linked, in one direction or the other.
    DuplicateLink(String, String),
    /// A section edit was refused.
    Section(SectionError),
    /// The document an edit needs is not in storage.
    NotFound(DocKey),
    /// A report command was refused.
    Report(ReportError),
    /// The paper has no artifact with this id.
    ArtifactNotFound { citekey: String, artifact_id: String },
    /// The paper's own header artifact is never deleted.
    CannotDeletePaper(String),
    /// An equation command was refused.
    Equation(EquationError),
}

/// Apply `command` to `workspace`: on success its documents hold the
/// edits (unsaved) and the returned [`ChangeSet`] lists them for an
/// adapter to persist; on error nothing changed.
pub fn apply(workspace: &mut ResearchWorkspace, command: &ResearchCommand) -> Result<Applied, ApplyError> {
    let result = match command {
        ResearchCommand::Relation(c) => relation_ops::apply(workspace, c),
        ResearchCommand::Artifact(ArtifactCommand::Delete { citekey, artifact_id, now }) => {
            relation_ops::delete_artifact(workspace, citekey, artifact_id, now)
        }
        ResearchCommand::Link(c) => apply_link(workspace, c),
        ResearchCommand::Section(c) => apply_section(workspace, c),
        ResearchCommand::Rewrite(set) => Ok(Applied { changes: set.clone(), reply: Reply::Rewritten }),
        ResearchCommand::Report(c) => apply_report(workspace, c),
        ResearchCommand::Equation(c) => apply_equation(workspace, c),
    };
    match result {
        Ok(applied) => {
            workspace.stage(&applied.changes);
            Ok(applied)
        }
        Err(e) => Err(e),
    }
}

/// `key`'s text, `None` if storage has none; [`ApplyError::Missing`] if the
/// adapter has not loaded it.
fn text_of(ws: &ResearchWorkspace, key: &DocKey) -> Result<Option<String>, ApplyError> {
    match ws.slot(key) {
        None => Err(ApplyError::Missing(key.clone())),
        Some(Slot::Absent) => Ok(None),
        Some(Slot::Loaded(doc)) => Ok(Some(doc.text().to_string())),
    }
}

/// A one-file change set replacing `key` with `new_text`, based on what
/// the workspace holds for it.
fn one_change(ws: &ResearchWorkspace, key: DocKey, new_text: String) -> ChangeSet {
    let base = ws.document(&key).map(|d| d.base());
    ChangeSet::of(alloc::vec![FileChange { key, base, new_text }])
}

/// Plan a report command: its document, plus any new files beside it,
/// each of which must not exist yet (a create never overwrites).
fn apply_report(ws: &ResearchWorkspace, command: &ReportCommand) -> Result<Applied, ApplyError> {
    let doc = command.doc().clone();
    let current = match text_of(ws, &doc) {
        Ok(t) => t,
        Err(e) => return Err(e),
    };
    let planned = match report::plan(current.as_deref(), command) {
        Ok(p) => p,
        Err(e) => return Err(ApplyError::Report(e)),
    };
    let mut changes = one_change(ws, doc, planned.text).changes;
    for (key, text) in planned.extra {
        match text_of(ws, &key) {
            Ok(None) => changes.push(FileChange { key, base: None, new_text: text }),
            Ok(Some(_)) => return Err(ApplyError::Report(ReportError::Exists)),
            Err(e) => return Err(e),
        }
    }
    // Files replaced (an edited equation, 2026-12-21): each must exist,
    // and is based on what was read, so a change on disk is refused.
    for (key, text) in planned.replaced {
        match text_of(ws, &key) {
            Ok(Some(_)) => {
                let base = ws.document(&key).map(|d| d.base());
                changes.push(FileChange { key, base, new_text: text });
            }
            Ok(None) => return Err(ApplyError::Report(ReportError::NoItem(String::from("the equation's file is missing")))),
            Err(e) => return Err(e),
        }
    }
    let mut set = ChangeSet::of(changes);
    // Binary files (#2136): new files only; the writer refuses one that
    // already exists (`base: None`), so nothing is overwritten.
    for (key, bytes) in planned.binaries {
        match key {
            DocKey::File(path) => set.binaries.push(BinaryChange { path, base: None, bytes }),
            DocKey::Mindmap | DocKey::Paper(_) | DocKey::Connections => return Err(ApplyError::Report(ReportError::BadName(String::from("not a file beside the report")))),
        }
    }
    Ok(Applied { changes: set, reply: Reply::Report(planned.added) })
}

/// Plan an equation command: a create's files must all be new; an edit's
/// must exist, each based on what was read, so a change on disk is
/// refused.
fn apply_equation(ws: &ResearchWorkspace, command: &EquationCommand) -> Result<Applied, ApplyError> {
    let current = match command {
        EquationCommand::Create { .. } => None,
        EquationCommand::Edit { slug, .. } | EquationCommand::Retitle { slug, .. } => match text_of(ws, &equation::doc_key(slug)) {
            Ok(t) => t,
            Err(e) => return Err(e),
        },
    };
    let files = match equation::plan(current.as_deref(), command) {
        Ok(f) => f,
        Err(e) => return Err(ApplyError::Equation(e)),
    };
    let mut changes = Vec::new();
    for (key, new_text, must_be_new) in files {
        match (text_of(ws, &key), must_be_new) {
            (Ok(None), true) => changes.push(FileChange { key, base: None, new_text }),
            (Ok(Some(_)), false) => {
                let base = ws.document(&key).map(|d| d.base());
                changes.push(FileChange { key, base, new_text });
            }
            (Ok(Some(_)), true) => return Err(ApplyError::Equation(EquationError::Exists(format!("{key:?}")))),
            (Ok(None), false) => return Err(ApplyError::NotFound(key)),
            (Err(e), _) => return Err(e),
        }
    }
    Ok(Applied { changes: ChangeSet::of(changes), reply: Reply::Rewritten })
}

fn apply_link(ws: &ResearchWorkspace, command: &LinkCommand) -> Result<Applied, ApplyError> {
    let text = match text_of(ws, &DocKey::Connections) {
        Ok(t) => t.unwrap_or_default(),
        Err(e) => return Err(e),
    };
    let all = links::parse(&text);
    let (kept, reply): (Vec<Connection>, Reply) = match command {
        LinkCommand::Add { source, target } => {
            if source == target {
                return Err(ApplyError::SelfLink(source.to_string()));
            }
            if all.iter().any(|c| links::joins(c, source, target)) {
                return Err(ApplyError::DuplicateLink(source.to_string(), target.to_string()));
            }
            let mut all = all;
            all.push(Connection { source: source.clone(), target: target.clone() });
            (all, Reply::Linked)
        }
        LinkCommand::Remove { a, b } => {
            let kept: Vec<Connection> = all.iter().filter(|c| !links::joins(c, a, b)).cloned().collect();
            if kept.len() == all.len() {
                return Ok(Applied { changes: ChangeSet::default(), reply: Reply::Unlinked(false) });
            }
            (kept, Reply::Unlinked(true))
        }
    };
    match links::render(&kept) {
        Ok(new_text) => Ok(Applied { changes: one_change(ws, DocKey::Connections, new_text), reply }),
        Err(e) => Err(ApplyError::Render(e)),
    }
}

fn apply_section(ws: &ResearchWorkspace, command: &SectionCommand) -> Result<Applied, ApplyError> {
    let doc = match command {
        SectionCommand::Write { doc, .. } | SectionCommand::Append { doc, .. } => doc,
    };
    let text = match text_of(ws, doc) {
        Ok(Some(t)) => t,
        Ok(None) => return Err(ApplyError::NotFound(doc.clone())),
        Err(e) => return Err(e),
    };
    let edited = match command {
        SectionCommand::Write { name, expected, body, .. } => sections::write(&text, name, *expected, body),
        SectionCommand::Append { name, block, .. } => sections::append(&text, name, block),
    };
    match edited {
        Ok(new_text) => Ok(Applied { changes: one_change(ws, doc.clone(), new_text), reply: Reply::SectionWritten }),
        Err(e) => Err(ApplyError::Section(e)),
    }
}

impl core::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Missing(k) => write!(f, "document not loaded: {k:?}"),
            Self::SelfRelation(n) => write!(f, "{n} cannot relate to itself"),
            Self::SourceNotArtifact(n) => write!(f, "{n} does not belong to a paper"),
            Self::RelationNotFound(id) => write!(f, "no relation {id}"),
            Self::Render(m) => write!(f, "{m}"),
            Self::SelfLink(n) => write!(f, "{n} cannot link to itself"),
            Self::DuplicateLink(a, b) => write!(f, "{a} and {b} are already linked"),
            Self::Section(e) => write!(f, "{e:?}"),
            Self::NotFound(k) => write!(f, "not found: {k:?}"),
            Self::Report(e) => write!(f, "{e}"),
            Self::ArtifactNotFound { citekey, artifact_id } => write!(f, "no artifact {artifact_id} in {citekey}"),
            Self::CannotDeletePaper(c) => write!(f, "{c}'s own header is never deleted"),
            Self::Equation(e) => write!(f, "{e}"),
        }
    }
}
