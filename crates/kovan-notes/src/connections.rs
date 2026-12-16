//! The user's own node-to-node connections, `<root>/mindmap/connections.toml`
//! (GitHub issue #285).
//!
//! # Why this exists beside [`crate::relation`]
//!
//! [`crate::relation`] records a typed relation **owned by an artifact**: the
//! relation artifact is appended to `<root>/mindmap.md` and each endpoint's
//! own artifact records the relation id. `add_connection` therefore refuses a
//! collection outright — `RelationError::SourceNotArtifact`, "a collection
//! cannot own a relation, having no file of its own".
//!
//! A mind-map hyperlink is exactly that excluded case: *this concept links to
//! that concept*, where neither end owns a document the link could live in.
//! The maintainer's decision of 2026-09-22 is where it goes instead — "user
//! connections go in the user root's `mindmap/connections.toml`, persisted
//! once, reverse edges derived" — and this module is that file.
//!
//! **Two stores, for now.** Relations owned by an artifact stay in
//! `mindmap.md`; this file holds the links that have no owner. Folding the
//! first into the second is the migration that decision implies, and is not
//! done here.
//!
//! # Persisted once, reverse derived
//!
//! A link is written in the direction the user made it, once. Both ends see
//! it: [`for_node`] returns a link whether the node is its source or its
//! target, so "what does this concept link to" and "what links here" come
//! from the same single entry rather than from two rows that can disagree.
//!
//! # Totality
//!
//! A missing file is "no connections yet", not an error — a fresh library has
//! none, and the mind map asks on every frame. An entry whose node id will
//! not parse is skipped rather than failing the whole file, the same rule
//! [`crate::index`] applies to a malformed entity: one bad row must not make
//! the rest unreadable.

use kovan_core::command::{ApplyError, LinkCommand, Reply, ResearchCommand};
use kovan_core::document::Revision;
use kovan_core::research::links;
use kovan_core::workspace::{ChangeSet, DocKey, FileChange};

use crate::node_id::NodeId;
use crate::research_store::{self, StoreError};
use crate::root::KovanRoot;

/// One user-made link between two nodes: `source` is the node the link
/// was made from, `target` the node it points at. Moved to
/// `kovan_core::research::links` on 2026-12-15 (#2095) and re-exported
/// here unchanged.
pub use kovan_core::research::links::Connection;

/// What went wrong writing the file. Reading never fails (see the module
/// doc's "Totality").
#[derive(Debug)]
pub enum ConnectionsError {
    /// Source and target are the same node.
    SelfLink(String),
    /// The link is already recorded, in one direction or the other.
    Duplicate(String, String),
    Io(std::io::Error),
    /// The file could not be rendered as TOML. Not reachable through this
    /// module's own types; kept so a future field cannot panic here.
    Render(String),
}

impl std::fmt::Display for ConnectionsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SelfLink(n) => write!(f, "{n} cannot link to itself"),
            Self::Duplicate(a, b) => write!(f, "{a} and {b} are already linked"),
            Self::Io(e) => write!(f, "{e}"),
            Self::Render(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ConnectionsError {}

/// The on-disk shape, a table array under a comment header, now written by
/// `kovan_core::research::links` (#2095):
///
/// ```toml
/// [[connection]]
/// source = "library:concept/njoy"
/// target = "corpus:concept/nuclear-data/njoy"
/// ```
///
/// Every connection in `root`, in the order they were made.
pub fn load(root: &KovanRoot) -> Vec<Connection> {
    match std::fs::read_to_string(root.mindmap_connections()) {
        Ok(text) => links::parse(&text),
        Err(_) => Vec::new(),
    }
}

/// Run one link command through the one writer ([`crate::research_store`])
/// and map its errors onto [`ConnectionsError`].
fn run(root: &KovanRoot, command: ResearchCommand) -> Result<Reply, ConnectionsError> {
    match research_store::run(root, &command) {
        Ok(applied) => Ok(applied.reply),
        Err(StoreError::Apply(ApplyError::SelfLink(n))) => Err(ConnectionsError::SelfLink(n)),
        Err(StoreError::Apply(ApplyError::DuplicateLink(a, b))) => Err(ConnectionsError::Duplicate(a, b)),
        Err(StoreError::Apply(ApplyError::Render(m))) => Err(ConnectionsError::Render(m)),
        Err(StoreError::Io { source, .. }) => Err(ConnectionsError::Io(source)),
        Err(other) => Err(ConnectionsError::Io(std::io::Error::other(other.to_string()))),
    }
}

/// Write `connections` to `root`, replacing whatever was there, creating
/// `mindmap/` if this is the first one.
///
/// Since 2026-12-15 through the one writer (#2095), as a rewrite based on
/// what the file holds now: "replacing whatever was there" is this
/// function's contract, so it checks nothing against an earlier read, but
/// it is journalled like every other write.
pub fn save(root: &KovanRoot, connections: &[Connection]) -> Result<(), ConnectionsError> {
    let new_text = match links::render(connections) {
        Ok(t) => t,
        Err(m) => return Err(ConnectionsError::Render(m)),
    };
    let path = root.mindmap_connections();
    if let Some(dir) = path.parent() {
        match std::fs::create_dir_all(dir) {
            Ok(()) => {}
            Err(e) => return Err(ConnectionsError::Io(e)),
        }
    }
    let base = match std::fs::read(&path) {
        Ok(bytes) => Some(Revision::of(&bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(ConnectionsError::Io(e)),
    };
    let set = ChangeSet { changes: vec![FileChange { key: DocKey::Connections, base, new_text }] };
    match run(root, ResearchCommand::Rewrite(set)) {
        Ok(_) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Create `mindmap/`, which the writer does not create, before a link
/// write.
fn ensure_dir(root: &KovanRoot) -> Result<(), ConnectionsError> {
    match root.mindmap_connections().parent() {
        Some(dir) => match std::fs::create_dir_all(dir) {
            Ok(()) => Ok(()),
            Err(e) => Err(ConnectionsError::Io(e)),
        },
        None => Ok(()),
    }
}

/// Record a link from `source` to `target`.
///
/// # Errors
///
/// [`ConnectionsError::SelfLink`] when the two are the same node, and
/// [`ConnectionsError::Duplicate`] when they are already linked **in either
/// direction** — the reverse is derived, so recording it again would only
/// draw the same link twice.
pub fn add(root: &KovanRoot, source: &NodeId, target: &NodeId) -> Result<(), ConnectionsError> {
    match ensure_dir(root) {
        Ok(()) => {}
        Err(e) => return Err(e),
    }
    let command = ResearchCommand::Link(LinkCommand::Add { source: source.clone(), target: target.clone() });
    match run(root, command) {
        Ok(_) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Remove the link between `a` and `b`, whichever direction it was made in.
/// `false` means there was none.
pub fn remove(root: &KovanRoot, a: &NodeId, b: &NodeId) -> Result<bool, ConnectionsError> {
    let command = ResearchCommand::Link(LinkCommand::Remove { a: a.clone(), b: b.clone() });
    match run(root, command) {
        Ok(Reply::Unlinked(removed)) => Ok(removed),
        Ok(other) => Err(ConnectionsError::Render(format!("unexpected reply {other:?}"))),
        Err(e) => Err(e),
    }
}

/// Every connection with `node` at either end, and the node at the *other*
/// end of each — which is what a star actually wants to draw.
///
/// The direction the link was made in is deliberately not reported: a
/// hyperlink between two concepts means the same thing from both sides, and
/// the mind map draws it on both.
pub fn for_node<'a>(connections: &'a [Connection], node: &NodeId) -> Vec<&'a NodeId> {
    connections
        .iter()
        .filter_map(|c| {
            if &c.source == node {
                Some(&c.target)
            } else if &c.target == node {
                Some(&c.source)
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node_id::Namespace;
    use crate::root::RootConfig;

    fn make_root() -> (tempfile::TempDir, KovanRoot) {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        (dir, root)
    }

    fn mine(path: &str) -> NodeId {
        NodeId::concept(Namespace::Library, path)
    }

    fn corpus(path: &str) -> NodeId {
        NodeId::concept(Namespace::Corpus, path)
    }

    /// A library with no connections file yet reads as "none", not as an
    /// error — the mind map asks on every frame.
    #[test]
    fn a_library_with_no_file_has_no_connections() {
        let (_dir, root) = make_root();
        assert!(!root.mindmap_connections().exists());
        assert!(load(&root).is_empty());
    }

    /// The maintainer's own example: a user topic `njoy` linked to the NJOY
    /// entry in the built-in corpus, surviving a round trip through the file.
    #[test]
    fn a_link_round_trips_and_is_visible_from_both_ends() {
        let (_dir, root) = make_root();
        let (from, to) = (mine("njoy"), corpus("nuclear-data/njoy"));
        add(&root, &from, &to).unwrap();

        let all = load(&root);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].source, from);
        assert_eq!(all[0].target, to);

        // Written once, seen from both ends.
        assert_eq!(for_node(&all, &from), vec![&to]);
        assert_eq!(for_node(&all, &to), vec![&from]);
        assert!(for_node(&all, &mine("somewhere-else")).is_empty());
    }

    /// The file is the tracked, readable TOML the decision asked for, not an
    /// opaque cache: check the shape a human would edit.
    #[test]
    fn the_file_is_readable_toml_with_one_entry_per_link() {
        let (_dir, root) = make_root();
        add(&root, &mine("njoy"), &corpus("nuclear-data/njoy")).unwrap();
        let text = std::fs::read_to_string(root.mindmap_connections()).unwrap();
        assert!(text.starts_with("# Kovan mind-map connections."), "{text}");
        assert!(text.contains("[[connection]]"), "{text}");
        assert!(text.contains("source = \"library:concept/njoy\""), "{text}");
        assert!(
            text.contains("target = \"corpus:concept/nuclear-data/njoy\""),
            "{text}"
        );
    }

    /// A link is recorded once. Asking for it again — in either direction —
    /// is refused rather than drawing the same line twice.
    #[test]
    fn a_link_is_never_recorded_twice_or_to_itself() {
        let (_dir, root) = make_root();
        let (a, b) = (mine("njoy"), corpus("nuclear-data/njoy"));
        add(&root, &a, &b).unwrap();

        assert!(matches!(
            add(&root, &a, &b),
            Err(ConnectionsError::Duplicate(..))
        ));
        assert!(
            matches!(add(&root, &b, &a), Err(ConnectionsError::Duplicate(..))),
            "the reverse is derived, so it is the same link"
        );
        assert!(matches!(
            add(&root, &a, &a),
            Err(ConnectionsError::SelfLink(_))
        ));
        assert_eq!(load(&root).len(), 1);
    }

    #[test]
    fn removing_a_link_works_from_either_direction_and_says_when_there_was_none() {
        let (_dir, root) = make_root();
        let (a, b) = (mine("njoy"), corpus("nuclear-data/njoy"));
        add(&root, &a, &b).unwrap();
        add(&root, &a, &mine("other")).unwrap();

        // Named backwards from how it was made, and still found.
        assert!(remove(&root, &b, &a).unwrap());
        assert_eq!(load(&root).len(), 1);
        assert!(!remove(&root, &b, &a).unwrap());
    }

    /// One unparseable row must not hide the rest — the same rule
    /// `index::rebuild` applies to a malformed entity.
    #[test]
    fn a_malformed_entry_is_skipped_and_the_rest_still_load() {
        let (_dir, root) = make_root();
        std::fs::create_dir_all(root.mindmap_dir()).unwrap();
        std::fs::write(
            root.mindmap_connections(),
            "[[connection]]\nsource = \"not a node id\"\ntarget = \"library:concept/njoy\"\n\n\
             [[connection]]\nsource = \"library:concept/njoy\"\ntarget = \"corpus:concept/nuclear-data/njoy\"\n",
        )
        .unwrap();
        let all = load(&root);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].source, mine("njoy"));
    }

    /// A file that is not TOML at all is "no connections", not a panic.
    #[test]
    fn an_unreadable_file_is_no_connections_rather_than_a_failure() {
        let (_dir, root) = make_root();
        std::fs::create_dir_all(root.mindmap_dir()).unwrap();
        std::fs::write(root.mindmap_connections(), "this is not toml {{{").unwrap();
        assert!(load(&root).is_empty());
    }

    /// #2095 gate, written before `add`/`remove`/`save` moved to the one
    /// writer: the file they write is byte-identical to what the pre-2095
    /// writer wrote (toml 0.8's `to_string_pretty` under the same header,
    /// kept here as the reference) for the same links, including none.
    #[test]
    fn connections_writes_are_byte_identical_to_the_pre_2095_writer() {
        fn reference(links: &[(String, String)]) -> String {
            #[derive(serde::Serialize)]
            struct File {
                #[serde(rename = "connection")]
                connections: Vec<E>,
            }
            #[derive(serde::Serialize)]
            struct E {
                source: String,
                target: String,
            }
            let body = toml::to_string_pretty(&File {
                connections: links.iter().map(|(s, t)| E { source: s.clone(), target: t.clone() }).collect(),
            })
            .unwrap();
            format!(
                "# Kovan mind-map connections.\n#\n# One entry per link the user made between two nodes, written in the\n\
                 # direction it was made. The reverse is derived when the map is drawn,\n# so a link is never recorded twice.\n\n{body}"
            )
        }
        let (_dir, root) = make_root();
        add(&root, &mine("njoy"), &corpus("nuclear-data/njoy")).unwrap();
        add(&root, &mine("a"), &mine("b/c")).unwrap();
        let two = std::fs::read_to_string(root.mindmap_connections()).unwrap();
        assert_eq!(
            two,
            reference(&[
                (mine("njoy").to_string(), corpus("nuclear-data/njoy").to_string()),
                (mine("a").to_string(), mine("b/c").to_string()),
            ])
        );
        assert!(remove(&root, &mine("b/c"), &mine("a")).unwrap());
        assert!(remove(&root, &mine("njoy"), &corpus("nuclear-data/njoy")).unwrap());
        let none = std::fs::read_to_string(root.mindmap_connections()).unwrap();
        assert_eq!(none, reference(&[]));
    }
}
