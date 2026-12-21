// SPDX-License-Identifier: AGPL-3.0-only
//! A kovan library listed from its files in memory (#2133): the topics and
//! projects (the concept tree) and the papers with their notes, for a front
//! end that has the library's bytes but no filesystem (the browser, after
//! opening a library ZIP).
//!
//! The rules are the desktop index's (`kovan_notes::index::KnowledgeIndex::rebuild`),
//! applied to paths instead of directories:
//!
//! - **Collections.** A `kovan.toml` under the topics (or projects) folder
//!   whose kind is that tree's. A collection is listed only when every
//!   folder above it inside the tree is a collection of the same kind, as
//!   the desktop recurses only into those. Its name is the file's `name`,
//!   or the folder's name.
//! - **Papers.** A `kovan.toml` of kind paper at `<papers>/<dir>/` or at
//!   `<papers>/<year>/<dir>/`, where `<papers>/<year>/` is not itself an
//!   entity. Its citekey is the file's `id`; its notes are `<id>.md` in the
//!   same folder.
//! - A `kovan.toml` that does not parse, or has a newer schema, is skipped,
//!   as the desktop skips it.
//!
//! The folders come from `kovan_root.toml`'s `[paths]` (`papers`, `topics`,
//! `projects`), with the desktop's defaults when absent. Only those three
//! keys are read here; the full root schema stays `kovan_notes::root`.
//!
//! `tests/library_listing_matches_the_desktop` in `kovan-notes` pins that a
//! library exported to a ZIP lists the same collections and papers as the
//! desktop index.

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::entity::{Access, EntityConfig, EntityKind, ENTITY_MARKER};

/// The library marker, `kovan_root.toml` (`kovan_notes::root::ROOT_MARKER`).
pub const ROOT_MARKER: &str = "kovan_root.toml";

/// Where the papers, topics and projects live, relative to the library.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(crate = "serde", default)]
pub struct LayoutPaths {
    /// Paper entities (default `papers`).
    pub papers: String,
    /// The topic tree (default `topics`).
    pub topics: String,
    /// The project tree (default `projects`).
    pub projects: String,
}

impl Default for LayoutPaths {
    /// The desktop's defaults (`kovan_notes::root::RootPaths::default`).
    fn default() -> Self {
        Self { papers: "papers".to_string(), topics: "topics".to_string(), projects: "projects".to_string() }
    }
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(crate = "serde")]
struct RootLayout {
    #[serde(default)]
    paths: LayoutPaths,
}

impl LayoutPaths {
    /// The layout `kovan_root.toml` names; the defaults when it names none.
    ///
    /// # Errors
    /// The TOML parser's message when the file does not parse.
    pub fn from_root_toml(text: &str) -> Result<Self, String> {
        match toml_nostd::from_str::<RootLayout>(text) {
            Ok(r) => Ok(LayoutPaths {
                papers: trim_slashes(&r.paths.papers),
                topics: trim_slashes(&r.paths.topics),
                projects: trim_slashes(&r.paths.projects),
            }),
            Err(e) => Err(format!("{ROOT_MARKER}: {e}")),
        }
    }
}

/// `a/b/` and `./a/b` as `a/b`.
fn trim_slashes(p: &str) -> String {
    let p = p.trim_start_matches("./");
    p.trim_matches('/').to_string()
}

/// One topic or project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    /// Its path inside its own tree, e.g. `htgrs/materials`.
    pub path: String,
    /// Topic or project.
    pub kind: EntityKind,
    /// Its display name.
    pub name: String,
}

/// One paper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paper {
    /// Its citekey (its identity).
    pub citekey: String,
    /// Redistribution status.
    pub access: Access,
    /// Topic paths it is filed under.
    pub topics: Vec<String>,
    /// Project paths it is filed under.
    pub projects: Vec<String>,
    /// The library path of its notes, `<dir>/<citekey>.md`.
    pub notes: String,
}

/// A library's collections and papers, sorted by path and citekey.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    /// Every topic and project.
    pub collections: Vec<Collection>,
    /// Every paper.
    pub papers: Vec<Paper>,
}

/// The entity at `path` (a `kovan.toml`), when it parses.
fn entity_at(files: &BTreeMap<String, Vec<u8>>, path: &str) -> Option<EntityConfig> {
    let bytes = files.get(path)?;
    let text = core::str::from_utf8(bytes).ok()?;
    EntityConfig::from_toml(text).ok()
}

/// `path` under `dir` (`""` is the library's own folder).
fn under(dir: &str, path: &str) -> String {
    if dir.is_empty() {
        path.to_string()
    } else {
        format!("{dir}/{path}")
    }
}

impl Listing {
    /// List the library whose files (library-relative `/` paths to bytes)
    /// are `files`, with the layout its `kovan_root.toml` names.
    ///
    /// # Errors
    /// `kovan_root.toml` is missing or does not parse: not a kovan library.
    pub fn from_files(files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let layout = match files.get(ROOT_MARKER) {
            Some(bytes) => match core::str::from_utf8(bytes) {
                Ok(text) => match LayoutPaths::from_root_toml(text) {
                    Ok(l) => l,
                    Err(e) => return Err(e),
                },
                Err(_) => return Err(format!("{ROOT_MARKER}: not UTF-8")),
            },
            None => return Err(format!("no {ROOT_MARKER}: not a kovan library")),
        };
        Ok(Self::with_layout(files, &layout))
    }

    /// List `files` with a given layout.
    pub fn with_layout(files: &BTreeMap<String, Vec<u8>>, layout: &LayoutPaths) -> Self {
        let mut collections = Vec::new();
        for (tree, kind) in [(&layout.topics, EntityKind::Topic), (&layout.projects, EntityKind::Project)] {
            collect_tree(files, tree, kind, &mut collections);
        }
        collections.sort_by(|a, b| a.path.cmp(&b.path));

        let mut papers = Vec::new();
        let prefix = if layout.papers.is_empty() { String::new() } else { format!("{}/", layout.papers) };
        let marker_tail = format!("/{ENTITY_MARKER}");
        for path in files.keys() {
            let Some(rest) = path.strip_prefix(prefix.as_str()) else { continue };
            let Some(dirs) = rest.strip_suffix(marker_tail.as_str()) else { continue };
            let parts: Vec<&str> = dirs.split('/').collect();
            let paper_dir = match parts.len() {
                1 => under(&layout.papers, parts[0]),
                // `<papers>/<year>/<dir>`: only when the year folder is not
                // itself an entity (the desktop's `year_dirs`).
                2 => {
                    let year = under(&layout.papers, parts[0]);
                    if files.contains_key(&format!("{year}/{ENTITY_MARKER}")) {
                        continue;
                    }
                    under(&year, parts[1])
                }
                _ => continue,
            };
            let Some(config) = entity_at(files, path) else { continue };
            if config.kind != EntityKind::Paper {
                continue;
            }
            papers.push(Paper {
                notes: format!("{paper_dir}/{}.md", config.id),
                access: match &config.source {
                    Some(s) => s.access,
                    None => Access::default(),
                },
                topics: config.classification.topics,
                projects: config.classification.projects,
                citekey: config.id,
            });
        }
        papers.sort_by(|a, b| a.citekey.cmp(&b.citekey));
        Listing { collections, papers }
    }

    /// The collections whose parent is `parent` (`""` for the tops of both
    /// trees), in path order.
    pub fn children(&self, parent: &str, kind: EntityKind) -> Vec<&Collection> {
        self.collections
            .iter()
            .filter(|c| c.kind == kind)
            .filter(|c| match c.path.rsplit_once('/') {
                Some((p, _)) => p == parent,
                None => parent.is_empty(),
            })
            .collect()
    }

    /// The papers filed directly under the collection `path` of `kind`.
    pub fn papers_in(&self, path: &str, kind: EntityKind) -> Vec<&Paper> {
        self.papers
            .iter()
            .filter(|p| match kind {
                EntityKind::Topic => p.topics.iter().any(|t| t == path),
                EntityKind::Project => p.projects.iter().any(|t| t == path),
                EntityKind::Paper | EntityKind::Equation => false,
            })
            .collect()
    }
}

/// Every collection of `kind` in the tree at `tree`, reached only through
/// collections of the same kind.
fn collect_tree(files: &BTreeMap<String, Vec<u8>>, tree: &str, kind: EntityKind, out: &mut Vec<Collection>) {
    let prefix = if tree.is_empty() { String::new() } else { format!("{tree}/") };
    let marker_tail = format!("/{ENTITY_MARKER}");
    // Every candidate inside the tree, by its path in the tree.
    let mut found: BTreeMap<String, EntityConfig> = BTreeMap::new();
    for path in files.keys() {
        let Some(rest) = path.strip_prefix(prefix.as_str()) else { continue };
        let Some(inner) = rest.strip_suffix(marker_tail.as_str()) else { continue };
        if inner.is_empty() {
            continue;
        }
        if let Some(config) = entity_at(files, path) {
            if config.kind == kind {
                found.insert(inner.to_string(), config);
            }
        }
    }
    for (inner, config) in &found {
        // Every folder above it in the tree must be a listed collection.
        let mut reachable = true;
        let mut at = inner.as_str();
        while let Some((parent, _)) = at.rsplit_once('/') {
            if !found.contains_key(parent) {
                reachable = false;
                break;
            }
            at = parent;
        }
        if !reachable {
            continue;
        }
        let slug = match inner.rsplit_once('/') {
            Some((_, s)) => s,
            None => inner.as_str(),
        };
        out.push(Collection {
            path: inner.clone(),
            kind,
            name: match &config.name {
                Some(n) => n.clone(),
                None => slug.to_string(),
            },
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::CiteKey;

    fn put(files: &mut BTreeMap<String, Vec<u8>>, path: &str, text: &str) {
        files.insert(path.to_string(), text.as_bytes().to_vec());
    }

    fn toml_of(c: &EntityConfig) -> String {
        toml_nostd::to_string(c).unwrap()
    }

    #[test]
    fn a_library_lists_its_concepts_and_papers_by_the_desktops_rules() {
        let mut files = BTreeMap::new();
        put(&mut files, ROOT_MARKER, "schema_version = 1\n[library]\nid = \"x\"\nname = \"X\"\n");
        put(&mut files, "topics/htgrs/kovan.toml", &toml_of(&EntityConfig::topic("htgrs", "HTGRs")));
        put(&mut files, "topics/htgrs/fuel/kovan.toml", &toml_of(&EntityConfig::topic("fuel", "Fuel")));
        // A topic under a plain folder is not reached, as on the desktop.
        put(&mut files, "topics/loose/deep/kovan.toml", &toml_of(&EntityConfig::topic("deep", "Deep")));
        put(&mut files, "topics/broken/kovan.toml", "not = [toml");
        put(&mut files, "projects/thesis/kovan.toml", &toml_of(&EntityConfig::project("thesis", "Thesis")));
        let a = EntityConfig::paper(CiteKey::parse("wang2018").unwrap(), Access::Open).with_topics(["htgrs/fuel"]);
        put(&mut files, "papers/2018/wang2018/kovan.toml", &toml_of(&a));
        let b = EntityConfig::paper(CiteKey::parse("old").unwrap(), Access::Restricted);
        put(&mut files, "papers/old/kovan.toml", &toml_of(&b));
        let listing = Listing::from_files(&files).unwrap();
        let paths: Vec<_> = listing.collections.iter().map(|c| (c.path.as_str(), c.kind)).collect();
        assert_eq!(paths, [("htgrs", EntityKind::Topic), ("htgrs/fuel", EntityKind::Topic), ("thesis", EntityKind::Project)]);
        assert_eq!(listing.children("", EntityKind::Topic).len(), 1);
        assert_eq!(listing.children("htgrs", EntityKind::Topic)[0].name, "Fuel");
        let keys: Vec<_> = listing.papers.iter().map(|p| (p.citekey.as_str(), p.notes.as_str())).collect();
        assert_eq!(keys, [("old", "papers/old/old.md"), ("wang2018", "papers/2018/wang2018/wang2018.md")]);
        assert_eq!(listing.papers_in("htgrs/fuel", EntityKind::Topic)[0].citekey, "wang2018");
    }

    #[test]
    fn a_zip_without_a_root_is_not_a_library_and_paths_follow_the_root() {
        assert!(Listing::from_files(&BTreeMap::new()).is_err());
        let mut files = BTreeMap::new();
        put(&mut files, ROOT_MARKER, "schema_version = 1\n[library]\nid = \"x\"\nname = \"X\"\n[paths]\npapers = \"lib/papers/\"\n");
        let p = EntityConfig::paper(CiteKey::parse("k").unwrap(), Access::Open);
        put(&mut files, "lib/papers/k/kovan.toml", &toml_of(&p));
        put(&mut files, "papers/z/kovan.toml", &toml_of(&p));
        let listing = Listing::from_files(&files).unwrap();
        assert_eq!(listing.papers.len(), 1);
        assert_eq!(listing.papers[0].notes, "lib/papers/k/k.md");
    }
}
