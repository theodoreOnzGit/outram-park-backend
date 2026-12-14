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

//! **OpenFOAM maths** shared by the workspace (maintainer direction,
//! 2026-12-14, gh:#2081): "petir could have an openfoam module, for some
//! openfoam maths to go there, the rule is to minimise duplication, and also
//! allow other modules to use openfoam math modules. you can reexport
//! openfoam math modules in outram-foam-basic-lib".
//!
//! # Lineage
//!
//! Everything here is **ported** from OpenFOAM (GPL-3.0), not written fresh.
//! Each item names the upstream file it translates. It lives in PETIR, not in
//! `outram-foam-basic-lib`, so that crates which need one OpenFOAM routine
//! (`teh-o-prke`, `tuas_boussinesq_solver`) can reach it without the whole
//! finite-volume library, and so that there is one copy. `outram-foam-basic-lib`
//! re-exports this module as `outram_foam_basic_lib::openfoam_math`.
//!
//! What OpenFOAM maths already lives elsewhere in PETIR, and is not moved:
//! [`SquareMatrix`](crate::linalg::square_matrix::SquareMatrix) itself
//! (`Foam::scalarSquareMatrix`, Crout LU from `LUDecompose`) is in
//! [`crate::linalg`], because the rest of PETIR builds on it; it is
//! re-exported here for discoverability.
//!
//! # Contents
//!
//! - [`scalar_matrices`]: `Foam::solve(scalarSquareMatrix&, List<Type>&)`,
//!   Gaussian elimination with partial pivoting, as
//!   [`SquareMatrix::solve_gaussian_openfoam`] and the free function
//!   [`solve_gaussian`].

pub mod scalar_matrices;

pub use crate::linalg::square_matrix::{MatrixError, SquareMatrix};
pub use scalar_matrices::solve_gaussian;
