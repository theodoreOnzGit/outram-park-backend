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

//! Pure-Rust dense LU solver: a **re-export** of `outram-foam-basic-lib`'s
//! `matrix::SquareMatrix` and `matrix::MatrixError`.
//!
//! ~~This is a *deliberate duplication*: `tuas_boussinesq_solver` needs only this small
//! self-contained LU solver from `outram-foam-basic-lib`, so the code is copied
//! here to remove the `outram-foam-basic-lib` path dependency entirely. That keeps
//! the inter-crate dependency graph acyclic when a future full `tampines`
//! (multiphase-flow) crate and `nee_soon` compose `teh-o-prke` and
//! `tuas_boussinesq_solver` together — decoupling is preferred over DRY here.
//! `teh-o-prke` carries an identical inlined copy for the same reason. If the
//! LU algorithm is ever changed, update all copies.~~
//!
//! **CORRECTED 2026-12-14:** the decoupling this copy was made for no longer
//! held. Since 2026-11-10 (gh:#1320) TUAS depends on
//! `outram-park-fork-coolprop`, which depends on `outram-foam-basic-lib`, so
//! the crate was linked against `outram-foam-basic-lib` anyway and carried a
//! second copy of its solver beside it. The copy is gone: TUAS now depends on
//! `outram-foam-basic-lib` directly and this module re-exports its solver, so
//! `crate::matrix::SquareMatrix` keeps working for every caller. The graph
//! stays acyclic: `outram-foam-basic-lib` depends on neither TUAS nor
//! CoolProp. Checked before the switch: the removed copy and
//! `outram-foam-basic-lib/src/matrix/square_matrix.rs` had the same function
//! bodies (only `rustfmt` layout differed; upstream adds `inverse` and
//! `multiply_vector`), so every solve gives bit-identical results.
//! `teh-o-prke` made the same switch the same day.
//!
//! Pure Rust, no `ndarray`, no BLAS/LAPACK (`outram-foam-basic-lib` pulls in
//! `ndarray-linalg` only behind its opt-in `blas-bench` feature), so it builds
//! unchanged on Android and in a `no_std` build. The tests below stay here so
//! TUAS keeps its own check on the solver it uses.
//!
//! **Moved again 2026-12-14 (gh:#2081, maintainer direction to deduplicate):**
//! `outram-foam-basic-lib`'s `SquareMatrix` was itself identical to PETIR's
//! `petir::linalg::square_matrix`, so PETIR's copy is now the only one and
//! `outram-foam-basic-lib` re-exports it. `solve_gaussian_openfoam` now lives
//! in `petir::openfoam::scalar_matrices`. This re-export therefore reaches
//! PETIR's copy; the import path here is unchanged.

pub use outram_foam_basic_lib::matrix::{MatrixError, SquareMatrix};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lu_solve_2x2() {
        // 2x + y = 5,  x + 3y = 10  →  x = 1, y = 3
        let mut m = SquareMatrix::new(2);
        m.set(0, 0, 2.0);
        m.set(0, 1, 1.0);
        m.set(1, 0, 1.0);
        m.set(1, 1, 3.0);
        let x = m.solve(&[5.0, 10.0]).unwrap();
        assert!((x[0] - 1.0).abs() < 1e-12, "x={}", x[0]);
        assert!((x[1] - 3.0).abs() < 1e-12, "y={}", x[1]);
    }

    #[test]
    fn lu_solve_3x3() {
        // A = [2 1 1; 1 3 1; 1 1 4], RHS chosen so solution = (1,2,3)
        let mut m = SquareMatrix::new(3);
        m.set(0, 0, 2.0);
        m.set(0, 1, 1.0);
        m.set(0, 2, 1.0);
        m.set(1, 0, 1.0);
        m.set(1, 1, 3.0);
        m.set(1, 2, 1.0);
        m.set(2, 0, 1.0);
        m.set(2, 1, 1.0);
        m.set(2, 2, 4.0);
        let x = m.solve(&[7.0, 10.0, 15.0]).unwrap();
        assert!((x[0] - 1.0).abs() < 1e-12, "x={}", x[0]);
        assert!((x[1] - 2.0).abs() < 1e-12, "y={}", x[1]);
        assert!((x[2] - 3.0).abs() < 1e-12, "z={}", x[2]);
    }

    #[test]
    fn lu_solve_needs_pivoting() {
        // First row has a zero on the diagonal — requires pivoting
        // 0·x + 1·y = 3,  2·x + 0·y = 4  →  x=2, y=3
        let mut m = SquareMatrix::new(2);
        m.set(0, 0, 0.0);
        m.set(0, 1, 1.0);
        m.set(1, 0, 2.0);
        m.set(1, 1, 0.0);
        let x = m.solve(&[3.0, 4.0]).unwrap();
        assert!((x[0] - 2.0).abs() < 1e-12, "x={}", x[0]);
        assert!((x[1] - 3.0).abs() < 1e-12, "y={}", x[1]);
    }

    #[test]
    fn singular_matrix_returns_err() {
        // A = [[1, 1], [1, 1]] — rank 1
        let mut m = SquareMatrix::new(2);
        m.set(0, 0, 1.0);
        m.set(0, 1, 1.0);
        m.set(1, 0, 1.0);
        m.set(1, 1, 1.0);
        let result = m.solve(&[2.0, 2.0]);
        assert!(
            matches!(result, Err(MatrixError::Singular { .. })),
            "expected Singular, got {:?}",
            result
        );
    }

    #[test]
    fn scaled_pivoting_large_row_contrast() {
        // A = [[1e8, 1], [1, 1e8]], solution x = [1, 1]
        let mut m = SquareMatrix::new(2);
        m.set(0, 0, 1.0e8);
        m.set(0, 1, 1.0);
        m.set(1, 0, 1.0);
        m.set(1, 1, 1.0e8);
        let rhs = [1.0e8 + 1.0, 1.0e8 + 1.0];
        let x = m.solve(&rhs).unwrap();
        assert!((x[0] - 1.0).abs() < 1e-6, "x[0]={}", x[0]);
        assert!((x[1] - 1.0).abs() < 1e-6, "x[1]={}", x[1]);
    }
}
