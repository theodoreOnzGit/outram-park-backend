//! The disk, Cargo and textual-scan adapter for the project rules (gh:#2169,
//! #2171, #2175). This is the only module in `project/` that touches the
//! filesystem or runs a process. Its symbol scan is textual, not LSP or MIR:
//! it finds top-level items by their declaration lines and nothing else.

use std::fs;
use std::io;
use std::path::{Component, Path};
use std::process::Command;

use kovan_core::source_transaction::{restore_plan, Transaction};

use super::diagnostics::CheckResult;
use super::indices::{Symbol, SymbolKind};

/// Why a transaction could not be persisted.
#[derive(Debug)]
pub enum PersistError {
    /// A path is absolute or climbs out of the crate root.
    UnsafePath { path: String },
    /// A file no longer holds the text the edit expected. Nothing was written.
    Conflict { path: String },
    /// Two edits name one file.
    DuplicatePath { path: String },
    /// A read or write failed. Files already written were restored.
    Io { path: String, message: String },
}

/// The text at `path`, or `None` if the file is absent.
fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Write `text`, or delete the file when `text` is `None`.
fn write_optional(path: &Path, text: Option<&str>) -> io::Result<()> {
    match text {
        Some(t) => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, t)
        }
        None => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        },
    }
}

/// Whether a repo-relative path stays inside the crate root.
fn is_safe_relative(path: &str) -> bool {
    let p = Path::new(path);
    !p.is_absolute()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// Persist `tx` under `root`.
///
/// Every edit is checked against the disk first, so a conflict writes
/// nothing. Writes then run in order; if one fails, the files already written
/// are restored with [`restore_plan`].
pub fn persist(root: &Path, tx: &Transaction) -> Result<(), PersistError> {
    for (i, edit) in tx.edits.iter().enumerate() {
        if !is_safe_relative(&edit.path) {
            return Err(PersistError::UnsafePath {
                path: edit.path.clone(),
            });
        }
        if tx.edits[..i].iter().any(|e| e.path == edit.path) {
            return Err(PersistError::DuplicatePath {
                path: edit.path.clone(),
            });
        }
        let now = read_optional(&root.join(&edit.path)).map_err(|e| PersistError::Io {
            path: edit.path.clone(),
            message: e.to_string(),
        })?;
        if now != edit.before {
            return Err(PersistError::Conflict {
                path: edit.path.clone(),
            });
        }
    }

    for (i, edit) in tx.edits.iter().enumerate() {
        if let Err(e) = write_optional(&root.join(&edit.path), edit.after.as_deref()) {
            for undo in restore_plan(tx, i) {
                // A restore that fails has nothing better to fall back to, so
                // the first error is the one reported.
                match write_optional(&root.join(&undo.path), undo.after.as_deref()) {
                    Ok(()) => {}
                    Err(_) => {}
                }
            }
            return Err(PersistError::Io {
                path: edit.path.clone(),
                message: e.to_string(),
            });
        }
    }
    Ok(())
}

/// Map a `cargo check` exit status to the state input.
pub fn check_result_from_success(success: bool) -> CheckResult {
    if success {
        CheckResult::Pass
    } else {
        CheckResult::Fail
    }
}

/// Run `cargo check --release` on `manifest`. Release mode everywhere, as the
/// workspace requires.
pub fn run_check(manifest: &Path) -> io::Result<CheckResult> {
    let status = Command::new("cargo")
        .arg("check")
        .arg("--release")
        .arg("--manifest-path")
        .arg(manifest)
        .status()?;
    Ok(check_result_from_success(status.success()))
}

/// Scan top-level declarations in `text` for the indices.
///
/// Textual: only lines starting at column zero with `pub`, `pub(crate)` and
/// `fn`, `struct`, `enum` or `type` are read. Methods inside `impl` blocks are
/// indented, so they are skipped here, and nothing resolves macros or
/// re-exports. Use LSP or MIR for the authoritative list.
pub fn scan_symbols(module: &str, text: &str) -> Vec<Symbol> {
    let mut found = Vec::new();
    for line in text.lines() {
        let decl = match line
            .strip_prefix("pub(crate) ")
            .or_else(|| line.strip_prefix("pub "))
        {
            Some(rest) => rest,
            None => continue,
        };
        let (kind, rest) = if let Some(rest) = decl.strip_prefix("fn ") {
            (SymbolKind::FreeFunction, rest)
        } else if let Some(rest) = decl.strip_prefix("struct ") {
            (SymbolKind::Struct, rest)
        } else if let Some(rest) = decl.strip_prefix("enum ") {
            (SymbolKind::Enum, rest)
        } else if let Some(rest) = decl.strip_prefix("type ") {
            (SymbolKind::Alias, rest)
        } else {
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if name.is_empty() {
            continue;
        }
        found.push(Symbol {
            name,
            module: module.to_string(),
            kind,
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use kovan_core::source_transaction::FileEdit;

    /// A fresh directory for one test, unique to this process and name.
    fn scratch_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kovan-codegen-adapter-{}-{}",
            std::process::id(),
            name
        ));
        let _ = fs::remove_dir_all(&dir);
        match fs::create_dir_all(&dir) {
            Ok(()) => dir,
            Err(e) => panic!("cannot create test directory: {e}"),
        }
    }

    #[test]
    fn check_result_maps_exit_status() {
        assert_eq!(check_result_from_success(true), CheckResult::Pass);
        assert_eq!(check_result_from_success(false), CheckResult::Fail);
    }

    #[test]
    fn persist_writes_and_creates_files() {
        let root = scratch_dir("writes");
        let tx = Transaction::new(
            "create",
            vec![FileEdit::new("src/new.rs", None, Some("pub fn f() {}\n"))],
        );
        assert!(persist(&root, &tx).is_ok());
        assert_eq!(
            fs::read_to_string(root.join("src/new.rs")).ok().as_deref(),
            Some("pub fn f() {}\n")
        );
    }

    #[test]
    fn persist_refuses_a_file_changed_on_disk() {
        let root = scratch_dir("conflict");
        assert!(fs::write(root.join("a.rs"), "changed").is_ok());
        let tx = Transaction::new(
            "edit",
            vec![FileEdit::new("a.rs", Some("original"), Some("new"))],
        );
        assert!(matches!(
            persist(&root, &tx),
            Err(PersistError::Conflict { path }) if path == "a.rs"
        ));
        assert_eq!(fs::read_to_string(root.join("a.rs")).ok().as_deref(), Some("changed"));
    }

    #[test]
    fn persist_refuses_paths_outside_the_crate() {
        let root = scratch_dir("unsafe");
        let tx = Transaction::new(
            "escape",
            vec![FileEdit::new("../outside.rs", None, Some("x"))],
        );
        assert!(matches!(persist(&root, &tx), Err(PersistError::UnsafePath { .. })));
    }

    #[test]
    fn scan_finds_top_level_items_and_skips_methods() {
        let text = "pub fn alpha() {}\npub(crate) struct Mesh;\npub enum Kind {}\npub type Grid = Mesh;\n    pub fn method(&self) {}\nfn private() {}\n";
        let found = scan_symbols("crate::m", text);
        let names: Vec<&str> = found.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "Mesh", "Kind", "Grid"]);
        assert_eq!(found[0].kind, SymbolKind::FreeFunction);
        assert_eq!(found[3].kind, SymbolKind::Alias);
    }
}
