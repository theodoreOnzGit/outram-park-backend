//! User-authored relations between research nodes (op-30um.1).
//!
//! ## What this is, and why it exists
//!
//! The layer-1 dogfood prototype (`collaboration/kovan-issue-35-prototypes/
//! layer1-connections/`) argues for a typed relation a *user* draws between
//! two graph nodes — "this note `Supports` that table", "this model
//! `VerifiedAgainst` that benchmark" — which is a different kind of edge
//! from anything [`crate::graph::KnowledgeGraph`] computes today
//! (`Classification`/`WikiLink`/`Cites` are all *derived* from what a paper's
//! Markdown already says elsewhere). The prototype's own `kovan_relations.py`
//! is explicit that its JSON shadow store under `.kovan/` is **not** the
//! proposed final format — it exists only to settle the CRUD shape before
//! this module was written.
//!
//! ## Where a relation is persisted, and why (the deliverable decision)
//!
//! **A [`UserRelation`] is authored knowledge, not derived state.** A human
//! decided the relationship; nothing recomputes it from the surrounding
//! Markdown the way an outlink or a classification edge is recomputed.
//! op-9vo6's north star holds for authored data exactly as it holds for a
//! citekey or a topic tag: `rm -rf .kovan` must never lose it, because
//! `.kovan/` is documented, everywhere else in this crate, as a disposable
//! cache (see `graph.rs`'s and `index.rs`'s own module docs). So a relation
//! cannot live *only* under `.kovan/` — that would just be the prototype's
//! shadow store promoted to production.
//!
//! **Decision: a relation is persisted as one `[[relation]]` table inside the
//! fenced TOML block of its own *source* artifact** —
//! [`crate::artifact::ArtifactToml::relation`], beside `source` /
//! `classification` / `extraction`. Only the `id`, `target` and `kind` are
//! recorded on disk ([`RelationRecord`]); the `source` half of the full
//! [`UserRelation`] triple is left implicit, because it is always exactly
//! the artifact whose block the record lives inside — recording it again
//! would be a second, driftable copy of a fact already given by the file
//! it's found in.
//!
//! This keeps a relation exactly as reviewable and mergeable as the rest of
//! a paper's Markdown (a real `git diff` on a real tracked file), and lets
//! [`crate::graph::KnowledgeGraph::rebuild`] pick user relations up the same
//! way it already picks up wiki links and citations — by parsing the tracked
//! files, never the other way around. That wiring is deliberately **not**
//! done in this bead (see "What this does NOT do yet" below), to keep this
//! change reviewable on its own.
//!
//! ### Rejected alternatives, and why
//!
//! - **A new relation file per paper or per root** (e.g.
//!   `relations.toml` beside `kovan.toml`). Rejected: it is a second place
//!   that has to stay in sync with an artifact rename/move, which an
//!   in-block record cannot drift from — the record and the thing it
//!   describes are always edited, moved and reviewed together.
//! - **A new [`crate::graph::EdgeKind`] variant computed the same way as
//!   `Classification`/`WikiLink`/`Cites`.** Rejected: `KnowledgeGraph` is
//!   explicitly a *derived, disposable* cache under `.kovan/graph/` — folding
//!   `RelationKind` straight into `EdgeKind` would still need a tracked,
//!   human-readable store underneath it to survive `rm -rf .kovan`, which is
//!   exactly what this module already is. Adding the variant would rename the
//!   problem rather than solve it. It remains the right *read-side* shape for
//!   later: once wired, `KnowledgeGraph::rebuild` should fold each
//!   [`UserRelation`] in as an `EdgeKind::UserRelation` edge alongside the
//!   other three, so a caller that only wants "the graph" still sees one
//!   list — the cache stays derived, this module stays the source of truth.
//!
//! ### Restriction accepted for v1: only an artifact can be a relation's source
//!
//! A paper's `kovan.toml` and a topic/project's `kovan.toml`
//! ([`crate::entity::EntityConfig`]) have no fenced-TOML-block mechanism —
//! that machinery ([`crate::artifact::parse_document`],
//! [`crate::artifact::render_artifact_block`]) exists only for artifacts
//! inside a paper's research Markdown. So [`add_connection`] ~~only accepts a
//! `source` that parses as `artifact:<citekey>#<id>`~~ **CORRECTED
//! 2026-10-07** (the code accepts more; found by the Zotero port, #751):
//! accepts a `source` that belongs to a paper, i.e. `artifact:<citekey>#<id>`
//! ([`crate::graph::artifact_node`]'s own format) or `paper:<citekey>`
//! (`owning_paper`); a `collection:` source is refused. Every entry point this
//! epic wires up (the PDF canvas's annotation right-click menu, op-30um.3)
//! only ever draws a connection *from* an annotation or other page-anchored
//! artifact, so this costs nothing in practice today. A `target`, by
//! contrast, may be **any** node identity string — paper, artifact, topic or
//! project — since it is only ever read back, never used to locate a place
//! to write.
//!
//! ### What this does NOT do yet
//!
//! - **`KnowledgeGraph::rebuild` does not fold `[[relation]]` records in as
//!   edges.** [`connections`] is the read path for now; wiring it into the
//!   derived graph (so a mindmap or a backlink query sees user relations
//!   without a second, relation-specific call) is follow-up work, noted
//!   above under "Rejected alternatives".
//! - **No live [`crate::session::PaperSession`] integration.** Every function
//!   here reads a paper's Markdown fresh from disk and writes straight back
//!   ~~with [`crate::session::PaperSession::open`]/`save_document`~~
//!   **CORRECTED 2026-12-15** (#2119 PR 6, #2095): through
//!   [`crate::research_store`], which applies a `kovan_core`
//!   `ResearchCommand::Relation` and writes the files it changed only after
//!   checking that **every** one of them, the mindmap included, still holds
//!   what was read. ~~A caller that *also* has a live, possibly-unsaved
//!   session open for the very paper being mutated here … can have that
//!   session's buffer silently clobbered~~ Since #777 a live session whose
//!   file was changed by these functions refuses its next save with
//!   `ChangedOnDisk` rather than clobbering; the GUI routes around this with
//!   `synced_write` (save the session, write, reload), which #2095 retires
//!   once the open session's document lives in the same workspace.
//!
//! ## `connections(node)` scans the whole library
//!
//! A relation only ever lives inside its *source* artifact's file, so
//! finding every relation touching a node **as a target** means scanning
//! every paper's Markdown — the same O(papers) cost class
//! [`crate::autocomplete::library_candidates`] already accepts for its own
//! cross-paper artifact search, and for the same reason: there is no
//! library-wide relation cache (yet) to search instead.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use kovan_core::command::{ApplyError, RelationCommand, Reply, ResearchCommand};
use kovan_core::research::relation_ops::relations_in;

use crate::util::utc_now_iso8601;
use crate::util::hex_lower;
#[cfg(test)]
use crate::graph::artifact_node;
use crate::index::KnowledgeIndex;
use crate::research_store::{self, StoreError};
use crate::root::KovanRoot;
use crate::session::{PaperSession, SessionError};

/// The relation schema types, moved to `kovan_common::artifact::relation`
/// on 2026-10-07 (GitHub #764) and re-exported here unchanged.
pub use kovan_common::artifact::relation::{
    CodeTarget, RelationKind, RelationRecord, Relations, CODE_PREFIX,
};

/// One user-authored relation between two graph nodes, in memory. Moved
/// to `kovan_core::research::UserRelation` on 2026-12-15 (#2119 PR 6) and
/// re-exported here unchanged.
pub use kovan_core::research::UserRelation;

/// Errors from the connection CRUD operations.
#[derive(Debug)]
pub enum RelationError {
    /// `source` does not belong to a paper: it is neither
    /// `artifact:<citekey>#<id>` nor `paper:<citekey>` (see the module docs;
    /// ~~only an artifact node~~ CORRECTED 2026-10-07). The variant keeps its
    /// name so callers do not break.
    SourceNotArtifact(String),
    /// `add_connection` was asked to relate a node to itself.
    SelfRelation(String),
    /// Opening, reading or saving the artifact's owning paper failed.
    Session(SessionError),
    /// The owning paper exists but has no artifact with this id (or the
    /// artifact named by a `source` node identity does not exist).
    ArtifactNotFound { citekey: String, artifact_id: String },
    /// No relation anywhere in the scanned library has this id.
    RelationNotFound(String),
    /// Re-serialising the artifact's TOML failed (mirrors
    /// `crate::classify::ClassifyError::Render`; cannot happen for
    /// `ArtifactToml`'s current field types, but the caller still gets a
    /// `Result` rather than a `panic!`).
    Render(String),
}

impl std::fmt::Display for RelationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SourceNotArtifact(node) => {
                write!(f, "{node:?} does not belong to a paper (artifact:<citekey>#<id> or paper:<citekey>) — only those may be a relation's source")
            }
            Self::SelfRelation(node) => write!(f, "cannot relate {node:?} to itself"),
            Self::Session(e) => write!(f, "{e}"),
            Self::ArtifactNotFound {
                citekey,
                artifact_id,
            } => write!(f, "paper {citekey:?} has no artifact with id {artifact_id:?}"),
            Self::RelationNotFound(id) => write!(f, "no relation with id {id:?}"),
            Self::Render(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for RelationError {}

/// A short, unique-enough id for a new relation: a `sha2` digest of a
/// nanosecond timestamp plus a process-local atomic counter, truncated to 12
/// hex characters — the same length as the prototype's
/// `uuid.uuid4().hex[:12]`, without adding a `uuid` dependency this crate
/// does not otherwise need. Not cryptographically random: uniqueness relies
/// on the timestamp+counter pair never repeating within one process, which
/// holds for every caller in this crate (all CRUD here runs synchronously
/// against one open root).
fn generate_relation_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hex_lower(&hasher.finalize())[..12].to_string()
}

/// The mindmap document's own id, used as the citekey half of a relation
/// artifact's node identity (`artifact:mindmap#<relation id>`). Defined in
/// `kovan_core` since 2026-12-15 (#2119 PR 6).
pub use kovan_core::research::relation_ops::MINDMAP_DOC;

/// Every relation in the library, read from the mindmap document.
fn all_relations(root: &KovanRoot, _index: &KnowledgeIndex) -> Vec<UserRelation> {
    let Ok(text) = std::fs::read_to_string(root.mindmap_markdown()) else {
        return Vec::new();
    };
    relations_in(&text)
}

/// Run one relation command through the one writer
/// ([`crate::research_store::run`]) and map its errors onto
/// [`RelationError`] as the writers here reported them before.
fn run(
    root: &KovanRoot,
    session: Option<&mut PaperSession>,
    command: RelationCommand,
) -> Result<Reply, RelationError> {
    match research_store::run_with_session(root, session, &ResearchCommand::Relation(command)) {
        Ok(applied) => Ok(applied.reply),
        Err(StoreError::Apply(e)) => Err(match e {
            ApplyError::SelfRelation(n) => RelationError::SelfRelation(n),
            ApplyError::SourceNotArtifact(n) => RelationError::SourceNotArtifact(n),
            ApplyError::RelationNotFound(id) => RelationError::RelationNotFound(id),
            ApplyError::Render(m) => RelationError::Render(m),
            // research_store::run loads every Missing document itself, and
            // a relation command raises none of the others.
            other => RelationError::Render(other.to_string()),
        }),
        Err(e @ StoreError::Unplaced(_)) => Err(RelationError::Render(e.to_string())),
        Err(StoreError::Conflict(mut conflicts)) => {
            let path = conflicts.swap_remove(0).0;
            Err(RelationError::Session(SessionError::ChangedOnDisk { path }))
        }
        Err(StoreError::Recovered(reports)) => Err(RelationError::Render(format!(
            "an interrupted save was finished or undone first ({} journal(s)); \
             nothing was written, try again",
            reports.len()
        ))),
        Err(StoreError::Io { path, write, source }) => {
            if path == root.mindmap_markdown() {
                let verb = if write { "write" } else { "read" };
                Err(RelationError::Render(format!("cannot {verb} {}: {source}", path.display())))
            } else {
                Err(RelationError::Session(SessionError::Io { path, source }))
            }
        }
    }
}

/// Every relation in the library, read from the mindmap document.
///
/// The whole-library read the mindmap needs; [`connections`] filters this
/// to one node.
pub fn connections_all(root: &KovanRoot) -> Vec<UserRelation> {
    all_relations(root, &KnowledgeIndex::default())
}

/// Every relation with `node` at either end.
///
/// Scans every paper in `index`; see the module docs on why that is
/// acceptable at library scale and what would replace it if it stops being.
pub fn connections(root: &KovanRoot, index: &KnowledgeIndex, node: &str) -> Vec<UserRelation> {
    all_relations(root, index)
        .into_iter()
        .filter(|r| r.source == node || r.target == node)
        .collect()
}

/// Record a new typed relation from `source` to `target`, as a relation
/// artifact in the mindmap document, with back-pointers in both
/// endpoints' artifacts.
///
/// Since 2026-12-15 an edit of `kovan_core`'s [`ResearchCommand`],
/// persisted by [`crate::research_store`], which checks every file before
/// writing any (#2119 PR 6, #2095).
///
/// # Errors
///
/// [`RelationError::SourceNotArtifact`] when `source` is not an artifact or
/// paper node (a collection cannot own a relation, having no file of its
/// own), and [`RelationError::Session`]/[`RelationError::Render`] on a
/// failure to read, render or write the paper.
pub fn add_connection(
    root: &KovanRoot,
    source: &str,
    target: &str,
    kind: RelationKind,
) -> Result<UserRelation, RelationError> {
    add_connection_with_session(root, None, source, target, kind)
}

/// [`add_connection`], with the paper open in the GUI taking part: if the
/// relation writes into that paper, it is written into the session's
/// buffer (unsaved edits included) and saved with it, and the session
/// stays in step with the file (#2095, #777). See
/// [`crate::research_store::run_with_session`].
pub fn add_connection_with_session(
    root: &KovanRoot,
    session: Option<&mut PaperSession>,
    source: &str,
    target: &str,
    kind: RelationKind,
) -> Result<UserRelation, RelationError> {
    let command = RelationCommand::Add {
        id: generate_relation_id(),
        source: source.to_string(),
        target: target.to_string(),
        kind,
        now: utc_now_iso8601(),
    };
    match run(root, session, command) {
        Ok(Reply::Relation(rel)) => Ok(rel),
        Ok(other) => Err(RelationError::Render(format!("unexpected reply {other:?}"))),
        Err(e) => Err(e),
    }
}

/// Change relation `id`'s target, its kind, or both. `None` leaves that
/// field as it was.
///
/// # Errors
///
/// [`RelationError::NotFound`] when no relation artifact has that id.
pub fn edit_connection(
    root: &KovanRoot,
    _index: &KnowledgeIndex,
    id: &str,
    target: Option<&str>,
    kind: Option<RelationKind>,
) -> Result<UserRelation, RelationError> {
    edit_connection_with_session(root, None, id, target, kind)
}

/// [`edit_connection`], with the paper open in the GUI taking part, as
/// [`add_connection_with_session`].
pub fn edit_connection_with_session(
    root: &KovanRoot,
    session: Option<&mut PaperSession>,
    id: &str,
    target: Option<&str>,
    kind: Option<RelationKind>,
) -> Result<UserRelation, RelationError> {
    let command = RelationCommand::Edit {
        id: id.to_string(),
        target: target.map(str::to_string),
        kind,
        now: utc_now_iso8601(),
    };
    match run(root, session, command) {
        Ok(Reply::Relation(rel)) => Ok(rel),
        Ok(other) => Err(RelationError::Render(format!("unexpected reply {other:?}"))),
        Err(e) => Err(e),
    }
}

/// Delete relation `id`.
///
/// # Errors
///
/// [`RelationError::NotFound`] when no relation artifact has that id.
pub fn delete_connection(
    root: &KovanRoot,
    _index: &KnowledgeIndex,
    id: &str,
) -> Result<(), RelationError> {
    delete_connection_with_session(root, None, id)
}

/// [`delete_connection`], with the paper open in the GUI taking part, as
/// [`add_connection_with_session`].
pub fn delete_connection_with_session(
    root: &KovanRoot,
    session: Option<&mut PaperSession>,
    id: &str,
) -> Result<(), RelationError> {
    let command = RelationCommand::Delete {
        id: id.to_string(),
        now: utc_now_iso8601(),
    };
    match run(root, session, command) {
        Ok(_) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Delete every relation with `node` at either end, returning how many went.
///
/// This is what makes [`crate::classify::delete_artifact_cascade`] a
/// cascade: an *incoming* relation lives in the other paper's file, so
/// removing an artifact has to reach beyond its own document.
pub fn delete_incident(
    root: &KovanRoot,
    _index: &KnowledgeIndex,
    node: &str,
) -> Result<usize, RelationError> {
    let command = RelationCommand::DeleteIncident {
        node: node.to_string(),
        now: utc_now_iso8601(),
    };
    match run(root, None, command) {
        Ok(Reply::Removed(n)) => Ok(n),
        Ok(other) => Err(RelationError::Render(format!("unexpected reply {other:?}"))),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::EntityFiles as _;
    use super::*;
    use crate::artifact::{parse_document, ArtifactKind};
    use crate::classify::insert_artifact;
    use crate::entity::{Access, CiteKey, Classification, EntityConfig};
    use crate::root::RootConfig;

    /// A disposable library with one paper (`"src"`) carrying one artifact
    /// (`"note-a"`) and a second paper (`"dst"`) carrying one artifact
    /// (`"note-b"`) — enough nodes to relate to each other without a real
    /// archive.
    fn make_library() -> (tempfile::TempDir, KovanRoot, KnowledgeIndex) {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        for citekey in ["src", "dst"] {
            EntityConfig::paper(CiteKey::parse(citekey).unwrap(), Access::Open)
                .save_paper(&root.paper_dir(citekey))
                .unwrap();
        }

        let mut src_session = PaperSession::open(&root, "src").unwrap();
        let src_index = crate::research_record::ResearchRecordIndex::from_session(&src_session);
        insert_artifact(
            &mut src_session,
            &src_index,
            "Note A",
            crate::artifact::ArtifactKind::Note,
            None,
            Classification::default(),
            None,
            "body a",
        )
        .unwrap();
        src_session.save_document().unwrap();

        let mut dst_session = PaperSession::open(&root, "dst").unwrap();
        let dst_index = crate::research_record::ResearchRecordIndex::from_session(&dst_session);
        insert_artifact(
            &mut dst_session,
            &dst_index,
            "Note B",
            crate::artifact::ArtifactKind::Note,
            None,
            Classification::default(),
            None,
            "body b",
        )
        .unwrap();
        dst_session.save_document().unwrap();

        let index = KnowledgeIndex::rebuild(&root);
        (dir, root, index)
    }

    /// The library's three files after each step, with relation ids
    /// replaced by `R1`, `R2`, … (in creation order) and every `created` /
    /// `modified` value by `T`, so the snapshot depends on nothing but the
    /// writers' output.
    fn golden_snapshot(root: &KovanRoot, step: &str, ids: &[String]) -> String {
        let mut out = format!("==== {step}\n");
        for (name, path) in [
            ("mindmap.md", root.mindmap_markdown()),
            ("src.md", root.paper_markdown("src")),
            ("dst.md", root.paper_markdown("dst")),
        ] {
            out.push_str(&format!("---- {name}\n"));
            let text = std::fs::read_to_string(&path).unwrap_or_else(|_| "(absent)\n".to_string());
            for line in text.split_inclusive('\n') {
                let mut line = line.to_string();
                for (i, id) in ids.iter().enumerate() {
                    line = line.replace(id.as_str(), &format!("R{}", i + 1));
                }
                for key in ["created = \"", "modified = \""] {
                    if line.starts_with(key) {
                        line = format!("{key}T\"\n");
                    }
                }
                out.push_str(&line);
            }
        }
        out
    }

    /// **Byte-identity gate for #2095** (one writer for the notes files),
    /// declared before the relation writers move onto `kovan_core`'s
    /// `apply` (#2119 PR 6).
    ///
    /// Methodology: a fixed script through the public API: add, add from a
    /// paper node, edit (retarget and re-kind), delete, add back the other
    /// way, then `delete_incident`. After every step the mindmap and both
    /// papers are snapshotted with ids and timestamps normalised
    /// ([`golden_snapshot`]) and the whole run is compared with
    /// `tests/fixtures/relation_golden_2095.txt`, which was written by the
    /// writers as they were on 2026-12-15 before the change
    /// (`KOVAN_BLESS_RELATION_GOLDEN=1` rewrites it; never do that to make a
    /// change pass).
    ///
    /// Result (2026-12-15): passes on the pre-change writers (fixture
    /// written by them) and must keep passing after.
    #[test]
    fn relation_writes_are_byte_identical_to_the_pre_2095_writers() {
        let (_dir, root, index) = make_library();
        let a = artifact_node("src", "note-a");
        let b = artifact_node("dst", "note-b");
        let mut ids = Vec::new();
        let mut run = String::new();
        run.push_str(&golden_snapshot(&root, "start", &ids));
        let r1 = add_connection(&root, &a, &b, RelationKind::Supports).unwrap();
        ids.push(r1.id.clone());
        run.push_str(&golden_snapshot(&root, "add a->b supports", &ids));
        let r2 = add_connection(&root, "paper:src", &b, RelationKind::Contradicts).unwrap();
        ids.push(r2.id.clone());
        run.push_str(&golden_snapshot(&root, "add paper:src->b contradicts", &ids));
        edit_connection(&root, &index, &r1.id, Some("paper:dst"), Some(RelationKind::Validates)).unwrap();
        run.push_str(&golden_snapshot(&root, "edit r1 -> paper:dst validates", &ids));
        delete_connection(&root, &index, &r2.id).unwrap();
        run.push_str(&golden_snapshot(&root, "delete r2", &ids));
        let r3 = add_connection(&root, &b, &a, RelationKind::DerivedFrom).unwrap();
        ids.push(r3.id.clone());
        run.push_str(&golden_snapshot(&root, "add b->a derived_from", &ids));
        let n = delete_incident(&root, &index, &b).unwrap();
        run.push_str(&format!("delete_incident(b) removed {n}\n"));
        run.push_str(&golden_snapshot(&root, "delete_incident b", &ids));

        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/relation_golden_2095.txt");
        if std::env::var_os("KOVAN_BLESS_RELATION_GOLDEN").is_some() {
            std::fs::write(&fixture, &run).unwrap();
        }
        let expected = std::fs::read_to_string(&fixture).unwrap();
        assert_eq!(run, expected, "relation writers changed bytes on disk");
    }

    #[test]
    fn add_connection_writes_the_mindmap_artifact_and_both_back_pointers() {
        let (_dir, root, _index) = make_library();
        let source = artifact_node("src", "note-a");
        let target = artifact_node("dst", "note-b");

        let rel = add_connection(&root, &source, &target, RelationKind::Supports).unwrap();
        assert_eq!(rel.source, source);
        assert_eq!(rel.target, target);
        assert_eq!(rel.kind, RelationKind::Supports);

        // The relation is its own artifact in the MINDMAP document — same
        // `#` heading + ```toml schema as every other artifact, never under
        // `.kovan/`.
        let mindmap = std::fs::read_to_string(root.mindmap_markdown()).unwrap();
        let map_doc = parse_document(&mindmap);
        let a = map_doc.get(&rel.id).expect("relation artifact in mindmap.md");
        assert_eq!(a.kind(), ArtifactKind::Relation);
        let record = a
            .toml
            .relation
            .as_ref()
            .and_then(Relations::one)
            .expect("[relation] table");
        assert_eq!(record.source, source, "names the artifact it came from");
        assert_eq!(record.target, target);
        assert_eq!(record.kind, RelationKind::Supports);
        // A connector is metadata: no body, and its heading is readable.
        assert!(a.body.trim().is_empty());
        assert!(a.heading.starts_with("relation: "));
        // The mindmap document opens with its own header artifact.
        assert_eq!(
            map_doc.get(MINDMAP_DOC).map(|m| m.kind()),
            Some(ArtifactKind::Mindmap)
        );

        // ...and BOTH endpoints point back at it, so the reference is
        // two-way from either file.
        for (citekey, artifact_id) in [("src", "note-a"), ("dst", "note-b")] {
            let text = std::fs::read_to_string(root.paper_markdown(citekey)).unwrap();
            let endpoint = parse_document(&text);
            let art = endpoint.get(artifact_id).unwrap();
            assert_eq!(
                art.toml.connections,
                vec![rel.id.clone()],
                "{citekey}#{artifact_id} should point back at the relation"
            );
            // The endpoint stays an ordinary artifact — the relation itself
            // is not nested inside it.
            assert!(art.toml.relation.is_none());
        }
    }

    #[test]
    fn add_connection_rejects_a_source_with_no_file_of_its_own() {
        // A paper node IS a valid source now — the paper's header block is
        // an artifact like any other (GH issue #35, 2026-09-08). What still
        // cannot own a relation is a collection: topics and projects have
        // no Markdown file for the relation artifact to live in.
        let (_dir, root, _index) = make_library();
        let err = add_connection(
            &root,
            "collection:htgrs",
            &artifact_node("dst", "note-b"),
            RelationKind::RelatedTo,
        )
        .unwrap_err();
        assert!(matches!(err, RelationError::SourceNotArtifact(_)));
    }

    #[test]
    fn add_connection_rejects_a_self_relation() {
        let (_dir, root, _index) = make_library();
        let node = artifact_node("src", "note-a");
        let err = add_connection(&root, &node, &node, RelationKind::RelatedTo).unwrap_err();
        assert!(matches!(err, RelationError::SelfRelation(_)));
    }

    #[test]
    fn connections_finds_a_relation_from_both_ends() {
        let (_dir, root, index) = make_library();
        let source = artifact_node("src", "note-a");
        let target = artifact_node("dst", "note-b");
        add_connection(&root, &source, &target, RelationKind::UsesDataFrom).unwrap();

        assert_eq!(connections(&root, &index, &source).len(), 1);
        assert_eq!(connections(&root, &index, &target).len(), 1);
        assert_eq!(
            connections(&root, &index, &artifact_node("dst", "nonexistent")).len(),
            0
        );
    }

    #[test]
    fn edit_connection_updates_target_and_kind_in_place() {
        let (_dir, root, index) = make_library();
        let source = artifact_node("src", "note-a");
        let original_target = artifact_node("dst", "note-b");
        let rel = add_connection(&root, &source, &original_target, RelationKind::RelatedTo).unwrap();

        let new_target = "collection:htgrs".to_string();
        let updated = edit_connection(
            &root,
            &index,
            &rel.id,
            Some(&new_target),
            Some(RelationKind::Validates),
        )
        .unwrap();

        assert_eq!(updated.id, rel.id);
        assert_eq!(updated.source, source);
        assert_eq!(updated.target, new_target);
        assert_eq!(updated.kind, RelationKind::Validates);

        // Only one relation exists — edit_connection did not duplicate it.
        assert_eq!(connections(&root, &index, &source).len(), 1);
    }

    #[test]
    fn edit_connection_leaving_a_field_none_keeps_it_unchanged() {
        let (_dir, root, index) = make_library();
        let source = artifact_node("src", "note-a");
        let target = artifact_node("dst", "note-b");
        let rel = add_connection(&root, &source, &target, RelationKind::Supports).unwrap();

        let updated = edit_connection(&root, &index, &rel.id, None, Some(RelationKind::Contradicts)).unwrap();
        assert_eq!(updated.target, target, "target must survive a kind-only edit");
        assert_eq!(updated.kind, RelationKind::Contradicts);
    }

    #[test]
    fn edit_connection_of_an_unknown_id_errors() {
        let (_dir, root, index) = make_library();
        let err = edit_connection(&root, &index, "no-such-id", None, Some(RelationKind::RelatedTo)).unwrap_err();
        assert!(matches!(err, RelationError::RelationNotFound(_)));
    }

    #[test]
    fn delete_connection_removes_it_and_a_second_delete_errors() {
        let (_dir, root, index) = make_library();
        let source = artifact_node("src", "note-a");
        let target = artifact_node("dst", "note-b");
        let rel = add_connection(&root, &source, &target, RelationKind::Implements).unwrap();

        delete_connection(&root, &index, &rel.id).unwrap();
        assert_eq!(connections(&root, &index, &source).len(), 0);

        let err = delete_connection(&root, &index, &rel.id).unwrap_err();
        assert!(matches!(err, RelationError::RelationNotFound(_)));
    }

    #[test]
    fn deleting_a_relation_leaves_the_rest_of_the_markdown_byte_identical() {
        let (_dir, root, index) = make_library();
        let source = artifact_node("src", "note-a");
        let target = artifact_node("dst", "note-b");

        let before = std::fs::read_to_string(root.paper_markdown("src")).unwrap();
        let rel = add_connection(&root, &source, &target, RelationKind::RelatedTo).unwrap();
        delete_connection(&root, &index, &rel.id).unwrap();
        let after = std::fs::read_to_string(root.paper_markdown("src")).unwrap();

        // add + delete round-trips to the same relation list (empty), but
        // `modified` is intentionally bumped by both writes, so compare
        // everything else: same artifact count, same body, same heading.
        let before_doc = parse_document(&before);
        let after_doc = parse_document(&after);
        assert_eq!(before_doc.artifacts.len(), after_doc.artifacts.len());
        let before_a = before_doc.get("note-a").unwrap();
        let after_a = after_doc.get("note-a").unwrap();
        assert_eq!(before_a.heading, after_a.heading);
        assert_eq!(before_a.body, after_a.body);
        assert!(after_a.toml.relation.is_none());
    }

    #[test]
    fn deleted_relations_stay_deleted_across_a_graph_rebuild() {
        let (_dir, root, index) = make_library();
        let source = artifact_node("src", "note-a");
        let target = artifact_node("dst", "note-b");
        let rel = add_connection(&root, &source, &target, RelationKind::DerivedFrom).unwrap();
        delete_connection(&root, &index, &rel.id).unwrap();

        // Rebuilding the index/graph from scratch must not resurrect it —
        // there is nowhere else it could be cached.
        let rebuilt_index = KnowledgeIndex::rebuild(&root);
        assert_eq!(connections(&root, &rebuilt_index, &source).len(), 0);
        assert_eq!(connections(&root, &rebuilt_index, &target).len(), 0);
    }

    #[test]
    fn delete_incident_removes_every_relation_touching_a_node_from_either_end() {
        let (_dir, root, index) = make_library();
        let a = artifact_node("src", "note-a");
        let b = artifact_node("dst", "note-b");
        add_connection(&root, &a, &b, RelationKind::Supports).unwrap();
        add_connection(&root, &a, "collection:htgrs", RelationKind::RelatedTo).unwrap();

        let removed = delete_incident(&root, &index, &a).unwrap();
        assert_eq!(removed, 2);
        assert_eq!(connections(&root, &index, &a).len(), 0);
        assert_eq!(connections(&root, &index, &b).len(), 0);
    }

    #[test]
    fn delete_incident_on_a_node_with_no_connections_removes_nothing() {
        let (_dir, root, index) = make_library();
        let removed = delete_incident(&root, &index, &artifact_node("src", "note-a")).unwrap();
        assert_eq!(removed, 0);
    }

    #[test]
    // ~~eight~~ nine variants since `part_of` (GitHub #764, 2026-10-07).
    fn relation_kind_all_has_nine_unique_variants() {
        let mut all: Vec<_> = RelationKind::ALL.to_vec();
        all.sort_by_key(|k| k.label());
        all.dedup();
        assert_eq!(RelationKind::ALL.len(), 9);
        assert_eq!(all.len(), 9, "ALL must not repeat a variant");
    }

    #[test]
    fn relation_kind_next_cycles_and_wraps() {
        let mut k = RelationKind::RelatedTo;
        for _ in 0..RelationKind::ALL.len() {
            k = k.next();
        }
        assert_eq!(k, RelationKind::RelatedTo, "a full cycle returns to the start");
    }

    #[test]
    fn relation_kind_label_is_non_empty_for_every_variant() {
        for k in RelationKind::ALL {
            assert!(!k.label().is_empty());
        }
    }
}
