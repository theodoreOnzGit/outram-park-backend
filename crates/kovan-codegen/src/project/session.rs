//! One editing session shared by Kvim and graphical Codegen (gh:#2184, ADR 04).
//!
//! Both editors write through this: a Kvim text change is recorded with
//! [`CodegenSession::edit_text`], a graphical change with
//! [`CodegenSession::apply`]. They land in one
//! [`kovan_core::source_transaction::History`], so either can be undone from
//! either editor. Save writes source and makes no git commit; the history
//! survives Save and is dropped by [`CodegenSession::close`]. A tab switch is
//! refused while there are unsaved changes. Text that does not parse is
//! still recorded and saved: analysis never blocks editing.
//!
//! Pure except [`CodegenSession::save`], which persists through
//! [`super::adapter::persist`] (checked against disk, rolled back on failure).

use std::path::Path;

use kovan_core::source_transaction::{FileEdit, History, SourceSet, Transaction, TxError};

use super::adapter::{persist, PersistError};

/// Why a tab switch was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchRefused {
    /// These files differ from disk; Save or Discard first.
    Unsaved { paths: Vec<String> },
}

/// The shared buffer, its saved state and one undo history.
#[derive(Debug, Clone, Default)]
pub struct CodegenSession {
    current: SourceSet,
    saved: SourceSet,
    history: History,
    /// Every path the session has seen, in first-seen order.
    paths: Vec<String>,
}

impl CodegenSession {
    /// Open a project from the files as they are on disk.
    pub fn open(files: &[(String, String)]) -> Self {
        let mut set = SourceSet::new();
        let mut paths = Vec::new();
        for (path, text) in files {
            set.insert(path, text);
            paths.push(path.clone());
        }
        Self { current: set.clone(), saved: set, history: History::new(), paths }
    }

    fn note_paths(&mut self, tx: &Transaction) {
        for edit in &tx.edits {
            if !self.paths.contains(&edit.path) {
                self.paths.push(edit.path.clone());
            }
        }
    }

    /// The current text of `path`.
    pub fn text(&self, path: &str) -> Option<&str> {
        self.current.read(path)
    }

    /// Every file the session holds now, in first-seen order.
    pub fn files(&self) -> Vec<(String, String)> {
        self.paths.iter().filter_map(|p| self.current.read(p).map(|t| (p.clone(), t.to_string()))).collect()
    }

    /// Record a Kvim edit: the whole new text of one file. No-op when the
    /// text is unchanged.
    pub fn edit_text(&mut self, path: &str, new_text: &str) -> Result<(), TxError> {
        let before = self.current.read(path).map(str::to_string);
        if before.as_deref() == Some(new_text) {
            return Ok(());
        }
        let tx = Transaction::new("Text edit", vec![FileEdit::new(path, before.as_deref(), Some(new_text))]);
        self.apply(&tx)
    }

    /// Apply a graphical (or any multi-file) transaction atomically.
    pub fn apply(&mut self, tx: &Transaction) -> Result<(), TxError> {
        match self.history.apply(&mut self.current, tx) {
            Ok(()) => {
                self.note_paths(tx);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// Undo the latest change, from whichever editor made it.
    pub fn undo(&mut self) -> Result<bool, TxError> {
        match self.history.undo(&mut self.current) {
            Ok(done) => Ok(done.is_some()),
            Err(e) => Err(e),
        }
    }

    /// Redo the latest undone change.
    pub fn redo(&mut self) -> Result<bool, TxError> {
        match self.history.redo(&mut self.current) {
            Ok(done) => Ok(done.is_some()),
            Err(e) => Err(e),
        }
    }

    /// Paths whose text differs from what was last saved.
    pub fn unsaved(&self) -> Vec<String> {
        self.paths.iter().filter(|p| self.current.read(p) != self.saved.read(p)).cloned().collect()
    }

    /// Whether the editor may switch tabs now.
    pub fn may_switch_tab(&self) -> Result<(), SwitchRefused> {
        let paths = self.unsaved();
        if paths.is_empty() {
            Ok(())
        } else {
            Err(SwitchRefused::Unsaved { paths })
        }
    }

    /// Write every unsaved file under `root`, as one persisted transaction.
    /// No git commit. The undo history is kept.
    pub fn save(&mut self, root: &Path) -> Result<usize, PersistError> {
        let edits: Vec<FileEdit> = self
            .unsaved()
            .iter()
            .map(|p| FileEdit::new(p, self.saved.read(p), self.current.read(p)))
            .collect();
        let n = edits.len();
        match persist(root, &Transaction::new("Save", edits)) {
            Ok(()) => {
                self.saved = self.current.clone();
                Ok(n)
            }
            Err(e) => Err(e),
        }
    }

    /// Throw away unsaved changes, back to the saved text. Recorded as one
    /// undoable change, so a discard can itself be undone before closing.
    pub fn discard(&mut self) -> Result<(), TxError> {
        let edits: Vec<FileEdit> = self
            .unsaved()
            .iter()
            .map(|p| FileEdit::new(p, self.current.read(p), self.saved.read(p)))
            .collect();
        if edits.is_empty() {
            return Ok(());
        }
        self.apply(&Transaction::new("Discard", edits))
    }

    /// Close the project: the history is dropped (not persisted).
    pub fn close(&mut self) {
        self.history.reset();
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn session() -> CodegenSession {
        CodegenSession::open(&[("src/a.rs".to_string(), "fn a() {}\n".to_string()), ("src/b.rs".to_string(), "fn b() {}\n".to_string())])
    }

    fn ok<T, E: std::fmt::Debug>(r: Result<T, E>) -> T {
        match r {
            Ok(v) => v,
            Err(e) => panic!("unexpected error: {e:?}"),
        }
    }

    fn graphical(s: &CodegenSession) -> Transaction {
        let b = s.text("src/b.rs").map(str::to_string);
        Transaction::new("Wire", vec![FileEdit::new("src/b.rs", b.as_deref(), Some("fn b() { a() }\n")), FileEdit::new("src/c.rs", None, Some("fn c() {}\n"))])
    }

    #[test]
    fn a_text_edit_and_a_graphical_edit_share_one_history() {
        let mut s = session();
        ok(s.edit_text("src/a.rs", "fn a() { 1 }\n"));
        let tx = graphical(&s);
        ok(s.apply(&tx));
        assert!(ok(s.undo()));
        assert_eq!(s.text("src/b.rs"), Some("fn b() {}\n"), "graphical undone first");
        assert_eq!(s.text("src/c.rs"), None);
        assert_eq!(s.text("src/a.rs"), Some("fn a() { 1 }\n"));
        assert!(ok(s.undo()));
        assert_eq!(s.text("src/a.rs"), Some("fn a() {}\n"), "then the text edit");
        assert!(!ok(s.undo()));
        assert!(ok(s.redo()));
        assert!(ok(s.redo()));
        assert_eq!(s.text("src/a.rs"), Some("fn a() { 1 }\n"));
        assert_eq!(s.text("src/c.rs"), Some("fn c() {}\n"));
    }

    #[test]
    fn a_new_edit_after_undo_drops_redo() {
        let mut s = session();
        ok(s.edit_text("src/a.rs", "x"));
        ok(s.undo());
        ok(s.edit_text("src/a.rs", "y"));
        assert!(!s.can_redo());
    }

    #[test]
    fn switching_tabs_is_refused_while_unsaved() {
        let mut s = session();
        assert_eq!(s.may_switch_tab(), Ok(()));
        ok(s.edit_text("src/a.rs", "x"));
        assert_eq!(s.may_switch_tab(), Err(SwitchRefused::Unsaved { paths: vec!["src/a.rs".to_string()] }));
        ok(s.discard());
        assert_eq!(s.may_switch_tab(), Ok(()));
    }

    fn root(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kovan-codegen-session-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        ok(fs::create_dir_all(dir.join("src")));
        ok(fs::write(dir.join("src/a.rs"), "fn a() {}\n"));
        ok(fs::write(dir.join("src/b.rs"), "fn b() {}\n"));
        dir
    }

    #[test]
    fn save_writes_every_changed_file_and_leaves_the_history() {
        let dir = root("save");
        let mut s = session();
        ok(s.edit_text("src/a.rs", "fn a() { 1 }\n"));
        let tx = graphical(&s);
        ok(s.apply(&tx));
        assert_eq!(ok(s.save(&dir)), 3);
        assert_eq!(ok(fs::read_to_string(dir.join("src/a.rs"))), "fn a() { 1 }\n");
        assert_eq!(ok(fs::read_to_string(dir.join("src/c.rs"))), "fn c() {}\n");
        assert!(!dir.join(".git").exists(), "no commit");
        assert_eq!(s.may_switch_tab(), Ok(()));
        assert!(ok(s.undo()), "history survives Save");
        assert_eq!(s.unsaved(), vec!["src/b.rs".to_string(), "src/c.rs".to_string()]);
    }

    #[test]
    fn discard_restores_the_saved_text() {
        let mut s = session();
        ok(s.edit_text("src/a.rs", "x"));
        let tx = graphical(&s);
        ok(s.apply(&tx));
        ok(s.discard());
        assert_eq!(s.text("src/a.rs"), Some("fn a() {}\n"));
        assert_eq!(s.text("src/c.rs"), None);
        assert!(s.unsaved().is_empty());
    }

    #[test]
    fn close_resets_the_history() {
        let mut s = session();
        ok(s.edit_text("src/a.rs", "x"));
        s.close();
        assert!(!s.can_undo() && !s.can_redo());
    }

    #[test]
    fn a_failed_multi_file_transaction_changes_nothing() {
        let mut s = session();
        let bad = Transaction::new("Bad", vec![FileEdit::new("src/a.rs", Some("fn a() {}\n"), Some("changed")), FileEdit::new("src/b.rs", Some("stale"), Some("changed"))]);
        assert!(s.apply(&bad).is_err());
        assert_eq!(s.text("src/a.rs"), Some("fn a() {}\n"));
        assert!(!s.can_undo());
        assert!(s.unsaved().is_empty());
    }

    #[test]
    fn stale_analysis_never_blocks_a_text_edit() {
        let dir = root("broken");
        let mut s = session();
        ok(s.edit_text("src/a.rs", "fn a( {\n"));
        assert_eq!(ok(s.save(&dir)), 1);
        assert_eq!(ok(fs::read_to_string(dir.join("src/a.rs"))), "fn a( {\n");
    }
}
