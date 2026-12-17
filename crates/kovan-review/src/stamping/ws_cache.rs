//! The **workspace cache** behind [`super::load_workspace`] (GitHub #856;
//! maintainer, 2026-10-13: "this is key").
//!
//! Every stamp step and every Add connection loads the workspace, and a
//! load refreshes every indexed folder: it parses every `.rs` file. On this
//! workspace (801 folders) that was 14.1 s on one thread and 2.5 s shared
//! over the cores (2026-10-13), paid again at each step of one stamp.
//!
//! This module keeps, per workspace root and per folder, what the last load
//! computed, and reuses it when everything that result depends on is the
//! same:
//!
//! ```text
//!  a folder's refreshed index depends on
//!    its kovan.toml            (the previous index: ids, callees, tests)
//!    its .rs files             (names and text)
//!    its review.md             ([upstream], cached reviews)
//!    the claims that can name one of its functions
//!                              (by path in the folder, by a hash one of
//!                               its functions has, or by an id it holds)
//!    HEAD                      only when an id was minted for a function
//!                              that no kovan.toml or review.md names yet
//! ```
//!
//! **A file is "the same"** when its length and modification time are those
//! seen before *and* the modification is at least [`RACY`] older than the
//! moment it was cached; otherwise its text is read and compared by hash.
//! (A file rewritten with the same length inside one timestamp tick would
//! otherwise be missed; git guards its index against the same race.)
//!
//! **Leak Before Break.** The cache can only return what a full load would
//! compute from the same inputs: the test `the_cache_gives_what_a_full_load_
//! gives` runs both after each kind of change and compares them. Nothing is
//! written to disk; the cache lives in the process and is dropped with it.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use super::context::KovanContext;
use std::time::{Duration, SystemTime};

use kovan_common::code_index::ids::Claim;
use kovan_common::review::index::FolderIndex;

use super::ReviewMdFile;

/// A file modified less than this before it was cached is compared by
/// content, not by timestamp (module doc).
const RACY: Duration = Duration::from_secs(2);

/// At most this many workspace roots are remembered; beyond it the one
/// used longest ago is dropped ([`evict_to`]).
///
/// ~~Beyond it the cache starts again~~ **CORRECTED 2026-10-13**: dropping
/// everything also dropped the workspace in use, so opening a seventeenth
/// root made the next load of the current one slow again. It also made
/// `the_cache_gives_what_a_full_load_gives` fail now and then: the test
/// suite opens hundreds of throwaway roots in parallel, and another test's
/// seventeenth wiped the cache that test was counting on. Under `cargo
/// test` the limit is therefore large, so no test's root is dropped by
/// another's; the dropping rule itself is tested with a small limit.
const MAX_ROOTS: usize = if cfg!(any(test, feature = "test-support")) { 4096 } else { 16 };

/// A file as last seen: length, modification time, content hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Seen {
    len: u64,
    modified: Option<SystemTime>,
    hash: u64,
}

fn hash_of(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

impl Seen {
    /// Record `text`, just read from `path`.
    pub(super) fn of(path: &Path, text: &str) -> Seen {
        let meta = std::fs::metadata(path).ok();
        Seen {
            len: meta.as_ref().map_or(text.len() as u64, |m| m.len()),
            modified: meta.and_then(|m| m.modified().ok()),
            hash: hash_of(text),
        }
    }

    /// Whether `path` still holds what was seen (module doc, "the same").
    pub(super) fn still(&self, path: &Path, cached_at: SystemTime) -> bool {
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        if meta.len() != self.len {
            return false;
        }
        let modified = meta.modified().ok();
        let settled = modified.is_some_and(|m| m + RACY < cached_at);
        if modified == self.modified && settled {
            return true;
        }
        std::fs::read_to_string(path).is_ok_and(|t| hash_of(&t) == self.hash)
    }
}

/// One `review.md` as parsed.
#[derive(Debug, Clone)]
pub(super) struct CachedReview {
    pub(super) seen: Seen,
    pub(super) cached_at: SystemTime,
    /// Shared with every [`super::Workspace`] loaded from it (GitHub #2060).
    pub(super) file: std::sync::Arc<ReviewMdFile>,
}

/// One folder's refreshed index and what it was computed from.
#[derive(Debug, Clone)]
pub(super) struct CachedFolder {
    pub(super) cached_at: SystemTime,
    pub(super) toml: Seen,
    /// The folder's derived cache (#1778), `None` when there was none: a
    /// rewritten or new cache refreshes the folder too.
    pub(super) derived: Option<Seen>,
    /// The folder's `.rs` files by name.
    pub(super) files: BTreeMap<String, Seen>,
    /// Hash of the folder's `review.md` text; `None` without one.
    pub(super) review: Option<u64>,
    /// The claims that could name one of its functions, sorted.
    pub(super) claims: Vec<Claim>,
    /// `Some(head)` when an id was minted with it (module doc).
    pub(super) head: Option<String>,
    /// Ids of the `kovan.toml` on disk (the priors).
    pub(super) prior_ids: BTreeSet<String>,
    /// Shared with every [`super::Workspace`] loaded from it (GitHub #2060).
    pub(super) fresh: std::sync::Arc<FolderIndex>,
}

impl CachedFolder {
    /// The claims of `all` that can affect this folder's ids: by a path in
    /// the folder, a hash one of its functions has, or an id it holds.
    pub(super) fn relevant(dir: &str, prior_ids: &BTreeSet<String>, fresh: &FolderIndex, all: &[Claim]) -> Vec<Claim> {
        let ids: BTreeSet<&str> = fresh.functions().map(|(_, f)| f.id.as_str()).collect();
        let hashes: BTreeSet<&str> = fresh.functions().map(|(_, f)| f.hash.as_str()).collect();
        let in_dir = |p: &str| {
            let file = p.split("::").next().unwrap_or("");
            file.rsplit_once('/').map_or("", |(d, _)| d) == dir
        };
        let mut v: Vec<Claim> = all
            .iter()
            .filter(|c| {
                ids.contains(c.id.as_str())
                    || prior_ids.contains(&c.id)
                    || c.hash.as_deref().is_some_and(|h| hashes.contains(h))
                    || c.path.as_deref().is_some_and(in_dir)
            })
            .cloned()
            .collect();
        v.sort();
        v
    }

    /// Whether the cached index is what a refresh would compute now.
    /// `names` are the folder's `.rs` files now; `review` its `review.md`
    /// text hash now.
    pub(super) fn valid(
        &self,
        root: &Path,
        dir: &str,
        names: &BTreeSet<String>,
        review: Option<u64>,
        all_claims: &[Claim],
        head: &str,
    ) -> bool {
        let at = |name: &str| root.join(dir).join(name);
        self.review == review
            && self.head.as_deref().is_none_or(|h| h == head)
            && names.len() == self.files.len()
            && names.iter().all(|n| self.files.contains_key(n))
            && self.toml.still(&at(super::KOVAN_TOML), self.cached_at)
            && {
                let d = root.join(kovan_common::code_index::derived::derived_rel(dir));
                match &self.derived {
                    Some(seen) => seen.still(&d, self.cached_at),
                    None => !d.exists(),
                }
            }
            && self.files.iter().all(|(n, s)| s.still(&at(n), self.cached_at))
            && Self::relevant(dir, &self.prior_ids, &self.fresh, all_claims) == self.claims
    }
}

/// What is remembered of one workspace root.
#[derive(Debug, Clone, Default)]
pub(super) struct RootCache {
    /// Folder -> its parsed `review.md`.
    ///
    /// Behind an `Arc` since GitHub #2060: [`take`] copies the cache on
    /// every [`super::load_workspace`] (every stamp step, background
    /// refresh, "Need you" check and review-mode open). Deep-copied, that
    /// was 939 folders and ~72,000 functions each time, and on a 16 GB
    /// machine the kovan process grew from 5 GB to 18 GB during stamping
    /// until the kernel killed it (2026-12-06). Now it copies pointers.
    pub(super) reviews: BTreeMap<String, std::sync::Arc<CachedReview>>,
    /// Folder -> its refreshed index (an `Arc`, as `reviews`).
    pub(super) folders: BTreeMap<String, std::sync::Arc<CachedFolder>>,
    /// How many folders the last load had to refresh (the rest were
    /// reused).
    pub(super) refreshed_last: usize,
    /// When it was last put back, as a count that only rises: the lowest
    /// is the one used longest ago.
    pub(super) used: u64,
    /// The last load's time checking the cache (the walk, the `review.md`
    /// reads, the folder checks) and refreshing the folders it could not
    /// reuse (GitHub #1018's refresh timing).
    pub(super) phases: (Duration, Duration),
}

/// Drop the roots used longest ago until fewer than `max` remain, so one
/// more fits. Never drops more than it must.
fn evict_to(m: &mut HashMap<PathBuf, RootCache>, max: usize) {
    while m.len() >= max.max(1) {
        let Some(oldest) = m.iter().min_by_key(|(_, c)| c.used).map(|(k, _)| k.clone()) else {
            return;
        };
        m.remove(&oldest);
    }
}

/// `ctx`'s workspace caches (a process-wide static before #2096).
fn store(ctx: &KovanContext) -> &RwLock<HashMap<PathBuf, RootCache>> {
    &ctx.workspaces
}

/// A copy of `root`'s cache (empty when there is none). The lock is held
/// only for the copy, so loads never wait for each other; the later
/// [`put`] wins.
///
/// ~~Take the cache out~~ **CORRECTED 2026-10-22** (GitHub #1018, "starting
/// a stamp should not wait on refresh"): taking it out meant that a stamp
/// prepared while a background refresh held the cache found it empty and
/// refreshed every folder itself. Two loads of one workspace at once now
/// both reuse it.
pub(super) fn take(ctx: &KovanContext, root: &Path) -> RootCache {
    store(ctx).write().ok().and_then(|m| m.get(root).cloned()).unwrap_or_default()
}

/// Remember `cache` for `root`.
pub(super) fn put(ctx: &KovanContext, root: &Path, mut cache: RootCache) {
    static TICK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    cache.used = TICK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut m) = store(ctx).write() {
        if !m.contains_key(root) {
            evict_to(&mut m, MAX_ROOTS);
        }
        m.insert(root.to_path_buf(), cache);
    }
}

/// Forget everything the shared context ([`KovanContext::shared`]) holds
/// about `root`: the next load computes all of it.
pub fn forget(root: &Path) {
    forget_in(&KovanContext::shared(), root)
}

/// [`forget`] in `ctx`.
pub fn forget_in(ctx: &KovanContext, root: &Path) {
    if let Ok(mut m) = store(ctx).write() {
        m.remove(root);
    }
}

/// How many folders the last load of `root` refreshed in the shared
/// context; `None` when the root is not cached. For the view's status line
/// and the tests.
pub fn refreshed_last(root: &Path) -> Option<usize> {
    refreshed_last_in(&KovanContext::shared(), root)
}

/// [`refreshed_last`] in `ctx`.
pub fn refreshed_last_in(ctx: &KovanContext, root: &Path) -> Option<usize> {
    store(ctx).write().ok().and_then(|m| m.get(root).map(|c| c.refreshed_last))
}

/// The content hash [`CachedFolder::review`] holds.
pub(super) fn text_hash(text: &str) -> u64 {
    hash_of(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Methodology: a store of three roots, used in the order a, b, c, is
    /// made to fit a limit of three (one must go to admit another), then a
    /// limit of one. Pass: the first drops only `a`, the one used longest
    /// ago; the second leaves nothing; a store under its limit is left
    /// alone. Result (2026-10-13): as stated.
    #[test]
    fn the_root_used_longest_ago_is_dropped_first() {
        let root = |used| RootCache { used, ..RootCache::default() };
        let mut m: HashMap<PathBuf, RootCache> =
            [("a", 1), ("b", 2), ("c", 3)].into_iter().map(|(k, u)| (PathBuf::from(k), root(u))).collect();
        evict_to(&mut m, 4);
        assert_eq!(m.len(), 3, "under the limit: nothing dropped");
        evict_to(&mut m, 3);
        let mut left: Vec<_> = m.keys().map(|k| k.display().to_string()).collect();
        left.sort();
        assert_eq!(left, ["b", "c"]);
        evict_to(&mut m, 1);
        assert!(m.is_empty());
        evict_to(&mut m, 0);
    }
}
