//! The desktop adapter for `kovan_core`'s [`ResearchCommand`]s (GitHub
//! #2119 PR 6, #2095): it loads the documents a command asks for from a
//! library on disk, and persists the [`ChangeSet`] `apply` returns.
//!
//! **One writer.** Every authored change that has moved to the core is
//! written here, and only here: [`persist`] checks that **every** file in
//! the set still holds the revision the command edited from before it
//! writes **any** (a multi-file generalisation of #777's
//! `ChangedOnDisk`), then writes them in the set's order.
//!
//! Today's writers that go through it: `crate::relation`'s add, edit,
//! delete and delete-incident. Others move one at a time (#2095).

use std::path::PathBuf;

use kovan_core::command::{apply, Applied, ApplyError, ResearchCommand};
use kovan_core::document::{Document, Revision, Stale};
use kovan_core::workspace::{ChangeSet, DocKey, ResearchWorkspace, Slot};

use crate::root::KovanRoot;

/// Why a command did not reach storage.
#[derive(Debug)]
pub enum StoreError {
    /// The core refused the command; nothing was written.
    Apply(ApplyError),
    /// A file changed on disk since it was read; nothing was written.
    Changed { path: PathBuf, stale: Option<Stale> },
    /// Reading or writing failed.
    Io {
        path: PathBuf,
        write: bool,
        source: std::io::Error,
    },
}

/// The file a document lives in.
pub fn path_of(root: &KovanRoot, key: &DocKey) -> PathBuf {
    match key {
        DocKey::Mindmap => root.mindmap_markdown(),
        DocKey::Paper(citekey) => root.paper_markdown(citekey),
    }
}

/// Load `key` into `ws` from disk.
///
/// A missing mindmap is [`Slot::Absent`]; a mindmap that cannot be read is
/// an error. A paper that is missing **or cannot be read** is `Absent`, as
/// `relation::link_back` treated it before (it skipped any paper
/// `PaperSession::open` refused).
pub fn load(root: &KovanRoot, ws: &mut ResearchWorkspace, key: DocKey) -> Result<(), StoreError> {
    let path = path_of(root, &key);
    let slot = match (&key, std::fs::read_to_string(&path)) {
        (_, Ok(text)) => Slot::Loaded(Document::loaded(text)),
        (DocKey::Mindmap, Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Slot::Absent,
        (DocKey::Mindmap, Err(source)) => {
            return Err(StoreError::Io { path, write: false, source });
        }
        (DocKey::Paper(_), Err(_)) => Slot::Absent,
    };
    ws.insert(key, slot);
    Ok(())
}

/// Apply `command` to `ws`, loading from `root` whatever it asks for.
/// Nothing is written.
pub fn apply_loading(
    root: &KovanRoot,
    ws: &mut ResearchWorkspace,
    command: &ResearchCommand,
) -> Result<Applied, StoreError> {
    loop {
        match apply(ws, command) {
            Ok(applied) => return Ok(applied),
            Err(ApplyError::Missing(key)) => match load(root, ws, key) {
                Ok(()) => {}
                Err(e) => return Err(e),
            },
            Err(e) => return Err(StoreError::Apply(e)),
        }
    }
}

/// Write `changes` to disk: first check every file, then write them all.
///
/// A file is stale when it exists but no longer holds `base`, or exists
/// although `base` says it did not. A file that has gone since it was read
/// is written afresh, as `PaperSession::save_document` does (#777). On
/// success `ws` records each document as saved.
pub fn persist(root: &KovanRoot, ws: &mut ResearchWorkspace, changes: &ChangeSet) -> Result<(), StoreError> {
    for change in &changes.changes {
        let path = path_of(root, &change.key);
        let current = match std::fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(source) => return Err(StoreError::Io { path, write: false, source }),
        };
        match (change.base, current) {
            (_, None) => {}
            (None, Some(_)) => return Err(StoreError::Changed { path, stale: None }),
            (Some(base), Some(bytes)) => {
                let now = Revision::of(&bytes);
                if now != base {
                    return Err(StoreError::Changed {
                        path,
                        stale: Some(Stale { base, current: now }),
                    });
                }
            }
        }
    }
    for change in &changes.changes {
        let path = path_of(root, &change.key);
        match std::fs::write(&path, &change.new_text) {
            Ok(()) => {}
            Err(source) => return Err(StoreError::Io { path, write: true, source }),
        }
    }
    ws.record_persisted(changes);
    Ok(())
}

/// Apply `command` to a fresh workspace read from `root` and persist it:
/// what each `crate::relation` writer does.
pub fn run(root: &KovanRoot, command: &ResearchCommand) -> Result<Applied, StoreError> {
    let mut ws = ResearchWorkspace::new();
    let applied = match apply_loading(root, &mut ws, command) {
        Ok(a) => a,
        Err(e) => return Err(e),
    };
    match persist(root, &mut ws, &applied.changes) {
        Ok(()) => Ok(applied),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root::RootConfig;
    use kovan_core::workspace::FileChange;

    fn library() -> (tempfile::TempDir, KovanRoot) {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        std::fs::create_dir_all(root.paper_dir("p")).unwrap();
        (dir, root)
    }

    fn change(key: DocKey, base: Option<&str>, text: &str) -> FileChange {
        FileChange {
            key,
            base: base.map(|b| Revision::of(b.as_bytes())),
            new_text: text.to_string(),
        }
    }

    /// The one-writer guarantee (#2095): a stale file **anywhere** in the
    /// set means **no** file is written, including those listed before it.
    #[test]
    fn a_stale_file_late_in_the_set_stops_every_write() {
        let (_d, root) = library();
        std::fs::write(root.mindmap_markdown(), "edited elsewhere").unwrap();
        let set = ChangeSet {
            changes: vec![
                change(DocKey::Paper("p".into()), None, "paper text"),
                change(DocKey::Mindmap, Some("what we read"), "mindmap text"),
            ],
        };
        let mut ws = ResearchWorkspace::new();
        match persist(&root, &mut ws, &set) {
            Err(StoreError::Changed { path, stale: Some(_) }) => {
                assert_eq!(path, root.mindmap_markdown())
            }
            other => panic!("expected Changed, got {other:?}"),
        }
        assert!(!root.paper_markdown("p").exists(), "the paper was written");
        assert_eq!(std::fs::read_to_string(root.mindmap_markdown()).unwrap(), "edited elsewhere");
    }

    /// A file the command thought absent, but which now exists, is a
    /// conflict too: someone else created it.
    #[test]
    fn a_file_created_since_reading_is_a_conflict() {
        let (_d, root) = library();
        std::fs::write(root.mindmap_markdown(), "new").unwrap();
        let set = ChangeSet { changes: vec![change(DocKey::Mindmap, None, "mine")] };
        match persist(&root, &mut ResearchWorkspace::new(), &set) {
            Err(StoreError::Changed { stale: None, .. }) => {}
            other => panic!("expected Changed, got {other:?}"),
        }
    }

    /// Unchanged bases write every file, in order; a file deleted since it
    /// was read is written afresh, as `PaperSession::save_document` does.
    #[test]
    fn matching_bases_write_every_file() {
        let (_d, root) = library();
        std::fs::write(root.paper_markdown("p"), "old").unwrap();
        let set = ChangeSet {
            changes: vec![
                change(DocKey::Paper("p".into()), Some("old"), "paper text"),
                change(DocKey::Mindmap, Some("gone"), "mindmap text"),
            ],
        };
        let mut ws = ResearchWorkspace::new();
        persist(&root, &mut ws, &set).unwrap();
        assert_eq!(std::fs::read_to_string(root.paper_markdown("p")).unwrap(), "paper text");
        assert_eq!(std::fs::read_to_string(root.mindmap_markdown()).unwrap(), "mindmap text");
    }

    /// `load` reads a missing mindmap or paper as absent.
    #[test]
    fn missing_documents_load_as_absent() {
        let (_d, root) = library();
        let mut ws = ResearchWorkspace::new();
        load(&root, &mut ws, DocKey::Mindmap).unwrap();
        load(&root, &mut ws, DocKey::Paper("nobody".into())).unwrap();
        assert!(matches!(ws.slot(&DocKey::Mindmap), Some(Slot::Absent)));
        assert!(matches!(ws.slot(&DocKey::Paper("nobody".into())), Some(Slot::Absent)));
    }
}
