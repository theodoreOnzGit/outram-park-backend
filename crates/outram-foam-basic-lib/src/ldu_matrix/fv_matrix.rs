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
use core::ops::{Add, AddAssign, Neg, Sub, SubAssign};
use alloc::sync::Arc;

use super::ldu_matrix::LduMatrix;
use super::solvers::conjugate_gradient::conjugate_gradient;
use super::solvers::gamg_openfoam::{face_area_pair_weights, gamg_openfoam, GamgAgglomeration, GamgError};
use super::solvers::gauss_seidel::gauss_seidel;
use super::solvers::krylov_solve::{krylov_solve, KrylovMethod, KrylovOptions};
use crate::fields::boundary::bc::PatchField;
use crate::fields::field::Field;
use crate::fields::vol_field::VolScalarField;
use crate::mesh::fv_mesh::FvMesh;

/// Sparse implicit matrix equation `A·φ = b` for a scalar field φ.
///
/// Mirrors `Foam::fvMatrix<scalar>` from
/// `src/finiteVolume/fvMatrices/fvMatrix/fvMatrix.H`.
///
/// Assembled incrementally by `fvm::` operators in Layer 3; solved via
/// `self.solve()`.
pub struct FvMatrix {
    /// Mesh the equation is defined on (shares the face addressing).
    pub mesh: Arc<FvMesh>,
    /// Sparse LDU coefficients of the operator `A`.
    pub ldu: LduMatrix,
    /// Right-hand-side source term, length `n_cells`.
    pub source: Field<f64>,
}

/// Solver settings passed to `FvMatrix::solve`.
#[derive(Debug, Clone, Copy)]
pub struct SolverSettings {
    /// Convergence tolerance on the normalised residual (dimensionless).
    pub tolerance: f64,
    /// Maximum iteration/sweep count before giving up.
    pub max_iter: usize,
}

impl Default for SolverSettings {
    fn default() -> Self {
        Self {
            tolerance: 1e-7,
            max_iter: 1000,
        }
    }
}

/// Summary of a linear solve.
#[derive(Debug, Clone, Copy)]
pub struct SolverPerformance {
    /// Number of iterations/sweeps actually performed.
    pub n_iterations: usize,
    /// Normalised residual at exit (dimensionless).
    pub final_residual: f64,
    /// `true` if `final_residual` dropped below the requested tolerance.
    pub converged: bool,
}

impl FvMatrix {
    /// Create a new zero-initialised FvMatrix for the given mesh.
    ///
    /// The LDU face addressing holds the mesh's internal faces, then one slot
    /// per [`CyclicCoupling`](crate::mesh::CyclicCoupling) (conformal periodic
    /// seam), then one slot per [`AmiWeight`](crate::mesh::AmiWeight) of each
    /// [`AmiCoupling`](crate::mesh::AmiCoupling) (non-conformal periodic / AMI
    /// seam, in `ami_couplings` order — see
    /// [`FvMesh::ami_ldu_start`](crate::mesh::FvMesh::ami_ldu_start)). Every
    /// matrix built on a given mesh therefore shares one structure — a
    /// prerequisite for the coefficient-wise matrix arithmetic (`+`/`−`).
    /// Operators that ignore seams (e.g. `fvm::ddt`) simply leave those slots
    /// zero; `fvm::laplacian`/`fvm::div` fill them via the paired-cell coupling.
    pub fn new(mesh: Arc<FvMesh>) -> Self {
        let mut owner = mesh.owner[..mesh.n_internal_faces].to_vec();
        let mut neighbour = mesh.neighbour.to_vec();
        for cc in &mesh.cyclic_couplings {
            owner.push(cc.owner);
            neighbour.push(cc.neighbour);
        }
        // Non-conformal (AMI) seams: one LDU face per weighted (target, source)
        // pair, appended after the cyclic couplings in `ami_couplings` order.
        for cc in &mesh.ami_couplings {
            for w in &cc.weights {
                owner.push(cc.target_cell);
                neighbour.push(w.source_cell);
            }
        }
        let n_cells = mesh.n_cells;
        Self {
            mesh,
            ldu: LduMatrix::new(n_cells, owner, neighbour),
            source: Field::zeros(n_cells),
        }
    }

    /// Solve `A·φ = source` and return the solution as a `VolScalarField`.
    ///
    /// Uses Gauss-Seidel as the default solver.  Layer 3 will add conjugate
    /// gradient / GAMG when those are ported.
    pub fn solve(
        &self,
        name: impl Into<String>,
        settings: SolverSettings,
    ) -> (VolScalarField, SolverPerformance) {
        let mut x = vec![0.0_f64; self.mesh.n_cells];
        let b: Vec<f64> = self.source.iter().copied().collect();
        let (iters, res) =
            gauss_seidel(&self.ldu, &b, &mut x, settings.tolerance, settings.max_iter);

        let boundary = self
            .mesh
            .patches
            .iter()
            .map(|p| PatchField::zero_gradient(p.size))
            .collect();
        let field = VolScalarField::new(name, self.mesh.clone(), Field::new(x), boundary);
        let perf = SolverPerformance {
            n_iterations: iters,
            final_residual: res,
            converged: res < settings.tolerance,
        };
        (field, perf)
    }

    /// Solve the system with preconditioned conjugate gradient (cold start).
    ///
    /// PCG requires a symmetric SPD matrix (`upper == lower`), which holds for
    /// the pressure Poisson equation assembled by `fvm::laplacian`. It converges
    /// in O(√κ) iterations versus O(κ) for Gauss-Seidel — dramatically faster
    /// for the elliptic pressure solve. Do **not** use it for the asymmetric
    /// convection-bearing momentum matrix.
    ///
    /// This starts the iteration from `x = 0`. In a transient solver, prefer
    /// [`solve_cg_with_guess`](Self::solve_cg_with_guess) to warm-start from the
    /// previous time step's field — near steady state that converges in a
    /// handful of iterations instead of from scratch every step.
    pub fn solve_cg(
        &self,
        name: impl Into<String>,
        settings: SolverSettings,
    ) -> (VolScalarField, SolverPerformance) {
        self.solve_cg_inner(name, None, settings)
    }

    /// Solve with PCG, **warm-started** from `initial` (typically the previous
    /// time step's field).
    ///
    /// The DIC-preconditioned CG begins from `initial.internal` instead of zero.
    /// For a transient run approaching steady state the solution barely changes
    /// between steps, so the starting residual is tiny and the solve completes
    /// in very few iterations — often zero. See
    /// [`conjugate_gradient`](crate::ldu_matrix::solvers::conjugate_gradient()) for the
    /// preconditioner and warm-start details.
    pub fn solve_cg_with_guess(
        &self,
        name: impl Into<String>,
        initial: &VolScalarField,
        settings: SolverSettings,
    ) -> (VolScalarField, SolverPerformance) {
        self.solve_cg_inner(name, Some(initial.internal.as_slice()), settings)
    }

    fn solve_cg_inner(
        &self,
        name: impl Into<String>,
        x0: Option<&[f64]>,
        settings: SolverSettings,
    ) -> (VolScalarField, SolverPerformance) {
        let b: Vec<f64> = self.source.iter().copied().collect();
        let (x, perf) = conjugate_gradient(&self.ldu, &b, x0, &settings);

        let boundary = self
            .mesh
            .patches
            .iter()
            .map(|p| PatchField::zero_gradient(p.size))
            .collect();
        let field = VolScalarField::new(name, self.mesh.clone(), Field::new(x), boundary);
        (field, perf)
    }

    /// Solve the system with GAMG, cold-started from `x = 0`.
    ///
    /// **CHANGED 2026-12-19** (gh:#2148): this is v2506 `GAMG`
    /// ([`gamg_openfoam`](crate::ldu_matrix::solvers::gamg_openfoam())) with
    /// `faceAreaPair` agglomeration from this matrix's mesh, the
    /// `GaussSeidel` smoother and every other control at its default,
    /// `relTol 0`. It replaced an approximate algebraic multigrid
    /// (algebraic-pair agglomeration, dense-LU coarsest level, L2 residual).
    /// The residual is now normalised as `lduMatrix::solver` does, so
    /// `settings.tolerance` means what it means for
    /// [`solve_cg`](Self::solve_cg). ~~It is near mesh-independent~~: the
    /// port is not (`gamg_openfoam_converges_under_refinement`).
    ///
    /// Requires a symmetric matrix (`upper == lower`), the pressure Poisson
    /// case, on internal faces only. As with PCG, prefer
    /// [`solve_gamg_with_guess`](Self::solve_gamg_with_guess) in a transient
    /// loop to warm-start from the previous time step's field.
    ///
    /// # Errors
    /// [`GamgError::CoupledFaces`] when the matrix carries cyclic or AMI
    /// slots (upstream interfaces, not ported);
    /// [`GamgError::NotUpperTriangular`] or [`GamgError::NoCoarseLevels`] from
    /// the agglomeration.
    pub fn solve_gamg(
        &self,
        name: impl Into<String>,
        settings: SolverSettings,
    ) -> Result<(VolScalarField, SolverPerformance), GamgError> {
        self.solve_gamg_inner(name, None, settings)
    }

    /// Solve with GAMG, **warm-started** from `initial` (typically the previous
    /// time step's field). See [`solve_gamg`](Self::solve_gamg).
    ///
    /// # Errors
    /// As [`solve_gamg`](Self::solve_gamg).
    pub fn solve_gamg_with_guess(
        &self,
        name: impl Into<String>,
        initial: &VolScalarField,
        settings: SolverSettings,
    ) -> Result<(VolScalarField, SolverPerformance), GamgError> {
        self.solve_gamg_inner(name, Some(initial.internal.as_slice()), settings)
    }

    fn solve_gamg_inner(
        &self,
        name: impl Into<String>,
        x0: Option<&[f64]>,
        settings: SolverSettings,
    ) -> Result<(VolScalarField, SolverPerformance), GamgError> {
        let nf = self.mesh.n_internal_faces;
        if self.ldu.n_internal_faces != nf {
            return Err(GamgError::CoupledFaces { matrix_faces: self.ldu.n_internal_faces, internal_faces: nf });
        }
        let mag_sf: Vec<f64> = self.mesh.face_area_vectors[..nf].iter().map(|s| s.mag()).collect();
        let weights = face_area_pair_weights(&self.mesh.face_area_vectors[..nf], &mag_sf);
        let agg = match GamgAgglomeration::pair(self.ldu.n_cells, &self.ldu.owner, &self.ldu.neighbour, &weights) {
            Ok(a) => a,
            Err(e) => return Err(e),
        };
        let b: Vec<f64> = self.source.iter().copied().collect();
        let mut x = match x0 {
            Some(g) => g.to_vec(),
            None => vec![0.0_f64; self.ldu.n_cells],
        };
        let (_, final_residual, n_iterations) =
            gamg_openfoam(&self.ldu, &agg, &b, &mut x, settings.tolerance, 0.0, settings.max_iter);
        let perf = SolverPerformance { n_iterations, final_residual, converged: final_residual < settings.tolerance };

        let boundary = self
            .mesh
            .patches
            .iter()
            .map(|p| PatchField::zero_gradient(p.size))
            .collect();
        let field = VolScalarField::new(name, self.mesh.clone(), Field::new(x), boundary);
        Ok((field, perf))
    }

    // ── Asymmetric Krylov solves (convection-bearing matrices) ─────────────

    /// Solve the system with **preconditioned BiCGStab**, cold-started from
    /// `x = 0`.
    ///
    /// This is the solver to use for any equation carrying a convection term —
    /// scalar transport, energy, species — where the matrix is **asymmetric**
    /// (`lower[f] != upper[f]`) because upwinding puts the flux on the donor side
    /// only. PCG ([`solve_cg`](Self::solve_cg)) and GAMG
    /// ([`solve_gamg`](Self::solve_gamg)) require symmetry and must not be used
    /// on those matrices; the only prior alternative was
    /// [`solve`](Self::solve)'s Gauss-Seidel, whose iteration count grows like
    /// the condition number.
    ///
    /// With the default [`KrylovOptions`] this is ILU(0)-preconditioned
    /// BiCGStab — the direct analogue of OpenFOAM's `PBiCGStab` with `DILU`.
    ///
    /// `settings.tolerance` is tested against the **relative 2-norm residual**
    /// `||b − A·phi||₂ / ||b||₂` (the same measure `solve_cg` uses), not the
    /// L1-scaled measure `solve` reports.
    ///
    /// In a transient loop prefer
    /// [`solve_bicgstab_with_guess`](Self::solve_bicgstab_with_guess) to
    /// warm-start from the previous time step.
    pub fn solve_bicgstab(
        &self,
        name: impl Into<String>,
        options: KrylovOptions,
        settings: SolverSettings,
    ) -> (VolScalarField, SolverPerformance) {
        self.solve_krylov_inner(name, None, KrylovMethod::BiCGStab, options, settings)
    }

    /// Solve with preconditioned BiCGStab, **warm-started** from `initial`
    /// (typically the previous time step's field).
    ///
    /// See [`solve_bicgstab`](Self::solve_bicgstab) for when to use BiCGStab at
    /// all. Near steady state the starting residual is already tiny, so the
    /// solve completes in a handful of iterations — often zero.
    pub fn solve_bicgstab_with_guess(
        &self,
        name: impl Into<String>,
        initial: &VolScalarField,
        options: KrylovOptions,
        settings: SolverSettings,
    ) -> (VolScalarField, SolverPerformance) {
        self.solve_krylov_inner(
            name,
            Some(initial.internal.as_slice()),
            KrylovMethod::BiCGStab,
            options,
            settings,
        )
    }

    /// Solve the system with **restarted, right-preconditioned GMRES(m)**,
    /// cold-started from `x = 0`.
    ///
    /// GMRES minimises the residual over the Krylov subspace, so its residual
    /// history is monotone and it cannot break down the way BiCGStab can — at
    /// the cost of storing `options.restart` basis vectors
    /// (`O(restart · n_cells)` memory). Reach for it when
    /// [`solve_bicgstab`](Self::solve_bicgstab) reports `converged = false` on a
    /// strongly nonnormal (high-Peclet, highly non-orthogonal) matrix.
    ///
    /// Like [`solve_bicgstab`](Self::solve_bicgstab), `settings.tolerance` is
    /// tested against `||b − A·phi||₂ / ||b||₂`.
    pub fn solve_gmres(
        &self,
        name: impl Into<String>,
        options: KrylovOptions,
        settings: SolverSettings,
    ) -> (VolScalarField, SolverPerformance) {
        self.solve_krylov_inner(name, None, KrylovMethod::Gmres, options, settings)
    }

    /// Solve with restarted GMRES(m), **warm-started** from `initial`.
    ///
    /// See [`solve_gmres`](Self::solve_gmres).
    pub fn solve_gmres_with_guess(
        &self,
        name: impl Into<String>,
        initial: &VolScalarField,
        options: KrylovOptions,
        settings: SolverSettings,
    ) -> (VolScalarField, SolverPerformance) {
        self.solve_krylov_inner(
            name,
            Some(initial.internal.as_slice()),
            KrylovMethod::Gmres,
            options,
            settings,
        )
    }

    /// Solve with the Krylov method named by `method`, optionally warm-started.
    ///
    /// The general form behind [`solve_bicgstab`](Self::solve_bicgstab) and
    /// [`solve_gmres`](Self::solve_gmres); use it when the method is chosen at
    /// run time (e.g. fall back from BiCGStab to GMRES after a breakdown)
    /// instead of being fixed at the call site.
    ///
    /// `initial` is the starting iterate; `None` starts from zero.
    pub fn solve_krylov(
        &self,
        name: impl Into<String>,
        initial: Option<&VolScalarField>,
        method: KrylovMethod,
        options: KrylovOptions,
        settings: SolverSettings,
    ) -> (VolScalarField, SolverPerformance) {
        self.solve_krylov_inner(
            name,
            initial.map(|f| f.internal.as_slice()),
            method,
            options,
            settings,
        )
    }

    fn solve_krylov_inner(
        &self,
        name: impl Into<String>,
        x0: Option<&[f64]>,
        method: KrylovMethod,
        options: KrylovOptions,
        settings: SolverSettings,
    ) -> (VolScalarField, SolverPerformance) {
        let b: Vec<f64> = self.source.iter().copied().collect();
        let (x, perf) = krylov_solve(&self.ldu, &b, x0, method, options, &settings);

        let boundary = self
            .mesh
            .patches
            .iter()
            .map(|p| PatchField::zero_gradient(p.size))
            .collect();
        let field = VolScalarField::new(name, self.mesh.clone(), Field::new(x), boundary);
        (field, perf)
    }

    // ── Operator helpers (used by fvm:: in Layer 3) ────────────────────────

    /// Add `coeff * I` to the diagonal (e.g. from a time derivative term).
    pub fn add_to_diag(&mut self, coeff: &Field<f64>) {
        for (d, &c) in self.ldu.diag.iter_mut().zip(coeff.iter()) {
            *d += c;
        }
    }

    /// Add `coeff[c]` to the source at cell `c`.
    pub fn add_to_source(&mut self, term: &Field<f64>) {
        self.source += term.clone();
    }

    /// Add upper/lower contributions from a face (used by fvm::laplacian etc.).
    pub fn add_face_coeff(&mut self, face: usize, coeff: f64) {
        let o = self.ldu.owner[face];
        let n = self.ldu.neighbour[face];
        // Laplacian: upper[f] = lower[f] = -coeff (off-diagonal negative)
        self.ldu.upper[face] -= coeff;
        self.ldu.lower[face] -= coeff;
        self.ldu.diag[o] += coeff;
        self.ldu.diag[n] += coeff;
    }

    /// Pin one cell to a reference value — fixes the singular pressure matrix
    /// in a closed domain (no fixed-pressure BCs).
    ///
    /// Adds a large coefficient to `diag[cell]` and a matching term to
    /// `source[cell]` so that the solution is forced toward `value`.
    pub fn set_reference(&mut self, cell: usize, value: f64) {
        self.ldu.diag[cell] += 1e30;
        self.source[cell] += 1e30 * value;
    }

    /// Pin one cell exactly as upstream `fvMatrix::setReference` does
    /// (gh:#1363): `source[c] += diag[c]*value; diag[c] += diag[c]`. The
    /// diagonal is doubled, not given a `1e30` penalty as
    /// [`Self::set_reference`] does, so the system stays well conditioned
    /// and its residual is comparable with an upstream log. The solution
    /// satisfies `p[c] ≈ value` only to the compatibility error of the
    /// right-hand side, as upstream's does.
    pub fn set_reference_openfoam(&mut self, cell: usize, value: f64) {
        self.source[cell] += self.ldu.diag[cell] * value;
        self.ldu.diag[cell] += self.ldu.diag[cell];
    }

    /// Diagonal coefficient per cell: `A[c] = diag[c]`.
    ///
    /// Used in PISO: `rAU = 1 / pEqn.a_field()`.
    pub fn a_field(&self) -> VolScalarField {
        let boundary = self
            .mesh
            .patches
            .iter()
            .map(|p| PatchField::zero_gradient(p.size))
            .collect();
        VolScalarField::new(
            "A",
            self.mesh.clone(),
            Field::new(self.ldu.diag.clone()),
            boundary,
        )
    }

    /// Off-diagonal residual: `H[c] = source[c] − Σ off-diag · x`.
    ///
    /// For a zero initial guess `x = 0` this is just `source`.
    /// Used in pressure correction: `H = pEqn.h_field(p)`.
    pub fn h_field(&self, x: &VolScalarField) -> VolScalarField {
        let n = self.mesh.n_cells;
        let mut h = vec![0.0_f64; n];
        for c in 0..n {
            h[c] = self.source[c];
        }
        // Iterate the full LDU face count (internal + appended cyclic couplings)
        // so periodic-seam off-diagonals contribute to H.
        for f in 0..self.ldu.n_internal_faces {
            let o = self.ldu.owner[f];
            let nb = self.ldu.neighbour[f];
            h[o] -= x.internal[nb] * self.ldu.upper[f];
            h[nb] -= x.internal[o] * self.ldu.lower[f];
        }
        let boundary = self
            .mesh
            .patches
            .iter()
            .map(|p| PatchField::zero_gradient(p.size))
            .collect();
        VolScalarField::new("H", self.mesh.clone(), Field::new(h), boundary)
    }
}

// ── Arithmetic ────────────────────────────────────────────────────────────────

impl Add for FvMatrix {
    type Output = Self;
    fn add(mut self, rhs: Self) -> Self {
        for (a, b) in self.ldu.diag.iter_mut().zip(&rhs.ldu.diag) {
            *a += b;
        }
        for (a, b) in self.ldu.lower.iter_mut().zip(&rhs.ldu.lower) {
            *a += b;
        }
        for (a, b) in self.ldu.upper.iter_mut().zip(&rhs.ldu.upper) {
            *a += b;
        }
        self.source += rhs.source;
        self
    }
}

impl Sub for FvMatrix {
    type Output = Self;
    fn sub(mut self, rhs: Self) -> Self {
        for (a, b) in self.ldu.diag.iter_mut().zip(&rhs.ldu.diag) {
            *a -= b;
        }
        for (a, b) in self.ldu.lower.iter_mut().zip(&rhs.ldu.lower) {
            *a -= b;
        }
        for (a, b) in self.ldu.upper.iter_mut().zip(&rhs.ldu.upper) {
            *a -= b;
        }
        self.source -= rhs.source;
        self
    }
}

impl Neg for FvMatrix {
    type Output = Self;
    fn neg(mut self) -> Self {
        for x in self.ldu.diag.iter_mut() {
            *x = -*x;
        }
        for x in self.ldu.lower.iter_mut() {
            *x = -*x;
        }
        for x in self.ldu.upper.iter_mut() {
            *x = -*x;
        }
        self.source = -self.source;
        self
    }
}

impl AddAssign for FvMatrix {
    fn add_assign(&mut self, rhs: Self) {
        for (a, b) in self.ldu.diag.iter_mut().zip(&rhs.ldu.diag) {
            *a += b;
        }
        for (a, b) in self.ldu.lower.iter_mut().zip(&rhs.ldu.lower) {
            *a += b;
        }
        for (a, b) in self.ldu.upper.iter_mut().zip(&rhs.ldu.upper) {
            *a += b;
        }
        self.source += rhs.source;
    }
}

impl SubAssign for FvMatrix {
    fn sub_assign(&mut self, rhs: Self) {
        for (a, b) in self.ldu.diag.iter_mut().zip(&rhs.ldu.diag) {
            *a -= b;
        }
        for (a, b) in self.ldu.lower.iter_mut().zip(&rhs.ldu.lower) {
            *a -= b;
        }
        for (a, b) in self.ldu.upper.iter_mut().zip(&rhs.ldu.upper) {
            *a -= b;
        }
        self.source -= rhs.source;
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::fv_mesh::{BoundaryPatch, FvMeshBuilder, PatchKind};
    use crate::primitives::Vector3;
    use approx::assert_relative_eq;

    fn unit_mesh() -> Arc<FvMesh> {
        Arc::new(
            FvMeshBuilder::new()
                .n_cells(2)
                .n_internal_faces(1)
                .owner(vec![0, 1, 0])
                .neighbour(vec![1])
                .patches(vec![
                    BoundaryPatch::new("right", 1, 1, PatchKind::Wall),
                    BoundaryPatch::new("left", 2, 1, PatchKind::Wall),
                ])
                .cell_volumes(vec![1.0, 1.0])
                .cell_centres(vec![
                    Vector3::new(0.25, 0.0, 0.0),
                    Vector3::new(0.75, 0.0, 0.0),
                ])
                .face_area_vectors(vec![
                    Vector3::new(1.0, 0.0, 0.0),
                    Vector3::new(1.0, 0.0, 0.0),
                    Vector3::new(-1.0, 0.0, 0.0),
                ])
                .face_centres(vec![
                    Vector3::new(0.5, 0.0, 0.0),
                    Vector3::new(1.0, 0.0, 0.0),
                    Vector3::new(0.0, 0.0, 0.0),
                ])
                .build()
                .unwrap(),
        )
    }

    #[test]
    fn solve_diagonal_system() {
        let mesh = unit_mesh();
        let mut mat = FvMatrix::new(mesh);

        // Set A = [[3,0],[0,5]], b = [6, 10]  → x = [2, 2]
        mat.ldu.diag[0] = 3.0;
        mat.ldu.diag[1] = 5.0;
        mat.source = Field::new(vec![6.0, 10.0]);

        let (phi, perf) = mat.solve("phi", SolverSettings::default());
        assert!(
            perf.converged,
            "did not converge: residual = {}",
            perf.final_residual
        );
        assert_relative_eq!(phi.internal[0], 2.0, epsilon = 1e-6);
        assert_relative_eq!(phi.internal[1], 2.0, epsilon = 1e-6);
    }

    #[test]
    fn add_face_coeff_symmetrises_diag() {
        let mesh = unit_mesh();
        let mut mat = FvMatrix::new(mesh);
        mat.add_face_coeff(0, 1.0);
        // owner = 0, neighbour = 1 → diag[0] += 1, diag[1] += 1
        assert_relative_eq!(mat.ldu.diag[0], 1.0);
        assert_relative_eq!(mat.ldu.diag[1], 1.0);
        assert_relative_eq!(mat.ldu.upper[0], -1.0);
        assert_relative_eq!(mat.ldu.lower[0], -1.0);
    }

    /// `solve_gamg` (v2506 GAMG, gh:#2148) on a 64-cell line with one fixed
    /// end agrees with PCG to the solver tolerance, cold and warm, and refuses
    /// a matrix with cyclic slots.
    #[test]
    fn solve_gamg_matches_pcg_and_refuses_coupled_faces() {
        use crate::test_support::{line_mesh, LineEnd};
        let n = 64;
        let mesh = line_mesh(n, LineEnd::wall("left"), LineEnd::wall("right"), 1.0);
        let mut m = FvMatrix::new(mesh.clone());
        for f in 0..n - 1 {
            m.ldu.upper[f] = 1.0;
            m.ldu.lower[f] = 1.0;
            m.ldu.diag[f] -= 1.0;
            m.ldu.diag[f + 1] -= 1.0;
        }
        m.ldu.diag[0] -= 2.0; // fixed value 0 on the left face
        for (c, s) in m.source.iter_mut().enumerate() {
            *s = -1.0 - (c % 5) as f64;
        }
        let settings = SolverSettings { tolerance: 1e-12, max_iter: 1000 };
        let (p_cg, _) = m.solve_cg("p", settings);
        let (p_gamg, perf) = match m.solve_gamg("p", settings) {
            Ok(r) => r,
            Err(e) => panic!("GAMG refused a plain line: {e:?}"),
        };
        assert!(perf.converged && perf.n_iterations > 0, "{perf:?}");
        let scale = p_cg.internal.iter().fold(0.0_f64, |a, v| a.max(v.abs()));
        for (a, b) in p_cg.internal.iter().zip(p_gamg.internal.iter()) {
            assert!((a - b).abs() < 1e-8 * scale, "{a} vs {b}");
        }
        let warm = match m.solve_gamg_with_guess("p", &p_gamg, settings) {
            Ok((_, perf)) => perf,
            Err(e) => panic!("{e:?}"),
        };
        assert_eq!(warm.n_iterations, 0);

        let ring = Arc::new(FvMesh::periodic_1d(8, 1.0, 1.0));
        let c = FvMatrix::new(ring.clone());
        match c.solve_gamg("p", settings) {
            Err(GamgError::CoupledFaces { matrix_faces, internal_faces }) => {
                assert!(matrix_faces > internal_faces);
            }
            other => panic!("expected CoupledFaces, got {:?}", other.map(|(_, p)| p)),
        }
    }
}
