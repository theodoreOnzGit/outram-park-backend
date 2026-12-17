//! `PaperSession` — the object that owns one open paper (§31, §43,
//! `op-9vo6.10`).
//!
//! Replaces the current ad-hoc per-panel state on `DigitiseApp`: today
//! `pdf_reader`, `markdown_editor`, `bibliography` and `table_digitiser`
//! are four independent sibling fields with no shared notion of "the paper
//! currently open" — each can point at a different file with nothing
//! keeping them in sync. `PaperSession` is the one thing a paper-centric
//! Research workspace (§25) opens: it owns the paper's identity and its
//! canonical Markdown buffer — the single authoritative in-memory copy
//! §32 requires.
//!
//! # Staged rollout — read before extending this struct
//!
//! Two things the Research workspace will eventually route through this
//! struct are deliberately absent rather than stubbed:
//!
//! - **A `kopitiam-pdf` reader instance** (§24, `op-9vo6.11`) — blocked on
//!   a `kopitiam-pdf` 0.3.2+ publish (kopitiam#96). Until then, opening a
//!   paper's PDF still goes through the existing
//!   `app::pdf_reader::PdfReaderState`.
//! - **A `kopitiam-neovim` buffer** (§26, `op-9vo6.17`) — `markdown` here
//!   is a plain `String` for now. §32's "the buffer is authoritative" rule
//!   already holds for that form; a later step may change the storage
//!   type without changing the rule.
//!
//! Wiring those two together live is `op-9vo6.18`'s job (`SyncController`),
//! not this one's.

use std::path::{Path, PathBuf};

use crate::root::KovanRoot;
use kovan_core::document::Document;

/// Errors opening or saving a paper session.
#[derive(Debug)]
pub enum SessionError {
    /// No paper with this citekey exists in the library.
    NotFound { citekey: String },
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The paper's Markdown changed on disk since this session read or last
    /// wrote it, so writing the buffer would overwrite what changed there
    /// (GitHub #777: a git reset, a pull, or another writer). Nothing was
    /// written.
    ChangedOnDisk { path: PathBuf },
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound { citekey } => {
                write!(f, "no paper with citekey {citekey:?} in this library")
            }
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::ChangedOnDisk { path } => write!(
                f,
                "{} changed on disk since it was opened; not saved, so nothing there is \
                 overwritten. Copy any unsaved edits, then reopen the paper",
                path.display()
            ),
        }
    }
}

impl std::error::Error for SessionError {}

/// One open paper: its identity and its canonical research Markdown (§12),
/// held in memory as the single authoritative copy while it's open.
///
/// Since 2026-12-15 the buffer, the dirty flag and the #777 stale check
/// live in [`kovan_core::document::Document`] (GitHub #2119, PR 5); this
/// type adds the paper's identity and the file I/O around it. The stale
/// check compares SHA-256 revisions where it used to keep a second full
/// copy of the file's text.
#[derive(Debug)]
pub struct PaperSession {
    citekey: String,
    markdown_path: PathBuf,
    /// The library root, where [`Self::save_document`]'s write is journalled
    /// by the one writer (#2095).
    root_dir: PathBuf,
    /// §32: while a paper is open, this buffer is authoritative. Artifact
    /// insertions (`op-9vo6.14`) go through [`Self::append_block`], never
    /// straight to disk behind it. Its base revision is the file as this
    /// session last read or wrote it: a save whose file no longer holds it
    /// refuses ([`SessionError::ChangedOnDisk`]) rather than overwrite a
    /// change it never saw (GitHub #777).
    document: Document,
}

impl PaperSession {
    /// Open the paper `citekey` from `root`, reading its canonical
    /// Markdown once into memory. Nothing else touches disk again until
    /// [`Self::save_document`].
    pub fn open(root: &KovanRoot, citekey: &str) -> Result<Self, SessionError> {
        let markdown_path = root.paper_markdown(citekey);
        if !markdown_path.is_file() {
            return Err(SessionError::NotFound {
                citekey: citekey.to_string(),
            });
        }
        match std::fs::read_to_string(&markdown_path) {
            Ok(markdown) => Ok(Self {
                citekey: citekey.to_string(),
                markdown_path,
                root_dir: root.path().to_path_buf(),
                document: Document::loaded(markdown),
            }),
            Err(source) => Err(SessionError::Io {
                path: markdown_path,
                source,
            }),
        }
    }

    pub fn citekey(&self) -> &str {
        &self.citekey
    }

    pub fn markdown_path(&self) -> &Path {
        &self.markdown_path
    }

    /// The current buffer text — the authoritative copy per §32.
    pub fn markdown(&self) -> &str {
        self.document.text()
    }

    /// Whether the buffer has unsaved changes.
    pub fn is_dirty(&self) -> bool {
        self.document.is_dirty()
    }

    /// Replace the buffer text (what an editor calls on every edit, once
    /// `op-9vo6.17`'s adapter exists). Marks dirty only on an actual change.
    pub fn set_markdown(&mut self, text: impl Into<String>) {
        self.document.set_text(text.into());
    }

    /// Append a fenced-TOML artifact block (a rendered `Artifact` — see
    /// `crate::artifact::render_artifact_block`) to the end of the buffer.
    /// §32's "insertions go through the buffer" guard: this is the one
    /// path `op-9vo6.14`'s classification flow writes through.
    pub fn append_block(&mut self, heading_and_block: &str) {
        self.document.append_block(heading_and_block);
    }

    /// Re-read the paper's Markdown from disk, replacing the buffer and
    /// clearing the dirty flag.
    ///
    /// Needed because a few operations deliberately work on their own
    /// short-lived sessions rather than this one —
    /// [`crate::classify::delete_artifact_cascade`] must edit *several*
    /// papers' files (an incoming relation lives in the other paper's
    /// Markdown), so it opens each from disk and saves it. Without this, a
    /// GUI holding an open session would keep showing the deleted artifact
    /// and would write its stale buffer back over the deletion on the next
    /// save. Call it after any such out-of-band write.
    ///
    /// Discards unsaved edits: save first if the buffer matters.
    pub fn reload(&mut self) -> Result<(), SessionError> {
        match std::fs::read_to_string(&self.markdown_path) {
            Ok(markdown) => {
                self.document.reload(markdown);
                Ok(())
            }
            Err(source) => Err(SessionError::Io {
                path: self.markdown_path.clone(),
                source,
            }),
        }
    }

    /// The buffer and the revision it is based on, for
    /// [`crate::research_store::run_with_session`], which puts it in a
    /// `ResearchWorkspace` so a command edits the open buffer rather than
    /// the file underneath it (#2095).
    pub fn document(&self) -> &Document {
        &self.document
    }

    /// Take `document` as this session's buffer once the one writer
    /// ([`crate::research_store`]) has saved it: what was on disk is now
    /// this text, so the session is clean and its base is current.
    pub(crate) fn adopt_saved(&mut self, document: Document) {
        self.document = document;
    }

    /// §37's "Save Document": write the buffer to disk. Does not stage or
    /// commit anything — that is `op-9vo6.19`'s separate "Save Repository".
    ///
    /// **Never overwrites a change it did not see** (GitHub #777; since
    /// 2026-12-15): if the file no longer holds what this session last read
    /// or wrote, nothing is written and [`SessionError::ChangedOnDisk`] is
    /// returned. On 2026-10-02 a save wrote a paper's notes without the
    /// annotation the file held, and it was recovered by hand from git. A
    /// file that is gone is written afresh: there is nothing left to lose.
    pub fn save_document(&mut self) -> Result<(), SessionError> {
        // Since 2026-12-15 through the one writer (#2095): the same base
        // check, now journalled like every other write to a notes file. A
        // file that no longer decodes as UTF-8 has a different revision,
        // so it refuses as changed too.
        use crate::research_store::{run_resolved, StoreError};
        use kovan_core::command::ResearchCommand;
        use kovan_core::workspace::{ChangeSet, DocKey, FileChange};
        let key = DocKey::Paper(self.citekey.clone());
        let set = ChangeSet::of(vec![FileChange {
                key: key.clone(),
                base: Some(self.document.base()),
                new_text: self.document.text().to_string(),
            }]);
        let path = self.markdown_path.clone();
        let resolve = |k: &DocKey| if *k == key { Some(path.clone()) } else { None };
        match run_resolved(&self.root_dir, &resolve, None, &ResearchCommand::Rewrite(set)) {
            Ok(_) => {
                self.document.mark_saved();
                Ok(())
            }
            Err(StoreError::Conflict(_)) => Err(SessionError::ChangedOnDisk {
                path: self.markdown_path.clone(),
            }),
            Err(StoreError::Io { source, .. }) => Err(SessionError::Io {
                path: self.markdown_path.clone(),
                source,
            }),
            Err(other) => Err(SessionError::Io {
                path: self.markdown_path.clone(),
                source: std::io::Error::other(other.to_string()),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::entity::EntityFiles as _;
    use super::*;
    use crate::entity::{Access, CiteKey, EntityConfig};
    use crate::root::RootConfig;

    fn make_paper() -> (tempfile::TempDir, KovanRoot, String) {
        let dir = tempfile::tempdir().unwrap();
        let root = KovanRoot::create(dir.path(), RootConfig::new("lib", "Lib"), false).unwrap();
        let citekey = "wang2018multiphysics";
        EntityConfig::paper(CiteKey::parse(citekey).unwrap(), Access::Restricted)
            .with_topics(["htgrs"])
            .save_paper(&root.paper_dir(citekey))
            .unwrap();
        (dir, root, citekey.to_string())
    }

    /// GitHub #777 (2026-10-02, recovered by hand from git): a save wrote a
    /// paper's notes without the annotation the file held. A session whose
    /// file changed on disk since it read it must refuse to write, leave the
    /// change there, and save again once reloaded. Kovan `AGENTS.md` lists
    /// this test as behaviour that must not regress.
    #[test]
    fn a_save_never_overwrites_a_change_made_on_disk() {
        let (_dir, root, citekey) = make_paper();
        let path = root.paper_markdown(&citekey);
        let mut session = match PaperSession::open(&root, &citekey) {
            Ok(session) => session,
            Err(e) => panic!("open: {e}"),
        };
        // Another writer adds an annotation behind the open session.
        let annotated = format!(
            "{}\n## Annotation (p3) — kept\n\nwritten elsewhere\n",
            session.markdown()
        );
        match std::fs::write(&path, &annotated) {
            Ok(()) => {}
            Err(e) => panic!("write: {e}"),
        }
        session.set_markdown(format!("{}\nan edit\n", session.markdown()));
        match session.save_document() {
            Err(SessionError::ChangedOnDisk { .. }) => {}
            other => panic!("a stale buffer must not be written: {other:?}"),
        }
        let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(on_disk, annotated, "the annotation on disk is untouched");

        // Reloaded, the session sees the annotation and saves normally.
        match session.reload() {
            Ok(()) => {}
            Err(e) => panic!("reload: {e}"),
        }
        session.set_markdown(format!("{}\nan edit\n", session.markdown()));
        match session.save_document() {
            Ok(()) => {}
            Err(e) => panic!("save after reload: {e}"),
        }
        let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(on_disk.contains("written elsewhere") && on_disk.contains("an edit"));
    }

    /// Methodology: a file overwritten behind the session with bytes that
    /// are not UTF-8 is a change on disk too (since 2026-12-15, PR 5 of
    /// #2119: the check compares revisions of bytes). It must refuse as
    /// `ChangedOnDisk`, not fail as an I/O error, and leave the bytes.
    ///
    /// Result (2026-12-15): passes. Before PR 5 this was `Io` (the old
    /// check read the file as text).
    #[test]
    fn a_save_refuses_when_the_file_became_non_utf8() {
        let (_dir, root, citekey) = make_paper();
        let path = root.paper_markdown(&citekey);
        let mut session = match PaperSession::open(&root, &citekey) {
            Ok(session) => session,
            Err(e) => panic!("open: {e}"),
        };
        let binary = [0xffu8, 0xfe, 0x00, 0x23];
        match std::fs::write(&path, binary) {
            Ok(()) => {}
            Err(e) => panic!("write: {e}"),
        }
        session.set_markdown("an edit\n");
        match session.save_document() {
            Err(SessionError::ChangedOnDisk { .. }) => {}
            other => panic!("expected ChangedOnDisk, got {other:?}"),
        }
        assert_eq!(std::fs::read(&path).unwrap_or_default(), binary);
    }

    #[test]
    fn open_reads_the_existing_markdown_stub() {
        let (_dir, root, citekey) = make_paper();
        let session = PaperSession::open(&root, &citekey).unwrap();
        assert!(session.markdown().contains("## Summary"));
        assert!(!session.is_dirty());
    }

    #[test]
    fn open_on_an_unknown_citekey_is_not_found() {
        let (_dir, root, _) = make_paper();
        let err = PaperSession::open(&root, "nonexistent2020nobody").unwrap_err();
        assert!(matches!(err, SessionError::NotFound { .. }));
    }

    #[test]
    fn set_markdown_marks_dirty_only_on_an_actual_change() {
        let (_dir, root, citekey) = make_paper();
        let mut session = PaperSession::open(&root, &citekey).unwrap();
        let original = session.markdown().to_string();

        session.set_markdown(original.clone());
        assert!(!session.is_dirty(), "identical text must not mark dirty");

        session.set_markdown(format!("{original}\nA new line."));
        assert!(session.is_dirty());
    }

    #[test]
    fn save_document_persists_and_clears_dirty() {
        let (_dir, root, citekey) = make_paper();
        let mut session = PaperSession::open(&root, &citekey).unwrap();
        session.set_markdown("# Rewritten\n\n## Summary\n\nNew content.\n");
        session.save_document().unwrap();
        assert!(!session.is_dirty());

        let on_disk = std::fs::read_to_string(root.paper_markdown(&citekey)).unwrap();
        assert_eq!(on_disk, session.markdown());
    }

    #[test]
    fn append_block_adds_a_blank_line_separator() {
        let (_dir, root, citekey) = make_paper();
        let mut session = PaperSession::open(&root, &citekey).unwrap();
        session.append_block("# A note\n\n```toml\n[kovan]\nid = \"a-note\"\n```\n");
        assert!(session.markdown().contains("## Summary\n\n# A note"));
        assert!(session.is_dirty());
    }
}
