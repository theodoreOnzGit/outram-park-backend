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

/// Sparse LDU (lower-diagonal-upper) matrix for FV implicit operators.
///
/// Mirrors `Foam::lduMatrix` from
/// `src/OpenFOAM/matrices/lduMatrix/lduMatrix/lduMatrix.H`.
///
/// Storage follows OpenFOAM's face-addressing convention:
/// ```text
/// A·x[c] = diag[c]·x[c]
///          + Σ_{f: owner[f]=c} upper[f]·x[neighbour[f]]
///          + Σ_{f: neighbour[f]=c} lower[f]·x[owner[f]]
/// ```
/// For a symmetric matrix (e.g. Laplacian), `lower[f] == upper[f]`.
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
#[derive(Debug, Clone)]
pub struct LduMatrix {
    /// Number of cells (matrix rows/columns; length of `diag`).
    pub n_cells: usize,
    /// Number of internal faces (length of `lower`/`upper`).
    pub n_internal_faces: usize,

    /// Diagonal coefficients, length `n_cells`.
    pub diag: Vec<f64>,
    /// Lower off-diagonal (neighbour → owner contribution), length `n_internal_faces`.
    pub lower: Vec<f64>,
    /// Upper off-diagonal (owner → neighbour contribution), length `n_internal_faces`.
    pub upper: Vec<f64>,

    /// Owner cell index per internal face (shared with `FvMesh`).
    pub owner: Vec<usize>,
    /// Neighbour cell index per internal face (shared with `FvMesh`).
    pub neighbour: Vec<usize>,
}

impl LduMatrix {
    /// Allocate a zero-filled LDU matrix for `n_cells` cells connected by the
    /// internal faces given by `owner`/`neighbour` (one entry per internal face,
    /// with `owner[f] < neighbour[f]`). All coefficients start at 0.0.
    pub fn new(n_cells: usize, owner: Vec<usize>, neighbour: Vec<usize>) -> Self {
        let n_int = owner.len();
        debug_assert_eq!(neighbour.len(), n_int);
        Self {
            n_cells,
            n_internal_faces: n_int,
            diag: vec![0.0; n_cells],
            lower: vec![0.0; n_int],
            upper: vec![0.0; n_int],
            owner,
            neighbour,
        }
    }

    /// Matrix–vector product `y = A·x` (used for residual calculation).
    pub fn multiply(&self, x: &[f64]) -> Vec<f64> {
        debug_assert_eq!(x.len(), self.n_cells);
        let mut y = vec![0.0_f64; self.n_cells];

        // Diagonal
        for c in 0..self.n_cells {
            y[c] += self.diag[c] * x[c];
        }

        // Off-diagonal (both lower and upper contributions per face)
        for f in 0..self.n_internal_faces {
            let o = self.owner[f];
            let n = self.neighbour[f];
            y[o] += self.upper[f] * x[n];
            y[n] += self.lower[f] * x[o];
        }

        y
    }

    /// Residual `r = b - A·x`.
    pub fn residual(&self, x: &[f64], b: &[f64]) -> Vec<f64> {
        let ax = self.multiply(x);
        b.iter().zip(ax.iter()).map(|(bi, ai)| bi - ai).collect()
    }

    /// L1-scaled norm of residual: `||r||₁ / (||A·x||₁ + ε)`.
    pub fn normalised_residual(&self, x: &[f64], b: &[f64]) -> f64 {
        let ax = self.multiply(x);
        let r_norm: f64 = b
            .iter()
            .zip(ax.iter())
            .map(|(bi, ai)| (bi - ai).abs())
            .sum();
        let ax_norm: f64 =
            ax.iter().map(|a| a.abs()).sum::<f64>() + b.iter().map(|bi| bi.abs()).sum::<f64>();
        let denom = ax_norm * 0.5;
        if denom < f64::EPSILON {
            r_norm
        } else {
            r_norm / denom
        }
    }

    /// The residual `rA = b - A x` in upstream's operation order
    /// (`lduMatrix::residual`, ESI v2506 `lduMatrixATmul.C`): `rA = source -
    /// diag*psi` per cell, then per face `rA[u] -= lower*psi[l]` and
    /// `rA[l] -= upper*psi[u]`. [`Self::residual`] forms `A x` first and
    /// subtracts, which rounds differently. Coupled interfaces do not exist in
    /// this matrix type (seam faces are ordinary faces here), so they do not
    /// enter.
    pub fn openfoam_residual(&self, x: &[f64], b: &[f64]) -> Vec<f64> {
        let mut r = vec![0.0_f64; self.n_cells];
        for c in 0..self.n_cells {
            r[c] = b[c] - self.diag[c] * x[c];
        }
        for f in 0..self.n_internal_faces {
            let (l, u) = (self.owner[f], self.neighbour[f]);
            r[u] -= self.lower[f] * x[l];
            r[l] -= self.upper[f] * x[u];
        }
        r
    }

    /// Upstream `lduMatrix::solver::normFactor` (`DEFAULT_NORM`, ESI v2506
    /// `lduMatrixSolver.C`): `sum(|A psi - xRef sumA| + |b - xRef sumA|) +
    /// small` with `xRef = average(psi)`, `small = 1e-20`. `ax` is `A psi` as
    /// upstream's `Amul` forms it ([`Self::multiply`] has the same order).
    pub fn openfoam_norm_factor(&self, psi: &[f64], b: &[f64], ax: &[f64]) -> f64 {
        let n = self.n_cells;
        let ones = vec![1.0_f64; n];
        let sum_a = self.multiply(&ones);
        let mut s = 0.0_f64;
        for v in psi {
            s += v;
        }
        let x_ref = s / n as f64;
        let mut norm = 0.0_f64;
        for c in 0..n {
            let pa = sum_a[c] * x_ref;
            norm += (ax[c] - pa).abs() + (b[c] - pa).abs();
        }
        norm + 1e-20
    }

    /// The initial residual OpenFOAM prints ("Initial residual = ..." in the
    /// solver log): `sum|b - A x| / normFactor`, with `normFactor = sum(|A x -
    /// xRef sumA| + |b - xRef sumA|) + 1e-20`, `xRef` the average of `x` and
    /// `sumA` the row sums of `A` (upstream `lduMatrix::solver::normFactor`,
    /// `lduMatrixSolver.C`; coupled-boundary interfaces do not exist in this
    /// matrix type, so they do not enter). gh:#1363: lets a run be compared
    /// with an upstream log, which [`Self::normalised_residual`] (a different
    /// normalisation) cannot.
    pub fn openfoam_initial_residual(&self, x: &[f64], b: &[f64]) -> f64 {
        let n = self.n_cells;
        let ax = self.multiply(x);
        let ones = vec![1.0_f64; n];
        let sum_a = self.multiply(&ones);
        let x_ref = x.iter().sum::<f64>() / n as f64;
        let mut res = 0.0_f64;
        let mut norm = 0.0_f64;
        for c in 0..n {
            let pa = sum_a[c] * x_ref;
            res += (b[c] - ax[c]).abs();
            norm += (ax[c] - pa).abs() + (b[c] - pa).abs();
        }
        res / (norm + 1e-20)
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_relative_eq;

    /// gh:#1363: from x = 0 the residual is |b|/|b| = 1 (upstream's first-step
    /// "Initial residual = 1"); at the exact solution it is 0.
    #[test]
    fn openfoam_initial_residual_is_one_from_zero_and_zero_at_solution() {
        let mut m = LduMatrix::new(2, vec![0], vec![1]);
        m.diag = vec![2.0, 2.0];
        m.upper = vec![-1.0];
        m.lower = vec![-1.0];
        let b = [1.0, 0.0];
        assert_relative_eq!(m.openfoam_initial_residual(&[0.0, 0.0], &b), 1.0, epsilon = 1e-12);
        assert_relative_eq!(
            m.openfoam_initial_residual(&[2.0 / 3.0, 1.0 / 3.0], &b),
            0.0,
            epsilon = 1e-12
        );
    }

    /// 2×2 identity:  diag = [1, 1], lower = upper = [] (no off-diag)
    fn identity_2x2() -> LduMatrix {
        let mut m = LduMatrix::new(2, vec![], vec![]);
        m.diag[0] = 1.0;
        m.diag[1] = 1.0;
        m
    }

    /// Symmetric tridiagonal for 3 cells connected by 2 internal faces:
    /// ```
    ///  A = [ 2 -1  0 ]
    ///      [-1  2 -1 ]
    ///      [ 0 -1  2 ]
    /// ```
    fn tridiag_3x3() -> LduMatrix {
        // faces: f0 = (0,1), f1 = (1,2)
        let mut m = LduMatrix::new(3, vec![0, 1], vec![1, 2]);
        m.diag = vec![2.0, 2.0, 2.0];
        m.upper = vec![-1.0, -1.0];
        m.lower = vec![-1.0, -1.0];
        m
    }

    #[test]
    fn identity_multiply() {
        let m = identity_2x2();
        let x = vec![3.0, 7.0];
        let y = m.multiply(&x);
        assert_relative_eq!(y[0], 3.0);
        assert_relative_eq!(y[1], 7.0);
    }

    #[test]
    fn tridiag_multiply() {
        let m = tridiag_3x3();
        // A · [1, 1, 1] = [1, 0, 1]  (boundary rows get diag contribution minus off-diag)
        let x = vec![1.0, 1.0, 1.0];
        let y = m.multiply(&x);
        assert_relative_eq!(y[0], 2.0 * 1.0 + (-1.0) * 1.0, epsilon = 1e-12);
        assert_relative_eq!(
            y[1],
            (-1.0) * 1.0 + 2.0 * 1.0 + (-1.0) * 1.0,
            epsilon = 1e-12
        );
        assert_relative_eq!(y[2], (-1.0) * 1.0 + 2.0 * 1.0, epsilon = 1e-12);
    }

    #[test]
    fn residual_exact_solution() {
        let m = identity_2x2();
        let b = vec![3.0, 7.0];
        let x = vec![3.0, 7.0]; // exact solution
        let r = m.residual(&x, &b);
        assert_relative_eq!(r[0], 0.0, epsilon = 1e-15);
        assert_relative_eq!(r[1], 0.0, epsilon = 1e-15);
    }
}
