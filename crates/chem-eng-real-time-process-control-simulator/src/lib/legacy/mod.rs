// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! **Legacy**, pre-agentic process-control code: this crate as published at
//! **v0.1.1** (`7c6eb468e`, 2026-06-19, Apache-2.0 at the time; relicensed by
//! the sole copyright holder since, see the crate `NOTICE`).
//!
//! Maintainer direction, 2026-12-14 (gh:#2082): keep a legacy copy of the
//! pre-agentic alpha and beta code as **ground truth, with minimal agentic
//! interference**, beside the [`crate::agentic`] copy that carries the latest
//! changes. Both are `pub(crate)`; the public API re-exports the agentic copy,
//! so consumers see no change.
//!
//! # What was changed from v0.1.1, and nothing else
//!
//! Mechanical edits only (maintainer: "make mechanical no_std edits to chem
//! eng v0.1.1"), so the crate keeps passing the workspace's `no_std`, wasm and
//! Android gates:
//!
//! 1. Paths: `crate::alpha_nightly` / `crate::beta_testing` / `crate::stable`
//!    became `crate::legacy::…`, because the code now sits one module down.
//! 2. `no_std`: the `crate::nostd_prelude::*` glob in each file (alloc types,
//!    `petir::real::Real`); `std::` paths to `core::`/`alloc::`; anything that
//!    writes a CSV file behind `#[cfg(feature = "std")]`; `uom`'s `sqrt` and
//!    `exp`, which `no_std` `uom` lacks, through PETIR's `RatioExt` /
//!    `QuantityMath`.
//! 3. PETIR maths (maintainer, 2026-12-14: "i'd rather use the PETIR
//!    calls"): every transcendental the workspace's `no_platform_libm` gate
//!    flags (`exp`, `sin`, `cos`, `sinh`, `cosh`, 29 lines) is spelled
//!    `r_exp()` etc. through `petir::mathf::RealMath` / `petir::uom_math::RatioMath`,
//!    so the legacy copy computes the same bits in `std` and `no_std` builds
//!    and never reaches the platform libm. The formulas are unchanged.
//! 4. Lints: `#[allow(..)]` attributes so unused legacy items do not warn.
//!
//! The numerics (the history-vector superposition of step responses, which
//! the agentic code replaced with O(1) recurrences) are as v0.1.1 wrote them.
//! Do not "fix" or modernise anything here: a defect found here is recorded,
//! and fixed in the agentic copy.
//!
//! Tier meaning (maintainer, 2026-12-14):
//! - [`alpha_nightly`]: **unverified and unvalidated**.
//! - [`beta_testing`]: **stabilised and validated**.
//! - [`stable`]: the stable API surface.

// Mechanical edit 4 (lints): unused legacy items must not warn.
#![allow(dead_code, unused_imports)]

pub mod alpha_nightly;
pub mod beta_testing;
pub mod stable;
