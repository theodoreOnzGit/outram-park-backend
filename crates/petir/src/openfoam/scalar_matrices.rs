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

//! OpenFOAM's dense Gaussian elimination, `Foam::solve` from
//! `scalarMatricesTemplates.C` (gh:#1439).
//!
//! # Provenance
//!
//! Translated from ESI v2506
//! `src/OpenFOAM/matrices/scalarMatrices/scalarMatricesTemplates.C`
//! (`Foam::solve(scalarSquareMatrix&, List<Type>&)`, GPL-3.0, OpenCFD) in
//! `teh-o-prke` (gh:#1439), moved to `outram-foam-basic-lib` on 2026-12-14
//! (`ffdd4a0e3`), and moved here the same day (gh:#2081) so that
//! [`SquareMatrix`] has one copy in the workspace. The arithmetic is unchanged
//! at every move. One mechanical edit was needed here: the private
//! `swap_entries` of the original is not visible outside
//! `linalg::square_matrix`, so the row swap reads both entries with `get` and
//! writes them with `set`. That moves the same two `f64` values, so the
//! result is bit-identical; `teh-o-prke`'s
//! `tests/genfoam_pointkinetics_vs_upstream.rs` (300/300 steps bit-identical
//! with GeN-Foam) is the gate.

use alloc::vec::Vec;

use crate::linalg::square_matrix::{MatrixError, SquareMatrix};

/// Solve `A·x = b` by **OpenFOAM's `Foam::solve(List<Type>& psi, const
/// scalarSquareMatrix&, const List<Type>& source)`** (gh:#1439): Gaussian
/// elimination with partial pivoting on the largest `|a(j,i)|` (strictly
/// greater wins, no row scaling), and NOT the Crout LU of
/// [`SquareMatrix::solve`]. It is the routine GeN-Foam's
/// `solvePointKinetics.H` calls (`solve(x, A, B)`), so a step that must
/// reproduce GeN-Foam bit for bit uses this one.
///
/// Translated from ESI v2506
/// `src/OpenFOAM/matrices/scalarMatrices/scalarMatricesTemplates.C`
/// (`Foam::solve(scalarSquareMatrix&, List<Type>&)`, GPL-3.0, OpenCFD):
/// the pivot search, the swap of columns `i..m` only, the reduction
/// `a(j,k) -= a(i,k) * a(j,i) / a(i,i)` over `k = m-1 .. i` (so `a(j,i)`
/// is still the original while `k > i`), the source update
/// `s(j) -= s(i) * (a(j,i) / a(i,i))`, and a back-substitution that
/// accumulates `sum_k a(j,k) x(k)` first. Upstream stops with a fatal
/// error when `|a(i,i)| < 1e-20` after pivoting; this returns
/// [`MatrixError::Singular`] there. `rhs` shorter than `n` returns
/// `Singular { col: 0 }`.
pub fn solve_gaussian(matrix: &SquareMatrix, rhs: &[f64]) -> Result<Vec<f64>, MatrixError> {
    let m = matrix.n();
    if rhs.len() < m {
        return Err(MatrixError::Singular { col: 0 });
    }
    let mut a = matrix.clone();
    let mut s: Vec<f64> = rhs.to_vec();
    for i in 0..m {
        let mut i_max = i;
        let mut largest = a.get(i_max, i).abs();
        for j in (i + 1)..m {
            if a.get(j, i).abs() > largest {
                i_max = j;
                largest = a.get(i_max, i).abs();
            }
        }
        if i != i_max {
            for k in i..m {
                let upper = a.get(i, k);
                let lower = a.get(i_max, k);
                a.set(i, k, lower);
                a.set(i_max, k, upper);
            }
            s.swap(i, i_max);
        }
        if a.get(i, i).abs() < 1.0e-20 {
            return Err(MatrixError::Singular { col: i });
        }
        for j in (i + 1)..m {
            let si = s.get(i).copied().unwrap_or(f64::NAN);
            let factor = a.get(j, i) / a.get(i, i);
            if let Some(slot) = s.get_mut(j) {
                *slot -= si * factor;
            }
            for k in (i..m).rev() {
                let reduced = a.get(j, k) - a.get(i, k) * a.get(j, i) / a.get(i, i);
                a.set(j, k, reduced);
            }
        }
    }
    for j in (0..m).rev() {
        let mut accumulated = 0.0_f64;
        for k in (j + 1)..m {
            accumulated += a.get(j, k) * s.get(k).copied().unwrap_or(f64::NAN);
        }
        let value = (s.get(j).copied().unwrap_or(f64::NAN) - accumulated) / a.get(j, j);
        if let Some(slot) = s.get_mut(j) {
            *slot = value;
        }
    }
    s.truncate(m);
    Ok(s)
}

impl SquareMatrix {
    /// Method form of [`solve_gaussian`]: OpenFOAM's `Foam::solve` Gaussian
    /// elimination (gh:#1439), not the Crout LU of [`solve`](Self::solve).
    /// Defined in [`crate::openfoam`] so the OpenFOAM routines sit together;
    /// the call `matrix.solve_gaussian_openfoam(&rhs)` is the same one
    /// `teh-o-prke` and `outram-foam-basic-lib` used before the move.
    pub fn solve_gaussian_openfoam(&self, rhs: &[f64]) -> Result<Vec<f64>, MatrixError> {
        solve_gaussian(self, rhs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn openfoam_elimination_solves_3x3_and_pivots() {
        // A = [2 1 1; 1 3 1; 1 1 4], solution (1, 2, 3); and a zero leading pivot
        let mut m = SquareMatrix::new(3);
        for (i, row) in [[2.0, 1.0, 1.0], [1.0, 3.0, 1.0], [1.0, 1.0, 4.0]].iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                m.set(i, j, *v);
            }
        }
        let x = match m.solve_gaussian_openfoam(&[7.0, 10.0, 15.0]) {
            Ok(x) => x,
            Err(e) => panic!("a non-singular 3x3 must solve: {e}"),
        };
        assert!((x[0] - 1.0).abs() < 1e-12 && (x[1] - 2.0).abs() < 1e-12 && (x[2] - 3.0).abs() < 1e-12);
        let mut p = SquareMatrix::new(2);
        p.set(0, 1, 1.0);
        p.set(1, 0, 2.0);
        let y = match solve_gaussian(&p, &[3.0, 4.0]) {
            Ok(y) => y,
            Err(e) => panic!("a permutation-like 2x2 must solve after the pivot: {e}"),
        };
        assert_eq!(y, vec![2.0, 3.0]);
    }

    #[test]
    fn openfoam_elimination_reports_singular_and_short_rhs() {
        let mut m = SquareMatrix::new(2);
        m.set(0, 0, 1.0);
        m.set(0, 1, 1.0);
        m.set(1, 0, 1.0);
        m.set(1, 1, 1.0);
        assert!(matches!(
            m.solve_gaussian_openfoam(&[2.0, 2.0]),
            Err(MatrixError::Singular { col: 1 })
        ));
        assert!(matches!(solve_gaussian(&m, &[2.0]), Err(MatrixError::Singular { col: 0 })));
    }
}
