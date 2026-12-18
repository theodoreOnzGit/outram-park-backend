// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
// Derived from OpenFOAM (www.openfoam.com)
// Copyright (C) 2004-2023 OpenFOAM Foundation
// Copyright (C) 2016-2023 OpenCFD Ltd.
//
// This file is part of OUTRAM PARK.
//
// OUTRAM PARK is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or (at your
// option) any later version.
//
// OUTRAM PARK is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// General Public License for more details.
//
// You should have received a copy of the GNU General Public License along
// with OUTRAM PARK.  If not, see <https://www.gnu.org/licenses/>.

//! **This is OUTRAM PARK's independent Rust translation of selected
//! OpenFOAM® primitive/finite-volume algorithms — it is not the official
//! OpenFOAM® software and is not affiliated with, endorsed by, or
//! sanctioned by OpenCFD Ltd. or the ESI Group.** OpenFOAM® is a registered
//! trademark of OpenCFD Limited. See `TRADEMARKS.md` (this crate's
//! directory, mirrored from the workspace root) for the full attribution
//! and non-affiliation notice.

//!
//! # `no_std` + `alloc` (gh:#1586)
//!
//! With its default `std` feature off the crate is `no_std` + `alloc`: the
//! physics (meshes, fields, the finite-volume operators, the LDU and Krylov
//! solvers, the ODE integrators, thermophysics, radiation) builds for a
//! bare-metal target (`cargo check -p outram-foam-basic-lib
//! --no-default-features --target x86_64-unknown-none`). `std` carries what
//! needs an operating system: the case reader/writer's files (`io`),
//! wall-clock timing, the thread pools (`math::parallel`, `ode::parallel`)
//! and the compute-backend probe. In a `no_std` build the float methods
//! `core` lacks (`sqrt`, `floor`, `mul_add`, ...) come from
//! `petir::real::Real` (`libm`); with `std` they are `std`'s own, so a `std`
//! build computes exactly what it did before. Unit tests always build with
//! `std`.

#![cfg_attr(not(any(feature = "std", test)), no_std)]

extern crate alloc;
// `thiserror` without its `std` default (the root's `thiserror-nostd` key,
// gh:#1586), under the name the code uses.
extern crate thiserror_nostd as thiserror;

/// What the `std` prelude gives every module and a `no_std` build has to
/// import: the `alloc` types and macros, and `petir::real::Real` for the
/// float methods `core` lacks. Each module glob-imports it in `no_std`
/// builds only, so a `std` build resolves every name exactly as before.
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

/// Cross-layer — where a numerical kernel runs (`ComputeBackend`: serial,
/// multi-CPU via `rayon`, or GPU via `wgpu`), the worker-count policy, and the
/// backend-selection rule. Dispatch only, no kernels.
pub mod compute;
/// Layer 2 — field containers (`VolField`/`SurfaceField`), boundary
/// conditions, and field-level tensor algebra.
pub mod fields;
/// Layer 4 — field-level fluid and solid thermodynamics (`FluidThermo`,
/// `SolidThermo`, `PsiThermo`, `RhoThermo`).
pub mod fluid_thermo;
/// Layer 3 — finite-volume discretisation operators (`fvc` explicit, `fvm`
/// implicit, and `adjust_phi` continuity correction).
pub mod fv_operators;
/// Layer 3 — optional source terms attached to finite-volume equations,
/// OpenFOAM's `fvOptions` (Foundation `fvModels`) mechanism.
pub mod fv_options;
/// Layer 1f — one-dimensional data interpolation (linear and spline).
pub mod interpolation;
/// OpenFOAM ASCII case I/O — `FoamFile` dictionaries, `polyMesh` read/write,
/// time-directory field read/write, and whole-case reading.
pub mod io;
/// Layer 2 — asymmetric Krylov iterative solvers (BiCGStab, restarted GMRES)
/// and preconditioners (Jacobi, ILU(0)) for the sparse `LduMatrix`.
pub mod krylov;
/// Layer 2 — sparse LDU (lower/diagonal/upper) matrices, the assembled
/// `FvMatrix`, and iterative linear solvers (CG, Gauss–Seidel, GAMG).
pub mod ldu_matrix;
/// Layer 2 — the discretisation-agnostic `LinearOperator` contract and the
/// generic Krylov drivers (`cg_op`, `bicgstab_op`, `gmres_op`) written against
/// it, so a finite-element crate can reuse this solver layer without adopting
/// the finite-volume `LduMatrix` layout (GitHub issue #175). Purely additive:
/// the existing finite-volume solvers are unchanged.
pub mod linear_operator;
pub mod limiters;
/// Layer 1g — mathematical special functions (inverse error function,
/// incomplete gamma functions and their inverse).
pub mod math;
/// Layer 1b — dense `SquareMatrix` with direct (LU) solve.
pub mod matrix;
/// PETIR's OpenFOAM maths module (`petir::openfoam`), re-exported so
/// callers of this crate find the OpenFOAM routines that live in PETIR
/// (gh:#2081): one copy in the workspace, reachable from here.
pub use petir::openfoam as openfoam_math;
/// Layer 2 — the finite-volume mesh: cells, faces, boundary patches, and
/// geometric metrics.
pub mod mesh;
/// Layer 1e — ordinary-differential-equation solvers (Euler, RKF45,
/// Rosenbrock23).
pub mod ode;
/// Layers 1c/1d — polynomial evaluation and closed-form equation solvers
/// (linear, quadratic, cubic).
pub mod polynomial;
/// Convenience re-exports of the most commonly used types and functions.
pub mod prelude;

/// P1 thermal radiation (ESI v2506): `G` equation, Marshak BCs, `Ru`/`Rp` (gh:#1379).
pub mod radiation;
/// `viewFactor` surface-to-surface radiation (ESI v2506), serial direct solver, reading `viewFactorsGen` output (gh:#1529).
pub mod view_factor_radiation;
/// `viewFactorsGen` view-factor generator (ESI v2506), serial, no agglomeration (gh:#1540).
pub mod view_factor_generation;

/// `indexedOctree` of ESI v2506 (build, `findNearest`, `findLine`), moved here from `outram-foam-mesh` for gh:#1564.
pub mod esi_octree;
/// Layer 1a — dimensionless scalar constants and the tensor-algebra
/// primitives (`Vector3`, `Tensor`, `SymmTensor`, `SphericalTensor`).
pub mod primitives;
/// Layer 5 (small solver) — steady heat conduction with a volumetric source,
/// the steady form of `laplacianFoam`, with radial and voxel meshers, a
/// closed-form verification reference and an energy balance (gh:#949).
pub mod steady_conduction;
/// Layer 1h — specie-level thermophysics: equations of state, thermo, and
/// transport models.
pub mod thermophysics;
/// Small meshes for tests, shared by the outram-foam crates (gh:#2085).
pub mod test_support;

/// this part is extension in Rust
/// Now under here, I want to expose the openfoam primitives to something
/// that can be human readable
///
/// Also useful add-ons for the underlying libraries are put here,
/// eg. generating one dimensional meshes for system code type simulations
/// in TAMPINES
pub mod interface;
