//! Renaming, moving and deleting a concept, as path arithmetic (GitHub
//! #2102): where each affected concept path goes, and how a list of paths
//! or a document's artifact blocks refer to the new ones.
//!
//! Moved from `kovan::concept_ops` and `kovan::classify` on 2026-12-15,
//! unchanged in behaviour. What stays in `kovan` is what touches the
//! library: reading the index, the papers' `kovan.toml`s and notes, and
//! writing the change set through the one writer (`kovan::concept_ops`).
//!
//! [`ConceptOp`], [`PathChange`], [`slugify`], [`within`], [`plan_moves`]
//! and [`retarget_paths`] are `no_std`; [`retarget_document`] needs `std`,
//! because its block scanner does (design question 7, #2119).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// What to do to a concept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConceptOp {
    /// Give it a new slug, keeping its parent.
    Rename { new_name: String },
    /// Move it under `new_parent` (`""` for the top of its tree), keeping
    /// its slug.
    Move { new_parent: String },
    /// Delete it and its subtree, ~~dropping every reference to any of
    /// them~~ **CORRECTED 2026-12-18 (gh:#2146):** dropping its paths from
    /// classifications. ~~A relation with an endpoint in the subtree is
    /// kept, still naming the deleted path; whether to drop it awaits the
    /// maintainer.~~ **CHANGED 2026-12-18 (gh:#2146, maintainer: "you shld
    /// delete the connections too"):** every relation with an endpoint in
    /// the subtree is deleted with it, back-pointers included
    /// (`relation_ops::delete_relations_matching`, called by
    /// `kovan_notes::concept_ops`).
    Delete,
}

/// What should happen to one classification path or relation endpoint when a
/// concept is renamed, moved or deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathChange {
    /// Not affected by this operation.
    Keep,
    /// Now lives at this path.
    To(String),
    /// The concept is gone; drop the reference.
    Remove,
}

/// Why the paths of an operation cannot be worked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConceptPathError {
    /// No concept at this path.
    Unknown(String),
    /// The new name has no usable characters for a slug.
    EmptyName,
    /// A concept already exists at the destination path.
    Occupied(String),
    /// A move would put a concept inside its own subtree.
    IntoItself(String),
}

/// A slug from free text: lower-case ASCII letters and digits, every other
/// run of characters one `-`, none leading or trailing. `"Coupled
/// neutronics methodology"` -> `"coupled-neutronics-methodology"`.
pub fn slugify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_was_dash = true; // suppresses a leading '-'
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_was_dash = false;
        } else if !last_was_dash {
            out.push('-');
            last_was_dash = true;
        }
    }
    if out.ends_with('-') {
        out.pop();
    }
    out
}

/// Whether `path` is `ancestor` itself or inside it.
pub fn within(ancestor: &str, path: &str) -> bool {
    path == ancestor || path.starts_with(&format!("{ancestor}/"))
}

/// Where an operation sends each affected concept path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConceptMoves {
    /// Where the concept itself ends up; `None` when it is deleted.
    pub new_path: Option<String>,
    /// `old path -> new path`, for the concept and every descendant,
    /// sorted. An empty new path means the path is removed.
    pub moves: Vec<(String, String)>,
}

impl ConceptMoves {
    /// What happens to a reference to `path`.
    pub fn change(&self, path: &str) -> PathChange {
        match self.moves.iter().find(|(old, _)| old == path) {
            None => PathChange::Keep,
            Some((_, dest)) if dest.is_empty() => PathChange::Remove,
            Some((_, dest)) => PathChange::To(dest.clone()),
        }
    }
}

/// The moves of `op` on the concept at `path`, among `existing`: every
/// concept path of the same kind (topics or projects) in the library.
///
/// # Errors
/// [`ConceptPathError`]: no concept at `path`, a name with no usable
/// characters, a destination already taken, or a move into the concept's
/// own subtree.
pub fn plan_moves(existing: &[&str], path: &str, op: &ConceptOp) -> Result<ConceptMoves, ConceptPathError> {
    if !existing.contains(&path) {
        return Err(ConceptPathError::Unknown(path.to_string()));
    }
    let parent = path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    let slug = path.rsplit('/').next().unwrap_or(path);
    let new_path = match op {
        ConceptOp::Delete => None,
        ConceptOp::Rename { new_name } => {
            let new_slug = slugify(new_name);
            if new_slug.is_empty() {
                return Err(ConceptPathError::EmptyName);
            }
            Some(if parent.is_empty() { new_slug } else { format!("{parent}/{new_slug}") })
        }
        ConceptOp::Move { new_parent } => {
            if within(path, new_parent) {
                return Err(ConceptPathError::IntoItself(path.to_string()));
            }
            Some(if new_parent.is_empty() { slug.to_string() } else { format!("{new_parent}/{slug}") })
        }
    };
    if let Some(dest) = &new_path {
        if dest != path && existing.contains(&dest.as_str()) {
            return Err(ConceptPathError::Occupied(dest.clone()));
        }
    }
    let mut moves: Vec<(String, String)> = existing
        .iter()
        .filter(|p| within(path, p))
        .map(|p| {
            let dest = match &new_path {
                None => String::new(),
                Some(dest) => format!("{dest}{}", &p[path.len()..]),
            };
            (p.to_string(), dest)
        })
        .collect();
    moves.sort();
    Ok(ConceptMoves { new_path, moves })
}

/// `list` with every path mapped through `map`, and whether anything
/// changed: a moved path takes its new place unless the list already holds
/// it (a rename can collide with a path already listed), a removed one is
/// dropped.
pub fn retarget_paths<F>(list: &[String], map: F) -> (Vec<String>, bool)
where
    F: Fn(&str) -> PathChange,
{
    let mut out: Vec<String> = Vec::with_capacity(list.len());
    let mut changed = false;
    for p in list {
        match map(p) {
            PathChange::Keep => out.push(p.clone()),
            PathChange::To(q) => {
                changed = true;
                if !out.contains(&q) {
                    out.push(q);
                }
            }
            PathChange::Remove => changed = true,
        }
    }
    (out, changed)
}

/// Rewrite every concept path a markdown document refers to, returning the
/// new document, or `None` when nothing referred to anything that changed.
///
/// A concept path appears in two places inside an artifact block, and both
/// are rewritten: its `[classification]` topics and projects, and a
/// `[relation]` endpoint naming a collection (`collection:<path>`). Wiki
/// links are not touched: they name a citekey, never a collection. Each
/// changed block is re-rendered through [`render_artifact_block`] with its
/// `modified` set to `now`; unchanged blocks are left byte for byte.
///
/// [`render_artifact_block`]: crate::artifact::literature::render_artifact_block
///
/// # Errors
/// The render's message, when a block cannot be serialised.
#[cfg(feature = "std")]
pub fn retarget_document<F>(md: &str, now: &str, map: F) -> Result<Option<String>, String>
where
    F: Fn(&str) -> PathChange,
{
    use crate::artifact::literature::{block_span, parse_document, render_artifact_block};
    use crate::artifact::relation::Relations;

    // Which collection path, if any, this endpoint names.
    let endpoint_path = |node: &str| node.strip_prefix("collection:").map(str::to_string);

    let ids: Vec<String> = parse_document(md).artifacts.iter().map(|a| a.id().to_string()).collect();
    let mut current = md.to_string();
    let mut changed_any = false;
    for id in ids {
        // Re-parse each time: an earlier splice moved every later span.
        let parsed = parse_document(&current);
        let Some(artifact) = parsed.get(&id) else {
            continue;
        };
        let mut toml = artifact.toml.clone();
        let mut changed = false;
        for list in [&mut toml.classification.topics, &mut toml.classification.projects] {
            let (out, list_changed) = retarget_paths(list, &map);
            changed |= list_changed;
            *list = out;
        }
        // Both shapes: a relation artifact's one `[relation]` and another
        // artifact's `[[relation]]` anchors (GH issue #743). An anchor's
        // empty `source` and a `code:` target are not collection paths.
        let records = toml.relation.as_mut().map_or(&mut [][..], Relations::records_mut);
        for rel in records.iter_mut() {
            for end in [&mut rel.source, &mut rel.target] {
                if let Some(path) = endpoint_path(end) {
                    match map(&path) {
                        PathChange::Keep => {}
                        PathChange::To(q) => {
                            *end = format!("collection:{q}");
                            changed = true;
                        }
                        // A relation with a deleted endpoint is dangling;
                        // ~~the caller drops the whole relation artifact.~~
                        // CORRECTED 2026-12-18 (gh:#2146): no caller did.
                        // CHANGED the same day: `kovan_notes::concept_ops`
                        // deletes such relations first, so none reaches here
                        // from a concept delete.
                        PathChange::Remove => changed = true,
                    }
                }
            }
        }
        if !changed {
            continue;
        }
        toml.kovan.modified = now.to_string();
        let rendered = match render_artifact_block(artifact.level, &artifact.heading, &toml, &artifact.body) {
            Ok(r) => r,
            Err(e) => return Err(e),
        };
        let span = block_span(&current, artifact);
        current = crate::artifact::splice_lines(&current, span, &rendered);
        changed_any = true;
    }
    Ok(changed_any.then_some(current))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// Methodology: the slug examples kovan's own test used before the
    /// move, plus the edge cases (punctuation only, leading/trailing).
    #[test]
    fn slugify_keeps_ascii_words_and_joins_the_rest() {
        assert_eq!(slugify("Coupled neutronics methodology"), "coupled-neutronics-methodology");
        assert_eq!(slugify("Table 4.4 — Core component materials"), "table-4-4-core-component-materials");
        assert_eq!(slugify("  --HTGR!!  "), "htgr");
        assert_eq!(slugify("—"), "");
    }

    /// Methodology: a small tree `a`, `a/b`, `a/b/c`, `ab`, `x` (`ab` is a
    /// sibling that shares a prefix, the case a naive `starts_with` gets
    /// wrong). Rename, move and delete `a/b`, and each error.
    #[test]
    fn moves_cover_the_subtree_and_nothing_else() {
        let tree = ["a", "a/b", "a/b/c", "ab", "x"];
        let renamed = plan_moves(&tree, "a/b", &ConceptOp::Rename { new_name: "Bee".into() }).unwrap();
        assert_eq!(renamed.new_path.as_deref(), Some("a/bee"));
        assert_eq!(renamed.moves, vec![("a/b".into(), "a/bee".into()), ("a/b/c".into(), "a/bee/c".into())]);
        assert_eq!(renamed.change("a/b/c"), PathChange::To("a/bee/c".into()));
        assert_eq!(renamed.change("ab"), PathChange::Keep);
        let moved = plan_moves(&tree, "a/b", &ConceptOp::Move { new_parent: String::new() }).unwrap();
        assert_eq!(moved.moves, vec![("a/b".into(), "b".into()), ("a/b/c".into(), "b/c".into())]);
        let deleted = plan_moves(&tree, "a/b", &ConceptOp::Delete).unwrap();
        assert_eq!(deleted.new_path, None);
        assert_eq!(deleted.change("a/b"), PathChange::Remove);
        assert_eq!(plan_moves(&tree, "nope", &ConceptOp::Delete), Err(ConceptPathError::Unknown("nope".into())));
        assert_eq!(plan_moves(&tree, "a", &ConceptOp::Rename { new_name: "!!".into() }), Err(ConceptPathError::EmptyName));
        assert_eq!(plan_moves(&tree, "a/b", &ConceptOp::Rename { new_name: "AB".into() }).map(|m| m.new_path), Ok(Some("a/ab".into())));
        assert_eq!(plan_moves(&tree, "a", &ConceptOp::Rename { new_name: "x".into() }), Err(ConceptPathError::Occupied("x".into())));
        assert_eq!(plan_moves(&tree, "a", &ConceptOp::Move { new_parent: "a/b".into() }), Err(ConceptPathError::IntoItself("a".into())));
        // Renaming to its own name is not "occupied".
        assert!(plan_moves(&tree, "x", &ConceptOp::Rename { new_name: "x".into() }).is_ok());
    }

    /// Methodology: a list where a move collides with a path already
    /// listed, a removal, and a list nothing touches.
    #[test]
    fn paths_are_retargeted_without_duplicates() {
        let map = |p: &str| match p {
            "old" => PathChange::To("new".into()),
            "gone" => PathChange::Remove,
            _ => PathChange::Keep,
        };
        let list: Vec<String> = vec!["new".into(), "old".into(), "gone".into(), "kept".into()];
        assert_eq!(retarget_paths(&list, map), (vec!["new".into(), "kept".into()], true));
        let untouched: Vec<String> = vec!["kept".into()];
        assert_eq!(retarget_paths(&untouched, map), (untouched.clone(), false));
    }
}
