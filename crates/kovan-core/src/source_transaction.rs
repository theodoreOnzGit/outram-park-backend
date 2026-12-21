//! Atomic, undoable edits to Rust source files (KOVAN codegen, gh:#2169).
//!
//! Kvim and the graphical codegen editor share one history. Every change is
//! a [`Transaction`]: a list of per-file edits that either all land or none
//! do. Each edit records the text it expects to replace (`before`) and the
//! text it writes (`after`), so a transaction can be undone exactly, and a
//! file that changed under the editor is refused instead of overwritten.
//!
//! This module never touches a filesystem. It works on a [`SourceSet`]
//! snapshot held in memory. The adapter that owns the disk persists the
//! edits it gets back, and if a write fails partway it runs
//! [`restore_plan`] to put the already-written files back.

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// An in-memory snapshot of source files, keyed by repo-relative path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceSet {
    files: BTreeMap<String, String>,
}

impl SourceSet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace one file's text.
    pub fn insert(&mut self, path: &str, text: &str) {
        self.files.insert(path.to_string(), text.to_string());
    }

    /// Current text of `path`, or `None` if the file is absent.
    pub fn read(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    fn set(&mut self, path: &str, text: Option<&str>) {
        match text {
            Some(t) => {
                self.files.insert(path.to_string(), t.to_string());
            }
            None => {
                self.files.remove(path);
            }
        }
    }
}

/// One file's change. `before` is what the file must contain for the edit to
/// apply; `None` means the file must not exist (a create). `after: None`
/// deletes the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdit {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl FileEdit {
    /// An edit from `before` to `after` for `path`.
    pub fn new(path: &str, before: Option<&str>, after: Option<&str>) -> Self {
        Self {
            path: path.to_string(),
            before: before.map(|s| s.to_string()),
            after: after.map(|s| s.to_string()),
        }
    }

    /// The same change run backwards.
    fn inverse(&self) -> Self {
        Self {
            path: self.path.clone(),
            before: self.after.clone(),
            after: self.before.clone(),
        }
    }
}

/// A labelled group of file edits applied as one step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transaction {
    pub label: String,
    pub edits: Vec<FileEdit>,
}

impl Transaction {
    pub fn new(label: &str, edits: Vec<FileEdit>) -> Self {
        Self {
            label: label.to_string(),
            edits,
        }
    }

    /// The transaction that undoes this one. Edits run in reverse order, so
    /// later changes unwind first.
    fn inverse(&self) -> Self {
        Self {
            label: self.label.clone(),
            edits: self.edits.iter().rev().map(FileEdit::inverse).collect(),
        }
    }
}

/// Why a transaction was not applied. In every case the set is unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxError {
    /// A file no longer holds the text the edit expected.
    Conflict { path: String },
    /// Two edits in one transaction name the same file.
    DuplicatePath { path: String },
}

/// Apply `tx` to `set`.
///
/// Every edit is checked first: a drifted file or a path named twice stops
/// the whole transaction before anything changes.
pub fn apply(set: &mut SourceSet, tx: &Transaction) -> Result<(), TxError> {
    for (i, edit) in tx.edits.iter().enumerate() {
        if tx.edits[..i].iter().any(|earlier| earlier.path == edit.path) {
            return Err(TxError::DuplicatePath {
                path: edit.path.clone(),
            });
        }
        if set.read(&edit.path) != edit.before.as_deref() {
            return Err(TxError::Conflict {
                path: edit.path.clone(),
            });
        }
    }
    for edit in &tx.edits {
        set.set(&edit.path, edit.after.as_deref());
    }
    Ok(())
}

/// The edits that put back the first `done` edits of `tx` after a failed
/// persist. The adapter writes these when a write at position `done` fails.
pub fn restore_plan(tx: &Transaction, done: usize) -> Vec<FileEdit> {
    tx.edits
        .iter()
        .take(done)
        .rev()
        .map(FileEdit::inverse)
        .collect()
}

/// Undo and redo for transactions applied through [`History`].
#[derive(Debug, Default, Clone)]
pub struct History {
    done: Vec<Transaction>,
    undone: Vec<Transaction>,
}

impl History {
    /// An empty history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply `tx` to `set` and record it. A new change drops anything that
    /// was undone.
    pub fn apply(&mut self, set: &mut SourceSet, tx: &Transaction) -> Result<(), TxError> {
        apply(set, tx)?;
        self.done.push(tx.clone());
        self.undone.clear();
        Ok(())
    }

    /// Reverse the most recent transaction. Returns the inverse transaction
    /// that was applied, so the adapter can persist its edits, or `None` if
    /// there is nothing to undo.
    pub fn undo(&mut self, set: &mut SourceSet) -> Result<Option<Transaction>, TxError> {
        let tx = match self.done.pop() {
            Some(tx) => tx,
            None => return Ok(None),
        };
        let inverse = tx.inverse();
        match apply(set, &inverse) {
            Ok(()) => {
                self.undone.push(tx);
                Ok(Some(inverse))
            }
            Err(e) => {
                self.done.push(tx);
                Err(e)
            }
        }
    }

    /// Re-apply the most recently undone transaction, returning it for
    /// persistence, or `None` if there is nothing to redo.
    pub fn redo(&mut self, set: &mut SourceSet) -> Result<Option<Transaction>, TxError> {
        let tx = match self.undone.pop() {
            Some(tx) => tx,
            None => return Ok(None),
        };
        match apply(set, &tx) {
            Ok(()) => {
                self.done.push(tx.clone());
                Ok(Some(tx))
            }
            Err(e) => {
                self.undone.push(tx);
                Err(e)
            }
        }
    }

    /// Drop all history, for when the project closes.
    pub fn reset(&mut self) {
        self.done.clear();
        self.undone.clear();
    }

    /// Whether [`Self::undo`] has anything to reverse.
    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    /// Whether [`Self::redo`] has anything to re-apply.
    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn set_with(files: &[(&str, &str)]) -> SourceSet {
        let mut s = SourceSet::new();
        for (p, t) in files {
            s.insert(p, t);
        }
        s
    }

    fn two_file_tx(a_after: &str, b_after: &str) -> Transaction {
        Transaction::new(
            "two files",
            vec![
                FileEdit::new("a.rs", Some("a0"), Some(a_after)),
                FileEdit::new("b.rs", Some("b0"), Some(b_after)),
            ],
        )
    }

    #[test]
    fn apply_writes_every_edit_in_order() {
        let mut s = set_with(&[("a.rs", "a0"), ("b.rs", "b0")]);
        apply(&mut s, &two_file_tx("a1", "b1")).map_or_else(|e| panic!("{e:?}"), |()| ());
        assert_eq!(s.read("a.rs"), Some("a1"));
        assert_eq!(s.read("b.rs"), Some("b1"));
    }

    #[test]
    fn apply_refuses_when_a_file_has_drifted() {
        let mut s = set_with(&[("a.rs", "a0"), ("b.rs", "changed elsewhere")]);
        let before = s.clone();
        let result = apply(&mut s, &two_file_tx("a1", "b1"));
        assert_eq!(
            result,
            Err(TxError::Conflict {
                path: "b.rs".to_string()
            })
        );
        // Nothing changed, including the file that still matched.
        assert_eq!(s, before);
    }

    #[test]
    fn apply_refuses_a_path_named_twice() {
        let mut s = set_with(&[("a.rs", "a0")]);
        let before = s.clone();
        let tx = Transaction::new(
            "twice",
            vec![
                FileEdit::new("a.rs", Some("a0"), Some("a1")),
                FileEdit::new("a.rs", Some("a1"), Some("a2")),
            ],
        );
        assert_eq!(
            apply(&mut s, &tx),
            Err(TxError::DuplicatePath {
                path: "a.rs".to_string()
            })
        );
        assert_eq!(s, before);
    }

    #[test]
    fn restore_plan_undoes_the_edits_already_written() {
        // Simulate a persist that fails at the third edit: the first two were
        // written, so the plan must put those two back, last first.
        let tx = Transaction::new(
            "three files",
            vec![
                FileEdit::new("a.rs", Some("a0"), Some("a1")),
                FileEdit::new("b.rs", Some("b0"), Some("b1")),
                FileEdit::new("c.rs", Some("c0"), Some("c1")),
            ],
        );
        let plan = restore_plan(&tx, 2);
        assert_eq!(
            plan,
            vec![
                FileEdit::new("b.rs", Some("b1"), Some("b0")),
                FileEdit::new("a.rs", Some("a1"), Some("a0")),
            ]
        );
    }

    #[test]
    fn undo_then_redo_restores_each_transaction() {
        let mut s = set_with(&[("a.rs", "a0")]);
        let mut h = History::new();
        let step1 = Transaction::new("step 1", vec![FileEdit::new("a.rs", Some("a0"), Some("a1"))]);
        let step2 = Transaction::new("step 2", vec![FileEdit::new("a.rs", Some("a1"), Some("a2"))]);
        h.apply(&mut s, &step1).map_or_else(|e| panic!("{e:?}"), |()| ());
        h.apply(&mut s, &step2).map_or_else(|e| panic!("{e:?}"), |()| ());
        assert_eq!(s.read("a.rs"), Some("a2"));

        let undone = h.undo(&mut s).map_or_else(|e| panic!("{e:?}"), |v| v);
        assert_eq!(undone.as_ref().map(|t| t.label.as_str()), Some("step 2"));
        assert_eq!(s.read("a.rs"), Some("a1"));
        assert!(h.undo(&mut s).map_or_else(|e| panic!("{e:?}"), |v| v).is_some());
        assert_eq!(s.read("a.rs"), Some("a0"));
        assert_eq!(h.undo(&mut s).map_or_else(|e| panic!("{e:?}"), |v| v), None);

        assert_eq!(h.redo(&mut s).map_or_else(|e| panic!("{e:?}"), |v| v).map(|t| t.label), Some("step 1".to_string()));
        assert_eq!(h.redo(&mut s).map_or_else(|e| panic!("{e:?}"), |v| v).map(|t| t.label), Some("step 2".to_string()));
        assert_eq!(s.read("a.rs"), Some("a2"));
        assert!(!h.can_redo());
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut s = set_with(&[("a.rs", "a0")]);
        let mut h = History::new();
        h.apply(
            &mut s,
            &Transaction::new("step 1", vec![FileEdit::new("a.rs", Some("a0"), Some("a1"))]),
        )
        .map_or_else(|e| panic!("{e:?}"), |()| ());
        h.undo(&mut s).map_or_else(|e| panic!("{e:?}"), |v| v);
        assert!(h.can_redo());
        h.apply(
            &mut s,
            &Transaction::new("other", vec![FileEdit::new("a.rs", Some("a0"), Some("x"))]),
        )
        .map_or_else(|e| panic!("{e:?}"), |()| ());
        assert!(!h.can_redo());
        assert_eq!(h.redo(&mut s).map_or_else(|e| panic!("{e:?}"), |v| v), None);
    }

    #[test]
    fn reset_clears_history() {
        let mut s = set_with(&[("a.rs", "a0")]);
        let mut h = History::new();
        h.apply(
            &mut s,
            &Transaction::new("step 1", vec![FileEdit::new("a.rs", Some("a0"), Some("a1"))]),
        )
        .map_or_else(|e| panic!("{e:?}"), |()| ());
        h.reset();
        assert!(!h.can_undo());
        assert_eq!(s.read("a.rs"), Some("a1"));
    }

    #[test]
    fn delete_and_create_are_edits() {
        let mut s = SourceSet::new();
        let mut h = History::new();
        h.apply(
            &mut s,
            &Transaction::new("create", vec![FileEdit::new("new.rs", None, Some("fn f() {}"))]),
        )
        .map_or_else(|e| panic!("{e:?}"), |()| ());
        assert_eq!(s.read("new.rs"), Some("fn f() {}"));

        h.apply(
            &mut s,
            &Transaction::new("delete", vec![FileEdit::new("new.rs", Some("fn f() {}"), None)]),
        )
        .map_or_else(|e| panic!("{e:?}"), |()| ());
        assert_eq!(s.read("new.rs"), None);

        h.undo(&mut s).map_or_else(|e| panic!("{e:?}"), |v| v);
        assert_eq!(s.read("new.rs"), Some("fn f() {}"));
        h.undo(&mut s).map_or_else(|e| panic!("{e:?}"), |v| v);
        assert_eq!(s.read("new.rs"), None);
    }
}
