// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Ong Kay Chen Theodore, National University of Singapore
//
// This file is part of Outram Park (outram-park-backend).

//! References that verification tests and examples judge this workspace's
//! two-phase and compressible solvers against (gh:#2086, maintainer
//! 2026-12-16: "move to library module in tampines, all examples are to use
//! this library").
//!
//! - [`toro_exact`]: the exact perfect-gas Riemann solver (Toro 2009, ch. 4).
//! - [`hem_rarefaction`]: the semi-analytical HEM water double rarefaction,
//!   on `tampines-steam-tables`' IAPWS-IF97 flashes.
//! - [`edwards_case`]: the Edwards–O'Brien (1970) blowdown case data and the
//!   digitised GS-1 pressure.
//!
//! Until 2026-12-18 these were two identical copies, in the `tests/common/`
//! folders of `tampines` and `tampines-steam-tables`. Both crates' tests now
//! use this module (`tampines-steam-tables` through a dev-dependency, since
//! `tampines` depends on it).

pub mod edwards_case;
pub mod hem_rarefaction;
pub mod toro_exact;
