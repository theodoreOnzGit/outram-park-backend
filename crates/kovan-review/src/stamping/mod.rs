//! **Signed review stamps from desktop kovan** (GitHub #770, #762, #765):
//! the GUI-free layer the stamp dialog calls. Plain functions over a
//! workspace folder, no egui, safe to run on a worker thread.
//!
//! ```text
//!   prepare_stamp(root, function, by) ──> StampContext (the wizard's
//!        │   applicability and prefilled answers; the same refusals)
//!   draft_stamp(root, request) ──> ReviewEntry (unsigned)
//!        │   gathers: kovan.toml (refreshed in memory), HEAD, Cargo.lock,
//!        │   callee hashes, git's test authorship,
//!        │   the change's authorship (authorship.rs) ── pure part: kovan_common::review::draft
//!        v
//!   UnlockedKey::sign_review (the human, with their passphrase)
//!        v
//!   write_review(root, &entry, comments) ──> <folder>/review.md (spliced)
//!                                            ── pure part: kovan_common::review::review_md_write
//!   register_key(root, &key_file, …) ──> kovan_root.toml (appended text)
//!                                            ── pure part: kovan_common::review::root_append
//!   stamp_states(root) ──> Vec<StampState> for kovan-web's Facts::new
//!                          (states.rs: GitFacts from git, engine::evaluate)
//! ```
//!
//! **After a squash or rebase** (GitHub #838) the commits the stamps certify
//! are gone from the branch: [`reanchor`] re-signs a module's unchanged
//! reviews at `HEAD` in one sign-off, carrying each checklist over.
//!
//! The dialog's state machine (steps, form checks, worker jobs) is
//! [`flow`]; its drawing is `app/stamp_dialog.rs` (GUI feature).
//!
//! **The need-you queue and commit-and-push** (GitHub #771, #740 U1/U5):
//! [`queue`] builds the ⚑ rows from the engine's verdict and git
//! ([`new_code`] folds new functions per commit, [`authorship`] reads the
//! trailers), [`relocate`] acknowledges moves and records deletions,
//! [`recent`] lists the last places reviewed, and [`commit_push`] commits
//! only the files kovan wrote and pushes them, never to `main`. The
//! drawing is `app/need_you_view.rs`.
//!
//! # Reused, not rewritten
//!
//! - `kovan.toml` reading and the rust-analyzer-free refresh:
//!   [`kovan_common::review::index::FolderIndex`],
//!   [`kovan_common::code_index::refresh::refresh_folder`] and
//!   [`kovan_common::code_index::refresh::all_claims`];
//! - `review.md` parsing: [`kovan_common::review::review_md::parse_review_md`];
//! - git: [`git`] (`git`, `rev_parse`, `show`,
//!   `is_dirty`), the `Cargo.lock` hash as `kovan-cli test` takes it
//!   ([`kovan_common::review::hash::sha256_tagged`] of the file);
//! - file discovery: `kovan_discovery::discover` (honours `.gitignore`,
//!   skips hidden folders), as `commands::test_evidence` does.
//!
//! # The index is refreshed in memory, never written
//!
//! Every function's `hash`/`doc_hash` is recomputed from the working tree
//! with the `syn` hasher before anything is drafted or judged, so an edit
//! that was not re-indexed still shows (an edited function is marked
//! `index_out_of_date`). Nothing here writes `kovan.toml`: that is
//! `kovan-cli index`'s job.
//!
//! # AI agents never stamp
//!
//! Agents write **unsigned justifications** instead ([`justify`], GitHub
//! #1019, `kovan-cli review justify`), which never count as review.
//! Nothing here signs. [`write_review`] refuses an unsigned review, and a
//! signature needs a key unlocked by its human owner's passphrase.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kovan_common::artifact::relation::RelationRecord;
use kovan_common::code_index::refresh::{all_claims, refresh_folder};
use kovan_common::review::draft::{draft_needs_fix, draft_review, DraftError, DraftInput};
use kovan_common::review::hash::sha256_tagged;
use kovan_common::review::index::{FolderIndex, FunctionIndex};
use kovan_common::review::review_md::{parse_review_md, NeedsFixEntry, ReviewDocument, ReviewEntry};
use kovan_common::review::review_md_write::{upsert_needs_fix, upsert_review};
use kovan_common::review::root::{ReviewRoot, Reviewer};
use kovan_common::review::root_append::{
    append_reviewer, append_reviewer_key, declare_founder, founding_reviewer, is_bare_key,
    unadmitted_reviewer,
};
use kovan_common::review::signed_at::{date_of, now_local};
use kovan_common::review::signing::keystore::KeyFile;
use kovan_common::review::types::ChangeAuthorship;
use kovan_common::review::wizard::{vv_case_author_prefill, Applicability, ReviewWizard};

pub mod git;
mod git_batch;
mod message_store;
mod hash_store;

pub mod authorship;
pub mod carry_forward;
pub mod commit_push;
pub mod context;
/// Concept links, the finder, formulas and concept areas (#770, #810).
pub mod concepts;
pub mod flow;
/// Agent justifications, unsigned (GitHub #1019).
pub mod justify;
/// The "Signing key" window: lock state, auto-lock, export and import
/// (GitHub #1020).
pub mod key_panel;
pub mod new_code;
/// Organisations and separation attestations (GitHub #810).
pub mod organisations;
pub mod queue;
pub mod recent;
/// Re-confirming an inherited-stale review (#770, #740).
pub mod reanchor;
pub mod refresh;
pub mod user_management;
pub mod reanchor_flow;
pub mod reconfirm;
pub mod relocate;
pub mod review_mode;
mod states;
pub mod ws_cache;

pub use context::KovanContext;
pub use states::{
    crates_needing_test, evaluate_loaded, evaluate_loaded_shared, evaluate_loaded_with, evaluate_workspace, evaluate_workspace_with, git_facts, stamp_states,
    stamp_states_in, stamp_states_timed, stamp_states_timed_in, RefreshTimings, WorkspaceEvaluation,
};

/// `review.md`.
pub const REVIEW_MD: &str = "review.md";
/// `kovan.toml`.
pub const KOVAN_TOML: &str = "kovan.toml";
/// `kovan_root.toml`.
pub const ROOT_FILE: &str = "kovan_root.toml";

/// One folder's `review.md` as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewMdFile {
    pub text: String,
    pub doc: ReviewDocument,
}

/// The workspace as the stamp dialog sees it.
#[derive(Debug, Clone)]
pub struct Workspace {
    pub root: PathBuf,
    /// `HEAD`, or empty when there is no commit (or no git).
    pub head: String,
    /// Every code-folder `kovan.toml`, refreshed from the working tree.
    /// Shared with the workspace cache, not copied (GitHub #2060).
    pub indexes: Vec<std::sync::Arc<FolderIndex>>,
    /// Workspace-relative folder -> its `review.md` (shared, as `indexes`).
    pub reviews: BTreeMap<String, std::sync::Arc<ReviewMdFile>>,
    /// `kovan_root.toml`'s review sections (empty when there is none).
    pub review_root: ReviewRoot,
    /// The caches this workspace was loaded with, and that everything
    /// computed from it keeps its answers in (#2096).
    pub(crate) ctx: KovanContext,
}

/// Workspace-relative, `/`-separated.
fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default()
}

/// `dir/name`, or `name` for the workspace folder itself.
pub(crate) fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// The names of the `.rs` files directly in `dir` (workspace-relative).
fn rust_file_names(root: &Path, dir: &str) -> BTreeSet<String> {
    let Ok(rd) = std::fs::read_dir(root.join(dir)) else {
        return BTreeSet::new();
    };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("rs") && p.is_file())
        .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
        .collect()
}

/// The `.rs` files directly in `dir` (workspace-relative), by file name.
fn rust_files(root: &Path, dir: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(rd) = std::fs::read_dir(root.join(dir)) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) == Some("rs") && p.is_file() {
            if let (Some(name), Ok(text)) = (
                p.file_name().and_then(|n| n.to_str()),
                std::fs::read_to_string(&p),
            ) {
                out.insert(name.to_string(), text);
            }
        }
    }
    out
}

/// Read the workspace (module doc): every `review.md`, every code-folder
/// `kovan.toml` written for its own folder (refreshed in memory), and
/// `kovan_root.toml`. `Err` only when `kovan_root.toml` exists and does not
/// parse (the registry cannot be built then).
pub fn load_workspace(root: &Path) -> Result<Workspace, String> {
    load_workspace_in(&KovanContext::shared(), root)
}

/// [`load_workspace`] with the caches of `ctx` (#2096): a caller that owns
/// its context, and every test, loads through this.
pub fn load_workspace_in(ctx: &KovanContext, root: &Path) -> Result<Workspace, String> {
    load_workspace_timed_in(ctx, root).map(|(ws, _)| ws)
}

/// Drop every answer this process keeps for `root`, as a new kovan run
/// starts (tests: the brute-force reference, GitHub #2061). The on-disk
/// stores are read again; they are keyed by content and commit.
#[cfg(test)]
pub(crate) fn forget_everything(root: &Path) {
    forget_everything_in(&KovanContext::shared(), root);
}

/// [`forget_everything`] in `ctx`.
#[cfg(test)]
pub(crate) fn forget_everything_in(ctx: &KovanContext, root: &Path) {
    ws_cache::forget_in(ctx, root);
    git_batch::forget(ctx, root);
    states::forget_kept(ctx, root);
    hash_store::forget(ctx, root);
    message_store::forget(ctx, root);
}

/// How long a [`load_workspace`] took, by phase (GitHub #1018).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadPhases {
    /// The walk, the `review.md` reads and the cache checks.
    pub cache_check: std::time::Duration,
    /// Refreshing the folders the cache could not reuse.
    pub folder_refresh: std::time::Duration,
    /// How many folders were refreshed.
    pub folders_refreshed: usize,
    /// Copying the workspace cache in and storing it back
    /// ([`ws_cache::take`], [`ws_cache::put`]; GitHub #1023, the part of a
    /// load the two phases above leave out).
    pub cache_copy: std::time::Duration,
}

/// At most this many threads refresh folders in one load (GitHub #2060).
/// Each new thread can take a glibc malloc arena of its own, and arenas
/// are never given back to the system: with `cores - 2` threads on every
/// cold load the kovan process kept growing on a 16 GB machine. Two keep
/// most of the speed-up (one thread: 14.1 s for 801 folders, 2026-10-13).
const MAX_REFRESH_THREADS: usize = 2;

/// [`load_workspace`], with its phases timed.
pub fn load_workspace_timed(root: &Path) -> Result<(Workspace, LoadPhases), String> {
    load_workspace_timed_in(&KovanContext::shared(), root)
}

/// [`load_workspace_timed`] with the caches of `ctx`.
pub fn load_workspace_timed_in(ctx: &KovanContext, root: &Path) -> Result<(Workspace, LoadPhases), String> {
    let clock = std::time::Instant::now();
    let mut cache = ws_cache::take(ctx, root);
    let copied = clock.elapsed();
    let ws = load_workspace_with(ctx, root, &mut cache);
    let mut phases = LoadPhases {
        cache_check: cache.phases.0,
        folder_refresh: cache.phases.1,
        folders_refreshed: cache.refreshed_last,
        cache_copy: copied,
    };
    let clock = std::time::Instant::now();
    ws_cache::put(ctx, root, cache);
    phases.cache_copy += clock.elapsed();
    ws.map(|w| (w, phases))
}

/// [`load_workspace`] computing everything, the cache neither read nor
/// written: what the cache is checked against.
///
/// The workspace carries the shared context, as before #2096: only the
/// load itself is uncached.
pub fn load_workspace_uncached(root: &Path) -> Result<Workspace, String> {
    load_workspace_with(&KovanContext::shared(), root, &mut ws_cache::RootCache::default())
}

/// [`load_workspace`] over `cache`: a `review.md` or a folder whose inputs
/// are unchanged is taken from it ([`ws_cache`]); everything else is read
/// and refreshed, and stored back.
fn load_workspace_with(ctx: &KovanContext, root: &Path, cache: &mut ws_cache::RootCache) -> Result<Workspace, String> {
    let started = std::time::Instant::now();
    let head = git::rev_parse(root, "HEAD").unwrap_or_default();
    let now = std::time::SystemTime::now();
    // One walk for both file kinds.
    let found = kovan_discovery::discover(root, &["md", "toml"]);
    let named = |p: &Path, name: &str| p.file_name().and_then(|f| f.to_str()) == Some(name);
    let mut reviews = BTreeMap::new();
    let mut kept_reviews = BTreeMap::new();
    for p in found.iter().filter(|p| named(p, REVIEW_MD)) {
        let dir = p.parent().map(|d| rel(root, d)).unwrap_or_default();
        let entry = match cache.reviews.remove(&dir) {
            Some(c) if c.seen.still(p, c.cached_at) => c,
            _ => {
                let Ok(text) = std::fs::read_to_string(p) else {
                    continue;
                };
                let doc = parse_review_md(&text);
                std::sync::Arc::new(ws_cache::CachedReview {
                    seen: ws_cache::Seen::of(p, &text),
                    cached_at: now,
                    file: std::sync::Arc::new(ReviewMdFile { text, doc }),
                })
            }
        };
        reviews.insert(dir.clone(), std::sync::Arc::clone(&entry.file));
        kept_reviews.insert(dir, entry);
    }
    cache.reviews = kept_reviews;
    let by_path: BTreeMap<String, ReviewDocument> = reviews
        .iter()
        .map(|(d, f)| (join(d, REVIEW_MD), f.doc.clone()))
        .collect();
    let claims = all_claims(&by_path);
    let mint = if head.is_empty() {
        "none"
    } else {
        head.as_str()
    };
    // Folders in walk order: reused from the cache, or to refresh.
    enum Slot {
        Cached(std::sync::Arc<ws_cache::CachedFolder>),
        Refresh,
    }
    let mut dirs: Vec<(String, PathBuf, Slot)> = Vec::new();
    for p in found.iter().filter(|p| named(p, KOVAN_TOML)) {
        let dir = p.parent().map(|d| rel(root, d)).unwrap_or_default();
        let names = rust_file_names(root, &dir);
        let review = reviews.get(&dir).map(|f| ws_cache::text_hash(&f.text));
        let slot = match cache.folders.remove(&dir) {
            Some(c) if c.valid(root, &dir, &names, review, &claims, &head) => Slot::Cached(c),
            _ => Slot::Refresh,
        };
        dirs.push((dir, p.clone(), slot));
    }
    // Refreshing parses every `.rs` file of a folder: by far the slowest
    // step (measured 2026-10-13 on this workspace, 801 folders: 14.1 s on
    // one thread, 2.5 s shared out). Folders are independent, so those the
    // cache does not hold are shared out over the cores, two left free for
    // the machine's user.
    let todo: Vec<(&str, &Path)> = dirs
        .iter()
        .filter(|(_, _, s)| matches!(s, Slot::Refresh))
        .map(|(d, p, _)| (d.as_str(), p.as_path()))
        .collect();
    cache.refreshed_last = todo.len();
    let checked = std::time::Instant::now();
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get().saturating_sub(2))
        .clamp(1, MAX_REFRESH_THREADS);
    let per = todo.len().div_ceil(threads).max(1);
    let refresh = |part: &[(&str, &Path)]| -> Vec<Option<ws_cache::CachedFolder>> {
        part.iter()
            .map(|(dir, toml_path)| {
                let text = std::fs::read_to_string(toml_path).ok()?;
                // The tracked file merged with its derived cache (#1778).
                let derived_path = root.join(kovan_common::code_index::derived::derived_rel(dir));
                let derived_text = std::fs::read_to_string(&derived_path).ok();
                let fi = kovan_common::code_index::derived::load(root, &text).ok()?;
                if fi.dir != *dir {
                    return None; // a fixture or a copy, not this folder's index
                }
                let files = rust_files(root, dir);
                let review = reviews.get(*dir);
                let fresh =
                    refresh_folder(&fi.krate, &fi.dir, Some(&fi), &files, review.map(|f| &f.doc), &claims, mint).0;
                let prior_ids: BTreeSet<String> = fi.functions().map(|(_, f)| f.id.clone()).collect();
                let relevant = ws_cache::CachedFolder::relevant(dir, &prior_ids, &fresh, &claims);
                // An id that neither the previous index nor a claim gave
                // was minted with HEAD.
                let minted = fresh
                    .functions()
                    .any(|(_, f)| !prior_ids.contains(&f.id) && !relevant.iter().any(|c| c.id == f.id));
                Some(ws_cache::CachedFolder {
                    cached_at: now,
                    toml: ws_cache::Seen::of(toml_path, &text),
                    derived: derived_text.map(|t| ws_cache::Seen::of(&derived_path, &t)),
                    files: files
                        .iter()
                        .map(|(n, t)| (n.clone(), ws_cache::Seen::of(&root.join(dir).join(n), t)))
                        .collect(),
                    review: review.map(|f| ws_cache::text_hash(&f.text)),
                    claims: relevant,
                    head: minted.then(|| head.clone()),
                    prior_ids,
                    fresh: std::sync::Arc::new(fresh),
                })
            })
            .collect()
    };
    let mut refreshed: std::collections::VecDeque<Option<std::sync::Arc<ws_cache::CachedFolder>>> = std::thread::scope(|scope| {
        let handles: Vec<_> = todo.chunks(per).map(|part| scope.spawn(|| refresh(part))).collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("a folder refresh does not panic"))
            .map(|e| e.map(std::sync::Arc::new))
            .collect()
    });
    cache.phases = (checked - started, checked.elapsed());
    let mut indexes = Vec::new();
    let mut kept = BTreeMap::new();
    for (dir, _, slot) in dirs {
        let entry = match slot {
            Slot::Cached(c) => Some(c),
            Slot::Refresh => refreshed.pop_front().flatten(),
        };
        if let Some(e) = entry {
            indexes.push(std::sync::Arc::clone(&e.fresh));
            kept.insert(dir, e);
        }
    }
    cache.folders = kept;
    let root_path = root.join(ROOT_FILE);
    let review_root = match std::fs::read_to_string(&root_path) {
        Ok(t) => ReviewRoot::parse(&t).map_err(|e| e.to_string())?,
        Err(_) => ReviewRoot::default(),
    };
    Ok(Workspace {
        root: root.to_path_buf(),
        head,
        indexes,
        reviews,
        review_root,
        ctx: ctx.clone(),
    })
}

impl Workspace {
    /// The function `function` names: an `fn:` id, or a call-graph id
    /// (`file.rs::Type::f#2`, what kovan-web uses). Returns its folder
    /// index, file name and entry.
    pub fn find(&self, function: &str) -> Option<(&FolderIndex, &str, &FunctionIndex)> {
        self.indexes.iter().find_map(|idx| {
            let idx: &FolderIndex = idx;
            idx.functions()
                .find(|(file, f)| f.id == function || call_graph_id(idx, file, f) == function)
                .map(|(file, f)| (idx, file, f))
        })
    }

    /// Function id -> its index hash now, over every folder.
    pub fn hashes(&self) -> BTreeMap<String, String> {
        self.indexes
            .iter()
            .flat_map(|i| i.functions().map(|(_, f)| (f.id.clone(), f.hash.clone())))
            .collect()
    }
}

/// The call-graph id of an index entry: `<file path>::<qual>` (the
/// index's `qual` is the call graph's id without the file prefix, `#k`
/// kept: `kovan_common::code_index::folders`).
pub fn call_graph_id(idx: &FolderIndex, file: &str, f: &FunctionIndex) -> String {
    format!("{}::{}", idx.file_path(file), f.qual)
}

/// `sha256:` of `<root>/Cargo.lock`, as `kovan-cli test` records it; `None`
/// when there is no lock file. See [`lock_bytes_hash`] for line endings.
pub fn cargo_lock_hash(root: &Path) -> Option<String> {
    std::fs::read(root.join("Cargo.lock"))
        .ok()
        .map(|b| lock_bytes_hash(&b))
}

/// `sha256:` of a `Cargo.lock`'s bytes with every CRLF pair read as LF, as
/// source files are hashed ([`kovan_common::code_index::links::text_hash`]).
/// A Windows checkout with `core.autocrlf = true` holds the committed lock
/// with CRLF; hashing it raw made every review stamped on Linux read
/// "pending workspace test" there (kovan CI, Windows runner, 2026-10-22).
/// A lock with no CRLF hashes exactly as before, so recorded stamps and
/// test runs stay valid.
pub fn lock_bytes_hash(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => kovan_common::code_index::links::text_hash(text),
        Err(_) => sha256_tagged(bytes),
    }
}

/// What the reviewer chose in the dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StampRequest {
    /// An `fn:` id or a call-graph id.
    pub function: String,
    /// The reviewer id; must be the signing key's reviewer.
    pub by: String,
    /// Wizard answers by question key.
    pub checklist: BTreeMap<String, String>,
    /// The reviewed change's authorship; `None` fills it from git's
    /// commit trailers ([`authorship::change_authorship`], #771).
    pub authorship: Option<ChangeAuthorship>,
    pub no_concept: Option<String>,
    pub relations: Vec<RelationRecord>,
    /// The reviewer's `[[reviewer.separation]]` attestation the review
    /// relies on for rung 5 (GitHub #810); `None` by default. Signed into
    /// the stamp (v3 bytes).
    pub separation_attestation: Option<String>,
}

/// A drafted, unsigned stamp and where it will be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftedStamp {
    pub entry: ReviewEntry,
    /// The folder's `review.md` (absolute).
    pub review_md: PathBuf,
    /// The function's call-graph id (kovan-web's key).
    pub call_graph_id: String,
}

/// The function `function` names in `ws`, checked for stamping at
/// `HEAD`: refused when there is no commit, the function is not indexed,
/// its file differs from `HEAD` (the stamp certifies `HEAD`), or the
/// index's hash is not the hash of the function at `HEAD`.
fn locate<'w>(
    root: &Path,
    ws: &'w Workspace,
    function: &str,
) -> Result<(&'w FolderIndex, &'w str, &'w FunctionIndex), String> {
    if ws.head.is_empty() {
        return Err("no commit: a stamp certifies a commit".into());
    }
    let (idx, file, f) = ws
        .find(function)
        .ok_or_else(|| format!("{function} is not in any kovan.toml (run kovan-cli index)"))?;
    let path = idx.file_path(file);
    if git::is_dirty(root, &path)? {
        return Err(format!(
            "{path} has changes not committed: a stamp certifies HEAD, commit first"
        ));
    }
    let at_head = states::fn_at(&mut git_batch::GitBatch::new_in(root, ws.ctx.clone()), &ws.head, &path, &f.qual).map(|h| h.hashes.hash);
    if at_head.as_deref() != Some(f.hash.as_str()) {
        return Err(format!(
            "{path}::{}: the index hash is not the function's hash at HEAD",
            f.qual
        ));
    }
    Ok((idx, file, f))
}

/// What the stamp dialog needs before the wizard is shown (GitHub #770):
/// which questions apply, and the starting answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StampContext {
    /// The function's `fn:` id.
    pub fn_id: String,
    /// Its call-graph id (kovan-web's key).
    pub call_graph_id: String,
    /// `file.rs::qual`, workspace-relative.
    pub path: String,
    /// The folder's `review.md`, workspace-relative.
    pub review_md: String,
    /// The wizard's applicability, exactly as [`draft_stamp`] will judge
    /// it (`physical_interface` from the index; a `units_documented` answer
    /// also turns it on there, as in [`kovan_common::review::draft`]).
    pub applicability: Applicability,
    /// The starting answers: this reviewer's previous answers still valid
    /// ([`ReviewWizard::prefill`]), plus `vv_case_author` from git
    /// ([`vv_case_author_prefill`]) when not answered before, plus, for a
    /// test function, its "this is a test" answers
    /// ([`kovan_common::review::wizard::test_function_prefill`]).
    pub answers: BTreeMap<String, String>,
    /// This reviewer already has a review of the function (it is replaced).
    pub restamp: bool,
    /// Added 2026-10-13 (maintainer: "for comments previously written in
    /// review.md, I want it autofilled as well"): the comments under this
    /// reviewer's previous review, as written; empty when there is none.
    /// The wizard's comments box starts from them, since a re-stamp
    /// replaces the entry and its comments together.
    pub previous_comments: String,
    /// Added 2026-10-10 (#770, #740 decision 7): the function's hash when
    /// the wizard opened. Signing refuses when the drafted hash differs
    /// (the code changed while it was being reviewed).
    pub hash: String,
    /// Added 2026-11-01 (GitHub #1106): the names of the callees (and types
    /// and constants used) without a valid stamp. Empty: the stamp will be
    /// valid. Otherwise it is written all the same and reads tentative
    /// until everything underneath is valid; the dialog says so.
    pub tentative_on: Vec<String>,
    /// Added 2026-10-10 (#770, #760 q11): the starting no-concept reason,
    /// this reviewer's previous one, else "upstream control flow / solver
    /// structure" for a confirmed port
    /// ([`review_mode::prefill::no_concept_prefill`]).
    pub no_concept: Option<String>,
    /// Added 2026-10-10 (#770, #760 q11): the architecture node suggested
    /// as a `part_of` relation, off until the reviewer accepts it
    /// ([`review_mode::prefill::suggest_architecture`]).
    pub suggested_architecture: Option<RelationRecord>,
    /// Added 2026-10-10 (#770, #740 decision 11): the concept this
    /// reviewer's previous review links (`implements`), the wizard's
    /// starting link.
    pub concept: Option<String>,
    /// Added 2026-10-10 (#770): the concept finder's candidates, the
    /// standard tree with seeded ones marked, then the workspace's own
    /// topics and projects ([`concepts::candidates`]).
    pub concepts: Vec<concepts::ConceptChoice>,
    /// Added 2026-12-07 (GitHub #2065): `Some(generator line)` when the
    /// callees this stamp records were found STRUCTURALLY (the default
    /// index: syn, by name and path) rather than by the semantic index. The
    /// dialog says so; the stamp is signed the same way and a later semantic
    /// validation that resolves them differently reads it as changed
    /// ("callees resolve differently"), never silently. `None`: semantic,
    /// or no provenance recorded.
    pub callees_from: Option<String>,
}

/// The wizard's applicability for function `f` of folder `idx` at `HEAD`,
/// as [`draft_stamp`] judges it, and git's messages on the reaching tests.
fn applicability_for(
    root: &Path,
    ws: &Workspace,
    idx: &FolderIndex,
    f: &FunctionIndex,
) -> (Applicability, Vec<String>) {
    let folder = ws.reviews.get(&idx.dir);
    let mut msgs = states::MessageCache::new();
    let tests = states::tests_at(&mut git_batch::GitBatch::new_in(root, ws.ctx.clone()), &ws.head, &idx.dir, &f.id, &mut msgs);
    let applicability = Applicability {
        is_port: folder
            .and_then(|m| m.doc.upstream())
            .is_some_and(|u| u.is_port),
        physical_interface: f.physical_interface,
        is_test: f.test,
        tests: tests.as_ref().map(|t| t.authorship()).unwrap_or_default(),
        shape: f.shape,
        hand_written_vv: false,
    };
    let messages = tests
        .map(|t| t.commit_messages.into_values().flatten().collect())
        .unwrap_or_default();
    (applicability, messages)
}

/// Check that `function` can be stamped by `by` at `HEAD` now and gather
/// the wizard's context ([`StampContext`]). Refused for every reason
/// [`draft_stamp`] refuses before the answers matter (no commit, not
/// indexed, uncommitted changes in its file, index hash not the hash at
/// `HEAD`, index entry out of date, a callee with no hash), with the same
/// messages. ~~and (added 2026-10-10, #740: "bottom-up is an enforced
/// rule") while a workspace callee has no standing stamp (valid or pending
/// a workspace test, corrected 2026-10-29)~~ **CORRECTED
/// 2026-11-01** (GitHub #1106, maintainer: "stamp functions without
/// reviewing the underlying functions"): a callee without a valid stamp no
/// longer refuses the stamp; it is listed in
/// [`StampContext::tentative_on`], and the stamp reads tentative until
/// everything underneath is valid ([`review_mode::blockers_of`]).
/// Reads git and ~~runs the staleness engine~~ (CHANGED 2026-12-06,
/// #2061) reuses the whole-workspace evaluation the state refresh kept
/// ([`evaluate_loaded_shared`]), running the engine only when the
/// workspace changed since; call it off the UI thread.
pub fn prepare_stamp(root: &Path, function: &str, by: &str) -> Result<StampContext, String> {
    prepare_stamp_in(&KovanContext::shared(), root, function, by)
}

/// [`prepare_stamp`] with the caches of `ctx` (#2096).
pub fn prepare_stamp_in(ctx: &KovanContext, root: &Path, function: &str, by: &str) -> Result<StampContext, String> {
    let ws = load_workspace_in(ctx, root)?;
    let (idx, file, f) = locate(root, &ws, function)?;
    let path = format!("{}::{}", idx.file_path(file), f.qual);
    if f.index_out_of_date {
        return Err(DraftError::IndexOutOfDate { path }.to_string());
    }
    let hashes = ws.hashes();
    if let Some(c) = f.depends_on().find(|c| !hashes.contains_key(*c)) {
        return Err(DraftError::MissingCalleeHash(c.clone()).to_string());
    }
    // ~~`review_mode::Snapshot::load(root)`: a second workspace load and a
    // whole-workspace evaluation for one function's blockers~~ CHANGED
    // (#2061): the evaluation the state refresh kept, when the workspace
    // is the one it was made from.
    let snap = review_mode::Snapshot {
        we: evaluate_loaded_shared(root, &ws),
        ws: ws.clone(),
    };
    let mut tentative_on: Vec<String> = review_mode::blockers_of(&snap, &f.id)
        .into_iter()
        .map(|(_, n)| n)
        .collect();
    // By name, so the dialog's list does not follow the ids' order.
    tentative_on.sort();
    let folder = ws.reviews.get(&idx.dir);
    let (applicability, messages) = applicability_for(root, &ws, idx, f);
    let previous = folder.and_then(|m| {
        m.doc
            .reviews()
            .find(|r| r.function_id() == f.id && r.review.by == by)
    });
    let wizard = ReviewWizard::embedded();
    let mut answers = previous
        .map(|r| wizard.prefill(&r.review.checklist, applicability))
        .unwrap_or_default();
    if let Some(a) = vv_case_author_prefill(&messages) {
        answers
            .entry("vv_case_author".to_string())
            .or_insert_with(|| a.to_string());
    }
    // A test function (or a type or constant that exists only for tests,
    // #843) starts with its "this is a test" answers (maintainer,
    // 2026-10-12); a previous answer is kept.
    if applicability.is_test {
        for (q, o) in kovan_common::review::wizard::test_prefill_for(applicability) {
            answers.entry(q.to_string()).or_insert_with(|| o.to_string());
        }
    }
    // Rung 4's "do the tests that reach this pass?" starts from the last
    // recorded full test run (#855): every reaching test passed in it. The
    // question is asked only once the validation case is said to be
    // hand-written, and the reviewer signs what is chosen.
    if !f.reached_by.is_empty()
        && idx.test_run.as_ref().is_some_and(|run| {
            run.suite == kovan_common::review::index::Suite::Full
                && f.reached_by.iter().all(|t| run.passed.contains(t))
        })
    {
        answers
            .entry("rung4_tests_pass".to_string())
            .or_insert_with(|| "all_pass".to_string());
    }
    let upstream = folder.and_then(|m| m.doc.upstream());
    let architectures = ws
        .reviews
        .values()
        .flat_map(|m| m.doc.architectures());
    Ok(StampContext {
        fn_id: f.id.clone(),
        call_graph_id: call_graph_id(idx, file, f),
        path,
        review_md: join(&idx.dir, REVIEW_MD),
        applicability,
        answers,
        restamp: previous.is_some(),
        previous_comments: folder
            .map(|m| review_mode::section::function_sections(&m.text, &f.id))
            .unwrap_or_default()
            .into_iter()
            .find(|s| s.kind == review_mode::section::SectionKind::Review && s.by == by)
            .map(|s| s.comments)
            .unwrap_or_default(),
        hash: f.hash.clone(),
        tentative_on,
        callees_from: match crate::commands::index::read_index_backend(root) {
            Some(b) if b.structural() => Some(b.generator),
            _ => None,
        },
        no_concept: review_mode::prefill::no_concept_prefill(
            previous.and_then(|r| r.review.no_concept.as_deref()),
            applicability.is_port,
        ),
        suggested_architecture: review_mode::prefill::suggest_architecture(
            &f.id,
            upstream,
            architectures,
        ),
        concept: previous.and_then(|r| concepts::linked_concepts(&r.relations).into_iter().next()),
        concepts: concepts::candidates(&idx.krate, &idx.file_path(file), concepts::workspace_concepts(root)),
    })
}

/// Draft the stamp for `req` at `HEAD` (module doc). Refused when there is
/// no commit, the function is not indexed, its file differs from `HEAD`
/// (the stamp certifies `HEAD`), the index's hash is not the hash of the
/// function at `HEAD`, the pure draft refuses
/// ([`kovan_common::review::draft::DraftError`]), or (#810) the request
/// names a separation attestation the reviewer does not have.
pub fn draft_stamp(root: &Path, req: &StampRequest) -> Result<DraftedStamp, String> {
    draft_stamp_loaded(root, &load_workspace(root)?, req)
}

/// [`draft_stamp`] over a workspace already loaded, so a batch (a module's
/// re-anchor, [`reanchor`]) loads it once. `ws` must be as loaded now: the
/// same refusals apply.
pub(crate) fn draft_stamp_loaded(
    root: &Path,
    ws: &Workspace,
    req: &StampRequest,
) -> Result<DraftedStamp, String> {
    let (idx, file, f) = locate(root, ws, &req.function)?;
    let path = idx.file_path(file);
    let hashes = ws.hashes();
    let folder = ws.reviews.get(&idx.dir);
    let previous = folder.and_then(|m| {
        m.doc
            .reviews()
            .find(|r| r.function_id() == f.id && r.review.by == req.by)
            .map(|r| r.kovan.clone())
    });
    let now = now_local();
    let mut msgs = states::MessageCache::new();
    let tests = states::tests_at(&mut git_batch::GitBatch::new_in(root, ws.ctx.clone()), &ws.head, &idx.dir, &f.id, &mut msgs)
        .map(|t| t.authorship())
        .unwrap_or_default();
    // The reviewed change's authorship, from the commit trailers (#771,
    // #764): since this reviewer's previous review, else all of it.
    let since = folder.and_then(|m| {
        m.doc
            .reviews()
            .find(|r| r.function_id() == f.id && r.review.by == req.by)
            .map(|r| r.review.commit.clone())
    });
    let authorship = req.authorship.clone().or_else(|| {
        authorship::change_authorship(root, &ws.head, &path, f.lines, since.as_deref())
    });
    let input = DraftInput {
        function: f.clone(),
        file: path,
        callee_hashes: f
            .depends_on()
            .filter_map(|c| hashes.get(c).map(|h| (c.clone(), h.clone())))
            .collect(),
        by: req.by.clone(),
        date: date_of(&now).unwrap_or_default(),
        now,
        commit: ws.head.clone(),
        cargo_lock: cargo_lock_hash(root),
        checklist: req.checklist.clone(),
        tests,
        is_port: folder
            .and_then(|m| m.doc.upstream())
            .is_some_and(|u| u.is_port),
        authorship,
        no_concept: req.no_concept.clone(),
        relations: req.relations.clone(),
        previous,
    };
    let mut entry = draft_review(&input).map_err(|e| e.to_string())?;
    if let Some(id) = &req.separation_attestation {
        let own = ws
            .review_root
            .reviewer(&req.by)
            .is_some_and(|r| r.separations.iter().any(|a| &a.id == id));
        if !own {
            return Err(format!(
                "{} has no separation attestation {id:?} in {ROOT_FILE}",
                req.by
            ));
        }
        entry.review.separation_attestation = Some(id.clone());
    }
    Ok(DraftedStamp {
        entry,
        review_md: root.join(join(&idx.dir, REVIEW_MD)),
        call_graph_id: call_graph_id(idx, file, f),
    })
}

/// Draft an open needs-fix on `function` at `HEAD` by `by`.
pub fn draft_needs_fix_for(
    root: &Path,
    function: &str,
    by: &str,
    note: &str,
) -> Result<NeedsFixEntry, String> {
    let ws = load_workspace(root)?;
    if ws.head.is_empty() {
        return Err("no commit: a needs-fix is raised against a commit".into());
    }
    let (idx, file, f) = ws
        .find(function)
        .ok_or_else(|| format!("{function} is not in any kovan.toml"))?;
    let now = now_local();
    draft_needs_fix(
        f,
        &idx.file_path(file),
        by,
        &date_of(&now).unwrap_or_default(),
        &now,
        &ws.head,
        note,
    )
    .map_err(|e| e.to_string())
}

/// The folder `review.md` of an entry whose `path` is `file.rs::item`.
fn review_md_for(root: &Path, path: Option<String>) -> Result<PathBuf, String> {
    let path = path.ok_or("the entry has no path")?;
    let (file, _) = path
        .split_once(".rs::")
        .ok_or_else(|| format!("{path} is not file.rs::item"))?;
    let dir = file.rsplit_once('/').map_or("", |(d, _)| d);
    Ok(root.join(join(dir, REVIEW_MD)))
}

/// Where a write went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenEntry {
    pub review_md: PathBuf,
    /// An earlier entry was replaced (else appended).
    pub replaced: bool,
}

fn write_text(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Write a **signed** review into its folder's `review.md` (replacing this
/// reviewer's earlier review of the function; every other byte kept:
/// [`kovan_common::review::review_md_write`]). An unsigned entry is refused.
pub fn write_review(
    root: &Path,
    entry: &ReviewEntry,
    comments: &str,
) -> Result<WrittenEntry, String> {
    if entry.review.signature.is_none() {
        return Err(
            "refusing to write an unsigned review: sign it with the reviewer's key first".into(),
        );
    }
    let path = review_md_for(root, entry.path())?;
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let w = upsert_review(&old, entry, comments).map_err(|e| e.to_string())?;
    write_text(&path, &w.text)?;
    // The folder's tracked kovan.toml keeps reached_by of reviewed
    // functions (#1776), so the stamp's commit holds the tests its rung is
    // judged on. Best effort: the review is written either way, and the
    // next `kovan-cli index` brings the cache in line.
    let dir = path
        .parent()
        .and_then(|d| d.strip_prefix(root).ok())
        .map(|d| d.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let _ = kovan_common::code_index::derived::sync_reviews(root, &dir, &w.text);
    Ok(WrittenEntry {
        review_md: path,
        replaced: w.replaced,
    })
}

/// Write a needs-fix entry into its folder's `review.md` (replacing the
/// entry with the same id, else appending).
pub fn write_needs_fix(
    root: &Path,
    entry: &NeedsFixEntry,
    comments: &str,
) -> Result<WrittenEntry, String> {
    let path = review_md_for(root, entry.path())?;
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let w = upsert_needs_fix(&old, entry, comments).map_err(|e| e.to_string())?;
    write_text(&path, &w.text)?;
    Ok(WrittenEntry {
        review_md: path,
        replaced: w.replaced,
    })
}

/// What [`register_key`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyRegistration {
    /// The root had no reviewer and no founder: this reviewer was
    /// registered as the founding maintainer, its key trusted on first use.
    Founder,
    /// A new reviewer, not admitted: counts for nothing until a maintainer
    /// admits it (`UnlockedKey::admit`).
    AwaitingAdmission,
    /// A key added to an existing reviewer; `needs_endorsement` when it is
    /// not the reviewer's first key and carries no endorsement yet.
    KeyAdded { needs_endorsement: bool },
}

fn read_root(root: &Path) -> Result<(PathBuf, String), String> {
    let path = root.join(ROOT_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "{}: {e} (open the workspace in kovan first)",
            path.display()
        )
    })?;
    Ok((path, text))
}

/// Register the key in `kf` in `<root>/kovan_root.toml` (appended text,
/// comments kept: [`kovan_common::review::root_append`]). Trust on first
/// use is given only to the first reviewer of a root with no reviewer and
/// either no founder or `[code_review] founder` (or, GitHub #1248,
/// `founders`) already naming this reviewer (what "Index fresh" writes when the keystore holds one
/// identity; added 2026-10-10 for the stamp dialog, #770). Any other root
/// registers the reviewer as awaiting admission (conservative: a root
/// whose founder is someone else trusts this reviewer only once a
/// maintainer admits it). `date` is
/// `YYYY-MM-DD`; `name` is display only. The file must exist.
pub fn register_key(
    root: &Path,
    kf: &KeyFile,
    name: Option<&str>,
    date: &str,
) -> Result<KeyRegistration, String> {
    let (path, text) = read_root(root)?;
    let parsed = ReviewRoot::parse(&text).map_err(|e| e.to_string())?;
    let key = kf.reviewer_key();
    // GitHub #1248: `founders = [...]` as well as `founder`.
    let declared = parsed.code_review.as_ref().map(|c| c.declared_founders()).unwrap_or_default();
    let (new, what) = match parsed.reviewer(&kf.reviewer) {
        Some(r) => {
            let first = r.keys.is_empty();
            let t = append_reviewer_key(&text, &kf.reviewer, &key).map_err(|e| e.to_string())?;
            (
                t,
                KeyRegistration::KeyAdded {
                    needs_endorsement: !first && is_bare_key(&key),
                },
            )
        }
        None if parsed.reviewers.is_empty() && (declared.is_empty() || declared.contains(&kf.reviewer)) => {
            let t = if declared.is_empty() {
                declare_founder(&text, &kf.reviewer).map_err(|e| e.to_string())?
            } else {
                // Named already (by "Index fresh" from the keystore, or by
                // hand): only the founding reviewer entry is added.
                text.clone()
            };
            let r = founding_reviewer(&kf.reviewer, name, key, date);
            (
                append_reviewer(&t, &r).map_err(|e| e.to_string())?,
                KeyRegistration::Founder,
            )
        }
        None => {
            let r = unadmitted_reviewer(&kf.reviewer, name, key);
            (
                append_reviewer(&text, &r).map_err(|e| e.to_string())?,
                KeyRegistration::AwaitingAdmission,
            )
        }
    };
    write_text(&path, &new)?;
    Ok(what)
}

/// Append a reviewer prepared (and, when not the founder, admitted) by
/// the caller to `<root>/kovan_root.toml`.
pub fn register_reviewer(root: &Path, reviewer: &Reviewer) -> Result<(), String> {
    let (path, text) = read_root(root)?;
    let new = append_reviewer(&text, reviewer).map_err(|e| e.to_string())?;
    write_text(&path, &new)
}

#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod need_you_tests;
// Shared fixtures (`Repo`, `founder_key`, …) that kovan's GUI tests reuse,
// hence `test-support` (#2098); its `#[test]` functions build only in a test
// build, so outside one only the fixtures remain.
#[cfg(any(test, feature = "test-support"))]
#[cfg_attr(not(test), allow(dead_code, unused_imports))]
pub mod tests;
