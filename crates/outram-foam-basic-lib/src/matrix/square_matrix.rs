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

/// Error type for `SquareMatrix::solve`.
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
#[derive(Debug, Clone, PartialEq)]
pub enum MatrixError {
    /// The matrix is exactly singular: the LU decomposition found a zero pivot
    /// at the given column (the entire remaining column was zero).
    Singular { col: usize },
}

impl core::fmt::Display for MatrixError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            MatrixError::Singular { col } => {
                write!(f, "matrix is singular: zero pivot at column {col}")
            }
        }
    }
}

impl core::error::Error for MatrixError {}

/// Row-major n×n dense matrix of `f64`. Maps to `Foam::scalarSquareMatrix`.
///
/// LU decomposition uses Crout's algorithm with scaled partial pivoting,
/// matching `Foam::LUDecompose(scalarSquareMatrix&, labelList&)`.
#[derive(Debug, Clone)]
pub struct SquareMatrix {
    n: usize,
    data: Vec<f64>,
}

impl SquareMatrix {
    /// Allocate an `n×n` matrix initialised to all zeros.
    pub fn new(n: usize) -> Self {
        Self {
            n,
            data: vec![0.0; n * n],
        }
    }

    /// The matrix order `n` (number of rows = number of columns).
    pub fn n(&self) -> usize {
        self.n
    }

    /// Element in row `i`, column `j` (both 0-based, must be `< n`).
    ///
    /// # Out of range reads `NaN`, and never panics
    ///
    /// `i >= n` or `j >= n` is a caller bug either way. Returning `NaN` rather
    /// than panicking is what lets this type be lifted verbatim into `petir`,
    /// which targets bare metal -- there a panic is not a stack trace and a
    /// non-zero exit, it is the end of the program. `NaN` propagates through
    /// every later operation and compares unequal to everything, so the bug
    /// still surfaces, just downstream rather than at the read.
    #[inline]
    pub fn get(&self, i: usize, j: usize) -> f64 {
        match self.data.get(self.offset(i, j)) {
            Some(&v) => v,
            None => f64::NAN,
        }
    }

    /// Row-major offset of `(i, j)`, saturating rather than wrapping.
    ///
    /// Saturation matters: `i * n` can overflow `usize` for an absurd `i`, and
    /// an overflow panics under `debug_assertions`. Saturating sends it past
    /// the end of `data` instead, where the bounds check turns it into the
    /// documented out-of-range behaviour.
    #[inline]
    fn offset(&self, i: usize, j: usize) -> usize {
        i.saturating_mul(self.n).saturating_add(j)
    }

    /// Set the element in row `i`, column `j` to `v` (0-based indices `< n`).
    ///
    /// # Out of range is ignored, and never panics
    ///
    /// See [`get`](Self::get) for why this does not panic. A write with
    /// `i >= n` or `j >= n` is discarded; the matrix is left unchanged.
    #[inline]
    pub fn set(&mut self, i: usize, j: usize, v: f64) {
        let idx = self.offset(i, j);
        if let Some(slot) = self.data.get_mut(idx) {
            *slot = v;
        }
    }

    /// Add `v` to the element in row `i`, column `j` (0-based indices `< n`).
    ///
    /// # Out of range is ignored, and never panics
    ///
    /// See [`get`](Self::get). An accumulation with `i >= n` or `j >= n` is
    /// discarded.
    #[inline]
    pub fn add(&mut self, i: usize, j: usize, v: f64) {
        let idx = self.offset(i, j);
        if let Some(slot) = self.data.get_mut(idx) {
            *slot += v;
        }
    }

    /// Exchange two entries, ignoring the request if either is out of range.
    ///
    /// Used by the row swap in [`lu_decompose`](Self::lu_decompose), where
    /// `Vec::swap` would panic on a bad index.
    #[inline]
    fn swap_entries(&mut self, i1: usize, j1: usize, i2: usize, j2: usize) {
        let a = self.offset(i1, j1);
        let b = self.offset(i2, j2);
        if a < self.data.len() && b < self.data.len() {
            self.data.swap(a, b);
        }
    }

    /// Reset every entry to zero, keeping the same order `n`.
    pub fn fill_zero(&mut self) {
        self.data.iter_mut().for_each(|x| *x = 0.0);
    }

    /// In-place LU decomposition with scaled partial pivoting.
    ///
    /// After the call, `self` holds the combined LU factors (lower strictly
    /// triangular, upper including diagonal). Returns the pivot-row indices.
    pub fn lu_decompose(&mut self) -> Vec<usize> {
        let n = self.n;
        // Grown by `push` inside the j-loop below, which visits j = 0..n in
        // order, so `pivot[j] = i_max` needs no subscript.
        let mut pivot: Vec<usize> = Vec::with_capacity(n);

        // Row scaling factors: 1 / max(|row|). `chunks_exact` walks the rows
        // without a range subscript; its argument must be non-zero, and for
        // n == 0 the `take` yields nothing either way.
        let mut vv: Vec<f64> = self
            .data
            .chunks_exact(n.max(1))
            .take(n)
            .map(|row| {
                let mx = row.iter().map(|x| x.abs()).fold(0.0_f64, f64::max);
                if mx > 0.0 {
                    1.0 / mx
                } else {
                    0.0
                }
            })
            .collect();

        for j in 0..n {
            // Update upper triangle elements above diagonal (rows i < j)
            for i in 0..j {
                let mut sum = self.get(i, j);
                for k in 0..i {
                    sum -= self.get(i, k) * self.get(k, j);
                }
                self.set(i, j, sum);
            }

            // Update diagonal and lower: find pivot simultaneously
            let mut i_max = j;
            let mut largest = 0.0_f64;
            for i in j..n {
                let mut sum = self.get(i, j);
                for k in 0..j {
                    sum -= self.get(i, k) * self.get(k, j);
                }
                self.set(i, j, sum);
                // `i < n == vv.len()`, so the fallback never fires; 0.0 would
                // simply mean "this row cannot win the pivot".
                let tmp = vv.get(i).copied().unwrap_or(0.0) * sum.abs();
                if tmp >= largest {
                    largest = tmp;
                    i_max = i;
                }
            }

            // Swap rows j ↔ i_max
            pivot.push(i_max);
            if j != i_max {
                for k in 0..n {
                    self.swap_entries(j, k, i_max, k);
                }
                if let Some(scale_j) = vv.get(j).copied() {
                    if let Some(slot) = vv.get_mut(i_max) {
                        *slot = scale_j;
                    }
                }
            }

            // Guard against exact singularity
            if self.get(j, j) == 0.0 {
                self.set(j, j, f64::EPSILON);
            }

            // Scale column below diagonal (store L multipliers).
            // `j + 1 < n` rather than `j < n - 1`: the same condition, without
            // the subtraction that would wrap for n == 0.
            if j + 1 < n {
                let r = 1.0 / self.get(j, j);
                for i in (j + 1)..n {
                    let scaled = self.get(i, j) * r;
                    self.set(i, j, scaled);
                }
            }
        }

        pivot
    }

    /// Solve `LU·x = b` in-place (`b` is overwritten with the solution).
    ///
    /// `pivot` must hold `n` entries and `b` must hold `n` values. A shorter
    /// one used to panic; it now returns early with `b` partly updated, so
    /// that this type can be lifted into `petir`, which targets bare metal
    /// where a panic ends the program. See [`get`](Self::get).
    ///
    /// Must be called after `lu_decompose`. Matches
    /// `Foam::LUBacksubstitute(scalarSquareMatrix&, labelList&, List<scalar>&)`.
    pub fn lu_back_substitute(&self, pivot: &[usize], b: &mut Vec<f64>) {
        let n = self.n;

        // Forward substitution with pivoting (lazy first-nonzero optimisation)
        let mut first_nz: Option<usize> = None;
        for i in 0..n {
            // A `pivot` or `b` shorter than `n` is a broken call, and used to
            // panic here. It now stops instead, leaving `b` partly updated --
            // see this method's doc comment.
            let (Some(&ip), Some(b_i)) = (pivot.get(i), b.get(i).copied()) else {
                return;
            };
            let Some(mut sum) = b.get(ip).copied() else {
                return;
            };
            if let Some(slot) = b.get_mut(ip) {
                *slot = b_i;
            }
            if let Some(start) = first_nz {
                for j in start..i {
                    sum -= self.get(i, j) * b.get(j).copied().unwrap_or(0.0);
                }
            } else if sum != 0.0 {
                first_nz = Some(i);
            }
            if let Some(slot) = b.get_mut(i) {
                *slot = sum;
            }
        }

        // Back substitution
        for i in (0..n).rev() {
            let Some(mut sum) = b.get(i).copied() else {
                return;
            };
            for j in (i + 1)..n {
                sum -= self.get(i, j) * b.get(j).copied().unwrap_or(0.0);
            }
            let diagonal = self.get(i, i);
            if let Some(slot) = b.get_mut(i) {
                *slot = sum / diagonal;
            }
        }
    }

    /// Solve `A·x = b` by **OpenFOAM's `Foam::solve(List<Type>& psi, const
    /// scalarSquareMatrix&, const List<Type>& source)`** (gh:#1439): Gaussian
    /// elimination with partial pivoting on the largest `|a(j,i)|` (strictly
    /// greater wins, no row scaling), and NOT the Crout LU of
    /// [`solve`](Self::solve). It is the routine GeN-Foam's
    /// `solvePointKinetics.H` calls (`solve(x, A, B)`), so a step that must
    /// reproduce GeN-Foam bit for bit uses this one.
    ///
    /// Moved here from `teh-o-prke`'s inlined copy of this type on 2026-12-14,
    /// unchanged, so every OpenFOAM matrix routine lives in this crate.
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
    pub fn solve_gaussian_openfoam(&self, rhs: &[f64]) -> Result<Vec<f64>, MatrixError> {
        let m = self.n;
        if rhs.len() < m {
            return Err(MatrixError::Singular { col: 0 });
        }
        let mut a = self.clone();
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
                    a.swap_entries(i, k, i_max, k);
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

    /// Convenience: decompose a copy and solve `A·x = b`.
    ///
    /// Returns `Err(MatrixError::Singular)` if the matrix has an exactly-zero
    /// pivot column (the LU sentinel `f64::EPSILON` was written to the diagonal).
    /// Ill-conditioned but non-singular matrices are not detected; for those,
    /// check the residual `‖Ax − b‖` manually.
    pub fn solve(&self, rhs: &[f64]) -> Result<Vec<f64>, MatrixError> {
        let mut a = self.clone();
        let pivot = a.lu_decompose();
        // lu_decompose writes exactly f64::EPSILON to the diagonal when the
        // pivot column was entirely zero — detect that sentinel here.
        for i in 0..self.n {
            if a.get(i, i) == f64::EPSILON {
                return Err(MatrixError::Singular { col: i });
            }
        }
        let mut b = rhs.to_vec();
        a.lu_back_substitute(&pivot, &mut b);
        Ok(b)
    }

    /// The inverse, built the way `Foam::LUscalarMatrix::inv` builds it
    /// (gh:#1361): one LU decomposition, then one back-substitution per unit
    /// vector `e_j`, whose result is column `j` of the inverse.
    ///
    /// GeN-Foam's `solvePolyharmonicSpline` keeps this inverse and forms
    /// `w = inv * v`; that is a different operation order from
    /// [`solve`](Self::solve) and rounds differently, so a translation of
    /// GeN-Foam uses this. Returns `Err(MatrixError::Singular)` under the same
    /// sentinel test as [`solve`](Self::solve).
    pub fn inverse(&self) -> Result<SquareMatrix, MatrixError> {
        let mut a = self.clone();
        let pivot = a.lu_decompose();
        for i in 0..self.n {
            if a.get(i, i) == f64::EPSILON {
                return Err(MatrixError::Singular { col: i });
            }
        }
        let mut inv = SquareMatrix::new(self.n);
        for j in 0..self.n {
            let mut source = vec![0.0; self.n];
            if let Some(slot) = source.get_mut(j) {
                *slot = 1.0;
            }
            a.lu_back_substitute(&pivot, &mut source);
            for (i, &x) in source.iter().enumerate() {
                inv.set(i, j, x);
            }
        }
        Ok(inv)
    }

    /// Matrix-vector product `self * x`, accumulated row by row in column
    /// order, `result[i] += self(i, j) * x[j]` from zero, exactly as
    /// `Foam::Matrix::Amul` does (gh:#1361). `x` shorter than `n` is treated
    /// as zero-padded.
    pub fn multiply_vector(&self, x: &[f64]) -> Vec<f64> {
        let mut result = vec![0.0; self.n];
        for (i, slot) in result.iter_mut().enumerate() {
            for (j, &xj) in x.iter().enumerate().take(self.n) {
                *slot += self.get(i, j) * xj;
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use petir::mathf::RealMath;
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
        // verify: 2+2+3=7, 1+6+3=10, 1+2+12=15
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
    fn lu_identity() {
        let mut m = SquareMatrix::new(3);
        m.set(0, 0, 1.0);
        m.set(1, 1, 1.0);
        m.set(2, 2, 1.0);
        let x = m.solve(&[7.0, -2.0, 5.0]).unwrap();
        assert!((x[0] - 7.0).abs() < 1e-12);
        assert!((x[1] + 2.0).abs() < 1e-12);
        assert!((x[2] - 5.0).abs() < 1e-12);
    }

    #[test]
    fn singular_matrix_returns_err() {
        // A = [[1, 1], [1, 1]] — rank 1, col 1 of L is all-zero after elimination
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
    fn fully_zero_matrix_returns_err() {
        let m = SquareMatrix::new(3); // all zeros
        let result = m.solve(&[1.0, 0.0, 0.0]);
        assert!(
            matches!(result, Err(MatrixError::Singular { col: 0 })),
            "expected Singular at col 0, got {:?}",
            result
        );
    }

    #[test]
    fn hilbert_5x5_residual_acceptable() {
        // Hilbert matrix H[i,j] = 1/(i+j+1) — condition number ≈ 5e5 for n=5.
        // f64 LU should still give ‖Ax − b‖/‖b‖ < 1e-8.
        let n = 5;
        let mut m = SquareMatrix::new(n);
        for i in 0..n {
            for j in 0..n {
                m.set(i, j, 1.0 / (i + j + 1) as f64);
            }
        }
        let b: Vec<f64> = (0..n).map(|_| 1.0).collect();
        let x = m
            .solve(&b)
            .expect("Hilbert 5×5 should not be detected as singular");

        // Compute residual r = Ax - b using the original matrix (reconstruct it).
        let mut m2 = SquareMatrix::new(n);
        for i in 0..n {
            for j in 0..n {
                m2.set(i, j, 1.0 / (i + j + 1) as f64);
            }
        }
        let mut r_norm_sq = 0.0_f64;
        let mut b_norm_sq = 0.0_f64;
        for i in 0..n {
            let ax_i: f64 = (0..n).map(|j| m2.get(i, j) * x[j]).sum();
            r_norm_sq += (ax_i - b[i]).r_powi(2);
            b_norm_sq += b[i].r_powi(2);
        }
        let rel_residual = r_norm_sq.sqrt() / b_norm_sq.sqrt();
        assert!(
            rel_residual < 1e-8,
            "relative residual {rel_residual:.3e} too large"
        );
    }

    #[test]
    fn scaled_pivoting_large_row_contrast() {
        // Row 0 has magnitude ~1e8, row 1 has magnitude ~1.
        // Scaled partial pivoting selects row 0 by scaled magnitude = 1/1e8 vs 1/1,
        // which differs from naïve partial pivoting. Both should give the correct answer;
        // this test verifies the result is accurate despite the magnitude contrast.
        // A = [[1e8, 1], [1, 1e8]], solution x = [1, 1]:
        //   row 0: 1e8 + 1 = 1e8+1 ✓
        //   row 1: 1 + 1e8 = 1e8+1 ✓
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

    #[test]
    fn inverse_times_vector_solves_and_singular_is_err() {
        // A = [3 1; 1 2], inverse = 1/5 [2 -1; -1 3]; solve (5,5) -> (1,2).
        let mut m = SquareMatrix::new(2);
        m.set(0, 0, 3.0);
        m.set(0, 1, 1.0);
        m.set(1, 0, 1.0);
        m.set(1, 1, 2.0);
        let inv = m.inverse().unwrap();
        assert!((inv.get(0, 0) - 0.4).abs() < 1e-15);
        assert!((inv.get(0, 1) + 0.2).abs() < 1e-15);
        assert!((inv.get(1, 0) + 0.2).abs() < 1e-15);
        assert!((inv.get(1, 1) - 0.6).abs() < 1e-15);
        let x = inv.multiply_vector(&[5.0, 5.0]);
        assert!((x[0] - 1.0).abs() < 1e-14 && (x[1] - 2.0).abs() < 1e-14);
        // a zero row: LU writes the EPSILON sentinel, `inverse` reports it.
        assert!(SquareMatrix::new(2).inverse().is_err());
    }

    #[test]
    fn lu_multiple_rhs() {
        // A = [3 1; 1 2]. Solve two RHS against the same LU factorisation.
        // RHS (5,5) → sol (1,2): 3+2=5 ✓, 1+4=5 ✓
        // RHS (13,11) → sol (3,4): 9+4=13 ✓, 3+8=11 ✓
        let mut m = SquareMatrix::new(2);
        m.set(0, 0, 3.0);
        m.set(0, 1, 1.0);
        m.set(1, 0, 1.0);
        m.set(1, 1, 2.0);
        let pivot = m.lu_decompose();

        let mut b1 = vec![5.0, 5.0];
        m.lu_back_substitute(&pivot, &mut b1);
        assert!((b1[0] - 1.0).abs() < 1e-12, "b1[0]={}", b1[0]);
        assert!((b1[1] - 2.0).abs() < 1e-12, "b1[1]={}", b1[1]);

        let mut b2 = vec![13.0, 11.0];
        m.lu_back_substitute(&pivot, &mut b2);
        assert!((b2[0] - 3.0).abs() < 1e-12, "b2[0]={}", b2[0]);
        assert!((b2[1] - 4.0).abs() < 1e-12, "b2[1]={}", b2[1]);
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
}
