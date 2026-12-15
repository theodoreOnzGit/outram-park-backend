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
//! **Not yet owned by the app, CLI and TUI** (#2096 follow-up): the entry
//! points they call (`load_workspace`, `evaluate_loaded`, …) still use the
//! one process-wide [`KovanContext::shared`], which is exactly the caching
//! they had before. Moving each caller to its own context is the next step.
//!
//! **Deliberately process-wide, and not here:** `git`'s spawn tally and its
//! limit on concurrent `git` processes, which describe the process rather
//! than a library; `ws_cache`'s use counter, which only orders entries; and
//! the read-only `OnceLock` tables in `corpus` and `concepts`.

use std::collections::HashMap;
use std::path::PathBuf;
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

    #[test]
    fn new_contexts_share_nothing_and_shared_is_one() {
        assert!(!KovanContext::new().same_as(&KovanContext::new()));
        assert!(KovanContext::shared().same_as(&KovanContext::shared()));
        let a = KovanContext::new();
        assert!(a.clone().same_as(&a));
    }
}
