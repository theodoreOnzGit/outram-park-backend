//! The relation writers of `kovan::relation`, as operations on a
//! [`ResearchWorkspace`] (GitHub #2119 PR 6, #2095).
//!
//! Ported from `kovan/src/relation.rs` as it was at `054d94967`
//! (`add_connection`, `edit_connection`, `delete_connection`,
//! `delete_incident`, and their helpers `link_back`, `open_mindmap`,
//! `render_relation_artifact`, `relation_heading`, `remove_relation_artifact`,
//! `owning_paper`, `parse_artifact_node`). Same edits in the same order;
//! what changed is that they edit in-memory documents and return a
//! [`ChangeSet`] instead of writing each file as they go, and that one
//! `now` from the command stamps every `modified` they write. The on-disk
//! bytes are pinned by kovan's
//! `relation_writes_are_byte_identical_to_the_pre_2095_writers`.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::artifact::literature::{
    block_span, parse_document, render_artifact_block, ArtifactKind, ArtifactMeta, ArtifactToml,
    ARTIFACT_LEVEL,
};
use crate::artifact::relation::{RelationRecord, Relations};
use crate::artifact::{remove_lines, splice_lines};
use crate::classification::Classification;
use crate::command::{Applied, ApplyError, RelationCommand, Reply};
use crate::research::UserRelation;
use crate::workspace::{ChangeSet, DocKey, FileChange, ResearchWorkspace, Slot};

/// The mindmap document's own id, used as the citekey half of a relation
/// artifact's node identity (`artifact:mindmap#<relation id>`).
pub const MINDMAP_DOC: &str = "mindmap";

/// Edits made so far, over the workspace's documents.
struct Edit<'a> {
    ws: &'a ResearchWorkspace,
    overlay: Vec<(DocKey, String)>,
}

impl<'a> Edit<'a> {
    fn new(ws: &'a ResearchWorkspace) -> Self {
        Self { ws, overlay: Vec::new() }
    }

    /// The document's current text: `Ok(None)` when it is absent,
    /// `Err(Missing)` when it was never loaded.
    fn text(&self, key: &DocKey) -> Result<Option<String>, ApplyError> {
        if let Some((_, t)) = self.overlay.iter().find(|(k, _)| k == key) {
            return Ok(Some(t.clone()));
        }
        match self.ws.slot(key) {
            Some(Slot::Loaded(d)) => Ok(Some(d.text().to_string())),
            Some(Slot::Absent) => Ok(None),
            None => Err(ApplyError::Missing(key.clone())),
        }
    }

    fn set(&mut self, key: DocKey, text: String) {
        match self.overlay.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = text,
            None => self.overlay.push((key, text)),
        }
    }

    /// The change set: every document whose text differs from storage.
    fn finish(self) -> ChangeSet {
        let mut changes = Vec::new();
        for (key, new_text) in self.overlay {
            let (base, unchanged) = match self.ws.slot(&key) {
                Some(Slot::Loaded(d)) => (Some(d.base()), d.text() == new_text),
                _ => (None, false),
            };
            if !unchanged {
                changes.push(FileChange { key, base, new_text });
            }
        }
        ChangeSet::of(changes)
    }
}

/// `artifact:<citekey>#<id>` as `(citekey, id)`.
fn parse_artifact_node(node: &str) -> Option<(&str, &str)> {
    node.strip_prefix("artifact:")?.split_once('#')
}

/// The paper a node belongs to: `artifact:<citekey>#<id>` and
/// `paper:<citekey>` resolve; a `collection:` node has none.
pub fn owning_paper(node: &str) -> Option<String> {
    if let Some((citekey, _)) = parse_artifact_node(node) {
        return Some(citekey.to_string());
    }
    node.strip_prefix("paper:").map(str::to_string)
}

fn header(kind: ArtifactKind, id: &str, created: &str, modified: &str) -> ArtifactToml {
    ArtifactToml {
        extra: Default::default(),
        kovan: ArtifactMeta {
            extra: Default::default(),
            id: id.to_string(),
            kind,
            created: created.to_string(),
            modified: modified.to_string(),
            reviewed: None,
            origin: None,
        },
        source: None,
        classification: Classification::default(),
        extraction: None,
        connections: Vec::new(),
        relation: None,
    }
}

/// The mindmap's text, created with its `[kovan] kind = "mindmap"` header
/// artifact when absent and `create` is set.
fn mindmap_text(edit: &mut Edit, create: bool, now: &str) -> Result<Option<String>, ApplyError> {
    match edit.text(&DocKey::Mindmap) {
        Ok(Some(t)) => Ok(Some(t)),
        Ok(None) if create => {
            let toml = header(ArtifactKind::Mindmap, MINDMAP_DOC, now, now);
            match render_artifact_block(ARTIFACT_LEVEL, MINDMAP_DOC, &toml, "") {
                Ok(rendered) => {
                    edit.set(DocKey::Mindmap, rendered.clone());
                    Ok(Some(rendered))
                }
                Err(e) => Err(ApplyError::Render(e)),
            }
        }
        Ok(None) => Ok(None),
        Err(e) => Err(e),
    }
}

fn relation_heading(rel: &UserRelation) -> String {
    format!("relation: {} {} {}", rel.source, rel.kind.as_str(), rel.target)
}

fn render_relation_artifact(rel: &UserRelation, created: &str, now: &str) -> Result<String, ApplyError> {
    let mut toml = header(ArtifactKind::Relation, &rel.id, created, now);
    toml.relation = Some(Relations::One(RelationRecord::new(
        rel.source.clone(),
        rel.target.clone(),
        rel.kind,
    )));
    match render_artifact_block(ARTIFACT_LEVEL, &relation_heading(rel), &toml, "") {
        Ok(r) => Ok(r),
        Err(e) => Err(ApplyError::Render(e)),
    }
}

/// Every relation in the mindmap text.
pub fn relations_in(mindmap: &str) -> Vec<UserRelation> {
    parse_document(mindmap)
        .artifacts
        .iter()
        .filter(|a| a.kind() == ArtifactKind::Relation)
        .filter_map(|a| {
            a.toml.relation.as_ref().and_then(Relations::one).map(|r| UserRelation {
                id: a.id().to_string(),
                source: r.source.clone(),
                target: r.target.clone(),
                kind: r.kind,
            })
        })
        .collect()
}

/// Add or remove `relation_id` in `node`'s artifact `connections` list.
/// A node with no paper, an absent paper or no such artifact is skipped.
fn link_back(edit: &mut Edit, node: &str, relation_id: &str, add: bool, now: &str) -> Result<(), ApplyError> {
    let Some(citekey) = owning_paper(node) else {
        return Ok(());
    };
    let artifact_id = match parse_artifact_node(node) {
        Some((_, id)) => id.to_string(),
        None => citekey.clone(),
    };
    let key = DocKey::Paper(citekey);
    let md = match edit.text(&key) {
        Ok(Some(t)) => t,
        Ok(None) => return Ok(()),
        Err(e) => return Err(e),
    };
    let parsed = parse_document(&md);
    let Some(artifact) = parsed.get(&artifact_id) else {
        return Ok(());
    };
    let mut toml = artifact.toml.clone();
    let had = toml.connections.iter().any(|c| c == relation_id);
    if add && !had {
        toml.connections.push(relation_id.to_string());
    } else if !add && had {
        toml.connections.retain(|c| c != relation_id);
    } else {
        return Ok(());
    }
    toml.kovan.modified = now.to_string();
    let rendered = match render_artifact_block(artifact.level, &artifact.heading, &toml, &artifact.body) {
        Ok(r) => r,
        Err(e) => return Err(ApplyError::Render(e)),
    };
    let span = block_span(&md, artifact);
    edit.set(key, splice_lines(&md, span, &rendered));
    Ok(())
}

/// Remove relation artifact `id` from the mindmap; whether it was there.
fn remove_relation_artifact(edit: &mut Edit, id: &str, now: &str) -> Result<bool, ApplyError> {
    let md = match mindmap_text(edit, false, now) {
        Ok(Some(t)) => t,
        Ok(None) => return Ok(false),
        Err(e) => return Err(e),
    };
    let parsed = parse_document(&md);
    let Some(artifact) = parsed
        .artifacts
        .iter()
        .find(|a| a.id() == id && a.kind() == ArtifactKind::Relation)
    else {
        return Ok(false);
    };
    let span = block_span(&md, artifact);
    edit.set(DocKey::Mindmap, splice_lines(&md, span, ""));
    Ok(true)
}

fn current_relations(edit: &Edit) -> Result<Vec<UserRelation>, ApplyError> {
    match edit.text(&DocKey::Mindmap) {
        Ok(Some(t)) => Ok(relations_in(&t)),
        Ok(None) => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn result_of(edit: Edit, reply: Reply) -> Result<Applied, ApplyError> {
    Ok(Applied { changes: edit.finish(), reply })
}

/// Apply one relation command (see [`crate::command::apply`]).
pub fn apply(ws: &ResearchWorkspace, command: &RelationCommand) -> Result<Applied, ApplyError> {
    let mut edit = Edit::new(ws);
    match command {
        RelationCommand::Add { id, source, target, kind, now } => {
            if source == target {
                return Err(ApplyError::SelfRelation(source.clone()));
            }
            if owning_paper(source).is_none() {
                return Err(ApplyError::SourceNotArtifact(source.clone()));
            }
            let rel = UserRelation {
                id: id.clone(),
                source: source.clone(),
                target: target.clone(),
                kind: *kind,
            };
            let md = match mindmap_text(&mut edit, true, now) {
                Ok(Some(t)) => t,
                Ok(None) => String::new(),
                Err(e) => return Err(e),
            };
            let rendered = match render_relation_artifact(&rel, now, now) {
                Ok(r) => r,
                Err(e) => return Err(e),
            };
            let mut next = md.trim_end().to_string();
            next.push_str("\n\n");
            next.push_str(rendered.trim_end());
            next.push('\n');
            edit.set(DocKey::Mindmap, next);
            for node in [source, target] {
                match link_back(&mut edit, node, id, true, now) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
            }
            result_of(edit, Reply::Relation(rel))
        }
        RelationCommand::Edit { id, target, kind, now } => {
            let found = match current_relations(&edit) {
                Ok(all) => all.into_iter().find(|r| r.id == *id),
                Err(e) => return Err(e),
            };
            let Some(mut rel) = found else {
                return Err(ApplyError::RelationNotFound(id.clone()));
            };
            let old_target = rel.target.clone();
            if let Some(t) = target {
                rel.target = t.clone();
            }
            if let Some(k) = kind {
                rel.kind = *k;
            }
            let md = match mindmap_text(&mut edit, false, now) {
                Ok(Some(t)) => t,
                Ok(None) => return Err(ApplyError::RelationNotFound(id.clone())),
                Err(e) => return Err(e),
            };
            let parsed = parse_document(&md);
            let Some(artifact) = parsed
                .artifacts
                .iter()
                .find(|a| a.id() == id.as_str() && a.kind() == ArtifactKind::Relation)
            else {
                return Err(ApplyError::RelationNotFound(id.clone()));
            };
            let created = artifact.toml.kovan.created.clone();
            let rendered = match render_relation_artifact(&rel, &created, now) {
                Ok(r) => r,
                Err(e) => return Err(e),
            };
            let span = block_span(&md, artifact);
            edit.set(DocKey::Mindmap, splice_lines(&md, span, &rendered));
            if old_target != rel.target {
                for (node, add) in [(&old_target, false), (&rel.target, true)] {
                    match link_back(&mut edit, node, id, add, now) {
                        Ok(()) => {}
                        Err(e) => return Err(e),
                    }
                }
            }
            result_of(edit, Reply::Relation(rel))
        }
        RelationCommand::Delete { id, now } => {
            let found = match current_relations(&edit) {
                Ok(all) => all.into_iter().find(|r| r.id == *id),
                Err(e) => return Err(e),
            };
            let Some(rel) = found else {
                return Err(ApplyError::RelationNotFound(id.clone()));
            };
            match remove_relation_artifact(&mut edit, id, now) {
                Ok(_) => {}
                Err(e) => return Err(e),
            }
            for node in [&rel.source, &rel.target] {
                match link_back(&mut edit, node, id, false, now) {
                    Ok(()) => {}
                    Err(e) => return Err(e),
                }
            }
            result_of(edit, Reply::Deleted)
        }
        RelationCommand::DeleteIncident { node, now } => match delete_incident_in(&mut edit, node, now) {
            Ok(removed) => result_of(edit, Reply::Removed(removed)),
            Err(e) => Err(e),
        },
    }
}

/// Remove every relation with `node` at either end, and its back-pointers;
/// how many went.
fn delete_incident_in(edit: &mut Edit, node: &str, now: &str) -> Result<usize, ApplyError> {
    delete_matching_in(edit, &|n: &str| n == node, now)
}

/// Remove every relation with an end that `doomed` accepts, and its
/// back-pointers; how many went.
fn delete_matching_in<F: Fn(&str) -> bool>(edit: &mut Edit, doomed: &F, now: &str) -> Result<usize, ApplyError> {
    let doomed: Vec<UserRelation> = match current_relations(edit) {
        Ok(all) => all.into_iter().filter(|r| doomed(&r.source) || doomed(&r.target)).collect(),
        Err(e) => return Err(e),
    };
    let mut removed = 0;
    for rel in doomed {
        match remove_relation_artifact(edit, &rel.id, now) {
            Ok(true) => {
                for n in [&rel.source, &rel.target] {
                    match link_back(edit, n, &rel.id, false, now) {
                        Ok(()) => {}
                        Err(e) => return Err(e),
                    }
                }
                removed += 1;
            }
            Ok(false) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(removed)
}

/// Remove every relation with an end that `doomed` accepts, with its
/// back-pointers in the papers, as one change set; [`Reply::Removed`]
/// counts them. A concept delete (gh:#2146, maintainer 2026-12-18: "you
/// shld delete the connections too") passes the nodes of the deleted
/// subtree; `RelationCommand::DeleteIncident` is the one-node case.
///
/// # Errors
/// [`ApplyError::Missing`] for a document to load first, or a render error.
pub fn delete_relations_matching<F: Fn(&str) -> bool>(
    ws: &ResearchWorkspace,
    doomed: F,
    now: &str,
) -> Result<Applied, ApplyError> {
    let mut edit = Edit::new(ws);
    match delete_matching_in(&mut edit, &doomed, now) {
        Ok(removed) => result_of(edit, Reply::Removed(removed)),
        Err(e) => Err(e),
    }
}

/// [`crate::command::ArtifactCommand::Delete`]: check the artifact exists
/// and is not the paper's header, remove every relation incident to it,
/// then remove its block from the paper as that edit left it. The order of
/// `kovan::classify::delete_artifact_cascade` before #2095, as one change
/// set; [`Reply::Removed`] counts the relations.
pub fn delete_artifact(ws: &ResearchWorkspace, citekey: &str, artifact_id: &str, now: &str) -> Result<Applied, ApplyError> {
    let mut edit = Edit::new(ws);
    let key = DocKey::Paper(citekey.to_string());
    let not_found = || ApplyError::ArtifactNotFound { citekey: citekey.to_string(), artifact_id: artifact_id.to_string() };
    let md = match edit.text(&key) {
        Ok(Some(t)) => t,
        Ok(None) => return Err(ApplyError::NotFound(key)),
        Err(e) => return Err(e),
    };
    match parse_document(&md).get(artifact_id) {
        None => return Err(not_found()),
        Some(a) if a.kind() == ArtifactKind::Paper => return Err(ApplyError::CannotDeletePaper(citekey.to_string())),
        Some(_) => {}
    }
    let node = format!("artifact:{citekey}#{artifact_id}");
    let removed = match delete_incident_in(&mut edit, &node, now) {
        Ok(n) => n,
        Err(e) => return Err(e),
    };
    let md = match edit.text(&key) {
        Ok(Some(t)) => t,
        Ok(None) => return Err(ApplyError::NotFound(key)),
        Err(e) => return Err(e),
    };
    let doc = parse_document(&md);
    let Some(artifact) = doc.artifacts.iter().find(|a| a.id() == artifact_id) else {
        return Err(not_found());
    };
    let span = block_span(&md, artifact);
    edit.set(key, remove_lines(&md, span));
    result_of(edit, Reply::Removed(removed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{apply as apply_command, ResearchCommand};
    use crate::document::Document;

    fn paper(id: &str, note: &str) -> String {
        format!(
            "# {id}\n\n```toml\n[kovan]\nid = \"{id}\"\nkind = \"paper\"\ncreated = \"t0\"\nmodified = \"t0\"\n```\n\n# {note}\n\n```toml\n[kovan]\nid = \"{note}\"\nkind = \"note\"\ncreated = \"t0\"\nmodified = \"t0\"\n```\n\nbody\n"
        )
    }

    /// Methodology: the load-on-request protocol and the change set of an
    /// add, in the core alone. The first apply asks for the mindmap, then
    /// for each endpoint paper; once they are given, the add changes three
    /// documents (mindmap created, both back-pointers), stages them as
    /// unsaved edits, and a self-relation or a collection source is
    /// refused with nothing changed. Byte identity with the old writers is
    /// kovan's golden test.
    ///
    /// Result (2026-12-15): passes.
    #[test]
    fn an_add_asks_for_its_documents_then_changes_three() {
        let mut ws = ResearchWorkspace::new();
        let cmd = ResearchCommand::Relation(RelationCommand::Add {
            id: "r1".to_string(),
            source: "artifact:a#na".to_string(),
            target: "artifact:b#nb".to_string(),
            kind: crate::artifact::relation::RelationKind::Supports,
            now: "t1".to_string(),
        });
        let mut asked = Vec::new();
        let applied = loop {
            match apply_command(&mut ws, &cmd) {
                Err(ApplyError::Missing(key)) => {
                    let slot = match &key {
                        DocKey::Mindmap => Slot::Absent,
                        DocKey::Paper(c) => Slot::Loaded(Document::loaded(paper(c, &format!("n{c}")))),
                        DocKey::Connections | DocKey::File(_) => panic!("a relation never asks for {key:?}"),
                    };
                    asked.push(key.clone());
                    ws.insert(key, slot);
                }
                other => break other,
            }
        };
        assert_eq!(
            asked,
            [DocKey::Mindmap, DocKey::Paper("a".to_string()), DocKey::Paper("b".to_string())]
        );
        let applied = match applied {
            Ok(a) => a,
            Err(e) => panic!("{e:?}"),
        };
        let keys: Vec<&DocKey> = applied.changes.changes.iter().map(|c| &c.key).collect();
        assert_eq!(keys.len(), 3);
        assert_eq!(applied.changes.changes[0].base, None, "the mindmap is created");
        assert!(applied.changes.changes[0].new_text.contains("kind = \"relation\""));
        assert!(applied.changes.changes[1].new_text.contains("connections = [\"r1\"]"));
        assert_eq!(ws.document(&DocKey::Paper("a".to_string())).map(|d| d.is_dirty()), Some(true));

        let before = ws.clone();
        let selfrel = ResearchCommand::Relation(RelationCommand::Add {
            id: "r2".to_string(),
            source: "paper:a".to_string(),
            target: "paper:a".to_string(),
            kind: crate::artifact::relation::RelationKind::Supports,
            now: "t2".to_string(),
        });
        assert_eq!(apply_command(&mut ws, &selfrel), Err(ApplyError::SelfRelation("paper:a".to_string())));
        let collection = ResearchCommand::Relation(RelationCommand::Add {
            id: "r3".to_string(),
            source: "collection:x".to_string(),
            target: "paper:a".to_string(),
            kind: crate::artifact::relation::RelationKind::Supports,
            now: "t3".to_string(),
        });
        assert!(matches!(apply_command(&mut ws, &collection), Err(ApplyError::SourceNotArtifact(_))));
        assert_eq!(ws, before, "a refused command changes nothing");
    }
}
