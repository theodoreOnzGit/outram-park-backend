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

//! Pure-Rust dense solvers: a **re-export** of `outram-foam-basic-lib`'s
//! `matrix::SquareMatrix` and `matrix::MatrixError`.
//!
//! ~~This is a *deliberate duplication*: `teh-o-prke` needs only this small
//! self-contained LU solver from `outram-foam-basic-lib`, so the code is copied
//! here to remove the `outram-foam-basic-lib` path dependency entirely. That keeps
//! the inter-crate dependency graph acyclic when a future full `tampines`
//! (multiphase-flow) crate and `nee_soon` compose `teh-o-prke` and
//! `tuas_boussinesq_solver` together — decoupling is preferred over DRY here.
//! `tuas_boussinesq_solver` carries an identical inlined copy for the same
//! reason. If the LU algorithm is ever changed, update all copies.~~
//!
//! **CORRECTED 2026-12-14:** the copy is gone. `teh-o-prke` now depends on
//! `outram-foam-basic-lib` directly and this module re-exports its solver,
//! so `crate::matrix::SquareMatrix` and the prelude keep working. The copy
//! had drifted: besides the LU it carried `solve_gaussian_openfoam`, the port
//! of OpenFOAM's `Foam::solve` Gaussian elimination (gh:#1439) that the
//! GeN-Foam point-kinetics step needs for bit-identity. That method moved,
//! unchanged, into `outram-foam-basic-lib`, beside the LU it was copied from;
//! the other function bodies were already the same as upstream (only
//! `rustfmt` layout differed), so every solve gives bit-identical results.
//! The graph stays acyclic: `outram-foam-basic-lib` depends on none of
//! `teh-o-prke`, `chem-eng`, TUAS or `nee_soon`, and with default features
//! off it brings in only `petir`, `thiserror` and `uom`, which this crate
//! already uses. `tuas_boussinesq_solver` made the same switch the same day.
//!
//! **Moved again 2026-12-14 (gh:#2081, maintainer direction to deduplicate):**
//! `outram-foam-basic-lib`'s `SquareMatrix` was itself identical to PETIR's
//! `petir::linalg::square_matrix`, so PETIR's copy is now the only one and
//! `outram-foam-basic-lib` re-exports it. `solve_gaussian_openfoam` now lives
//! in `petir::openfoam::scalar_matrices`. This re-export therefore reaches
//! PETIR's copy; the import path here is unchanged.
//!
//! Pure Rust, no `ndarray`, no BLAS/LAPACK (`outram-foam-basic-lib` pulls in
//! `ndarray-linalg` only behind its opt-in `blas-bench` feature), so it builds
//! unchanged on Android and in a `no_std` build. The tests below stay here so
//! this crate keeps its own check on the solvers it uses.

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
    fn openfoam_elimination_solves_3x3_and_pivots() {
        // A = [2 1 1; 1 3 1; 1 1 4], solution (1, 2, 3); and a zero leading pivot
        let mut m = SquareMatrix::new(3);
        for (i, row) in [[2.0, 1.0, 1.0], [1.0, 3.0, 1.0], [1.0, 1.0, 4.0]].iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                m.set(i, j, *v);
            }
        }
        let x = m.solve_gaussian_openfoam(&[7.0, 10.0, 15.0]).unwrap();
        assert!((x[0] - 1.0).abs() < 1e-12 && (x[1] - 2.0).abs() < 1e-12 && (x[2] - 3.0).abs() < 1e-12);
        let mut p = SquareMatrix::new(2);
        p.set(0, 1, 1.0);
        p.set(1, 0, 2.0);
        let y = p.solve_gaussian_openfoam(&[3.0, 4.0]).unwrap();
        assert_eq!(y, vec![2.0, 3.0]);
    }

    #[test]
    fn openfoam_elimination_reports_singular_and_short_rhs() {
        let mut m = SquareMatrix::new(2);
        for i in 0..2 {
            for j in 0..2 {
                m.set(i, j, 1.0);
            }
        }
        assert!(matches!(
            m.solve_gaussian_openfoam(&[2.0, 2.0]),
            Err(MatrixError::Singular { col: 1 })
        ));
        assert!(m.solve_gaussian_openfoam(&[2.0]).is_err());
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
