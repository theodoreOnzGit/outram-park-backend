//! The caches the stamping code keeps per library root, as one owned value
//! (GitHub #2096).
//!
//! Before 2026-12-15 they were eight process-wide statics (`ws_cache`'s
//! `STORE`, `git_batch`'s `KEPT`/`FIXED`, `hash_store`'s and
//! `message_store`'s stores, and `states`' three `KEPT`s). Two things went
//! wrong with that: tests running side by side evicted each other's roots
//! (each store keeps a few roots and starts again past them), the flake
//! behind #1880; and nothing owned the memory, which let #2060 grow.
//!
//! A [`KovanContext`] owns them. It travels inside the values the stamping
//! code already passes around (a loaded `Workspace`, a `GitBatch`), so the
//! code below the entry points reads its caches from what it was handed,
//! never from a global. [`super::load_workspace_in`] and
//! `GitBatch::new_in` take one explicitly; a test makes its own with
//! [`KovanContext::new`] and shares nothing with the tests beside it.
//!
//! ~~**Not yet owned by the app, CLI and TUI** (#2096 follow-up): the entry
//! points they call (`load_workspace`, `evaluate_loaded`, …) still use the
//! one process-wide [`KovanContext::shared`], which is exactly the caching
//! they had before. Moving each caller to its own context is the next step.~~
//! **CORRECTED 2026-12-16 (#2122):** the entry points without a context
//! argument use [`KovanContext::shared`], and in a desktop, CLI or TUI
//! process that **is** the process's own context: one per process, as
//! each front end owns one. The desktop Code Review view holds it as a
//! field and, on a switch to another workspace, drops the old root's
//! caches with [`KovanContext::forget_root`] (the #2060 memory concern).
//! Threading a context argument through the ~40 remaining entry points was
//! not done: they must move together or the stamp dialog stops reusing
//! the refresh's evaluation (the #2061 lag), and it would add nothing a
//! single process needs. A test still gets isolation from
//! [`KovanContext::new`] and the `_in` entry points.
//!
//! **Deliberately process-wide, and not here:** `git`'s spawn tally and its
//! limit on concurrent `git` processes, which describe the process rather
//! than a library; `ws_cache`'s use counter, which only orders entries; and
//! the read-only `OnceLock` tables in `corpus` and `concepts`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

/// The per-library caches of the stamping code. Cloning shares them.
#[derive(Clone, Default)]
pub struct KovanContext {
    /// `ws_cache`: each root's last workspace load.
    pub(super) workspaces: Arc<RwLock<HashMap<PathBuf, super::ws_cache::RootCache>>>,
    /// `git_batch`: answers kept for a root's current `HEAD`.
    pub(super) head_answers: Arc<RwLock<HashMap<PathBuf, super::git_batch::Kept>>>,
    /// `git_batch`: answers about fixed commits, which never change.
    pub(super) fixed_answers: Arc<RwLock<HashMap<PathBuf, super::git_batch::Fixed>>>,
    /// `hash_store`: each root's kept function hashes.
    pub(super) hashes: Arc<RwLock<HashMap<PathBuf, super::hash_store::Store>>>,
    /// `message_store`: each root's kept commit messages.
    pub(super) messages: Arc<RwLock<HashMap<PathBuf, super::message_store::Store>>>,
    /// `states`: parsed `reached_by` per (root, commit, folder).
    pub(super) reached_by: Arc<RwLock<HashMap<super::states::ReachedByKey, Option<super::states::ReachedBy>>>>,
    /// `states`: crate fingerprints per (root, commit, lock).
    pub(super) locks: Arc<RwLock<HashMap<super::states::LockKey, super::states::Fingerprints>>>,
    /// `states`: each root's last evaluation.
    pub(super) evaluations: Arc<RwLock<HashMap<PathBuf, super::states::KeptEvaluation>>>,
}

impl KovanContext {
    /// A context with nothing kept: what a test, or a caller that owns its
    /// own caches, starts from.
    pub fn new() -> Self {
        Self::default()
    }

    /// The one process-wide context the entry points without a context
    /// argument use: the caching they had before #2096.
    pub fn shared() -> Self {
        static SHARED: OnceLock<KovanContext> = OnceLock::new();
        SHARED.get_or_init(KovanContext::new).clone()
    }

    /// Drop everything kept for `root` in every cache (#2122): what an app
    /// does when it moves to another workspace, so the old one's memory is
    /// given back. The on-disk stores are untouched and read again if the
    /// root is opened later. Returns how many entries were dropped.
    pub fn forget_root(&self, root: &Path) -> usize {
        fn by_root<V>(m: &RwLock<HashMap<PathBuf, V>>, root: &Path) -> usize {
            let mut g = match m.write() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            match g.remove(root) {
                Some(_) => 1,
                None => 0,
            }
        }
        fn by_key<V>(m: &RwLock<HashMap<(PathBuf, String, String), V>>, root: &Path) -> usize {
            let mut g = match m.write() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            let before = g.len();
            g.retain(|k, _| k.0 != root);
            before - g.len()
        }
        by_root(&self.workspaces, root)
            + by_root(&self.head_answers, root)
            + by_root(&self.fixed_answers, root)
            + by_root(&self.hashes, root)
            + by_root(&self.messages, root)
            + by_root(&self.evaluations, root)
            + by_key(&self.reached_by, root)
            + by_key(&self.locks, root)
    }

    /// Whether any cache holds something for `root`.
    pub fn holds_root(&self, root: &Path) -> bool {
        fn has<K, V, F: Fn(&K) -> bool>(m: &RwLock<HashMap<K, V>>, is: F) -> bool {
            match m.read() {
                Ok(g) => g.keys().any(is),
                Err(p) => p.into_inner().keys().any(is),
            }
        }
        has(&self.workspaces, |k| k == root)
            || has(&self.head_answers, |k| k == root)
            || has(&self.fixed_answers, |k| k == root)
            || has(&self.hashes, |k| k == root)
            || has(&self.messages, |k| k == root)
            || has(&self.evaluations, |k| k == root)
            || has(&self.reached_by, |k| k.0 == root)
            || has(&self.locks, |k| k.0 == root)
    }

    /// Whether `self` and `other` share their caches.
    pub fn same_as(&self, other: &KovanContext) -> bool {
        Arc::ptr_eq(&self.workspaces, &other.workspaces)
    }
}

impl std::fmt::Debug for KovanContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KovanContext { .. }")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Methodology (#2122): two fixture workspaces loaded into one fresh
    /// context; forget one. Pass: the forgotten root holds nothing in any
    /// cache afterwards, the other is untouched, and forgetting again drops
    /// nothing.
    ///
    /// Result (2026-12-16): passes.
    #[test]
    fn forgetting_a_root_drops_only_that_roots_caches() {
        let ctx = KovanContext::new();
        let (a, b) = (super::super::tests::Repo::new(), super::super::tests::Repo::new());
        for r in [&a, &b] {
            assert!(super::super::load_workspace_in(&ctx, r.path()).is_ok());
            assert!(ctx.holds_root(r.path()));
        }
        assert!(ctx.forget_root(a.path()) > 0);
        assert!(!ctx.holds_root(a.path()));
        assert!(ctx.holds_root(b.path()));
        assert_eq!(ctx.forget_root(a.path()), 0);
    }

    #[test]
    fn new_contexts_share_nothing_and_shared_is_one() {
        assert!(!KovanContext::new().same_as(&KovanContext::new()));
        assert!(KovanContext::shared().same_as(&KovanContext::shared()));
        let a = KovanContext::new();
        assert!(a.clone().same_as(&a));
    }
}
