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

use std::path::{Path, PathBuf};

use kovan_core::command::{apply, Applied, ApplyError, ResearchCommand};
use kovan_core::document::{Document, Revision, Stale};
use kovan_core::workspace::{ChangeSet, DocKey, ResearchWorkspace, Slot};

use crate::root::KovanRoot;

/// Why a command did not reach storage.
#[derive(Debug)]
pub enum StoreError {
    /// The core refused the command; nothing was written.
    Apply(ApplyError),
    /// Files changed on disk since they were read; nothing was written.
    /// `None` means the file was created by someone else since it was read
    /// as absent.
    Conflict(Vec<(PathBuf, Option<Stale>)>),
    /// A crash had left a change set half-written, and [`recover`] has just
    /// finished or undone it; nothing of this set was written. Re-read and
    /// try again.
    Recovered(Vec<RecoveryReport>),
    /// The place being written to has no file for this document (a
    /// project folder has no mindmap or papers).
    Unplaced(DocKey),
    /// Reading or writing failed.
    Io {
        path: PathBuf,
        write: bool,
        source: std::io::Error,
    },
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Apply(e) => write!(f, "{e}"),
            Self::Conflict(c) => {
                let paths: Vec<String> = c.iter().map(|(p, _)| p.display().to_string()).collect();
                write!(f, "changed on disk since it was read: {}", paths.join(", "))
            }
            Self::Recovered(r) => write!(
                f,
                "an interrupted save was finished or undone first ({} journal(s)); nothing was written, try again",
                r.len()
            ),
            Self::Unplaced(k) => write!(f, "no file for {k:?} here"),
            Self::Io { path, write, source } => {
                let verb = if *write { "write" } else { "read" };
                write!(f, "cannot {verb} {}: {source}", path.display())
            }
        }
    }
}

/// The file a document lives in.
pub fn path_of(root: &KovanRoot, key: &DocKey) -> PathBuf {
    match key {
        DocKey::Mindmap => root.mindmap_markdown(),
        DocKey::Paper(citekey) => root.paper_markdown(citekey),
        DocKey::Connections => root.mindmap_connections(),
        DocKey::File(rel) => root.path().join(rel),
    }
}

/// The file `key` names inside a project folder `dir`: only
/// [`DocKey::File`]; the library's documents have no place there.
pub fn path_in_folder(dir: &Path, key: &DocKey) -> Option<PathBuf> {
    match key {
        DocKey::File(rel) => Some(dir.join(rel)),
        DocKey::Mindmap | DocKey::Paper(_) | DocKey::Connections => None,
    }
}

fn resolved<F: Fn(&DocKey) -> Option<PathBuf>>(resolve: &F, key: &DocKey) -> Result<PathBuf, StoreError> {
    match resolve(key) {
        Some(p) => Ok(p),
        None => Err(StoreError::Unplaced(key.clone())),
    }
}

/// Load `key` into `ws` from disk.
///
/// A missing mindmap is [`Slot::Absent`]; a mindmap that cannot be read is
/// an error. A paper that is missing **or cannot be read** is `Absent`, as
/// `relation::link_back` treated it before (it skipped any paper
/// `PaperSession::open` refused).
pub fn load(root: &KovanRoot, ws: &mut ResearchWorkspace, key: DocKey) -> Result<(), StoreError> {
    load_in(&|k: &DocKey| Some(path_of(root, k)), ws, key)
}

/// [`load`], resolving files with `resolve`. A missing file is absent; a
/// paper or the connections file that cannot be read is absent too (as
/// `kovan::connections::load` read it: total); for the others a read
/// failure is an error.
fn load_in<F: Fn(&DocKey) -> Option<PathBuf>>(
    resolve: &F,
    ws: &mut ResearchWorkspace,
    key: DocKey,
) -> Result<(), StoreError> {
    let path = match resolved(resolve, &key) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let slot = match (&key, std::fs::read_to_string(&path)) {
        (_, Ok(text)) => Slot::Loaded(Document::loaded(text)),
        (DocKey::Paper(_) | DocKey::Connections, Err(_)) => Slot::Absent,
        (DocKey::Mindmap | DocKey::File(_), Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            Slot::Absent
        }
        (DocKey::Mindmap | DocKey::File(_), Err(source)) => {
            return Err(StoreError::Io { path, write: false, source });
        }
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
    apply_loading_in(&|k: &DocKey| Some(path_of(root, k)), ws, command)
}

fn apply_loading_in<F: Fn(&DocKey) -> Option<PathBuf>>(
    resolve: &F,
    ws: &mut ResearchWorkspace,
    command: &ResearchCommand,
) -> Result<Applied, StoreError> {
    loop {
        match apply(ws, command) {
            Ok(applied) => return Ok(applied),
            Err(ApplyError::Missing(key)) => match load_in(resolve, ws, key) {
                Ok(()) => {}
                Err(e) => return Err(e),
            },
            Err(e) => return Err(StoreError::Apply(e)),
        }
    }
}

/// Where a [`persist`] stops. Only [`StopAfter::Nothing`] is used outside
/// the crash tests, which stop after each step and then run [`recover`],
/// as a crash at that point and a reopen would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopAfter {
    /// Run every step.
    Nothing,
    /// Stop with the journal written and no temp.
    Journal,
    /// Stop with the journal and every temp written, nothing renamed.
    Staging,
    /// Stop after this many renames.
    Renames(usize),
}

/// The journal's format version. **2 since 2026-12-16 (#2124, maintainer:
/// "format bump now")**: an entry's `new` may be absent, meaning the
/// target is deleted. A format-1 journal is a format-2 journal whose every
/// entry has `new`, so recovery reads both.
const JOURNAL_FORMAT: u32 = 2;

/// The suffix of a staged file, beside its target so the rename is atomic.
const TEMP_SUFFIX: &str = ".kovan-tmp";

/// A pending change set on disk, `.kovan/pending/<id>.toml` (design §4.1
/// step 2). Paths are relative to the library root, so a moved library
/// still recovers; revisions are lower-case SHA-256 hex.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Journal {
    format: u32,
    entry: Vec<JournalEntry>,
}

/// One file of a [`Journal`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct JournalEntry {
    /// The target, relative to the library root.
    path: String,
    /// The staged file, relative to the library root.
    temp: String,
    /// What the target held when it was checked; absent if it did not
    /// exist. A roll-back is only safe while the target still holds this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before: Option<String>,
    /// The revision being written; absent when the target is deleted
    /// (format 2, #2124).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    new: Option<String>,
}

/// What [`recover`] did with one journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryOutcome {
    /// Every target already held its new revision; the journal was removed.
    Done,
    /// The remaining renames (and deletions, #2124) were finished; these
    /// files were written or deleted.
    RolledForward(Vec<PathBuf>),
    /// The staged files were removed; every target still held what it held
    /// before.
    RolledBack(Vec<PathBuf>),
    /// The targets match neither state; the journal is left in place for a
    /// person to look at, never guessed at.
    LeftInPlace(String),
}

/// One journal [`recover`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReport {
    /// The journal file.
    pub journal: PathBuf,
    /// What was done.
    pub outcome: RecoveryOutcome,
}

/// The directory pending journals are written to, under the gitignored
/// state directory (`.kovan/`, derived data only, #1776).
pub fn pending_dir(root: &KovanRoot) -> PathBuf {
    pending_in(root.path())
}

/// The pending-journal directory of the place rooted at `base`:
/// `<base>/.kovan/pending`, which for a library is [`pending_dir`].
fn pending_in(base: &Path) -> PathBuf {
    base.join(crate::root::STATE_DIR).join("pending")
}

/// Remove `<base>/.kovan/pending`, and `<base>/.kovan`, if empty: a
/// project folder keeps no state, so a finished persist leaves nothing.
fn tidy_state_dir(base: &Path) {
    let pending = pending_in(base);
    match std::fs::remove_dir(&pending) {
        Ok(()) => match pending.parent() {
            Some(state) => match std::fs::remove_dir(state) {
                // Not empty (a library's caches live there): keep it.
                Ok(()) | Err(_) => {}
            },
            None => {}
        },
        // Not empty, or not there: either way nothing to tidy.
        Err(_) => {}
    }
}

fn io_err(path: &std::path::Path, write: bool, source: std::io::Error) -> StoreError {
    StoreError::Io { path: path.to_path_buf(), write, source }
}

/// `path`'s staged copy, `<path>.kovan-tmp`.
fn temp_of(path: &std::path::Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(TEMP_SUFFIX);
    PathBuf::from(name)
}

/// The revision `path` holds, `None` if it does not exist.
fn current_revision(path: &std::path::Path) -> Result<Option<Revision>, StoreError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(Revision::of(&bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(io_err(path, false, source)),
    }
}

/// Write `bytes` to `path` and flush them to the device.
fn write_synced(path: &std::path::Path, bytes: &[u8]) -> Result<(), StoreError> {
    use std::io::Write;
    let mut file = match std::fs::File::create(path) {
        Ok(f) => f,
        Err(source) => return Err(io_err(path, true, source)),
    };
    match file.write_all(bytes) {
        Ok(()) => {}
        Err(source) => return Err(io_err(path, true, source)),
    }
    match file.sync_all() {
        Ok(()) => Ok(()),
        Err(source) => Err(io_err(path, true, source)),
    }
}

/// Flush `dir`'s entries, so a rename into it survives a power cut. Unix
/// only; elsewhere a directory cannot be opened for this and the rename's
/// own durability is the file system's.
fn sync_dir(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        match std::fs::File::open(dir) {
            // A failed directory flush loses durability, not correctness:
            // the journal still describes the set, so it is not an error.
            Ok(d) => match d.sync_all() {
                Ok(()) | Err(_) => {}
            },
            Err(_) => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

/// `path` relative to the library root, `/`-separated.
fn relative(base: &Path, path: &Path) -> String {
    match path.strip_prefix(base) {
        Ok(rel) => rel.to_string_lossy().replace('\\', "/"),
        Err(_) => path.to_string_lossy().into_owned(),
    }
}

/// Write `changes` to disk as one change set (design §4.1).
///
/// 1. **Check** every file: it is stale when it exists but no longer holds
///    `base`, or exists although `base` says it did not. Any stale file
///    refuses the whole set before a byte is written. A file deleted since
///    it was read is written afresh, as `PaperSession::save_document` does
///    (#777).
/// 2. **Journal** the set in `.kovan/pending/<id>.toml`, flushed.
/// 3. **Stage** each new text (or binary file, #2123) in
///    `<path>.kovan-tmp`, flushed. A deletion (#2124) stages nothing.
/// 4. **Rename** each staged file over its target, in the set's order, and
///    delete each deleted file. A deletion is checked like a write: the
///    file must still hold its `base`; one already gone is skipped.
/// 5. **Clear** the journal; `ws` records each document as saved.
///
/// A crash between 2 and 5 is finished or undone by [`recover`], which runs
/// first here, before every persist. If it found anything to do, this
/// returns [`StoreError::Recovered`] and writes nothing, so the caller
/// re-reads what is now on disk.
pub fn persist(root: &KovanRoot, ws: &mut ResearchWorkspace, changes: &ChangeSet) -> Result<(), StoreError> {
    persist_until(root, ws, changes, StopAfter::Nothing)
}

fn persist_until(
    root: &KovanRoot,
    ws: &mut ResearchWorkspace,
    changes: &ChangeSet,
    stop: StopAfter,
) -> Result<(), StoreError> {
    persist_until_in(root.path(), &|k: &DocKey| Some(path_of(root, k)), ws, changes, stop)
}

fn persist_until_in<F: Fn(&DocKey) -> Option<PathBuf>>(
    base: &Path,
    resolve: &F,
    ws: &mut ResearchWorkspace,
    changes: &ChangeSet,
    stop: StopAfter,
) -> Result<(), StoreError> {
    match recover_in(base) {
        Ok(reports) => {
            let acted = reports
                .iter()
                .any(|r| !matches!(r.outcome, RecoveryOutcome::LeftInPlace(_)));
            if acted {
                return Err(StoreError::Recovered(reports));
            }
        }
        Err(e) => return Err(e),
    }
    if changes.is_empty() {
        return Ok(());
    }

    // Every file of the set, text, then binary, then deleted: target,
    // base, new bytes (`None`: delete it).
    let mut writes: Vec<(PathBuf, Option<Revision>, Option<&[u8]>)> =
        Vec::with_capacity(changes.changes.len() + changes.binaries.len() + changes.deletions.len());
    for change in &changes.changes {
        match resolved(resolve, &change.key) {
            Ok(p) => writes.push((p, change.base, Some(change.new_text.as_bytes()))),
            Err(e) => return Err(e),
        }
    }
    // Binary files (#2123): journalled by hash like any other file.
    for b in &changes.binaries {
        match kovan_core::interop::safe_entry_name(&b.path) {
            Ok(n) if n == b.path => writes.push((base.join(&b.path), b.base, Some(&b.bytes))),
            Ok(_) | Err(_) => return Err(StoreError::Unplaced(DocKey::File(b.path.clone()))),
        }
    }
    // Deletions (#2124): a file already gone has nothing left to delete.
    for d in &changes.deletions {
        let path = match kovan_core::interop::safe_entry_name(&d.path) {
            Ok(n) if n == d.path => base.join(&d.path),
            Ok(_) | Err(_) => return Err(StoreError::Unplaced(DocKey::File(d.path.clone()))),
        };
        match current_revision(&path) {
            Ok(Some(_)) => writes.push((path, Some(d.base), None)),
            Ok(None) => {}
            Err(e) => return Err(e),
        }
    }
    if writes.is_empty() {
        return Ok(());
    }

    // 1. Check.
    let mut befores = Vec::with_capacity(writes.len());
    let mut conflicts = Vec::new();
    for (path, change_base, _) in &writes {
        let path = path.clone();
        let current = match current_revision(&path) {
            Ok(c) => c,
            Err(e) => return Err(e),
        };
        match (*change_base, current) {
            (_, None) => {}
            (None, Some(_)) => conflicts.push((path.clone(), None)),
            (Some(base), Some(now)) if now != base => {
                conflicts.push((path.clone(), Some(Stale { base, current: now })))
            }
            (Some(_), Some(_)) => {}
        }
        befores.push((path, current));
    }
    if !conflicts.is_empty() {
        return Err(StoreError::Conflict(conflicts));
    }

    // 2. Journal, before any temp exists, so a crash at any later point
    // leaves a journal naming every temp it may have left (design §4.1,
    // steps 2 and 3 swapped on 2026-12-15).
    let mut entries = Vec::with_capacity(writes.len());
    let mut id = <sha2::Sha256 as sha2::Digest>::new();
    for ((_, _, bytes), (path, before)) in writes.iter().zip(&befores) {
        let new = bytes.map(Revision::of);
        sha2::Digest::update(&mut id, relative(base, path).as_bytes());
        match new {
            Some(r) => sha2::Digest::update(&mut id, r.0),
            None => sha2::Digest::update(&mut id, b"deleted"),
        }
        entries.push(JournalEntry {
            path: relative(base, path),
            temp: relative(base, &temp_of(path)),
            before: before.map(|b| b.to_string()),
            new: new.map(|r| r.to_string()),
        });
    }
    let journal = Journal { format: JOURNAL_FORMAT, entry: entries };
    let dir = pending_in(base);
    match std::fs::create_dir_all(&dir) {
        Ok(()) => {}
        Err(source) => return Err(io_err(&dir, true, source)),
    }
    let journal_path = dir.join(format!("{}.toml", Revision(sha2::Digest::finalize(id).into())));
    let text = match toml::to_string(&journal) {
        Ok(t) => t,
        Err(e) => return Err(io_err(&journal_path, true, std::io::Error::other(e))),
    };
    match write_synced(&journal_path, text.as_bytes()) {
        Ok(()) => sync_dir(&dir),
        Err(e) => {
            match std::fs::remove_file(&journal_path) {
                Ok(()) | Err(_) => {}
            }
            return Err(e);
        }
    }
    if stop == StopAfter::Journal {
        return Ok(());
    }

    // 3. Stage. On failure the journal rolls the set back: nothing has
    // been renamed, so every target still holds its `before`.
    for ((_, _, bytes), (path, _)) in writes.iter().zip(&befores) {
        // A deletion stages nothing.
        let bytes = match bytes {
            Some(b) => *b,
            None => continue,
        };
        // A file new to the library may be in a folder new to it too (a
        // new paper's PDF); an empty folder left by a roll-back is harmless.
        if let Some(parent) = path.parent() {
            match std::fs::create_dir_all(parent) {
                Ok(()) => {}
                Err(source) => {
                    match recover_in(base) {
                        Ok(_) | Err(_) => {}
                    }
                    return Err(io_err(parent, true, source));
                }
            }
        }
        match write_synced(&temp_of(path), bytes) {
            Ok(()) => {}
            Err(e) => {
                match recover_in(base) {
                    Ok(_) | Err(_) => {}
                }
                return Err(e);
            }
        }
    }
    if stop == StopAfter::Staging {
        return Ok(());
    }

    // 4. Rename, or delete. A failure here leaves the journal for
    // `recover`, which rolls the rest forward next time.
    for (n, ((_, _, bytes), (path, _))) in writes.iter().zip(&befores).enumerate() {
        let done = match bytes {
            Some(_) => std::fs::rename(temp_of(path), path),
            None => match std::fs::remove_file(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            },
        };
        match done {
            Ok(()) => {}
            Err(source) => return Err(io_err(path, true, source)),
        }
        if let Some(parent) = path.parent() {
            sync_dir(parent);
        }
        if stop == StopAfter::Renames(n + 1) {
            return Ok(());
        }
    }

    // 5. Clear.
    match std::fs::remove_file(&journal_path) {
        Ok(()) => {}
        Err(source) => return Err(io_err(&journal_path, true, source)),
    }
    tidy_state_dir(base);
    ws.record_persisted(changes);
    Ok(())
}

fn parse_revision(hex: &str) -> Option<Revision> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        match u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16) {
            Ok(b) => *byte = b,
            Err(_) => return None,
        }
    }
    Some(Revision(out))
}

/// Finish or undo every change set a crash left half-written (design §4.1
/// "Recovery"). For each journal in [`pending_dir`]:
///
/// - every target holds its new revision: the journal is removed (**done**);
/// - every target holds its new revision **or** has its staged copy holding
///   it: the remaining renames are made (**roll forward**);
/// - every target still holds what it held before: the staged copies are
///   removed (**roll back**);
/// - otherwise the journal is left in place and reported.
///
/// Runs before every [`persist`]; the GUI and CLI also call it when a
/// library is opened.
pub fn recover(root: &KovanRoot) -> Result<Vec<RecoveryReport>, StoreError> {
    recover_in(root.path())
}

/// [`recover`] for the place rooted at `base` (a library or a project
/// folder).
pub fn recover_in(base: &Path) -> Result<Vec<RecoveryReport>, StoreError> {
    let dir = pending_in(base);
    let listing = match std::fs::read_dir(&dir) {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(io_err(&dir, false, source)),
    };
    let mut journals: Vec<PathBuf> = Vec::new();
    for item in listing {
        match item {
            Ok(entry) => {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "toml") {
                    journals.push(path);
                }
            }
            Err(source) => return Err(io_err(&dir, false, source)),
        }
    }
    journals.sort();
    let mut reports = Vec::with_capacity(journals.len());
    for journal in journals {
        let outcome = match recover_one(base, &journal) {
            Ok(o) => o,
            Err(e) => return Err(e),
        };
        let finished = !matches!(outcome, RecoveryOutcome::LeftInPlace(_));
        if finished {
            match std::fs::remove_file(&journal) {
                Ok(()) => {}
                Err(source) => return Err(io_err(&journal, true, source)),
            }
        }
        reports.push(RecoveryReport { journal, outcome });
    }
    tidy_state_dir(base);
    Ok(reports)
}

/// One line for a status bar or terminal saying what [`recover`] did, or
/// `None` when there was nothing to do.
pub fn describe_recovery(reports: &[RecoveryReport]) -> Option<String> {
    let mut parts = Vec::new();
    for r in reports {
        let part = match &r.outcome {
            RecoveryOutcome::Done => "an interrupted save had finished".to_string(),
            RecoveryOutcome::RolledForward(files) => {
                format!("finished an interrupted save ({} file(s))", files.len())
            }
            RecoveryOutcome::RolledBack(files) => {
                format!("undid an interrupted save ({} file(s) unchanged)", files.len())
            }
            RecoveryOutcome::LeftInPlace(why) => format!(
                "an interrupted save needs a look: {} ({why})",
                r.journal.display()
            ),
        };
        parts.push(part);
    }
    if parts.is_empty() { None } else { Some(parts.join("; ")) }
}

fn recover_one(base: &Path, journal_path: &Path) -> Result<RecoveryOutcome, StoreError> {
    let text = match std::fs::read_to_string(journal_path) {
        Ok(t) => t,
        Err(source) => return Err(io_err(journal_path, false, source)),
    };
    let journal: Journal = match toml::from_str(&text) {
        Ok(j) => j,
        Err(e) => return Ok(RecoveryOutcome::LeftInPlace(format!("unreadable journal: {e}"))),
    };
    if journal.format != JOURNAL_FORMAT && journal.format != 1 {
        return Ok(RecoveryOutcome::LeftInPlace(format!(
            "journal format {} is not {JOURNAL_FORMAT}",
            journal.format
        )));
    }
    struct State {
        path: PathBuf,
        temp: PathBuf,
        before: Option<Revision>,
        /// `None`: the target is deleted (format 2).
        new: Option<Revision>,
        target: Option<Revision>,
        staged: Option<Revision>,
    }
    let mut states = Vec::with_capacity(journal.entry.len());
    for e in &journal.entry {
        let new = match &e.new {
            None => None,
            Some(hex) => match parse_revision(hex) {
                Some(r) => Some(r),
                None => return Ok(RecoveryOutcome::LeftInPlace(format!("bad revision for {}", e.path))),
            },
        };
        let before = match &e.before {
            None => None,
            Some(hex) => match parse_revision(hex) {
                Some(r) => Some(r),
                None => {
                    return Ok(RecoveryOutcome::LeftInPlace(format!("bad revision for {}", e.path)))
                }
            },
        };
        let path = base.join(&e.path);
        let temp = base.join(&e.temp);
        let target = match current_revision(&path) {
            Ok(r) => r,
            Err(err) => return Err(err),
        };
        let staged = match current_revision(&temp) {
            Ok(r) => r,
            Err(err) => return Err(err),
        };
        states.push(State { path, temp, before, new, target, staged });
    }

    if states.iter().all(|s| s.target == s.new) {
        for s in &states {
            match std::fs::remove_file(&s.temp) {
                Ok(()) | Err(_) => {}
            }
        }
        return Ok(RecoveryOutcome::Done);
    }
    // A deletion needs no staging (`staged` and `new` are both `None`), so
    // it is always ready to roll forward.
    if states.iter().all(|s| s.target == s.new || s.staged == s.new) {
        let mut written = Vec::new();
        for s in &states {
            if s.target == s.new {
                match std::fs::remove_file(&s.temp) {
                    Ok(()) | Err(_) => {}
                }
                continue;
            }
            let done = match s.new {
                Some(_) => std::fs::rename(&s.temp, &s.path),
                None => std::fs::remove_file(&s.path),
            };
            match done {
                Ok(()) => written.push(s.path.clone()),
                Err(source) => return Err(io_err(&s.path, true, source)),
            }
        }
        return Ok(RecoveryOutcome::RolledForward(written));
    }
    if states.iter().all(|s| s.target == s.before) {
        let mut restored = Vec::new();
        for s in &states {
            match std::fs::remove_file(&s.temp) {
                Ok(()) | Err(_) => {}
            }
            restored.push(s.path.clone());
        }
        return Ok(RecoveryOutcome::RolledBack(restored));
    }
    Ok(RecoveryOutcome::LeftInPlace(
        "targets hold neither the old nor the new revision".to_string(),
    ))
}

/// Apply `command` to a fresh workspace read from `root` and persist it:
/// what each `crate::relation` writer does.
pub fn run(root: &KovanRoot, command: &ResearchCommand) -> Result<Applied, StoreError> {
    run_with_session(root, None, command)
}

/// [`run`], with the paper open in the GUI taking part (#2095, retiring
/// the PDF reader's `synced_write`).
///
/// The session's buffer, unsaved edits included, goes into the workspace
/// as that paper's document, so the command edits **it** rather than the
/// file beneath it. If the command changes that paper, the buffer is
/// written with the change (its base checked like any other file, #777)
/// and the session adopts the saved text: no save-first, no reload. If the
/// command does not change it, the session is left exactly as it was,
/// unsaved edits and all. On an error the session is unchanged.
pub fn run_with_session(
    root: &KovanRoot,
    session: Option<&mut crate::session::PaperSession>,
    command: &ResearchCommand,
) -> Result<Applied, StoreError> {
    run_resolved(root.path(), &|k: &DocKey| Some(path_of(root, k)), session, command)
}

/// [`run_with_session`] for any place: `base` is the place's directory
/// (journal and relative paths), `resolve` names each document's file.
/// `kovan::concept_ops` uses it with the paths its plan already holds.
pub(crate) fn run_resolved<F: Fn(&DocKey) -> Option<PathBuf>>(
    base: &Path,
    resolve: &F,
    session: Option<&mut crate::session::PaperSession>,
    command: &ResearchCommand,
) -> Result<Applied, StoreError> {
    let mut ws = ResearchWorkspace::new();
    let key = session
        .as_ref()
        .map(|s| DocKey::Paper(s.citekey().to_string()));
    if let (Some(s), Some(k)) = (session.as_ref(), key.as_ref()) {
        ws.insert(k.clone(), Slot::Loaded(s.document().clone()));
    }
    let applied = match apply_loading_in(resolve, &mut ws, command) {
        Ok(a) => a,
        Err(e) => return Err(e),
    };
    match persist_until_in(base, resolve, &mut ws, &applied.changes, StopAfter::Nothing) {
        Ok(()) => {}
        Err(e) => return Err(e),
    }
    if let (Some(s), Some(k)) = (session, key) {
        let touched = applied.changes.changes.iter().any(|c| c.key == k);
        if touched {
            if let Some(doc) = ws.document(&k) {
                s.adopt_saved(doc.clone());
            }
        }
    }
    Ok(applied)
}


/// [`run`] for a standalone project folder `dir` (`kovan::project`): its
/// documents are [`DocKey::File`]s relative to `dir`, journalled in
/// `<dir>/.kovan/pending/`, which is removed again once empty.
pub fn run_in_folder(dir: &Path, command: &ResearchCommand) -> Result<Applied, StoreError> {
    let resolve = |k: &DocKey| path_in_folder(dir, k);
    let mut ws = ResearchWorkspace::new();
    let applied = match apply_loading_in(&resolve, &mut ws, command) {
        Ok(a) => a,
        Err(e) => return Err(e),
    };
    match persist_until_in(dir, &resolve, &mut ws, &applied.changes, StopAfter::Nothing) {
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
        let set = ChangeSet::of(vec![
                change(DocKey::Paper("p".into()), None, "paper text"),
                change(DocKey::Mindmap, Some("what we read"), "mindmap text"),
            ]);
        let mut ws = ResearchWorkspace::new();
        match persist(&root, &mut ws, &set) {
            Err(StoreError::Conflict(c)) => {
                assert_eq!(c.len(), 1);
                assert_eq!(c[0].0, root.mindmap_markdown());
                assert!(c[0].1.is_some());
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
        let set = ChangeSet::of(vec![change(DocKey::Mindmap, None, "mine")]);
        match persist(&root, &mut ResearchWorkspace::new(), &set) {
            Err(StoreError::Conflict(c)) => assert!(c[0].1.is_none()),
            other => panic!("expected Changed, got {other:?}"),
        }
    }

    /// Unchanged bases write every file, in order; a file deleted since it
    /// was read is written afresh, as `PaperSession::save_document` does.
    #[test]
    fn matching_bases_write_every_file() {
        let (_d, root) = library();
        std::fs::write(root.paper_markdown("p"), "old").unwrap();
        let set = ChangeSet::of(vec![
                change(DocKey::Paper("p".into()), Some("old"), "paper text"),
                change(DocKey::Mindmap, Some("gone"), "mindmap text"),
            ]);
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

    /// The crash-test set: a paper that holds "old", and a mindmap that
    /// does not exist yet.
    fn crash_set(root: &KovanRoot) -> ChangeSet {
        std::fs::write(root.paper_markdown("p"), "old").unwrap();
        ChangeSet::of(vec![
                change(DocKey::Paper("p".into()), Some("old"), "paper text"),
                change(DocKey::Mindmap, None, "mindmap text"),
            ])
    }

    /// Nothing but the targets is left: no temp, no journal (what `git
    /// status` would show; `.kovan/` is gitignored, but the journal must go
    /// all the same).
    fn assert_clean(root: &KovanRoot) {
        assert!(!temp_of(&root.paper_markdown("p")).exists(), "paper temp left");
        assert!(!temp_of(&root.mindmap_markdown()).exists(), "mindmap temp left");
        let left = std::fs::read_dir(pending_dir(root)).map(|d| d.count()).unwrap_or(0);
        assert_eq!(left, 0, "journal left");
    }

    fn assert_old(root: &KovanRoot) {
        assert_eq!(std::fs::read_to_string(root.paper_markdown("p")).unwrap(), "old");
        assert!(!root.mindmap_markdown().exists());
    }

    fn assert_new(root: &KovanRoot) {
        assert_eq!(std::fs::read_to_string(root.paper_markdown("p")).unwrap(), "paper text");
        assert_eq!(std::fs::read_to_string(root.mindmap_markdown()).unwrap(), "mindmap text");
    }

    /// Gate (design §4.1): a successful persist leaves no temp or journal.
    #[test]
    fn a_successful_persist_leaves_nothing_behind() {
        let (_d, root) = library();
        let set = crash_set(&root);
        persist(&root, &mut ResearchWorkspace::new(), &set).unwrap();
        assert_new(&root);
        assert_clean(&root);
    }

    /// Crash after the journal, before any temp: roll back.
    #[test]
    fn a_crash_after_the_journal_rolls_back() {
        let (_d, root) = library();
        let set = crash_set(&root);
        persist_until(&root, &mut ResearchWorkspace::new(), &set, StopAfter::Journal).unwrap();
        let reports = recover(&root).unwrap();
        assert!(matches!(reports[0].outcome, RecoveryOutcome::RolledBack(_)), "{reports:?}");
        assert_old(&root);
        assert_clean(&root);
    }

    /// Crash with one temp half-written: it can never be renamed in, so the
    /// set rolls back and the partial temp goes.
    #[test]
    fn a_crash_while_staging_rolls_back() {
        let (_d, root) = library();
        let set = crash_set(&root);
        persist_until(&root, &mut ResearchWorkspace::new(), &set, StopAfter::Journal).unwrap();
        std::fs::write(temp_of(&root.paper_markdown("p")), "paper text").unwrap();
        std::fs::write(temp_of(&root.mindmap_markdown()), "mindm").unwrap();
        let reports = recover(&root).unwrap();
        assert!(matches!(reports[0].outcome, RecoveryOutcome::RolledBack(_)), "{reports:?}");
        assert_old(&root);
        assert_clean(&root);
    }

    /// Crash with every temp staged, nothing renamed: roll forward.
    #[test]
    fn a_crash_after_staging_rolls_forward() {
        let (_d, root) = library();
        let set = crash_set(&root);
        persist_until(&root, &mut ResearchWorkspace::new(), &set, StopAfter::Staging).unwrap();
        let reports = recover(&root).unwrap();
        match &reports[0].outcome {
            RecoveryOutcome::RolledForward(written) => assert_eq!(written.len(), 2),
            other => panic!("{other:?}"),
        }
        assert_new(&root);
        assert_clean(&root);
    }

    /// Methodology (#2123, binary files journalled by hash): a change set
    /// of one text file and one binary file in a folder that does not exist
    /// yet. (1) The binary's base is stale: the whole set is refused and
    /// nothing is written. (2) A name that is not a plain relative path is
    /// refused before anything is written. (3) A crash after staging: the
    /// journal (format unchanged) names the binary by hash and recovery
    /// rolls both forward. (4) An uninterrupted persist writes both and
    /// leaves nothing behind.
    ///
    /// Result (2026-12-16): passes.
    #[test]
    fn binary_files_are_written_with_the_set_by_hash() {
        use kovan_core::workspace::BinaryChange;
        let pdf = |base: Option<&[u8]>, path: &str| BinaryChange {
            path: path.to_string(),
            base: base.map(Revision::of),
            bytes: vec![0x25, 0x50, 0xff, 0x00],
        };
        let set_with = |b: BinaryChange| ChangeSet {
            changes: vec![change(DocKey::Mindmap, None, "mindmap text")],
            binaries: vec![b],
            deletions: vec![],
        };
        let (_d, root) = library();
        let target = root.path().join("papers/new/new.pdf");

        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, [1u8, 2]).unwrap();
        match persist(&root, &mut ResearchWorkspace::new(), &set_with(pdf(Some(&[9u8]), "papers/new/new.pdf"))) {
            Err(StoreError::Conflict(c)) => assert_eq!(c[0].0, target),
            other => panic!("expected a conflict, got {other:?}"),
        }
        assert_eq!(std::fs::read(&target).unwrap(), [1u8, 2]);
        assert!(!root.mindmap_markdown().exists());
        std::fs::remove_dir_all(root.path().join("papers/new")).unwrap();

        for bad in ["../escape.pdf", "/abs.pdf", "papers//x.pdf"] {
            match persist(&root, &mut ResearchWorkspace::new(), &set_with(pdf(None, bad))) {
                Err(StoreError::Unplaced(_)) => {}
                other => panic!("{bad}: expected a refusal, got {other:?}"),
            }
        }
        assert!(!root.mindmap_markdown().exists() && !root.path().parent().unwrap().join("escape.pdf").exists());

        let set = set_with(pdf(None, "papers/new/new.pdf"));
        persist_until(&root, &mut ResearchWorkspace::new(), &set, StopAfter::Staging).unwrap();
        let journal = std::fs::read_dir(pending_dir(&root)).unwrap().next().unwrap().unwrap().path();
        let text = std::fs::read_to_string(journal).unwrap();
        assert!(text.contains("format = 2") && text.contains(&Revision::of(&[0x25, 0x50, 0xff, 0x00]).to_string()), "{text}");
        let reports = recover(&root).unwrap();
        match &reports[0].outcome {
            RecoveryOutcome::RolledForward(written) => assert_eq!(written.len(), 2),
            other => panic!("{other:?}"),
        }
        assert_eq!(std::fs::read(&target).unwrap(), [0x25, 0x50, 0xff, 0x00]);
        assert_clean(&root);

        std::fs::remove_dir_all(root.path().join("papers/new")).unwrap();
        std::fs::remove_file(root.mindmap_markdown()).unwrap();
        persist(&root, &mut ResearchWorkspace::new(), &set).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), [0x25, 0x50, 0xff, 0x00]);
        assert_eq!(std::fs::read_to_string(root.mindmap_markdown()).unwrap(), "mindmap text");
        assert_clean(&root);
    }

    /// Methodology (#2124, journal format 2): a change set writing one text
    /// file and deleting another. (1) The file to delete was changed since
    /// it was read: the whole set is refused, nothing written or deleted.
    /// (2) A crash after the journal: the format-2 journal has no `new` for
    /// the deletion; recovery rolls the text back, since it was not staged,
    /// and the file to delete is kept. (3) A crash after staging: recovery
    /// rolls forward, writing the text and deleting the file. (4) A
    /// deletion of a file already gone is skipped. (5) A format-1 journal
    /// (every entry has `new`) still recovers.
    ///
    /// Result (2026-12-16): passes.
    #[test]
    fn deletions_are_checked_journalled_and_recovered() {
        use kovan_core::workspace::DeleteChange;
        let (_d, root) = library();
        let gone = root.path().join("papers/p/old.md");
        let reset = || {
            std::fs::write(&gone, "old note").unwrap();
            match std::fs::remove_file(root.mindmap_markdown()) {
                Ok(()) | Err(_) => {}
            }
        };
        let set = |base: &str| ChangeSet {
            changes: vec![change(DocKey::Mindmap, None, "mindmap text")],
            binaries: vec![],
            deletions: vec![DeleteChange { path: "papers/p/old.md".into(), base: Revision::of(base.as_bytes()) }],
        };

        reset();
        match persist(&root, &mut ResearchWorkspace::new(), &set("what we read")) {
            Err(StoreError::Conflict(c)) => assert_eq!(c[0].0, gone),
            other => panic!("expected a conflict, got {other:?}"),
        }
        assert!(gone.exists() && !root.mindmap_markdown().exists());

        reset();
        persist_until(&root, &mut ResearchWorkspace::new(), &set("old note"), StopAfter::Journal).unwrap();
        let journal = std::fs::read_dir(pending_dir(&root)).unwrap().next().unwrap().unwrap().path();
        let text = std::fs::read_to_string(&journal).unwrap();
        assert!(text.contains("format = 2"), "{text}");
        assert_eq!(text.matches("new = ").count(), 1, "no `new` for the deletion: {text}");
        let reports = recover(&root).unwrap();
        assert!(matches!(reports[0].outcome, RecoveryOutcome::RolledBack(_)), "{reports:?}");
        assert!(gone.exists() && !root.mindmap_markdown().exists());

        reset();
        persist_until(&root, &mut ResearchWorkspace::new(), &set("old note"), StopAfter::Staging).unwrap();
        let reports = recover(&root).unwrap();
        match &reports[0].outcome {
            RecoveryOutcome::RolledForward(done) => assert_eq!(done.len(), 2),
            other => panic!("{other:?}"),
        }
        assert!(!gone.exists());
        assert_eq!(std::fs::read_to_string(root.mindmap_markdown()).unwrap(), "mindmap text");
        assert_clean(&root);

        std::fs::remove_file(root.mindmap_markdown()).unwrap();
        persist(&root, &mut ResearchWorkspace::new(), &set("old note")).unwrap();
        assert!(!gone.exists() && root.mindmap_markdown().exists(), "an already-deleted file is skipped");
        assert_clean(&root);

        // A format-1 journal: a crash after staging one text file.
        std::fs::remove_file(root.mindmap_markdown()).unwrap();
        persist_until(&root, &mut ResearchWorkspace::new(), &ChangeSet::of(vec![change(DocKey::Mindmap, None, "v1")]), StopAfter::Staging)
            .unwrap();
        let journal = std::fs::read_dir(pending_dir(&root)).unwrap().next().unwrap().unwrap().path();
        let v2 = std::fs::read_to_string(&journal).unwrap();
        std::fs::write(&journal, v2.replace("format = 2", "format = 1")).unwrap();
        let reports = recover(&root).unwrap();
        assert!(matches!(reports[0].outcome, RecoveryOutcome::RolledForward(_)), "{reports:?}");
        assert_eq!(std::fs::read_to_string(root.mindmap_markdown()).unwrap(), "v1");
        assert_clean(&root);
    }

    /// Crash after the first rename: the second is finished.
    #[test]
    fn a_crash_between_renames_rolls_forward() {
        let (_d, root) = library();
        let set = crash_set(&root);
        persist_until(&root, &mut ResearchWorkspace::new(), &set, StopAfter::Renames(1)).unwrap();
        assert_eq!(std::fs::read_to_string(root.paper_markdown("p")).unwrap(), "paper text");
        assert!(!root.mindmap_markdown().exists());
        let reports = recover(&root).unwrap();
        match &reports[0].outcome {
            RecoveryOutcome::RolledForward(written) => {
                assert_eq!(written, &vec![root.mindmap_markdown()])
            }
            other => panic!("{other:?}"),
        }
        assert_new(&root);
        assert_clean(&root);
    }

    /// Crash after every rename, before the journal went: done.
    #[test]
    fn a_crash_before_clearing_is_done() {
        let (_d, root) = library();
        let set = crash_set(&root);
        persist_until(&root, &mut ResearchWorkspace::new(), &set, StopAfter::Renames(2)).unwrap();
        let reports = recover(&root).unwrap();
        assert_eq!(reports[0].outcome, RecoveryOutcome::Done);
        assert_new(&root);
        assert_clean(&root);
    }

    /// Someone edited a target after the crash: neither state holds, so the
    /// journal stays and is reported, and nothing is touched.
    #[test]
    fn a_journal_matching_neither_state_is_left_in_place() {
        let (_d, root) = library();
        let set = crash_set(&root);
        persist_until(&root, &mut ResearchWorkspace::new(), &set, StopAfter::Journal).unwrap();
        std::fs::write(root.paper_markdown("p"), "edited by hand").unwrap();
        let reports = recover(&root).unwrap();
        assert!(matches!(reports[0].outcome, RecoveryOutcome::LeftInPlace(_)));
        assert_eq!(std::fs::read_to_string(root.paper_markdown("p")).unwrap(), "edited by hand");
        assert!(reports[0].journal.exists());
    }

    /// The next persist after a crash recovers first and writes nothing,
    /// so its caller re-reads; the one after that goes through.
    #[test]
    fn a_persist_after_a_crash_recovers_first() {
        let (_d, root) = library();
        let set = crash_set(&root);
        persist_until(&root, &mut ResearchWorkspace::new(), &set, StopAfter::Staging).unwrap();
        let next = ChangeSet::of(vec![change(DocKey::Paper("p".into()), Some("paper text"), "again")]);
        match persist(&root, &mut ResearchWorkspace::new(), &next) {
            Err(StoreError::Recovered(r)) => assert_eq!(r.len(), 1),
            other => panic!("expected Recovered, got {other:?}"),
        }
        assert_new(&root);
        persist(&root, &mut ResearchWorkspace::new(), &next).unwrap();
        assert_eq!(std::fs::read_to_string(root.paper_markdown("p")).unwrap(), "again");
        assert_clean(&root);
    }

    #[test]
    fn recovery_is_described_in_one_line() {
        assert_eq!(describe_recovery(&[]), None);
        let (_d, root) = library();
        let set = crash_set(&root);
        persist_until(&root, &mut ResearchWorkspace::new(), &set, StopAfter::Staging).unwrap();
        let line = describe_recovery(&recover(&root).unwrap()).unwrap();
        assert_eq!(line, "finished an interrupted save (2 file(s))");
    }
}
