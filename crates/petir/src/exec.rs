// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Ong Kay Chen Theodore, National University of Singapore
//
// This file is part of Outram Park (outram-park-backend).

//! Running a future to completion without an async runtime, for the
//! workspace's GPU code (gh:#2083). Behind the opt-in `std` feature: it parks
//! an OS thread.
//!
//! `wgpu`'s `request_adapter`, `request_device` and buffer mapping return
//! futures, and no crate here wants an executor as a dependency for those few
//! calls. Until 2026-12-18 the same `Wake`-based thread park (the shape of
//! `pollster::block_on`) was written out nine times: in `outram-mc-libs`,
//! `boon-lay`, `outram-blender`, `outram-park-fork-liggghts`,
//! `outram-park-fork-pflotran`, `njoy-outram-park-fork`, twice in
//! `outram-foam-basic-lib`, and in this crate's `wgsl::gpu`. Maintainer,
//! 2026-12-16: "move to PETIR and let them use the GPU stuff there". Each of
//! those now calls this one.
//!
//! This is not numerics and has no upstream to port: it is workspace code,
//! moved here.

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread;

/// Wakes the thread that is blocked in [`block_on`].
struct ThreadWaker(thread::Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

/// Poll `future` on the calling thread until it is ready, parking the thread
/// between polls; its waker unparks it.
pub fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(v) => return v,
            Poll::Pending => thread::park(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicBool, Ordering};

    /// A future that is pending once and wakes itself, then is ready: the
    /// park and the unpark both happen.
    #[test]
    fn a_pending_future_is_woken_and_finishes() {
        struct OnceThenReady(AtomicBool);
        impl Future for OnceThenReady {
            type Output = u32;
            fn poll(self: core::pin::Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u32> {
                match self.0.swap(true, Ordering::SeqCst) {
                    true => Poll::Ready(7),
                    false => {
                        cx.waker().wake_by_ref();
                        Poll::Pending
                    }
                }
            }
        }
        assert_eq!(block_on(OnceThenReady(AtomicBool::new(false))), 7);
        assert_eq!(block_on(async { 1 + 1 }), 2);
    }
}
