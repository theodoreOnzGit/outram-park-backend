//! The in-memory research workspace the core edits, and the change sets
//! `apply` hands back to an adapter (GitHub #2119, PR 6; design doc §2,
//! §4.1).
//!
//! The core never touches storage. An adapter loads the documents a
//! command needs into a [`ResearchWorkspace`] (on request: [`crate::command::apply`]
//! answers [`crate::command::ApplyError::Missing`] for a document it has not
//! been given), and persists the [`ChangeSet`] it returns. A document is
//! named by a logical [`DocKey`], not a path: a paper's path depends on its
//! `kovan.toml` year, which only the adapter reads.

use alloc::string::String;
use alloc::vec::Vec;

use crate::document::{Document, Revision};

/// Which authored document, by its role in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocKey {
    /// The library's `mindmap.md`, which holds the relation artifacts.
    Mindmap,
    /// A paper's research Markdown, by citekey.
    Paper(String),
    /// The library's unowned mind-map links, `mindmap/connections.toml`
    /// (`kovan::connections`, #285).
    Connections,
    /// Any other authored file, by its path relative to the place the
    /// adapter persists into (a library root or a project folder),
    /// `/`-separated: a `kovan.toml` a concept operation rewrites, or a
    /// project folder's `markdown/<key>.md`.
    File(String),
}

/// What the adapter found for a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot {
    /// Read from storage.
    Loaded(Document),
    /// Not in storage (or not readable as a document: the adapter decides).
    Absent,
}

/// The documents an adapter has loaded, in load order.
///
/// A `Vec` of pairs, not a map: a command touches a handful of documents,
/// and load order keeps every walk over it deterministic.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResearchWorkspace {
    slots: Vec<(DocKey, Slot)>,
}

impl ResearchWorkspace {
    /// An empty workspace.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record what storage holds for `key`, replacing any earlier slot.
    pub fn insert(&mut self, key: DocKey, slot: Slot) {
        match self.slots.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = slot,
            None => self.slots.push((key, slot)),
        }
    }

    /// What was recorded for `key`, or `None` if it was never loaded.
    pub fn slot(&self, key: &DocKey) -> Option<&Slot> {
        self.slots.iter().find(|(k, _)| k == key).map(|(_, s)| s)
    }

    /// The loaded document for `key`, if any.
    pub fn document(&self, key: &DocKey) -> Option<&Document> {
        match self.slot(key) {
            Some(Slot::Loaded(d)) => Some(d),
            _ => None,
        }
    }

    /// The documents' keys, in load order.
    pub fn keys(&self) -> impl Iterator<Item = &DocKey> {
        self.slots.iter().map(|(k, _)| k)
    }

    /// Put each change's text into its document as an unsaved edit
    /// (what `apply` does on success). A document that was absent stays
    /// absent until it is persisted ([`Self::record_persisted`]).
    pub fn stage(&mut self, changes: &ChangeSet) {
        for change in &changes.changes {
            if let Some((_, Slot::Loaded(doc))) =
                self.slots.iter_mut().find(|(k, _)| *k == change.key)
            {
                doc.set_text(change.new_text.clone());
            }
        }
    }

    /// Record that every change in `changes` is now in storage: each
    /// document becomes clean and based on its new text.
    pub fn record_persisted(&mut self, changes: &ChangeSet) {
        for change in &changes.changes {
            self.insert(
                change.key.clone(),
                Slot::Loaded(Document::loaded(change.new_text.clone())),
            );
        }
    }
}

/// One document's new text, and the revision it was edited from (`None`
/// when the document did not exist).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub key: DocKey,
    pub base: Option<Revision>,
    pub new_text: String,
}

/// A file written as bytes in a change set (#2123, maintainer decision
/// 2026-12-16: binary files are journalled **by hash**): a PDF or dataset a
/// ZIP re-import takes or adds. It is not a research document, so it never
/// enters a [`ResearchWorkspace`]; the adapter's writer checks, journals,
/// stages and renames it with the set's text files, all or nothing. The
/// journal already records every file by its SHA-256 (`before`, `new`), so
/// it records a binary file exactly as a text file and its format does not
/// change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryChange {
    /// The file, relative to the place written into, `/`-separated; a name
    /// [`crate::interop::safe_entry_name`] accepts unchanged, or the
    /// adapter refuses the set.
    pub path: String,
    /// What the file held when it was read; `None` when it did not exist.
    pub base: Option<Revision>,
    /// The new bytes.
    pub bytes: Vec<u8>,
}

/// A file deleted in a change set (#2124, maintainer decision 2026-12-16):
/// a file a ZIP re-import was told to delete, after the user confirmed it.
/// The adapter's writer deletes it only while it still holds `base`, with
/// the set's other files, all or nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteChange {
    /// The file, relative to the place written into, `/`-separated; a name
    /// [`crate::interop::safe_entry_name`] accepts unchanged, or the
    /// adapter refuses the set.
    pub path: String,
    /// What the file held when it was read. A file that holds anything
    /// else when the set is written is a conflict; one already gone is
    /// left gone.
    pub base: Revision,
}

/// Everything one command changed, one entry per document, in the order
/// the command first changed them, any binary files written with it
/// (#2123) and any files it deletes (#2124); both additive, and empty in
/// every change set but a ZIP re-import's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeSet {
    pub changes: Vec<FileChange>,
    pub binaries: Vec<BinaryChange>,
    pub deletions: Vec<DeleteChange>,
}

impl ChangeSet {
    /// A change set of text changes only, as every command but a ZIP
    /// re-import makes.
    pub fn of(changes: Vec<FileChange>) -> Self {
        Self { changes, binaries: Vec::new(), deletions: Vec::new() }
    }

    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.binaries.is_empty() && self.deletions.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use alloc::vec;

    /// Methodology: insert replaces in place and keeps load order; stage
    /// edits a loaded document and leaves an absent one absent; recording
    /// a persist makes both clean documents at their new text.
    ///
    /// Result (2026-12-15): passes.
    #[test]
    fn a_workspace_stages_and_records_changes() {
        let mut ws = ResearchWorkspace::new();
        ws.insert(DocKey::Mindmap, Slot::Absent);
        ws.insert(DocKey::Paper("a".to_string()), Slot::Loaded(Document::loaded("x\n".to_string())));
        ws.insert(DocKey::Mindmap, Slot::Absent);
        assert_eq!(ws.keys().count(), 2);
        let changes = ChangeSet::of(vec![
                FileChange { key: DocKey::Mindmap, base: None, new_text: "m\n".to_string() },
                FileChange {
                    key: DocKey::Paper("a".to_string()),
                    base: Some(Revision::of(b"x\n")),
                    new_text: "y\n".to_string(),
                },
            ]);
        ws.stage(&changes);
        assert_eq!(ws.slot(&DocKey::Mindmap), Some(&Slot::Absent));
        let a = ws.document(&DocKey::Paper("a".to_string())).map(|d| (d.text().to_string(), d.is_dirty()));
        assert_eq!(a, Some(("y\n".to_string(), true)));
        ws.record_persisted(&changes);
        assert_eq!(ws.document(&DocKey::Mindmap).map(|d| d.is_dirty()), Some(false));
        assert_eq!(ws.document(&DocKey::Paper("a".to_string())).map(|d| d.base()), Some(Revision::of(b"y\n")));
        assert!(!changes.is_empty() && ChangeSet::default().is_empty());
    }
}
