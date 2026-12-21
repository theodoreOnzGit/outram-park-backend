// SPDX-License-Identifier: AGPL-3.0-only
//! Standalone equations in a library's `equations/` folder (maintainer,
//! 2026-12-21): the file side of [`kovan_core::research::equation`], whose
//! module docs give the layout. Every write goes through the one writer
//! ([`research_store::run`]); listing and reading go to the files.

use crate::entity::EntityFiles as _;
use std::path::PathBuf;

use kovan_core::classification::Classification;
use kovan_core::command::ResearchCommand;
use kovan_core::research::equation::{self as core_eq, EquationCommand, EQUATIONS_DIR};

use crate::entity::{EntityConfig, EntityKind};
use crate::research_store::{self, StoreError};
use crate::root::KovanRoot;

/// One equation found in a library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquationEntry {
    /// Its folder name, which never changes.
    pub slug: String,
    /// Its title.
    pub title: String,
    /// The topics and projects it was added under.
    pub classification: Classification,
}

/// Why an equation operation failed.
#[derive(Debug)]
pub enum EquationStoreError {
    /// The writer refused or failed.
    Store(StoreError),
    /// Reading a file failed.
    Io(PathBuf, std::io::Error),
    /// Its `kovan.toml` could not be written.
    Entity(String),
}

impl std::fmt::Display for EquationStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(e) => write!(f, "{e}"),
            Self::Io(p, e) => write!(f, "{}: {e}", p.display()),
            Self::Entity(m) => write!(f, "{m}"),
        }
    }
}

/// The library's equations folder.
pub fn equations_dir(root: &KovanRoot) -> PathBuf {
    root.path().join(EQUATIONS_DIR)
}

/// Equation `slug`'s `.tex` file.
pub fn tex_path(root: &KovanRoot, slug: &str) -> PathBuf {
    equations_dir(root).join(slug).join(format!("{slug}.tex"))
}

/// Every equation in the library, by title and then slug (the same order
/// on every file system). A folder whose `kovan.toml` is unreadable or not
/// an equation is left out, untouched.
pub fn list(root: &KovanRoot) -> Vec<EquationEntry> {
    let entries = match std::fs::read_dir(equations_dir(root)) {
        Ok(e) => e,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        match EntityConfig::load(&entry.path()) {
            Ok(c) if c.kind == EntityKind::Equation => out.push(EquationEntry {
                slug: entry.file_name().to_string_lossy().to_string(),
                title: c.name.clone().unwrap_or_else(|| c.id.clone()),
                classification: c.classification.clone(),
            }),
            Ok(_) | Err(_) => {}
        }
    }
    out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()).then_with(|| a.slug.cmp(&b.slug)));
    out
}

/// The equations added under topic or project `path` (of `kind`).
pub fn under(all: &[EquationEntry], kind: EntityKind, path: &str) -> Vec<EquationEntry> {
    all.iter()
        .filter(|e| match kind {
            EntityKind::Topic => e.classification.topics.iter().any(|t| t == path),
            EntityKind::Project => e.classification.projects.iter().any(|t| t == path),
            EntityKind::Paper | EntityKind::Equation => false,
        })
        .cloned()
        .collect()
}

/// Create an equation titled `title` under `classification`, with `body`:
/// its folder is named from the title, `-2`, `-3`, … when taken. Returns
/// the slug.
///
/// # Errors
///
/// [`EquationStoreError::Entity`] or [`EquationStoreError::Store`].
pub fn create(
    root: &KovanRoot,
    title: &str,
    classification: Classification,
    body: &str,
    now: &str,
) -> Result<String, EquationStoreError> {
    let title = if title.trim().is_empty() { "Equation" } else { title.trim() };
    let base = core_eq::slug(title);
    let mut slug = base.clone();
    let mut n = 2;
    while equations_dir(root).join(&slug).exists() {
        slug = format!("{base}-{n}");
        n += 1;
    }
    let marker = match EntityConfig::equation(slug.clone(), title, classification).to_toml() {
        Ok(t) => t,
        Err(e) => return Err(EquationStoreError::Entity(e)),
    };
    let command = EquationCommand::Create {
        slug: slug.clone(),
        title: title.to_string(),
        body: body.to_string(),
        marker,
        now: now.to_string(),
    };
    match research_store::run(root, &ResearchCommand::Equation(command)) {
        Ok(_) => Ok(slug),
        Err(e) => Err(EquationStoreError::Store(e)),
    }
}

/// The body of equation `slug` (what the editor shows).
///
/// # Errors
///
/// [`EquationStoreError::Io`].
pub fn read_body(root: &KovanRoot, slug: &str) -> Result<String, EquationStoreError> {
    let path = tex_path(root, slug);
    match std::fs::read_to_string(&path) {
        Ok(t) => Ok(core_eq::equation_body(&t)),
        Err(e) => Err(EquationStoreError::Io(path, e)),
    }
}

/// Save `body` as equation `slug`'s `.tex`, through the one writer.
///
/// # Errors
///
/// [`EquationStoreError::Store`], e.g. when the file changed on disk.
pub fn save(root: &KovanRoot, slug: &str, body: &str, now: &str) -> Result<(), EquationStoreError> {
    let command = EquationCommand::Edit { slug: slug.to_string(), body: body.to_string(), now: now.to_string() };
    match research_store::run(root, &ResearchCommand::Equation(command)) {
        Ok(_) => Ok(()),
        Err(e) => Err(EquationStoreError::Store(e)),
    }
}

/// Retitle equation `slug` to `title`: its `kovan.toml` name and its
/// artifact's heading; the folder, slug and `.tex` stay.
///
/// # Errors
///
/// [`EquationStoreError::Entity`] when its `kovan.toml` cannot be read or
/// written, [`EquationStoreError::Store`] when the writer refuses.
pub fn retitle(root: &KovanRoot, slug: &str, title: &str, now: &str) -> Result<(), EquationStoreError> {
    let dir = equations_dir(root).join(slug);
    let mut config = match EntityConfig::load(&dir) {
        Ok(c) => c,
        Err(e) => return Err(EquationStoreError::Entity(e.to_string())),
    };
    let title = if title.trim().is_empty() { "Equation" } else { title.trim() };
    config.name = Some(title.to_string());
    let marker = match config.to_toml() {
        Ok(t) => t,
        Err(e) => return Err(EquationStoreError::Entity(e)),
    };
    let command = EquationCommand::Retitle { slug: slug.to_string(), title: title.to_string(), marker, now: now.to_string() };
    match research_store::run(root, &ResearchCommand::Equation(command)) {
        Ok(_) => Ok(()),
        Err(e) => Err(EquationStoreError::Store(e)),
    }
}

/// What [`delete`] removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deleted {
    /// Files removed from the equation's folder.
    pub files: usize,
    /// Connections (relations and hyperlinks) with an end at it.
    pub connections: usize,
}

/// Whether `node` (a relation's or link's end, in either string form)
/// names equation `slug`.
fn names_equation(node: &str, slug: &str) -> bool {
    node.strip_prefix("equation:").or_else(|| node.strip_prefix("library:equation/")) == Some(slug)
}

/// How many connections end at equation `slug`: relations in the mind
/// map document and hyperlinks, for [`delete`]'s confirmation.
pub fn connection_count(root: &KovanRoot, slug: &str) -> usize {
    let relations = crate::relation::connections_all(root)
        .iter()
        .filter(|r| names_equation(&r.source, slug) || names_equation(&r.target, slug))
        .count();
    let node = kovan_core::node_id::NodeId::equation(slug);
    let links = crate::connections::load(root).iter().filter(|c| c.source == node || c.target == node).count();
    relations + links
}

/// Delete equation `slug` (maintainer, 2026-12-21: "it should delete the
/// entire equation folder, including the kovan md and toml etc."): every
/// file in `equations/<slug>/`, and every connection with an end at it
/// (relations with their back-pointers in the papers, and hyperlinks), as
/// one change set through the one writer, each file checked against what
/// was read. Nothing else is touched. Cannot be undone.
///
/// # Errors
///
/// [`EquationStoreError::Io`] for a name that is not a folder, a folder
/// that is not an equation, or a file that cannot be read;
/// [`EquationStoreError::Store`] when the writer refuses (a file changed
/// since it was read).
pub fn delete(root: &KovanRoot, slug: &str) -> Result<Deleted, EquationStoreError> {
    use kovan_core::command::{ApplyError, Reply};
    use kovan_core::workspace::{ChangeSet, DeleteChange, DocKey, FileChange, ResearchWorkspace, Slot};
    let dir = equations_dir(root).join(slug);
    let invalid = |why: &str| EquationStoreError::Io(dir.clone(), std::io::Error::new(std::io::ErrorKind::InvalidInput, why.to_string()));
    if slug.is_empty() || slug == "." || slug == ".." || slug.contains(['/', '\\']) {
        return Err(invalid("not an equation folder name"));
    }
    match EntityConfig::load(&dir) {
        Ok(c) if c.kind == EntityKind::Equation => {}
        Ok(_) | Err(_) => return Err(invalid("not an equation")),
    }
    let now = crate::util::utc_now_iso8601();
    let mut ws = ResearchWorkspace::new();
    // Relations with an end at it, and their back-pointers.
    let (mut changes, relations) = loop {
        match kovan_core::research::relation_ops::delete_relations_matching(&ws, |n: &str| names_equation(n, slug), &now) {
            Ok(applied) => {
                let removed = match applied.reply {
                    Reply::Removed(n) => n,
                    _ => 0,
                };
                break (applied.changes.changes, removed);
            }
            Err(ApplyError::Missing(key)) => match research_store::load(root, &mut ws, key) {
                Ok(()) => {}
                Err(e) => return Err(EquationStoreError::Store(e)),
            },
            Err(e) => return Err(EquationStoreError::Entity(e.to_string())),
        }
    };
    // Hyperlinks to or from it.
    if ws.slot(&DocKey::Connections).is_none() {
        match research_store::load(root, &mut ws, DocKey::Connections) {
            Ok(()) => {}
            Err(e) => return Err(EquationStoreError::Store(e)),
        }
    }
    let mut links = 0;
    if let Some(Slot::Loaded(doc)) = ws.slot(&DocKey::Connections) {
        let node = kovan_core::node_id::NodeId::equation(slug);
        let all = kovan_core::research::links::parse(doc.text());
        let kept: Vec<_> = all.iter().filter(|c| c.source != node && c.target != node).cloned().collect();
        links = all.len() - kept.len();
        if links > 0 {
            match kovan_core::research::links::render(&kept) {
                Ok(text) => changes.push(FileChange { key: DocKey::Connections, base: Some(doc.base()), new_text: text }),
                Err(e) => return Err(EquationStoreError::Entity(e)),
            }
        }
    }
    // Every file in its folder.
    let mut files = Vec::new();
    crate::report::files_under(&dir, &dir, "", &mut files);
    let mut set = ChangeSet::of(changes);
    for rel in &files {
        let path = dir.join(rel);
        match std::fs::read(&path) {
            Ok(bytes) => set.deletions.push(DeleteChange {
                path: format!("{EQUATIONS_DIR}/{slug}/{}", rel.to_string_lossy().replace('\\', "/")),
                base: kovan_core::document::Revision::of(&bytes),
            }),
            Err(e) => return Err(EquationStoreError::Io(path, e)),
        }
    }
    match research_store::run(root, &ResearchCommand::Rewrite(set)) {
        Ok(_) => {}
        Err(e) => return Err(EquationStoreError::Store(e)),
    }
    crate::report::remove_empty_dirs(&dir);
    Ok(Deleted { files: files.len(), connections: relations + links })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An equation added under a topic gets its folder (kovan.toml,
    /// kovan.md, the .tex), is listed under that topic only, reads back,
    /// saves, and a second of the same title gets its own folder. A topic
    /// folder written before equations existed still loads.
    #[test]
    fn an_equation_is_a_folder_of_its_own_listed_under_its_topic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(dir.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        let topic = Classification { topics: vec!["heat".into()], projects: Vec::new() };
        let slug = create(&root, "Fourier's law", topic.clone(), "$$q = -k \\nabla T$$", "2026-12-21T12:00:00Z").expect("create");
        assert_eq!(slug, "fourier-s-law");
        let folder = equations_dir(&root).join(&slug);
        for f in ["kovan.toml", "kovan.md", "fourier-s-law.tex"] {
            assert!(folder.join(f).is_file(), "{f}");
        }
        let toml = std::fs::read_to_string(folder.join("kovan.toml")).expect("toml");
        assert!(toml.contains("kind = \"equation\"") && toml.contains("heat"), "{toml}");
        let md = std::fs::read_to_string(folder.join("kovan.md")).expect("md");
        let a = kovan_core::research::equation::read(&md).expect("one formula artifact");
        assert_eq!(a.id(), "fourier-s-law");
        assert_eq!(read_body(&root, &slug).expect("body"), "$$q = -k \\nabla T$$");

        save(&root, &slug, "$$q = h \\Delta T$$", "2026-12-21T13:00:00Z").expect("save");
        assert_eq!(read_body(&root, &slug).expect("body"), "$$q = h \\Delta T$$");

        retitle(&root, &slug, "Newton's law of cooling", "2026-12-21T13:30:00Z").expect("retitle");
        assert_eq!(list(&root)[0].title, "Newton's law of cooling");
        assert!(tex_path(&root, &slug).is_file(), "the folder and file keep their names");

        let again = create(&root, "Fourier's law", Classification::default(), "", "2026-12-21T14:00:00Z").expect("again");
        assert_eq!(again, "fourier-s-law-2");
        let all = list(&root);
        assert_eq!(all.len(), 2);
        let heat = under(&all, EntityKind::Topic, "heat");
        assert_eq!(heat.iter().map(|e| e.slug.as_str()).collect::<Vec<_>>(), ["fourier-s-law"]);
        assert!(under(&all, EntityKind::Project, "heat").is_empty());

        // Delete (2026-12-21): the whole folder, and every connection to
        // it, in one write; the other equation is untouched.
        let other = "fourier-s-law-2";
        let node = kovan_core::node_id::NodeId::equation(&slug);
        let concept = kovan_core::node_id::NodeId::concept(kovan_core::node_id::Namespace::Library, "heat");
        crate::connections::add(&root, &concept, &node).expect("link to it");
        crate::connections::add(&root, &concept, &kovan_core::node_id::NodeId::equation(other)).expect("link to the other");
        std::fs::write(equations_dir(&root).join(&slug).join("notes.txt"), "extra").expect("an extra file");
        assert_eq!(connection_count(&root, &slug), 1);
        assert!(matches!(delete(&root, "heat"), Err(EquationStoreError::Io(..))), "not an equation: refused");
        let gone = delete(&root, &slug).expect("delete");
        assert_eq!(gone, Deleted { files: 4, connections: 1 });
        assert!(!equations_dir(&root).join(&slug).exists(), "the folder is gone");
        assert_eq!(list(&root).iter().map(|e| e.slug.as_str()).collect::<Vec<_>>(), [other]);
        let links = crate::connections::load(&root);
        assert_eq!(links.len(), 1, "only the link to the other equation is left");
        assert_eq!(read_body(&root, other).expect("the other is kept"), "");

        // Load old data: a topic written before the equation kind.
        let old = "schema_version = 1\nid = \"heat\"\nkind = \"topic\"\nname = \"Heat\"\n";
        let t = dir.path().join("old");
        std::fs::create_dir_all(&t).expect("dir");
        std::fs::write(t.join("kovan.toml"), old).expect("write");
        assert_eq!(EntityConfig::load(&t).expect("old topic loads").kind, EntityKind::Topic);
    }
}
