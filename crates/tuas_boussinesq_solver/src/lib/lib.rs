// Note: //! indicates crate level documentation
//
//
//! A Library which contains useful traits and methods for thermal
//! hydraulics calculations in salt loops
//!
//!
//! This crate has heavy reliance on units of measure (uom) released under
//! Apache 2.0 license. So you'll need to get used to unit safe calculations
//! with uom as well.
//!
//!
//! This library was initially developed for
//! use in my PhD thesis under supervision
//! of Professor Per F. Peterson. It a thermal hydraulics
//! library in Rust that is released under the ~~GNU General Public License
//! v 3.0~~ **AGPL-3.0-only** (see below). This is partly due to the fact that some of the libraries
//! inherit from GeN-Foam and OpenFOAM, both licensed under GNU General
//! Public License v3.0.
//!
//! As such, the entire library is released under ~~GNU GPL v3.0~~ **AGPL-3.0-only**
//! (relicensed 2026-10-20, gh:#973; a combined work, ported files keep GPL-3.0,
//! `LICENSE.GPL-3.0`). It is a strong
//! copyleft license which means you cannot use it in proprietary software.
//!
//!
//! License
//!    This is a thermal hydraulics library written
//!    in rust meant to help with the
//!    fluid mechanics and heat transfer aspects of the calculations
//!    for the Compact Integral Effects Tests (CIET) and hopefully
//!    Gen IV Reactors such as the Fluoride Salt cooled High Temperature
//!    Reactor (FHR)
//!     
//!    Copyright (C) 2022-2023  Theodore Kay Chen Ong, Singapore Nuclear
//!    Research and Safety Initiative, Per F. Peterson, University of
//!    California, Berkeley Thermal Hydraulics Laboratory
//!
//!    tuas_boussinesq_solver is free software; you can
//!    redistribute it and/or modify it
//!    under the terms of the GNU General Public License as published by the
//!    Free Software Foundation; either version 2 of the License, or (at your
//!    option) any later version.
//!
//!    tuas_boussinesq_solver is distributed in the hope
//!    that it will be useful, but WITHOUT
//!    ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
//!    FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
//!    for more details.
//!
//!    This thermal hydraulics library
//!    contains some code copied from GeN-Foam, and OpenFOAM derivative.
//!    This offering is not approved or endorsed by the OpenFOAM Foundation nor
//!    OpenCFD Limited, producer and distributor of the OpenFOAM(R)software via
//!    www.openfoam.com, and owner of the OPENFOAM(R) and OpenCFD(R) trademarks.
//!    Nor is it endorsed by the authors and owners of GeN-Foam.
//!
//!    You should have received a copy of the GNU General Public License
//!    along with this program.  If not, see <http://www.gnu.org/licenses/>.
//!
//! © All rights reserved. Theodore Kay Chen Ong,
//! Singapore Nuclear Research and Safety Initiative,
//! Per F. Peterson,
//! University of California, Berkeley Thermal Hydraulics Laboratory
//!
//! Main author of the code: Theodore Kay Chen Ong, supervised by
//! Professor Per F. Peterson
//!
//! Btw, I no affiliation with the Rust Foundation.
//!
#![warn(missing_docs)]
// `no_std` + `alloc` without the default `std` feature (gh:#1601, epic
// gh:#1585). Unit tests always build with `std`.
#![cfg_attr(not(any(feature = "std", test)), no_std)]
#![cfg_attr(not(feature = "std"), allow(dead_code, unused_imports, unused_variables, unused_mut))]

extern crate alloc;
extern crate approx_nostd as approx;
extern crate ndarray_nostd as ndarray;
extern crate thiserror_nostd as thiserror;

/// What the `std` prelude gives every module and a `no_std` build has to
/// import: the `alloc` types and macros, and `petir::real::Real` for the
/// float methods `core` lacks (`sqrt`, `floor`, ...). Glob-imported by each
/// module in `no_std` builds only, so a `std` build resolves every name, and
/// computes every number, exactly as before.
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
pub(crate) mod nostd_prelude {
    pub(crate) use alloc::borrow::ToOwned;
    pub(crate) use alloc::boxed::Box;
    pub(crate) use alloc::format;
    pub(crate) use alloc::string::{String, ToString};
    pub(crate) use alloc::vec;
    pub(crate) use alloc::vec::Vec;
    pub(crate) use petir::real::Real;
}
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use nostd_prelude::*;

/// `std::thread`'s `spawn`, `JoinHandle` and `sleep` in a `std` build,
/// unchanged. Without `std` (gh:#1601) there are no threads: `spawn` runs
/// its closure at once and `join` hands back the result. Every spawned
/// closure in this crate works on its own clone and is joined before its
/// result is used, so the numbers, and the order they are combined in, are
/// the same. `sleep` returns at once.
pub mod thread {
    #[cfg(any(feature = "std", test))]
    pub use std::thread::{sleep, spawn, Builder, JoinHandle};

    /// A finished "thread": the closure has already run.
    #[cfg(not(any(feature = "std", test)))]
    #[derive(Debug)]
    pub struct JoinHandle<T>(T);

    #[cfg(not(any(feature = "std", test)))]
    impl<T> JoinHandle<T> {
        /// The closure's result. Never an error: nothing can panic across
        /// a thread boundary that does not exist.
        pub fn join(self) -> Result<T, core::convert::Infallible> {
            Ok(self.0)
        }
    }

    /// Run `f` now.
    #[cfg(not(any(feature = "std", test)))]
    pub fn spawn<F, T>(f: F) -> JoinHandle<T>
    where
        F: FnOnce() -> T,
    {
        JoinHandle(f())
    }

    /// No clock to wait on without `std`.
    #[cfg(not(any(feature = "std", test)))]
    pub fn sleep(_dur: core::time::Duration) {}
}

/// `std::sync::Mutex` in a `std` build, unchanged. Without `std`
/// (gh:#1601), a `spin::Mutex` behind the same `new` / `lock` signatures; a
/// spin lock is never poisoned, so `lock` always returns `Ok`.
pub mod sync {
    #[cfg(any(feature = "std", test))]
    pub use std::sync::Mutex;

    /// A spin lock standing in for `std::sync::Mutex`.
    #[cfg(not(any(feature = "std", test)))]
    #[derive(Debug, Default)]
    pub struct Mutex<T>(spin::Mutex<T>);

    #[cfg(not(any(feature = "std", test)))]
    impl<T> Mutex<T> {
        /// Wrap `value`.
        pub const fn new(value: T) -> Self {
            Self(spin::Mutex::new(value))
        }
        /// Lock; never poisoned.
        pub fn lock(&self) -> Result<spin::MutexGuard<'_, T>, core::convert::Infallible> {
            Ok(self.0.lock())
        }
    }
}

/// `std::time::SystemTime` in a `std` build, unchanged. Without `std`
/// (gh:#1601) there is no clock: `now()` is a fixed instant and `elapsed()`
/// is zero, so wall-clock timing reads 0 s and real-time pacing does not
/// wait.
pub mod time {
    #[cfg(any(feature = "std", test))]
    pub use std::time::SystemTime;

    /// A clock reading without a clock.
    #[cfg(not(any(feature = "std", test)))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub struct SystemTime;

    #[cfg(not(any(feature = "std", test)))]
    impl SystemTime {
        /// The only instant there is.
        pub fn now() -> Self {
            SystemTime
        }
        /// Always zero.
        pub fn elapsed(&self) -> Result<core::time::Duration, core::convert::Infallible> {
            Ok(core::time::Duration::ZERO)
        }
    }
}

extern crate uom;

// /// for mostly incompressible fluids using the Boussinesq Approximation
// /// that is, density doesn't change much except for natural convection
// ///
// /// also, radiation heat transfer is NOT included in this one (yet)
// /// though to be honest, it is not too different in implementation compared
// /// to conduction
// pub mod boussinesq_solver;

/// for mostly incompressible fluids using the Boussinesq Approximation
/// that is, density doesn't change much except for natural convection
///
/// also, radiation heat transfer is NOT included in this one (yet)
/// though to be honest, it is not too different in implementation compared
/// to conduction

/// provides error types for tuas_boussinesq_solver
pub mod tuas_lib_error;

/// PETIR-backed root finding, quadrature and spline tables, with the
/// convergence semantics of the `peroxide`/`roots` calls they replaced
/// (gh:#989).
pub(crate) mod numerical_methods;

/// Pure-Rust dense LU solver (`SquareMatrix`), ~~inlined from `outram-foam-basic-lib`
/// so this crate has no `outram-foam-basic-lib` dependency~~ **CORRECTED
/// 2026-12-14:** re-exported from `outram-foam-basic-lib`, which this crate
/// depends on directly (and already did indirectly through
/// `outram-park-fork-coolprop` since gh:#1320) — see the module doc.
pub mod matrix;

#[warn(missing_docs)]
/// prelude, for easy importing
pub mod prelude;

#[warn(missing_docs)]
/// Module specifically for thermophysical properties
/// For liquids and solids with almost invariable density
///
pub mod boussinesq_thermophysical_properties;

#[warn(missing_docs)]
/// Module for correlations of fluid mechanics
/// suitable for tuas_boussinesq_solver (single phase, negligble density changes
/// except for buoyancy)
pub mod fluid_mechanics_correlations;

#[warn(missing_docs)]
/// Module for heat transfer correlations
/// suitable for tuas_boussinesq_solver (single phase, negligble density changes
/// except for buoyancy)
pub mod heat_transfer_correlations;

#[warn(missing_docs)]
/// specific dimensions for control volume construction
pub mod control_volume_dimensions;

#[warn(missing_docs)]
/// Module for boundary conditions
pub mod boundary_conditions;

/// Module for single control volumes (mainly for fluid control volumes,
/// but solid control volumes are set by setting flowrate to zero)
///
/// Single control volumes by default have functions which abstract away
/// the details of calculating heat transfer between different
/// single control volumes as well as between single control volumes and
/// different boundary conditions
///
/// This will abstract away some functionality of the following
/// modules, and is therefore dependent on these modules:
///
/// 1. boussinesq_thermophysical_properties
/// 2. fluid_mechanics_correlations
/// 3. heat_transfer_correlations
/// 4. control_volume_dimensions
/// 5. boundary_conditions
///
/// By itself, it will NOT contain functions on how to interact with array
/// control volumes. This is to prevent overbloated hard to read code
#[warn(missing_docs)]
pub mod single_control_vol;

/// Module for array control volumes (mainly for fluid control volumes,
/// but solid control volumes are set by setting flowrate to zero)
/// suitable for tuas_boussinesq_solver (single phase, negligble density changes
/// except for buoyancy)
///
/// also contains code to help calculate pressure drop and mass flow rate
/// amongst multiple fluid components (eg. pipes) which are usually
/// represented by array control volumes
/// This will abstract away some functionality of the following
/// modules, and is therefore dependent on these modules:
///
/// 1. boussinesq_thermophysical_properties
/// 2. fluid_mechanics_correlations
/// 3. heat_transfer_correlations
/// 4. control_volume_dimensions
/// 5. boundary_conditions
/// 6. single_control_vol
///
/// By itself, it will NOT contain functions on how to interact with array
/// control volumes. This is to prevent overbloated hard to read code
#[warn(missing_docs)]
pub mod array_fluid_collections;

/// Module for pre-built-components
/// suitable for tuas_boussinesq_solver (single phase, negligble density changes
/// except for buoyancy)
///
/// It's dependent on all the other modules within the tuas_boussinesq_solver
///
/// You don't want to write everything from scratch right?
#[warn(missing_docs)]
pub mod pre_built_components;

/// Test-support helpers for verification & validation (V&V) tests.
///
/// Compiled only under `cfg(test)`, so it adds nothing to the public API.
/// Its single job is to give every CSV-writing test a deterministic output
/// location under the crate's gitignored `verification_and_validation/`
/// folder, so the raw simulation traces land in one predictable place for
/// plotting regardless of the directory a test happens to run from.
#[cfg(test)]
pub(crate) mod vnv_test_support {
    use std::path::PathBuf;

    /// Deterministic path for a V&V CSV output file.
    ///
    /// Returns `<crate manifest dir>/verification_and_validation/<file_name>`,
    /// creating the `verification_and_validation/` directory first if it does
    /// not exist (so a test never fails on a missing folder). The path is built
    /// from `CARGO_MANIFEST_DIR`, so it is independent of the test process's
    /// current working directory.
    ///
    /// # Parameters
    /// - `file_name`: a bare CSV file name such as `"ciet_heater_steady_state.csv"`
    ///   (no directory components). Name it per test/dataset so the output is
    ///   easy to find and plot.
    ///
    /// The returned [`PathBuf`] is accepted directly by `csv::Writer::from_path`.
    pub fn vnv_csv_path(file_name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("verification_and_validation");
        std::fs::create_dir_all(&dir)
            .expect("could not create verification_and_validation output directory");
        dir.join(file_name)
    }
}
