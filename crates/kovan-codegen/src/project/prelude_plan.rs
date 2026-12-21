//! Prelude generation as one transaction (gh:#2180).
//!
//! Joins the pure rules in [`super::prelude`]: every item placed in the
//! prelude has its defining declaration promoted from `pub(crate)` to `pub`,
//! and the prelude file is re-rendered, all as one
//! [`kovan_core::source_transaction::Transaction`]. An item already `pub` is
//! left alone and an unchanged prelude is not rewritten, so a second run on
//! its own output plans no edits (repeated-run stability).

use kovan_core::source_transaction::{FileEdit, SourceSet, Transaction};

use super::prelude::{promote_visibility, render_prelude, PreludeEntry, PreludeError, PromoteError};

/// Where an owner module's source lives, e.g. `("crate::kinetics", "src/kinetics.rs")`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerFile {
    pub owner_path: String,
    pub file: String,
}

/// Why a prelude plan could not be made. Nothing is planned on any error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    Render(PreludeError),
    /// No [`OwnerFile`] names this entry's owner module.
    UnknownOwner { owner_path: String },
    /// The owner file is not in the source set.
    MissingFile { file: String },
    /// No top-level declaration of the item, `pub` or `pub(crate)`.
    ItemNotFound { name: String, file: String },
    /// More than one top-level declaration matches.
    Ambiguous { name: String, file: String },
}

/// Whether `text` holds a top-level `pub fn|struct|enum|type NAME`.
fn is_already_public(text: &str, name: &str) -> bool {
    let kinds = ["fn", "struct", "enum", "type"];
    text.lines().any(|line| {
        kinds.iter().any(|kind| {
            match line.strip_prefix("pub ").and_then(|r| r.strip_prefix(kind)).and_then(|r| r.strip_prefix(' ')) {
                Some(rest) => {
                    rest.starts_with(name)
                        && match rest[name.len()..].chars().next() {
                            Some(c) => !(c.is_alphanumeric() || c == '_'),
                            None => true,
                        }
                }
                None => false,
            }
        })
    })
}

/// Plan the prelude at `prelude_file` for `entries`.
///
/// Owner files are edited in the order first named; several entries in one
/// file make one edit. The prelude edit comes last.
pub fn plan_prelude(
    set: &SourceSet,
    prelude_file: &str,
    entries: &[PreludeEntry],
    owners: &[OwnerFile],
) -> Result<Transaction, PlanError> {
    let rendered = match render_prelude(entries) {
        Ok(text) => text,
        Err(e) => return Err(PlanError::Render(e)),
    };

    // (file, original, current text)
    let mut changed: Vec<(String, String, String)> = Vec::new();
    for entry in entries {
        let file = match owners.iter().find(|o| o.owner_path == entry.owner_path) {
            Some(o) => o.file.clone(),
            None => {
                return Err(PlanError::UnknownOwner {
                    owner_path: entry.owner_path.clone(),
                })
            }
        };
        let current = match changed.iter().find(|(f, _, _)| *f == file) {
            Some((_, _, text)) => text.clone(),
            None => match set.read(&file) {
                Some(text) => text.to_string(),
                None => return Err(PlanError::MissingFile { file }),
            },
        };
        let promoted = match promote_visibility(&current, &entry.name) {
            Ok(text) => text,
            Err(PromoteError::NotFound { name }) => {
                if is_already_public(&current, &name) {
                    continue;
                }
                return Err(PlanError::ItemNotFound { name, file });
            }
            Err(PromoteError::Ambiguous { name }) => return Err(PlanError::Ambiguous { name, file }),
        };
        match changed.iter_mut().find(|(f, _, _)| *f == file) {
            Some(slot) => slot.2 = promoted,
            None => changed.push((file, current, promoted)),
        }
    }

    let mut edits: Vec<FileEdit> = changed
        .iter()
        .map(|(file, before, after)| FileEdit::new(file, Some(before), Some(after)))
        .collect();
    let old_prelude = set.read(prelude_file);
    if old_prelude != Some(rendered.as_str()) {
        edits.push(FileEdit::new(prelude_file, old_prelude, Some(&rendered)));
    }
    Ok(Transaction::new("Generate prelude", edits))
}

/// A child of the prelude, e.g. `prelude/physics.rs` (gh:#2180).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreludeChild {
    /// The module name: a Rust identifier such as `physics`.
    pub name: String,
    pub entries: Vec<PreludeEntry>,
}

/// Why a child could not be planned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeError {
    Plan(PlanError),
    /// A child name that is not a plain identifier, or `mod`.
    BadChildName { name: String },
    DuplicateChild { name: String },
}

fn is_ident(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c == '_' => chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') && name != "mod" && name != "_",
        _ => false,
    }
}

/// Plan the folder prelude: `src/prelude/mod.rs` re-exports `root` and
/// declares each child, and each `src/prelude/<child>.rs` re-exports its own
/// entries. Names collide only within one file. One transaction; a
/// repeated run plans no edits.
pub fn plan_prelude_tree(
    set: &SourceSet,
    root: &[PreludeEntry],
    children: &[PreludeChild],
    owners: &[OwnerFile],
) -> Result<Transaction, TreeError> {
    let mut names: Vec<&str> = Vec::new();
    for child in children {
        if !is_ident(&child.name) {
            return Err(TreeError::BadChildName { name: child.name.clone() });
        }
        if names.contains(&child.name.as_str()) {
            return Err(TreeError::DuplicateChild { name: child.name.clone() });
        }
        names.push(&child.name);
    }
    names.sort_unstable();
    // Plan each file in turn on a working copy, so promotions accumulate.
    let mut work = set.clone();
    let mut groups: Vec<(String, &[PreludeEntry])> = vec![("src/prelude/mod.rs".to_string(), root)];
    for child in children {
        groups.push((format!("src/prelude/{}.rs", child.name), &child.entries));
    }
    for (file, entries) in &groups {
        let tx = match plan_prelude(&work, file, entries, owners) {
            Ok(tx) => tx,
            Err(e) => return Err(TreeError::Plan(e)),
        };
        for edit in &tx.edits {
            if let Some(after) = &edit.after {
                work.insert(&edit.path, after);
            }
        }
    }
    // The child declarations follow the root's re-exports.
    let mut root_text = match work.read("src/prelude/mod.rs") {
        Some(t) => t.to_string(),
        None => String::new(),
    };
    if !names.is_empty() {
        root_text.push('\n');
        for n in &names {
            root_text.push_str(&format!("pub mod {n};\n"));
        }
    }
    work.insert("src/prelude/mod.rs", &root_text);
    // Diff the working copy against the original, in a stable order.
    let mut paths: Vec<String> = owners.iter().map(|o| o.file.clone()).collect();
    paths.dedup();
    for (file, _) in &groups {
        paths.push(file.clone());
    }
    let mut edits = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for p in &paths {
        if seen.contains(&p.as_str()) {
            continue;
        }
        seen.push(p);
        let before = set.read(p);
        let after = work.read(p);
        if before != after {
            edits.push(FileEdit::new(p, before, after));
        }
    }
    Ok(Transaction::new("Generate prelude", edits))
}

#[cfg(test)]
mod tests {
    use super::super::prelude::EntryKind;
    use super::*;
    use kovan_core::source_transaction::apply;

    fn entry(name: &str, owner: &str) -> PreludeEntry {
        PreludeEntry {
            name: name.to_string(),
            owner_path: owner.to_string(),
            kind: EntryKind::FreeItem,
        }
    }

    fn owner(path: &str, file: &str) -> OwnerFile {
        OwnerFile {
            owner_path: path.to_string(),
            file: file.to_string(),
        }
    }

    fn fixture() -> SourceSet {
        let mut set = SourceSet::new();
        set.insert("src/kinetics.rs", "pub(crate) fn decay() {}\npub(crate) struct Chain;\npub(crate) fn hidden() {}\n");
        set.insert("src/mesh.rs", "pub fn cells() {}\n");
        set.insert("src/prelude.rs", "");
        set
    }

    #[test]
    fn generation_promotes_items_and_writes_the_prelude_in_one_transaction() {
        let mut set = fixture();
        let entries = [entry("decay", "crate::kinetics"), entry("Chain", "crate::kinetics"), entry("cells", "crate::mesh")];
        let owners = [owner("crate::kinetics", "src/kinetics.rs"), owner("crate::mesh", "src/mesh.rs")];
        let tx = match plan_prelude(&set, "src/prelude.rs", &entries, &owners) {
            Ok(tx) => tx,
            Err(e) => panic!("plan failed: {e:?}"),
        };
        // One edit for kinetics (both items), none for the already-public mesh, one prelude.
        assert_eq!(tx.edits.len(), 2);
        match apply(&mut set, &tx) {
            Ok(()) => {}
            Err(e) => panic!("apply failed: {e:?}"),
        }
        assert_eq!(set.read("src/kinetics.rs"), Some("pub fn decay() {}\npub struct Chain;\npub(crate) fn hidden() {}\n"));
        assert_eq!(set.read("src/mesh.rs"), Some("pub fn cells() {}\n"));
        assert_eq!(
            set.read("src/prelude.rs"),
            Some("// Generated: public prelude. Re-exports only.\npub use crate::kinetics::Chain;\npub use crate::mesh::cells;\npub use crate::kinetics::decay;\n")
        );
    }

    #[test]
    fn repeated_generation_is_stable() {
        let mut set = fixture();
        let entries = [entry("decay", "crate::kinetics"), entry("cells", "crate::mesh")];
        let owners = [owner("crate::kinetics", "src/kinetics.rs"), owner("crate::mesh", "src/mesh.rs")];
        let first = match plan_prelude(&set, "src/prelude.rs", &entries, &owners) {
            Ok(tx) => tx,
            Err(e) => panic!("plan failed: {e:?}"),
        };
        match apply(&mut set, &first) {
            Ok(()) => {}
            Err(e) => panic!("apply failed: {e:?}"),
        }
        let snapshot = set.clone();
        match plan_prelude(&set, "src/prelude.rs", &entries, &owners) {
            Ok(second) => assert!(second.edits.is_empty(), "second run planned {:?}", second.edits),
            Err(e) => panic!("second plan failed: {e:?}"),
        }
        assert_eq!(set, snapshot);
    }

    #[test]
    fn errors_plan_nothing() {
        let set = fixture();
        let owners = [owner("crate::kinetics", "src/kinetics.rs")];
        match plan_prelude(&set, "src/prelude.rs", &[entry("absent", "crate::kinetics")], &owners) {
            Err(PlanError::ItemNotFound { name, .. }) => assert_eq!(name, "absent"),
            other => panic!("expected ItemNotFound, got {other:?}"),
        }
        match plan_prelude(&set, "src/prelude.rs", &[entry("x", "crate::nowhere")], &owners) {
            Err(PlanError::UnknownOwner { owner_path }) => assert_eq!(owner_path, "crate::nowhere"),
            other => panic!("expected UnknownOwner, got {other:?}"),
        }
        match plan_prelude(&set, "src/prelude.rs", &[entry("a", "crate::k"), entry("a", "crate::m")], &owners) {
            Err(PlanError::Render(PreludeError::Collision { name })) => assert_eq!(name, "a"),
            other => panic!("expected Collision, got {other:?}"),
        }
    }

    #[test]
    fn children_are_generated_as_their_own_files_and_declared() {
        let mut set = SourceSet::new();
        set.insert("src/kinetics.rs", "pub(crate) fn decay() {}\n");
        set.insert("src/solve.rs", "pub(crate) fn newton() {}\npub(crate) fn decay() {}\n");
        let owners = [owner("crate::kinetics", "src/kinetics.rs"), owner("crate::solve", "src/solve.rs")];
        let children = [
            PreludeChild { name: "physics".to_string(), entries: vec![entry("decay", "crate::kinetics")] },
            PreludeChild { name: "numerics".to_string(), entries: vec![entry("newton", "crate::solve"), entry("decay", "crate::solve")] },
        ];
        let tx = match plan_prelude_tree(&set, &[], &children, &owners) {
            Ok(tx) => tx,
            Err(e) => panic!("{e:?}"),
        };
        let mut done = set.clone();
        for e in &tx.edits {
            if let Some(a) = &e.after {
                done.insert(&e.path, a);
            }
        }
        assert_eq!(done.read("src/prelude/mod.rs"), Some("// Generated: public prelude. Re-exports only.\n\npub mod numerics;\npub mod physics;\n"));
        assert_eq!(done.read("src/prelude/physics.rs"), Some("// Generated: public prelude. Re-exports only.\npub use crate::kinetics::decay;\n"));
        assert_eq!(done.read("src/prelude/numerics.rs"), Some("// Generated: public prelude. Re-exports only.\npub use crate::solve::decay;\npub use crate::solve::newton;\n"));
        assert_eq!(done.read("src/solve.rs"), Some("pub fn newton() {}\npub fn decay() {}\n"));
        // Stable: a second run on the output plans nothing.
        match plan_prelude_tree(&done, &[], &children, &owners) {
            Ok(tx) => assert!(tx.edits.is_empty(), "{:?}", tx.edits),
            Err(e) => panic!("{e:?}"),
        }
        let bad = [PreludeChild { name: "Phys-ics".to_string(), entries: vec![] }];
        assert_eq!(plan_prelude_tree(&set, &[], &bad, &owners), Err(TreeError::BadChildName { name: "Phys-ics".to_string() }));
    }
}
