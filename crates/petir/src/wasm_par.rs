// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Ong Kay Chen Theodore, National University of Singapore
//
// This file is part of Outram Park (outram-park-backend).

//! Serial stand-ins for the `rayon` surface the workspace uses, for `wasm32`
//! and `no_std` builds (bead `op-okqo.1`; one copy since gh:#2083).
//!
//! # Why this exists
//!
//! `rayon-core` does not build for `wasm32-unknown-unknown` at all: it needs
//! OS threads and fails with `cannot find module or crate sys`. Crates that use
//! `rayon` therefore declare it only for targets that have threads, and on
//! the others bring in this module instead:
//!
//! ```ignore
//! // in the crate root:
//! #[cfg(any(target_arch = "wasm32", not(feature = "std")))]
//! use petir::wasm_par;
//! // at a call site:
//! #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
//! use rayon::prelude::*;
//! #[cfg(any(target_arch = "wasm32", not(feature = "std")))]
//! use crate::wasm_par::prelude::*;
//! #[cfg(any(target_arch = "wasm32", not(feature = "std")))]
//! use crate::wasm_par as rayon;   // so `rayon::ThreadPoolBuilder` resolves here
//! ```
//!
//! Until 2026-12-18 each of `outram-mc-libs`, `boon-lay`, `outram-blender`,
//! `outram-park-fork-liggghts` and `njoy-outram-park-fork` held its own copy
//! (the first two identical, the rest subsets of this one).
//!
//! # This runs the work serially
//!
//! Nothing here is concurrent. `wasm32-unknown-unknown` is single-threaded,
//! so the honest way to keep one source tree compiling for it is to let the
//! parallel adapters degrade to their sequential equivalents rather than fake
//! concurrency.
//!
//! **Whether that leaves a result unchanged is the caller's to say**, not this
//! module's: it is exact when every parallel region maps independent work and
//! collects in order (as each user states at its `use petir::wasm_par;`). A
//! kernel whose result depends on the worker count must not use this shim
//! without saying so.
//!
//! # Scope
//!
//! Deliberately minimal: the union of what its users call. A call site
//! reaching for a `rayon` API that is not here fails the `wasm32` build, which
//! is intended: extending the shim should be a deliberate act, not something
//! a catch-all quietly absorbs.

/// Mirror of `rayon::prelude`, so a call site can swap one import for another.
pub mod prelude {
    pub use super::{IntoParallelIterator, ParallelSlice, ParallelSliceMut};
}

/// Serial stand-in for `rayon`'s `IntoParallelIterator`.
pub trait IntoParallelIterator: IntoIterator + Sized {
    /// Sequential stand-in for `rayon`'s `into_par_iter`.
    fn into_par_iter(self) -> <Self as IntoIterator>::IntoIter {
        self.into_iter()
    }
}

impl<T: IntoIterator> IntoParallelIterator for T {}

/// Serial stand-in for `rayon`'s `ParallelSlice`.
pub trait ParallelSlice<T> {
    /// Sequential stand-in for `rayon`'s `par_iter`.
    fn par_iter(&self) -> core::slice::Iter<'_, T>;
    /// Sequential stand-in for `rayon`'s `par_chunks`.
    fn par_chunks(&self, size: usize) -> core::slice::Chunks<'_, T>;
}

impl<T> ParallelSlice<T> for [T] {
    fn par_iter(&self) -> core::slice::Iter<'_, T> {
        self.iter()
    }
    fn par_chunks(&self, size: usize) -> core::slice::Chunks<'_, T> {
        self.chunks(size)
    }
}

/// Serial stand-in for `rayon`'s `ParallelSliceMut`.
pub trait ParallelSliceMut<T> {
    /// Sequential stand-in for `rayon`'s `par_iter_mut`.
    fn par_iter_mut(&mut self) -> core::slice::IterMut<'_, T>;
    /// Sequential stand-in for `rayon`'s `par_chunks_mut`.
    fn par_chunks_mut(&mut self, size: usize) -> core::slice::ChunksMut<'_, T>;
}

impl<T> ParallelSliceMut<T> for [T] {
    fn par_iter_mut(&mut self) -> core::slice::IterMut<'_, T> {
        self.iter_mut()
    }
    fn par_chunks_mut(&mut self, size: usize) -> core::slice::ChunksMut<'_, T> {
        self.chunks_mut(size)
    }
}

/// Serial stand-in for `rayon::ThreadPoolBuilder`.
///
/// Accepts and ignores a worker count: there is one thread available and
/// asking for more cannot change that, so [`ThreadPool::current_num_threads`]
/// reports the truth (`1`) rather than the request.
#[derive(Debug, Default, Clone, Copy)]
pub struct ThreadPoolBuilder;

impl ThreadPoolBuilder {
    /// Stand-in for `rayon::ThreadPoolBuilder::new`.
    pub fn new() -> Self {
        Self
    }

    /// Accepts the requested worker count and ignores it; see the type docs.
    pub fn num_threads(self, _n: usize) -> Self {
        self
    }

    /// Always succeeds. `Result` is kept so a call site's `match` on
    /// `build()` compiles unchanged on both targets.
    pub fn build(self) -> Result<ThreadPool, core::convert::Infallible> {
        Ok(ThreadPool)
    }
}

/// Serial stand-in for `rayon::ThreadPool`.
#[derive(Debug, Clone, Copy)]
pub struct ThreadPool;

impl ThreadPool {
    /// Runs `op` immediately on the calling thread.
    pub fn install<R>(&self, op: impl FnOnce() -> R) -> R {
        op()
    }

    /// Always `1`: the honest answer on a single-threaded target, and
    /// deliberately not the count requested from
    /// [`ThreadPoolBuilder::num_threads`].
    pub fn current_num_threads(&self) -> usize {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::prelude::*;
    use super::*;
    use alloc::vec::Vec;

    /// Every adapter is its sequential counterpart, in order.
    #[test]
    fn the_adapters_are_their_serial_counterparts() {
        let v: Vec<u32> = (0..5u32).into_par_iter().map(|i| i * i).collect();
        assert_eq!(v, [0, 1, 4, 9, 16]);
        let s = [1.0_f64, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(s.par_iter().sum::<f64>(), 15.0);
        let sums: Vec<f64> = s.par_chunks(2).map(|c| c.iter().sum()).collect();
        assert_eq!(sums, [3.0, 7.0, 5.0]);
        let mut m = [1, 2, 3, 4, 5];
        m.par_iter_mut().for_each(|x| *x *= 10);
        assert_eq!(m, [10, 20, 30, 40, 50]);
        m.par_chunks_mut(2).for_each(|c| c[0] = 0);
        assert_eq!(m, [0, 20, 0, 40, 0]);
    }

    /// The pool runs on the caller and reports one thread whatever was asked.
    #[test]
    fn the_pool_runs_inline_and_reports_one_thread() {
        let pool = match ThreadPoolBuilder::new().num_threads(8).build() {
            Ok(p) => p,
            Err(never) => match never {},
        };
        assert_eq!(pool.current_num_threads(), 1);
        assert_eq!(pool.install(|| 6 * 7), 42);
    }
}
