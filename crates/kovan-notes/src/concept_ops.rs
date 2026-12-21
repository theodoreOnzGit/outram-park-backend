//! Full CRUD on a user's concepts — rename, move and delete — as a single
//! **transactional** rewrite of every reference to the paths involved.
//!
//! # Why this is not three small functions
//!
//! A concept's *path* is its identity. Renaming `htgrs` to `htgr` does not
//! touch one directory: it changes the path of every descendant, and every
//! place that names any of those paths has to change with it, or the library
//! is left pointing at concepts that no longer exist. Epic #241 listed
//! Rename / Move / Merge / Delete as out of scope for exactly this reason —
//! "they need the transactional rewrite of classifications and `[[...]]`
//! links". This module is that rewrite.
//!
//! # What refers to a concept path
//!
//! Four things, and all four are handled here:
//!
//! 1. Its **directory**, under `topics/` or `projects/`, with its subtree.
//! 2. Each paper's **`kovan.toml`** `[classification]`.
//! 3. Each **artifact block** in any markdown: its own `[classification]`,
//!    and a `[relation]` endpoint naming `collection:<path>`.
//! 4. The **mindmap document**, whose relation artifacts are blocks of the
//!    same shape. On a **delete** (CHANGED 2026-12-18, gh:#2146, maintainer:
//!    "you shld delete the connections too") a relation with an end in the
//!    deleted subtree is deleted, with its id in the papers' `connections`
//!    lists, in the same change set; a rename or move retargets it.
//!
//! Wiki links are not in the list: `[[target]]` names a citekey, never a
//! collection, so a concept rename cannot invalidate one.
//!
//! # Plan, then apply
//!
//! [`plan`] reads and computes; [`apply`] writes. Nothing is written while
//! anything can still fail to *compute*, so an operation that turns out to
//! be impossible leaves the library untouched rather than half-rewritten.
//! A caller can also show the plan first — how many papers and artifacts a
//! rename will touch is exactly the thing a user wants to know before
//! agreeing to it.
//!
//! Writing itself is ordered so the worst interruption is recoverable: every
//! **file** edit lands first, and the **directory move** last. Interrupted in
//! between, the references point at a path the directory has not reached yet,
//! which `plan` can be run again to finish — the opposite order would leave
//! references pointing at a directory that is already gone.

use crate::entity::EntityFiles as _;
use std::path::PathBuf;

use crate::classify::{retarget_document, PathChange};
use crate::entity::{EntityConfig, EntityKind};
use crate::index::KnowledgeIndex;
use crate::root::KovanRoot;
use crate::session::PaperSession;
use kovan_core::command::ResearchCommand;
use kovan_core::document::Revision;
use kovan_core::workspace::{ChangeSet, DocKey, FileChange};

/// What to do to a concept. Moved to kovan-core on 2026-12-15 (#2102),
/// unchanged, with the path arithmetic of [`plan`]
/// ([`kovan_core::research::concepts`]).
pub use kovan_core::research::concepts::ConceptOp;
use kovan_core::research::concepts::{plan_moves, retarget_paths, ConceptPathError};

/// Why an operation cannot be planned or applied.
#[derive(Debug)]
pub enum ConceptOpError {
    /// No such concept in the index.
    Unknown(String),
    /// The new name has no usable characters for a slug.
    EmptyName,
    /// A concept already exists at the destination path.
    Occupied(String),
    /// A move would put a concept inside its own subtree.
    IntoItself(String),
    /// Rewriting a document's blocks failed.
    Document { path: PathBuf, message: String },
    Io { path: PathBuf, message: String },
}

impl std::fmt::Display for ConceptOpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown(p) => write!(f, "no concept at {p:?}"),
            Self::EmptyName => write!(f, "name has no usable characters"),
            Self::Occupied(p) => write!(f, "something already exists at {p:?}"),
            Self::IntoItself(p) => write!(f, "cannot move {p:?} inside itself"),
            Self::Document { path, message } => {
                write!(f, "{}: {message}", path.display())
            }
            Self::Io { path, message } => write!(f, "{}: {message}", path.display()),
        }
    }
}

impl std::error::Error for ConceptOpError {}

/// A computed, not-yet-applied change set.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The concept this is about, and its kind.
    pub path: String,
    pub kind: EntityKind,
    /// `old path -> new path`, for the concept and every descendant.
    /// Empty `new` means the path is being removed.
    pub moves: Vec<(String, String)>,
    /// The directory to move, and where to — `None` when deleting.
    pub dir: (PathBuf, Option<PathBuf>),
    /// Whole file contents to write, computed from what is on disk now.
    pub edits: Vec<(PathBuf, String)>,
    /// The same edits as the one writer's change set (#2095), in the same
    /// order: each file by its role (a paper's notes, the mindmap, or a
    /// `kovan.toml` by its path under the library root) with the revision
    /// the plan read, so a file changed between [`plan`] and [`apply`]
    /// refuses the whole set instead of being overwritten.
    pub changes: ChangeSet,
    /// The library root the plan was made in: where the writer journals.
    pub root_dir: PathBuf,
    /// How many papers' own classifications change.
    pub papers_touched: usize,
    /// How many standalone equations' classifications change (#2167).
    pub equations_touched: usize,
    /// How many connections (relations in the mindmap) a delete removes
    /// because an end is in the deleted subtree (gh:#2146); 0 otherwise.
    pub connections_removed: usize,
}

impl Plan {
    /// Whether this plan deletes rather than relocates.
    pub fn is_delete(&self) -> bool {
        self.dir.1.is_none()
    }

    /// A one-line summary for a confirmation prompt.
    pub fn summary(&self) -> String {
        let concepts = self.moves.len();
        let files = self.edits.len();
        let equations = if self.equations_touched > 0 {
            format!(" and {} equation(s)", self.equations_touched)
        } else {
            String::new()
        };
        if self.is_delete() {
            format!(
                "delete {concepts} concept(s) and {} connection(s), updating {files} file(s) and {} paper classification(s){equations}",
                self.connections_removed, self.papers_touched
            )
        } else {
            format!(
                "move {concepts} concept(s), updating {files} file(s) and {} paper classification(s){equations}",
                self.papers_touched
            )
        }
    }
}

/// The tree a concept of `kind` lives in.
fn tree_root(root: &KovanRoot, kind: EntityKind) -> PathBuf {
    match kind {
        EntityKind::Project => root.projects_dir(),
        _ => root.topics_dir(),
    }
}

impl From<ConceptPathError> for ConceptOpError {
    fn from(e: ConceptPathError) -> Self {
        match e {
            ConceptPathError::Unknown(p) => Self::Unknown(p),
            ConceptPathError::EmptyName => Self::EmptyName,
            ConceptPathError::Occupied(p) => Self::Occupied(p),
            ConceptPathError::IntoItself(p) => Self::IntoItself(p),
        }
    }
}

/// Compute the change set for `op` on the concept at `path`.
///
/// Reads the whole library; writes nothing.
pub fn plan(
    root: &KovanRoot,
    index: &KnowledgeIndex,
    path: &str,
    kind: EntityKind,
    op: &ConceptOp,
) -> Result<Plan, ConceptOpError> {
    plan_with_session(root, index, path, kind, op, None)
}

/// The revision of `path`'s bytes now, `None` if it cannot be read.
fn revision_on_disk(path: &std::path::Path) -> Option<Revision> {
    match std::fs::read(path) {
        Ok(bytes) => Some(Revision::of(&bytes)),
        Err(_) => None,
    }
}

/// `path` under `root`, `/`-separated, for a [`DocKey::File`].
fn rel_key(root: &KovanRoot, path: &std::path::Path) -> DocKey {
    let rel = match path.strip_prefix(root.path()) {
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => path.to_string_lossy().into_owned(),
    };
    DocKey::File(rel)
}

/// [`plan`], reading the paper open in the GUI from its session buffer
/// (unsaved edits included) rather than from disk, so the rename edits
/// what the user sees and [`apply_with_session`] writes both (#2095: the
/// "concept_ops does not reload an open session" gap).
pub fn plan_with_session(
    root: &KovanRoot,
    index: &KnowledgeIndex,
    path: &str,
    kind: EntityKind,
    op: &ConceptOp,
    session: Option<&PaperSession>,
) -> Result<Plan, ConceptOpError> {
    // Where each affected path goes: the core's arithmetic (#2102) over
    // this kind's concepts in the index.
    let existing: Vec<&str> = index.collections.iter().filter(|c| c.kind == kind).map(|c| c.path.as_str()).collect();
    let planned = match plan_moves(&existing, path, op) {
        Ok(p) => p,
        Err(e) => return Err(e.into()),
    };
    let new_path = planned.new_path.clone();
    let change = |p: &str| -> PathChange { planned.change(p) };

    let mut edits: Vec<(PathBuf, String)> = Vec::new();
    let mut changes: Vec<FileChange> = Vec::new();
    let mut papers_touched = 0;

    // 1b. A delete removes every connection with an end in the deleted
    // subtree, with its back-pointers in the papers (gh:#2146, maintainer
    // 2026-12-18: "you shld delete the connections too"). The steps below
    // start from the text this leaves, keeping the revision read from
    // storage, so the plan is still one change set checked against disk.
    let (mut cascade, connections_removed) = match op {
        ConceptOp::Delete => match delete_connections(root, session, &change) {
            Ok(r) => r,
            Err(e) => return Err(e),
        },
        _ => (Vec::new(), 0),
    };

    // 2. Each paper's own classification.
    for paper in &index.papers {
        let dir = root.paper_dir(&paper.citekey);
        // Read before loading, so the base is never newer than the config.
        let config_base = revision_on_disk(&dir.join(crate::entity::ENTITY_MARKER));
        let Ok(mut config) = EntityConfig::load(&dir) else {
            continue;
        };
        let mut touched = false;
        for list in [
            &mut config.classification.topics,
            &mut config.classification.projects,
        ] {
            let (out, changed) = retarget_paths(list, change);
            touched |= changed;
            if touched {
                *list = out;
            }
        }
        if touched {
            // A paper left with nothing is back in the inbox, not in limbo:
            // `EntityConfig::validate` rejects an empty classification, and
            // an unclassified paper is exactly what `unsorted` is for.
            if config.classification.topics.is_empty()
                && config.classification.projects.is_empty()
            {
                config.classification = crate::entity::Classification::unsorted();
            }
            // Serialised here rather than saved, so a failure is found
            // while the plan is still only a plan.
            config.validate().map_err(|e| ConceptOpError::Document {
                path: dir.join(crate::entity::ENTITY_MARKER),
                message: e.to_string(),
            })?;
            let toml = config.to_toml().map_err(|message| ConceptOpError::Document {
                path: dir.join(crate::entity::ENTITY_MARKER),
                message,
            })?;
            let marker = dir.join(crate::entity::ENTITY_MARKER);
            changes.push(FileChange { key: rel_key(root, &marker), base: config_base, new_text: toml.clone() });
            edits.push((marker, toml));
            papers_touched += 1;
        }

        // 3. The paper's artifact blocks.
        let md_path = root.paper_markdown(&paper.citekey);
        let open = session.filter(|s| s.citekey() == paper.citekey);
        let key = DocKey::Paper(paper.citekey.clone());
        // The cascade's text, when it removed a back-pointer here: it is
        // written even if retargeting changes nothing more.
        let cascaded = take_change(&mut cascade, &key);
        let read = match (&cascaded, open) {
            (Some(c), _) => Some((c.new_text.clone(), c.base)),
            (None, Some(s)) => Some((s.markdown().to_string(), Some(s.document().base()))),
            (None, None) => match std::fs::read(&md_path) {
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(text) => {
                        let base = Revision::of(text.as_bytes());
                        Some((text, Some(base)))
                    }
                    Err(_) => None,
                },
                Err(_) => None,
            },
        };
        if let Some((md, md_base)) = read {
            let text = match retarget_document(&md, &change) {
                Ok(Some(new_md)) => Some(new_md),
                Ok(None) => cascaded.map(|c| c.new_text),
                Err(e) => {
                    return Err(ConceptOpError::Document {
                        path: md_path,
                        message: e.to_string(),
                    })
                }
            };
            if let Some(new_md) = text {
                changes.push(FileChange { key, base: md_base, new_text: new_md.clone() });
                edits.push((md_path, new_md));
            }
        }
    }

    // 2b. Each standalone equation's classification (#2167): only the list
    // of this concept's kind, as an equation is filed under one topic or
    // project. One whose concept is deleted is left unfiled, at the top of
    // the library: an equation needs no classification.
    let mut equations_touched = 0;
    for eq in crate::equation::list(root) {
        let dir = crate::equation::equations_dir(root).join(&eq.slug);
        let marker = dir.join(crate::entity::ENTITY_MARKER);
        let config_base = revision_on_disk(&marker);
        let Ok(mut config) = EntityConfig::load(&dir) else {
            continue;
        };
        let list = match kind {
            EntityKind::Project => &mut config.classification.projects,
            EntityKind::Topic | EntityKind::Paper | EntityKind::Equation => &mut config.classification.topics,
        };
        let (out, changed) = retarget_paths(list, change);
        if !changed {
            continue;
        }
        *list = out;
        let toml = match config.to_toml() {
            Ok(t) => t,
            Err(message) => return Err(ConceptOpError::Document { path: marker, message }),
        };
        changes.push(FileChange { key: rel_key(root, &marker), base: config_base, new_text: toml.clone() });
        edits.push((marker, toml));
        equations_touched += 1;
    }

    // 3b. A back-pointer the cascade removed in a paper the index does not
    // list (none should be: kept so no removal is silently dropped).
    for c in std::mem::take(&mut cascade) {
        if let DocKey::Paper(citekey) = &c.key {
            edits.push((root.paper_markdown(citekey), c.new_text.clone()));
            changes.push(c);
        } else {
            cascade.push(c);
        }
    }

    // 4. The mindmap document's relation artifacts.
    let map_path = root.mindmap_markdown();
    let cascaded = take_change(&mut cascade, &DocKey::Mindmap);
    let read = match &cascaded {
        Some(c) => Some((c.new_text.clone(), c.base)),
        None => match std::fs::read_to_string(&map_path) {
            Ok(md) => {
                let base = Some(Revision::of(md.as_bytes()));
                Some((md, base))
            }
            Err(_) => None,
        },
    };
    if let Some((md, base)) = read {
        let text = match retarget_document(&md, &change) {
            Ok(Some(new_md)) => Ok(Some(new_md)),
            Ok(None) => Ok(cascaded.map(|c| c.new_text)),
            Err(e) => Err(e),
        };
        match text {
            Ok(Some(new_md)) => {
                changes.push(FileChange { key: DocKey::Mindmap, base, new_text: new_md.clone() });
                edits.push((map_path, new_md));
            }
            Ok(None) => {}
            Err(e) => {
                return Err(ConceptOpError::Document {
                    path: map_path,
                    message: e.to_string(),
                })
            }
        }
    }

    let tree = tree_root(root, kind);

    // 5. A rename's new name, in the concept's own entity file. Its label
    // everywhere (the index's `name`, the map's node) comes from there, so
    // moving the folder alone left the old name showing (2026-12-11). The
    // file is edited where it is now; `apply` writes edits before it moves
    // the folder, so the move carries the edited file along.
    if let ConceptOp::Rename { new_name } = op {
        let concept_dir = tree.join(path);
        let concept_base = revision_on_disk(&concept_dir.join(crate::entity::ENTITY_MARKER));
        let mut config = match EntityConfig::load(&concept_dir) {
            Ok(config) => config,
            Err(e) => {
                return Err(ConceptOpError::Document {
                    path: concept_dir.join(crate::entity::ENTITY_MARKER),
                    message: e.to_string(),
                })
            }
        };
        config.name = Some(new_name.trim().to_string());
        match config.to_toml() {
            Ok(toml) => {
                let marker = concept_dir.join(crate::entity::ENTITY_MARKER);
                changes.push(FileChange { key: rel_key(root, &marker), base: concept_base, new_text: toml.clone() });
                edits.push((marker, toml));
            }
            Err(message) => {
                return Err(ConceptOpError::Document {
                    path: concept_dir.join(crate::entity::ENTITY_MARKER),
                    message,
                })
            }
        }
    }

    let dir = (
        tree.join(path),
        new_path.as_ref().map(|dest| tree.join(dest)),
    );

    Ok(Plan {
        path: path.to_string(),
        kind,
        moves: planned.moves,
        dir,
        edits,
        changes: ChangeSet::of(changes),
        root_dir: root.path().to_path_buf(),
        papers_touched,
        equations_touched,
        connections_removed,
    })
}

/// Remove `key`'s change from `changes`, if there is one.
fn take_change(changes: &mut Vec<FileChange>, key: &DocKey) -> Option<FileChange> {
    match changes.iter().position(|c| c.key == *key) {
        Some(i) => Some(changes.remove(i)),
        None => None,
    }
}

/// The change set removing every connection with an end in the concepts
/// `change` removes (gh:#2146), and how many: the core's
/// `delete_relations_matching`, loading the mindmap and papers it asks
/// for (the open paper from its session). Writes nothing.
fn delete_connections<F: Fn(&str) -> PathChange>(
    root: &KovanRoot,
    session: Option<&PaperSession>,
    change: &F,
) -> Result<(Vec<FileChange>, usize), ConceptOpError> {
    use kovan_core::command::{ApplyError, Reply};
    use kovan_core::workspace::{ResearchWorkspace, Slot};
    let mut ws = ResearchWorkspace::new();
    if let Some(s) = session {
        ws.insert(DocKey::Paper(s.citekey().to_string()), Slot::Loaded(s.document().clone()));
    }
    let doomed = |node: &str| match node.strip_prefix("collection:") {
        Some(path) => change(path) == PathChange::Remove,
        None => false,
    };
    let now = crate::util::utc_now_iso8601();
    loop {
        match kovan_core::research::relation_ops::delete_relations_matching(&ws, doomed, &now) {
            Ok(applied) => {
                let removed = match applied.reply {
                    Reply::Removed(n) => n,
                    _ => 0,
                };
                return Ok((applied.changes.changes, removed));
            }
            Err(ApplyError::Missing(key)) => match crate::research_store::load(root, &mut ws, key) {
                Ok(()) => {}
                Err(e) => return Err(ConceptOpError::Io { path: root.mindmap_markdown(), message: e.to_string() }),
            },
            Err(e) => return Err(ConceptOpError::Document { path: root.mindmap_markdown(), message: e.to_string() }),
        }
    }
}

/// Apply a [`Plan`]: every file edit first, the directory move last.
///
/// See the module docs for why that order is the recoverable one.
///
/// Since 2026-12-15 the file edits go through the one writer (#2095): every
/// file is checked against the revision the plan read before any is
/// written, and the set is journalled. A file changed since [`plan`] means
/// nothing is written or moved; plan again.
pub fn apply(plan: &Plan) -> Result<(), ConceptOpError> {
    apply_with_session(plan, None)
}

/// [`apply`], with the paper open in the GUI taking part: if the plan
/// rewrites that paper (made by [`plan_with_session`] from its buffer), the
/// session adopts the saved text and stays in step with the file.
pub fn apply_with_session(plan: &Plan, session: Option<&mut PaperSession>) -> Result<(), ConceptOpError> {
    // Each change's file is the path the plan computed for it.
    let resolve = |k: &DocKey| {
        plan.changes
            .changes
            .iter()
            .position(|c| c.key == *k)
            .and_then(|i| plan.edits.get(i).map(|(p, _)| p.clone()))
    };
    let command = ResearchCommand::Rewrite(plan.changes.clone());
    match crate::research_store::run_resolved(&plan.root_dir, &resolve, session, &command) {
        Ok(_) => {}
        Err(crate::research_store::StoreError::Io { path, source, .. }) => {
            return Err(ConceptOpError::Io { path, message: source.to_string() });
        }
        Err(e) => {
            let path = match &e {
                crate::research_store::StoreError::Conflict(c) => match c.first() {
                    Some((p, _)) => p.clone(),
                    None => plan.root_dir.clone(),
                },
                _ => plan.root_dir.clone(),
            };
            return Err(ConceptOpError::Io { path, message: format!("{e}; nothing was changed, try again") });
        }
    }
    let (from, to) = &plan.dir;
    match to {
        Some(dest) => {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| ConceptOpError::Io {
                    path: parent.to_path_buf(),
                    message: e.to_string(),
                })?;
            }
            std::fs::rename(from, dest).map_err(|e| ConceptOpError::Io {
                path: from.clone(),
                message: e.to_string(),
            })?;
        }
        None => {
            std::fs::remove_dir_all(from).map_err(|e| ConceptOpError::Io {
                path: from.clone(),
                message: e.to_string(),
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::{Access, CiteKey};

    /// A library with a nested topic tree, a paper filed in the deepest
    /// topic, and an artifact in that paper connected to a sibling topic.
    fn library() -> (tempfile::TempDir, KovanRoot) {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(
            dir.path(),
            crate::root::RootConfig::new("lib", "Lib"),
            false,
        )
        .unwrap();
        for (path, name) in [
            ("htgrs", "HTGRs"),
            ("htgrs/fuel", "Fuel"),
            ("htgrs/fuel/triso", "TRISO"),
            ("htgrs/thermal", "Thermal"),
        ] {
            EntityConfig::topic(path.rsplit('/').next().unwrap(), name)
                .save(&root.topics_dir().join(path))
                .unwrap();
        }
        let paper_dir = root.paper_dir("ong2026fuel");
        let mut config = EntityConfig::paper(CiteKey::parse("ong2026fuel").unwrap(), Access::Open);
        config.classification = crate::entity::Classification {
            topics: vec!["htgrs/fuel/triso".to_string()],
            projects: Vec::new(),
        };
        config.save_paper(&paper_dir).unwrap();

        // An artifact classified under one topic and connected to another.
        let md = root.paper_markdown("ong2026fuel");
        let body = std::fs::read_to_string(&md).unwrap();
        let block = "\n# Figure 3\n\n```toml\n[kovan]\nid = \"fig-3\"\nkind = \"digitised_graph\"\ncreated = \"2026-01-01T00:00:00Z\"\nmodified = \"2026-01-01T00:00:00Z\"\n\n[classification]\ntopics = [\"htgrs/fuel/triso\"]\n\n[relation]\nsource = \"artifact:ong2026fuel#fig-3\"\ntarget = \"collection:htgrs/thermal\"\nkind = \"related_to\"\n```\n\n";
        std::fs::write(&md, format!("{body}{block}")).unwrap();
        (dir, root)
    }

    /// Renaming a concept rewrites its whole subtree, every paper filed
    /// anywhere inside it, and every artifact block that named one of those
    /// paths — classification and relation endpoint alike.
    #[test]
    fn renaming_rewrites_the_subtree_and_every_reference() {
        let (_d, root) = library();
        let index = KnowledgeIndex::rebuild(&root);
        let op = ConceptOp::Rename {
            new_name: "Gas Reactors".to_string(),
        };
        let plan = plan(&root, &index, "htgrs", EntityKind::Topic, &op).unwrap();

        // The concept and all three descendants move.
        assert_eq!(plan.moves.len(), 4, "{:?}", plan.moves);
        assert!(plan
            .moves
            .contains(&("htgrs/fuel/triso".to_string(), "gas-reactors/fuel/triso".to_string())));
        assert_eq!(plan.papers_touched, 1);
        assert!(!plan.is_delete());

        apply(&plan).unwrap();
        let index = KnowledgeIndex::rebuild(&root);

        assert!(index.collections.iter().all(|c| !c.path.starts_with("htgrs")));
        assert_eq!(
            index.papers[0].topics,
            vec!["gas-reactors/fuel/triso".to_string()],
            "the paper followed its topic"
        );
        let md = std::fs::read_to_string(root.paper_markdown("ong2026fuel")).unwrap();
        assert!(
            md.contains("gas-reactors/fuel/triso"),
            "the artifact's classification followed too"
        );
        assert!(
            md.contains("collection:gas-reactors/thermal"),
            "so did its relation endpoint: {md}"
        );
        assert!(!md.contains("htgrs/"), "nothing still points at the old path");
    }

    /// #2167: a standalone equation follows its concept through a rename
    /// and a move, and is left unfiled (not deleted) when its concept is
    /// deleted; an equation filed elsewhere is untouched.
    #[test]
    fn equations_follow_a_renamed_moved_or_deleted_concept() {
        let (_d, root) = library();
        let fuel = crate::entity::Classification { topics: vec!["htgrs/fuel".into()], projects: Vec::new() };
        let thermal = crate::entity::Classification { topics: vec!["htgrs/thermal".into()], projects: Vec::new() };
        let a = crate::equation::create(&root, "Fuel balance", fuel, "$$a$$", "2026-12-21T00:00:00Z").unwrap();
        let b = crate::equation::create(&root, "Heat balance", thermal, "$$b$$", "2026-12-21T00:00:00Z").unwrap();
        let topics = |slug: &str| -> Vec<String> {
            crate::equation::list(&root).into_iter().find(|e| e.slug == slug).unwrap().classification.topics
        };
        let index = KnowledgeIndex::rebuild(&root);
        let p = plan(&root, &index, "htgrs/fuel", EntityKind::Topic, &ConceptOp::Rename { new_name: "Fuels".into() }).unwrap();
        assert_eq!(p.equations_touched, 1);
        assert!(p.summary().contains("1 equation(s)"), "{}", p.summary());
        apply(&p).unwrap();
        assert_eq!(topics(&a), ["htgrs/fuels"]);
        assert_eq!(topics(&b), ["htgrs/thermal"], "filed elsewhere: untouched");
        let index = KnowledgeIndex::rebuild(&root);
        let p = plan(&root, &index, "htgrs/fuels", EntityKind::Topic, &ConceptOp::Move { new_parent: "htgrs/thermal".into() }).unwrap();
        apply(&p).unwrap();
        assert_eq!(topics(&a), ["htgrs/thermal/fuels"]);
        let index = KnowledgeIndex::rebuild(&root);
        let p = plan(&root, &index, "htgrs/thermal/fuels", EntityKind::Topic, &ConceptOp::Delete).unwrap();
        apply(&p).unwrap();
        assert!(topics(&a).is_empty(), "unfiled, at the top of the library");
        assert_eq!(crate::equation::read_body(&root, &a).unwrap(), "$$a$$", "the equation itself is kept");
        assert_eq!(topics(&b), ["htgrs/thermal"]);
    }

    /// Moving a concept to a new parent takes its subtree with it, and a
    /// move into its own subtree is refused rather than losing the tree.
    #[test]
    fn moving_reparents_the_subtree_and_refuses_a_cycle() {
        let (_d, root) = library();
        let index = KnowledgeIndex::rebuild(&root);

        let into_itself = ConceptOp::Move {
            new_parent: "htgrs/fuel".to_string(),
        };
        assert!(matches!(
            plan(&root, &index, "htgrs", EntityKind::Topic, &into_itself),
            Err(ConceptOpError::IntoItself(_))
        ));

        let op = ConceptOp::Move {
            new_parent: "htgrs/thermal".to_string(),
        };
        let plan = plan(&root, &index, "htgrs/fuel", EntityKind::Topic, &op).unwrap();
        apply(&plan).unwrap();

        let index = KnowledgeIndex::rebuild(&root);
        assert!(index
            .collections
            .iter()
            .any(|c| c.path == "htgrs/thermal/fuel/triso"));
        assert_eq!(
            index.papers[0].topics,
            vec!["htgrs/thermal/fuel/triso".to_string()]
        );
    }

    /// Deleting drops the subtree and every reference to it; a paper left
    /// with no classification goes back to the Unsorted inbox rather than
    /// becoming invalid.
    #[test]
    fn deleting_drops_references_and_returns_the_paper_to_unsorted() {
        let (_d, root) = library();
        let index = KnowledgeIndex::rebuild(&root);
        let plan = plan(&root, &index, "htgrs/fuel", EntityKind::Topic, &ConceptOp::Delete).unwrap();
        assert!(plan.is_delete());
        assert_eq!(plan.moves.len(), 2, "the concept and its one descendant");

        apply(&plan).unwrap();
        let index = KnowledgeIndex::rebuild(&root);

        assert!(!root.topics_dir().join("htgrs/fuel").exists());
        assert!(index.collections.iter().any(|c| c.path == "htgrs"));
        assert_eq!(
            index.papers[0].topics,
            vec![crate::entity::UNSORTED.to_string()],
            "a paper with nothing left is in the inbox, not invalid"
        );
        let md = std::fs::read_to_string(root.paper_markdown("ong2026fuel")).unwrap();
        assert!(
            !md.contains("htgrs/fuel"),
            "the artifact's classification lost the deleted path: {md}"
        );
    }

    /// Methodology (gh:#2146, maintainer 2026-12-18: "you shld delete the
    /// connections too"): through the one relation writer, connect the
    /// paper's figure to `htgrs/fuel/triso` and the paper itself to
    /// `htgrs/fuel` (both inside the subtree to delete), and the paper to
    /// `htgrs/thermal` (outside it); then, with the paper open, delete
    /// `htgrs/fuel`. Pass: the plan counts 2 connections; afterwards only
    /// the `htgrs/thermal` connection is left, the paper's back-pointers
    /// list only its id, and the open session equals the file.
    /// Result 2026-12-18: passes.
    #[test]
    fn deleting_a_concept_deletes_its_connections() {
        use crate::relation::{self, RelationKind};
        let (_d, root) = library();
        let into_fig = relation::add_connection(&root, "artifact:ong2026fuel#fig-3", "collection:htgrs/fuel/triso", RelationKind::Supports).unwrap();
        let into_fuel = relation::add_connection(&root, "paper:ong2026fuel", "collection:htgrs/fuel", RelationKind::Validates).unwrap();
        let kept = relation::add_connection(&root, "paper:ong2026fuel", "collection:htgrs/thermal", RelationKind::Contradicts).unwrap();
        let index = KnowledgeIndex::rebuild(&root);
        let mut session = PaperSession::open(&root, "ong2026fuel").unwrap();

        let deleting = plan_with_session(&root, &index, "htgrs/fuel", EntityKind::Topic, &ConceptOp::Delete, Some(&session)).unwrap();
        assert_eq!(deleting.connections_removed, 2);
        assert!(deleting.summary().contains("2 connection(s)"), "{}", deleting.summary());
        let keys: Vec<&DocKey> = deleting.changes.changes.iter().map(|c| &c.key).collect();
        for (i, k) in keys.iter().enumerate() {
            assert!(!keys[..i].contains(k), "one change per file: {keys:?}");
        }
        apply_with_session(&deleting, Some(&mut session)).unwrap();

        let all = relation::connections_all(&root);
        assert_eq!(all.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec![kept.id.as_str()], "{all:?}");
        let md = std::fs::read_to_string(root.paper_markdown("ong2026fuel")).unwrap();
        assert!(md.contains(&kept.id), "{md}");
        assert!(!md.contains(&into_fig.id) && !md.contains(&into_fuel.id), "back-pointers removed: {md}");
        assert_eq!(session.markdown(), md, "the open session stays in step");
        // A rename keeps every connection, moved to the new path.
        let index = KnowledgeIndex::rebuild(&root);
        let renaming = plan(&root, &index, "htgrs/thermal", EntityKind::Topic, &ConceptOp::Rename { new_name: "Heat".into() }).unwrap();
        assert_eq!(renaming.connections_removed, 0);
        apply(&renaming).unwrap();
        assert_eq!(relation::connections_all(&root)[0].target, "collection:htgrs/heat");
    }

    /// Planning writes nothing: a plan that is computed and then dropped
    /// leaves the library exactly as it was.
    #[test]
    fn planning_alone_changes_nothing() {
        let (_d, root) = library();
        let index = KnowledgeIndex::rebuild(&root);
        let before = std::fs::read_to_string(root.paper_markdown("ong2026fuel")).unwrap();

        let _plan = plan(
            &root,
            &index,
            "htgrs",
            EntityKind::Topic,
            &ConceptOp::Rename {
                new_name: "Something Else".to_string(),
            },
        )
        .unwrap();

        assert!(root.topics_dir().join("htgrs").exists());
        assert_eq!(
            std::fs::read_to_string(root.paper_markdown("ong2026fuel")).unwrap(),
            before
        );
    }
    /// The renamed concept shows its new name. The map and the index draw a
    /// concept's label from the `name` in its own entity file, so moving the
    /// folder to the new slug alone left the old name on screen (maintainer,
    /// 2026-12-11: "when i renamed a mindmap node, it doesn't show up").
    /// A rename that changes only capitals or punctuation keeps its slug
    /// and must still change the name.
    #[test]
    fn a_renamed_concept_shows_its_new_name() {
        for (new_name, new_path) in [("Gas Reactors", "gas-reactors"), ("HTGRS!", "htgrs")] {
            let (_d, root) = library();
            let index = KnowledgeIndex::rebuild(&root);
            let op = ConceptOp::Rename {
                new_name: new_name.to_string(),
            };
            let plan = plan(&root, &index, "htgrs", EntityKind::Topic, &op).unwrap();
            apply(&plan).unwrap();
            let index = KnowledgeIndex::rebuild(&root);
            let renamed = index
                .collections
                .iter()
                .find(|c| c.kind == EntityKind::Topic && c.path == new_path)
                .unwrap_or_else(|| panic!("{new_path} is in the index"));
            assert_eq!(renamed.name, new_name, "renamed to {new_name:?}");
            let child = index
                .collections
                .iter()
                .find(|c| c.path == format!("{new_path}/fuel"))
                .unwrap_or_else(|| panic!("{new_path}/fuel moved with it"));
            assert_eq!(child.name, "Fuel", "a sub-concept keeps its own name");
        }
    }

    /// #2095: a file changed between [`plan`] and [`apply`] is not
    /// overwritten. Before the one writer, `apply` wrote the plan's text
    /// over it; now nothing is written and the folder does not move.
    #[test]
    fn a_file_changed_after_planning_stops_the_whole_operation() {
        let (_dir, root) = library();
        let index = KnowledgeIndex::rebuild(&root);
        let plan = plan(&root, &index, "htgrs", EntityKind::Topic, &ConceptOp::Rename { new_name: "HTGR".into() }).unwrap();
        let md = root.paper_markdown("ong2026fuel");
        let edited = format!("{}\nedited elsewhere\n", std::fs::read_to_string(&md).unwrap());
        std::fs::write(&md, &edited).unwrap();
        let config_before = std::fs::read_to_string(root.paper_dir("ong2026fuel").join(crate::entity::ENTITY_MARKER)).unwrap();

        match apply(&plan) {
            Err(ConceptOpError::Io { path, .. }) => assert_eq!(path, md),
            other => panic!("expected a refusal, got {other:?}"),
        }
        assert_eq!(std::fs::read_to_string(&md).unwrap(), edited);
        assert_eq!(
            std::fs::read_to_string(root.paper_dir("ong2026fuel").join(crate::entity::ENTITY_MARKER)).unwrap(),
            config_before,
            "no file of the set was written"
        );
        assert!(root.topics_dir().join("htgrs").is_dir(), "the folder did not move");
    }

    /// #2095: with the paper open, a rename edits its buffer: the unsaved
    /// edit is written with the rename, and the session is clean and holds
    /// exactly what was written.
    #[test]
    fn a_rename_edits_the_open_paper_and_keeps_its_unsaved_edit() {
        let (_dir, root) = library();
        let index = KnowledgeIndex::rebuild(&root);
        let mut session = PaperSession::open(&root, "ong2026fuel").unwrap();
        session.set_markdown(format!("{}\nunsaved edit\n", session.markdown()));
        let op = ConceptOp::Rename { new_name: "HTGR".into() };
        let plan = plan_with_session(&root, &index, "htgrs", EntityKind::Topic, &op, Some(&session)).unwrap();
        apply_with_session(&plan, Some(&mut session)).unwrap();

        let written = std::fs::read_to_string(root.paper_markdown("ong2026fuel")).unwrap();
        assert!(written.contains("unsaved edit"));
        assert!(written.contains("htgr/fuel/triso") && !written.contains("htgrs/"));
        assert_eq!(session.markdown(), written);
        assert!(!session.is_dirty());
        assert!(root.topics_dir().join("htgr").is_dir());
        assert!(!root.state_dir().join("pending").exists() || std::fs::read_dir(root.state_dir().join("pending")).unwrap().count() == 0);
    }
}
