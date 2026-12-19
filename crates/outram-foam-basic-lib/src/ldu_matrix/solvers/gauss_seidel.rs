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

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::ldu_matrix::ldu_matrix::LduMatrix;

/// Gauss-Seidel iterative solver for `A·x = b`: upstream's `smoothSolver` with
/// the `GaussSeidel` smoother, `nSweeps 1`, `relTol 0`, `minIter 0`.
///
/// **CHANGED 2026-12-18 (maintainer: "ESI v2506, switch the defaults").** This is
/// now ESI v2506's `smoothSolver::solve` (`smoothSolver.C`) driving
/// `GaussSeidelSmoother::smooth` (`GaussSeidelSmoother.C`), operation for
/// operation:
/// - `normFactor` is formed once from the initial `x`
///   ([`LduMatrix::openfoam_norm_factor`]);
/// - the initial residual is `sum|b - A x| / normFactor`, and if it is already
///   below `tol` no sweep is made (`checkConvergence`);
/// - otherwise each sweep is `bPrime = b`, then per cell in order `psii =
///   bPrime[c] - sum upper*x[u]` over the faces the cell owns, `psii /=
///   diag[c]`, `bPrime[u] -= lower*psii`; after each sweep the residual is
///   upstream's `lduMatrix::residual` form ([`LduMatrix::openfoam_residual`])
///   over the same `normFactor`;
/// - the loop is upstream's `do { } while`: at least one sweep once it is
///   entered, then until `iters >= max_iter` or the residual is below `tol`.
///
/// It used to sweep over a per-cell adjacency list, multiply by `1/diag` and
/// test [`LduMatrix::normalised_residual`] (a different normalisation) after
/// every sweep. Against the real ESI `smoothSolver` on the gh:#1362 cavity
/// matrix that form was 4737/12000 bit-identical, 3.2e-13 worst; this is
/// 12000/12000, residuals included
/// (`tests/openfoam_solvers_code_to_code.rs`).
///
/// **The returned residual is now upstream's** (`sum|r| / normFactor`, the
/// "Final residual" of the log), not [`LduMatrix::normalised_residual`].
///
/// **DEVIATION (faces not in upstream order).** Upstream requires faces in
/// upper-triangular order (owner < neighbour, sorted by owner) and treats
/// coupled patches as interfaces lagged at the start of each sweep. This
/// matrix type stores seams (cyclic, AMI) as ordinary faces appended after the
/// internal ones. Any face out of upstream order is re-oriented (owner and
/// neighbour swapped, with `upper` and `lower`) and the faces are stably sorted
/// by owner before sweeping; a matrix already in upstream order is swept
/// unchanged, so its arithmetic is upstream's. Seams are therefore solved
/// implicitly here where upstream lags them (open on gh:#1489).
///
/// Returns `(iters, final_residual)`.
pub fn gauss_seidel(
    mat: &LduMatrix,
    b: &[f64],
    x: &mut Vec<f64>,
    tol: f64,
    max_iter: usize,
) -> (usize, f64) {
    debug_assert_eq!(b.len(), mat.n_cells);
    debug_assert_eq!(x.len(), mat.n_cells);
    let n = mat.n_cells;
    if n == 0 {
        return (0, 0.0);
    }
    let faces = UpperTriangularFaces::new(mat);

    let ax = mat.multiply(x);
    let norm_factor = mat.openfoam_norm_factor(x, b, &ax);
    let mut initial = 0.0_f64;
    for c in 0..n {
        initial += (b[c] - ax[c]).abs();
    }
    let mut residual = initial / norm_factor;
    if residual < tol {
        return (0, residual);
    }

    let mut b_prime = vec![0.0_f64; n];
    let mut iters = 0usize;
    loop {
        b_prime.copy_from_slice(b);
        faces.sweep(mat, &mut b_prime, x);
        let r = mat.openfoam_residual(x, b);
        let mut s = 0.0_f64;
        for v in &r {
            s += v.abs();
        }
        residual = s / norm_factor;
        iters += 1;
        if !(iters < max_iter && !(residual < tol)) {
            break;
        }
    }
    (iters, residual)
}

/// Upstream's `smoothSolver` with the `symGaussSeidel` smoother, `nSweeps 1`,
/// `relTol 0`, `minIter 0` (ESI v2506 `smoothSolver::solve`,
/// `symGaussSeidelSmoother::smooth`), on `x` in place.
///
/// The driver is [`gauss_seidel`]'s (one `normFactor` from the initial `x`,
/// the initial residual from `b - Amul(x)`, later ones in upstream's
/// `lduMatrix::residual` form, `do { } while`); each sweep is a forward
/// Gauss-Seidel pass (`bPrime = b`; per cell `psii = bPrime[c] - sum
/// upper*x[u]`, `psii /= diag[c]`, `bPrime[u] -= lower*psii`) followed by a
/// backward pass over the cells in reverse that reuses the same `bPrime`
/// (`psii = bPrime[c] - sum upper*x[u]`, `psii /= diag[c]`, no
/// distribution). Added 2026-12-19 for the ESI `pimpleFoam` cavity (gh:#1363),
/// whose `U` solver is `smoothSolver`/`symGaussSeidel`. The same
/// face-order deviation as [`gauss_seidel`] applies to seam faces.
///
/// Returns `(initial_residual, final_residual, sweeps)`.
pub fn sym_gauss_seidel(mat: &LduMatrix, b: &[f64], x: &mut [f64], tol: f64, max_iter: usize) -> (f64, f64, usize) {
    sym_gauss_seidel_rel(mat, b, x, tol, 0.0, max_iter)
}

/// As [`sym_gauss_seidel`], with OpenFOAM v2506's `SolverPerformance::checkConvergence`
/// relative-tolerance test: `residual < tol || (rel_tol > SMALL && residual < rel_tol * initial)`
/// (`SMALL = 1e-15`, gh:#2148 / gh:#1291).
pub fn sym_gauss_seidel_rel(mat: &LduMatrix, b: &[f64], x: &mut [f64], tol: f64, rel_tol: f64, max_iter: usize) -> (f64, f64, usize) {
    const SMALL: f64 = 1.0e-15;
    let converged = |initial: f64, residual: f64| {
        residual < tol || (rel_tol > SMALL && residual < rel_tol * initial)
    };
    let n = mat.n_cells;
    if n == 0 {
        return (0.0, 0.0, 0);
    }
    let faces = UpperTriangularFaces::new(mat);
    let ax = mat.multiply(x);
    let norm_factor = mat.openfoam_norm_factor(x, b, &ax);
    let sum_mag = |r: &[f64]| {
        let mut s = 0.0_f64;
        for v in r {
            s += v.abs();
        }
        s
    };
    // upstream's initial residual is `source - Apsi` (smoothSolver.C), the
    // later ones `lduMatrix::residual`, which rounds differently
    let r0: Vec<f64> = (0..n).map(|c| b[c] - ax[c]).collect();
    let initial = sum_mag(&r0) / norm_factor;
    let mut residual = initial;
    if converged(initial, residual) {
        return (initial, residual, 0);
    }
    let mut b_prime = vec![0.0_f64; n];
    let mut iters = 0usize;
    loop {
        b_prime.copy_from_slice(b);
        faces.sweep(mat, &mut b_prime, x);
        faces.sweep_backward(mat, &b_prime, x);
        residual = sum_mag(&mat.openfoam_residual(x, b)) / norm_factor;
        iters += 1;
        if !(iters < max_iter && !converged(initial, residual)) {
            break;
        }
    }
    (initial, residual, iters)
}

/// The faces of an [`LduMatrix`] in upstream's upper-triangular order, as
/// `GaussSeidelSmoother` reads them through `ownerStartAddr`: `owner < up`,
/// sorted by owner (stable). `row_lo` is the coefficient of row `owner` in
/// column `up` (upstream `upper`), `row_hi` that of row `up` in column `owner`
/// (upstream `lower`).
struct UpperTriangularFaces {
    own_start: Vec<usize>,
    up: Vec<usize>,
    row_lo: Vec<f64>,
    row_hi: Vec<f64>,
}

impl UpperTriangularFaces {
    fn new(mat: &LduMatrix) -> Self {
        let nf = mat.n_internal_faces;
        let mut order: Vec<usize> = (0..nf).collect();
        let lo = |f: usize| mat.owner[f].min(mat.neighbour[f]);
        let mut sorted = true;
        for f in 0..nf {
            if mat.owner[f] > mat.neighbour[f] || (f > 0 && lo(f) < lo(f - 1)) {
                sorted = false;
                break;
            }
        }
        if !sorted {
            order.sort_by_key(|&f| lo(f));
        }
        let mut own_start = vec![0usize; mat.n_cells + 1];
        let mut up = Vec::with_capacity(nf);
        let mut row_lo = Vec::with_capacity(nf);
        let mut row_hi = Vec::with_capacity(nf);
        for &f in &order {
            let (o, nb) = (mat.owner[f], mat.neighbour[f]);
            if o < nb {
                own_start[o + 1] += 1;
                up.push(nb);
                row_lo.push(mat.upper[f]);
                row_hi.push(mat.lower[f]);
            } else {
                own_start[nb + 1] += 1;
                up.push(o);
                row_lo.push(mat.lower[f]);
                row_hi.push(mat.upper[f]);
            }
        }
        for c in 0..mat.n_cells {
            own_start[c + 1] += own_start[c];
        }
        Self { own_start, up, row_lo, row_hi }
    }

    /// One `GaussSeidelSmoother::smooth` sweep (ESI v2506), `b_prime` holding
    /// the source on entry.
    fn sweep(&self, mat: &LduMatrix, b_prime: &mut [f64], x: &mut [f64]) {
        for c in 0..mat.n_cells {
            let (f_start, f_end) = (self.own_start[c], self.own_start[c + 1]);
            let mut psii = b_prime[c];
            for f in f_start..f_end {
                psii -= self.row_lo[f] * x[self.up[f]];
            }
            psii /= mat.diag[c];
            for f in f_start..f_end {
                b_prime[self.up[f]] -= self.row_hi[f] * psii;
            }
            x[c] = psii;
        }
    }
    /// The backward half of `symGaussSeidelSmoother::smooth` (ESI v2506):
    /// cells in reverse, `psii = bPrime[c] - sum upper*x[u]`, `psii /=
    /// diag[c]`, with the `bPrime` the forward half left.
    fn sweep_backward(&self, mat: &LduMatrix, b_prime: &[f64], x: &mut [f64]) {
        for c in (0..mat.n_cells).rev() {
            let (f_start, f_end) = (self.own_start[c], self.own_start[c + 1]);
            let mut psii = b_prime[c];
            for f in f_start..f_end {
                psii -= self.row_lo[f] * x[self.up[f]];
            }
            psii /= mat.diag[c];
            x[c] = psii;
        }
    }
}

/// `n_sweeps` Gauss-Seidel sweeps in OpenFOAM-v2506 arithmetic.
///
/// Mirrors `Foam::GaussSeidelSmoother::smooth` (`GaussSeidelSmoother.C`, ESI v2506) line
/// for line: per sweep `bPrime = b`; for each cell in order `psii = bPrime[c] - sum
/// upper*psi[u]` over the faces the cell owns, `psii /= diag[c]` (a DIVISION, where
/// [`gauss_seidel`] multiplies by `1/diag`), then `bPrime[u] -= lower*psii` over the same
/// faces. Requires faces sorted by owner (upper-triangular order, as OpenFOAM writes
/// them). No convergence test: exactly `n_sweeps` sweeps, as `smoothSolver` with a fixed
/// iteration count. gh:#1362 row 3: [`gauss_seidel`] agrees with upstream only to ~1e-13
/// after 30 sweeps because of the `/diag` against `*inv_diag` rounding; this is
/// bit-identical.
///
/// # Arguments
/// * `mat` - matrix (`lower` used as stored).
/// * `b` - right-hand side.
/// * `x` - iterate, updated in place.
/// * `n_sweeps` - number of sweeps.
pub fn gauss_seidel_upstream(mat: &LduMatrix, b: &[f64], x: &mut [f64], n_sweeps: usize) {
    let n = mat.n_cells;
    debug_assert_eq!(b.len(), n);
    debug_assert_eq!(x.len(), n);
    // ownerStartAddr: first face owned by each cell (faces sorted by owner)
    let mut own_start = vec![0usize; n + 1];
    for f in 0..mat.n_internal_faces {
        own_start[mat.owner[f] + 1] += 1;
    }
    for c in 0..n {
        own_start[c + 1] += own_start[c];
    }
    let mut b_prime = vec![0.0_f64; n];
    for _ in 0..n_sweeps {
        b_prime.copy_from_slice(b);
        for c in 0..n {
            let (f_start, f_end) = (own_start[c], own_start[c + 1]);
            let mut psii = b_prime[c];
            for f in f_start..f_end {
                psii -= mat.upper[f] * x[mat.neighbour[f]];
            }
            psii /= mat.diag[c];
            for f in f_start..f_end {
                b_prime[mat.neighbour[f]] -= mat.lower[f] * psii;
            }
            x[c] = psii;
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_relative_eq;

    fn tridiag_3x3() -> LduMatrix {
        let mut m = LduMatrix::new(3, vec![0, 1], vec![1, 2]);
        m.diag = vec![4.0, 4.0, 4.0]; // diagonal dominant
        m.upper = vec![-1.0, -1.0];
        m.lower = vec![-1.0, -1.0];
        m
    }

    /// symGaussSeidel converges on the 3x3 system, in fewer sweeps than
    /// forward Gauss-Seidel, and one sweep equals a forward then a backward
    /// pass done by hand.
    #[test]
    fn sym_gauss_seidel_solves_and_one_sweep_is_forward_then_backward() {
        let mat = tridiag_3x3();
        let b = vec![3.0, 2.0, 3.0];
        let mut x = vec![0.0; 3];
        let (init, res, it) = sym_gauss_seidel(&mat, &b, &mut x, 1e-12, 100);
        assert_eq!(init, 1.0);
        assert!(res < 1e-12);
        let mut xg = vec![0.0; 3];
        let (it_g, _) = gauss_seidel(&mat, &b, &mut xg, 1e-12, 100);
        assert!(it < it_g, "sym {it} forward {it_g}");
        // one sweep by hand: forward x0 = 3/4, x1 = (2 + x0)/4, x2 = (3 + x1)/4;
        // backward x2 = (3 + x1)/4 (same), x1 = (2 + 0.75 + x2)/4 with bPrime[1]
        // = 2 + x0, x0 = (3 + x1)/4.
        let mut x = vec![0.0; 3];
        sym_gauss_seidel(&mat, &b, &mut x, 0.0, 1);
        let f0 = 3.0 / 4.0;
        let f1 = (2.0 - -1.0 * f0) / 4.0;
        let f2 = (3.0 - -1.0 * f1) / 4.0;
        let b1 = (2.0 - -1.0 * f0 - -1.0 * f2) / 4.0;
        let b0 = (3.0 - -1.0 * b1) / 4.0;
        assert_eq!(x, vec![b0, b1, f2]);
    }

    #[test]
    fn solves_diagonally_dominant_system() {
        let mat = tridiag_3x3();
        // Known solution: x = [1, 1, 1], b = A·[1,1,1]
        let b = vec![3.0, 2.0, 3.0]; // [4-1, 4-2, 4-1]
        let mut x = vec![0.0; 3];
        let (iters, res) = gauss_seidel(&mat, &b, &mut x, 1e-8, 100);
        assert!(res < 1e-7, "residual {res} after {iters} iters");
        assert_relative_eq!(x[0], 1.0, epsilon = 1e-5);
        assert_relative_eq!(x[1], 1.0, epsilon = 1e-5);
        assert_relative_eq!(x[2], 1.0, epsilon = 1e-5);
    }

    #[test]
    fn diagonal_system_one_iter() {
        // Pure diagonal — Gauss-Seidel solves in 1 iteration
        let mut m = LduMatrix::new(3, vec![], vec![]);
        m.diag = vec![2.0, 3.0, 5.0];
        let b = vec![4.0, 9.0, 15.0];
        let mut x = vec![0.0; 3];
        let (iters, _res) = gauss_seidel(&m, &b, &mut x, 1e-12, 10);
        assert_eq!(iters, 1);
        assert_relative_eq!(x[0], 2.0, epsilon = 1e-12);
        assert_relative_eq!(x[1], 3.0, epsilon = 1e-12);
        assert_relative_eq!(x[2], 3.0, epsilon = 1e-12);
    }

    #[test]
    fn upstream_form_matches_the_reference_form_to_rounding() {
        let mat = tridiag_3x3();
        let b = vec![3.0, 2.0, 3.0];
        let mut x1 = vec![0.0; 3];
        gauss_seidel(&mat, &b, &mut x1, 0.0, 7);
        let mut x2 = vec![0.0; 3];
        gauss_seidel_upstream(&mat, &b, &mut x2, 7);
        for i in 0..3 {
            assert_relative_eq!(x1[i], x2[i], epsilon = 1e-14);
        }
    }
}
