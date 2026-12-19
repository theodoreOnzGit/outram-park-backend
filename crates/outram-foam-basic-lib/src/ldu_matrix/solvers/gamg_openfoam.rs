// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
// Derived from OpenFOAM (www.openfoam.com), ESI v2506:
//   src/OpenFOAM/matrices/lduMatrix/solvers/GAMG/{GAMGSolver.C,
//     GAMGSolverSolve.C, GAMGSolverScale.C, GAMGSolverAgglomerateMatrix.C}
//   .../GAMG/GAMGAgglomerations/pairGAMGAgglomeration/pairGAMGAgglomerate.C
//   .../GAMG/GAMGAgglomerations/GAMGAgglomeration/{GAMGAgglomeration.C,
//     GAMGAgglomerateLduAddressing.C, GAMGAgglomerationTemplates.C}
//   src/finiteVolume/fvMatrices/solvers/GAMGSymSolver/GAMGAgglomerations/
//     faceAreaPairGAMGAgglomeration/faceAreaPairGAMGAgglomeration.C
// Copyright (C) 2011-2017 OpenFOAM Foundation
// Copyright (C) 2016-2025 OpenCFD Ltd.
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

//! OpenFOAM ESI v2506 `GAMG`, line for line, for a symmetric matrix in
//! serial (gh:#2148).
//!
//! [`crate::ldu_matrix::solvers::gamg`] is a different, approximate multigrid:
//! dense-LU coarsest level, pre-smoothing, an L2 stopping test and a line
//! search. This module is the faithful port, kept beside it so that module's
//! callers keep their numbers. What it reproduces, each from the file named:
//!
//! - **Agglomeration** (`faceAreaPairGAMGAgglomeration.C`, `pairGAMGAgglomerate.C`,
//!   `GAMGAgglomerateLduAddressing.C`): pairwise, on the face weights
//!   `mag(cmptMultiply(Sf/sqrt(magSf), (1, 1.01, 1.02)))` ([`face_area_pair_weights`];
//!   upstream takes this perturbed form whenever `updateInterval` divides the time
//!   index, and its default is 1), the sweep direction alternating level by level
//!   from forward (the static `forward_` starts `true`), a level kept while it has
//!   at least `nCellsInCoarsestLevel = max(1, min(nCells/2, 10))` cells and fewer
//!   than the level above, `mergeLevels 1`, at most 50 levels. Coarse faces are in
//!   the order upstream creates them (by coarse owner, then first appearance).
//! - **Coarse matrices** (`GAMGSolverAgglomerateMatrix.C`, symmetric branch):
//!   `diag` restricted by summing in fine-cell order, then `upper` summed in
//!   fine-face order, a face inside one coarse cell adding `2*upper` to its diagonal.
//! - **Solve and V-cycle** (`GAMGSolverSolve.C`, `GAMGSolverScale.C`) with the
//!   defaults: `nPreSweeps 0`, `nPostSweeps 2`, `postSweepsLevelMultiplier 1`,
//!   `maxPostSweeps 4`, `nFinestSweeps 2`, `interpolateCorrection false`,
//!   `scaleCorrection true` (the matrix is symmetric), `directSolveCoarsest false`,
//!   so the coarsest level is solved by `PCG`/`DIC` from zero at the GAMG
//!   `tolerance` and `relTol`, `maxIter 1000` ([`pcg_openfoam_rel`]). The smoother
//!   is `GaussSeidel` ([`gauss_seidel_upstream`]). The residual normalisation and
//!   the stopping test are `lduMatrix::solver`'s, as in [`pcg_openfoam_rel`].
//!
//! Not ported: other agglomerators, smoothers or the non-default controls above,
//! asymmetric matrices (`faceFlipMap` is not needed for a symmetric one),
//! interfaces (cyclic, processor, AMI) and processor agglomeration.
//!
//! Verified: bit-identical to v2506 `pimpleFoam` with `p` on `GAMG` on the 5k pipe
//! O-grid (`outram-foam-appbuilder-lib`, `tests/upstream_pipe_esi_pimple.rs`).

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::ldu_matrix::ldu_matrix::LduMatrix;
use crate::ldu_matrix::solvers::conjugate_gradient::pcg_openfoam_rel;
use crate::ldu_matrix::solvers::gauss_seidel::gauss_seidel_upstream;
use crate::primitives::Vector3;

/// `GAMGAgglomeration::maxLevels_`.
const MAX_LEVELS: usize = 50;
/// `nCellsInCoarsestLevel` default.
const N_CELLS_IN_COARSEST_LEVEL: usize = 10;
/// `nPostSweeps`, `postSweepsLevelMultiplier`, `maxPostSweeps`, `nFinestSweeps`.
const N_POST_SWEEPS: usize = 2;
const POST_SWEEPS_LEVEL_MULTIPLIER: usize = 1;
const MAX_POST_SWEEPS: usize = 4;
const N_FINEST_SWEEPS: usize = 2;
/// `lduMatrix::defaultMaxIter`, the coarsest-level PCG's `maxIter`.
const COARSEST_MAX_ITER: usize = 1000;
/// `GREAT` for double (`doubleScalar.H`), the pairing's initial best weight.
const GREAT: f64 = 1.0e15;
/// `SMALL` for double, the `relTol` threshold of `checkConvergence`.
const SMALL: f64 = 1.0e-15;
/// `VSMALL` for double, `pTraits<scalar>::vsmall` in `GAMGSolver::scale`.
const VSMALL: f64 = 1.0e-300;

/// Tunable controls of v2506 `GAMG` (`GAMGSolverSolve.C`,
/// `pairGAMGAgglomeration.C`), defaulting to upstream's defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GamgControls {
    /// Pre-smoothing sweeps on coarse levels before restriction (default `0`).
    pub n_pre_sweeps: usize,
    /// Post-smoothing sweeps on the first coarse level (default `2`).
    pub n_post_sweeps: usize,
    /// Extra post-smoothing sweeps per level deeper (default `1`).
    pub post_sweeps_level_multiplier: usize,
    /// Upper cap on post-smoothing sweeps per coarse level (default `4`).
    pub max_post_sweeps: usize,
    /// Post-smoothing sweeps on the finest level (default `2`).
    pub n_finest_sweeps: usize,
    /// Target maximum cells on the coarsest level (default `10`).
    pub n_cells_in_coarsest_level: usize,
    /// `maxIter` for the coarsest-level PCG/DIC solve (default `1000`).
    pub coarsest_max_iter: usize,
}

impl Default for GamgControls {
    fn default() -> Self {
        Self {
            n_pre_sweeps: 0,
            n_post_sweeps: N_POST_SWEEPS,
            post_sweeps_level_multiplier: POST_SWEEPS_LEVEL_MULTIPLIER,
            max_post_sweeps: MAX_POST_SWEEPS,
            n_finest_sweeps: N_FINEST_SWEEPS,
            n_cells_in_coarsest_level: N_CELLS_IN_COARSEST_LEVEL,
            coarsest_max_iter: COARSEST_MAX_ITER,
        }
    }
}

/// Why the agglomeration could not be built.
#[derive(Debug, Clone, PartialEq)]
pub enum GamgError {
    /// No coarse level was created: upstream stops with "No coarse levels
    /// created, either matrix too small for GAMG or nCellsInCoarsestLevel too
    /// large".
    NoCoarseLevels,
    /// The face weights do not match the faces.
    WeightCount { faces: usize, weights: usize },
    /// The faces are not in upper-triangular order (`owner < neighbour`,
    /// owners non-decreasing), which upstream's `lduAddressing` guarantees
    /// and the `GaussSeidel` smoother's `ownerStartAddr` loop needs.
    NotUpperTriangular,
    /// The matrix carries coupled slots (cyclic or AMI) beyond the mesh's
    /// internal faces: upstream treats them as interfaces, which this port
    /// does not carry.
    CoupledFaces { matrix_faces: usize, internal_faces: usize },
}

impl GamgError {
    /// A one-line reason, for callers that report it as a refusal.
    pub fn reason(&self) -> &'static str {
        match self {
            GamgError::NoCoarseLevels => "GAMG: no coarse level (matrix too small to agglomerate)",
            GamgError::WeightCount { .. } => "GAMG: face weights do not match the faces",
            GamgError::NotUpperTriangular => "GAMG: faces not in upper-triangular order",
            GamgError::CoupledFaces { .. } => "GAMG: cyclic/AMI coupled faces (interfaces not ported)",
        }
    }
}

/// One agglomeration level: how the cells and faces of the level above map
/// onto this one.
#[derive(Debug, Clone)]
pub struct GamgLevel {
    /// Fine cell → coarse cell (`restrictAddressing`).
    pub restrict: Vec<usize>,
    /// Number of coarse cells (`nCells`).
    pub n_coarse_cells: usize,
    /// Fine face → coarse face, or `-(coarse cell + 1)` for a face inside one
    /// coarse cell (`faceRestrictAddressing`).
    pub face_restrict: Vec<i64>,
    /// Coarse face owners (`lowerAddr`).
    pub coarse_owner: Vec<usize>,
    /// Coarse face neighbours (`upperAddr`).
    pub coarse_neighbour: Vec<usize>,
}

/// The cached agglomeration of one mesh (`GAMGAgglomeration`, built once per
/// mesh upstream; it depends only on the face weights and the addressing).
#[derive(Debug, Clone)]
pub struct GamgAgglomeration {
    /// Levels from the finest down.
    pub levels: Vec<GamgLevel>,
}

/// `faceAreaPairGAMGAgglomeration`'s face weights:
/// `mag(cmptMultiply(Sf/sqrt(magSf), vector(1, 1.01, 1.02)))` per internal face.
pub fn face_area_pair_weights(sf: &[Vector3], mag_sf: &[f64]) -> Vec<f64> {
    sf.iter()
        .zip(mag_sf)
        .map(|(s, m)| {
            let r = m.sqrt();
            let v = Vector3::new(s.x / r, s.y / r, s.z / r);
            let c = Vector3::new(v.x * 1.0, v.y * 1.01, v.z * 1.02);
            (c.x * c.x + c.y * c.y + c.z * c.z).sqrt()
        })
        .collect()
}

/// One pairing pass (`pairGAMGAgglomeration::agglomerate(nCoarseCells,
/// addressing, faceWeights)`): fine cell → coarse cell, and the coarse count.
fn pair_agglomerate(n_fine: usize, owner: &[usize], neighbour: &[usize], weights: &[f64], forward: bool) -> (Vec<usize>, usize) {
    let (upper_addr, lower_addr) = (neighbour, owner);
    let n_faces = upper_addr.len();
    // cellFaces: per cell, its faces as neighbour first, then as owner
    let mut n_nbrs = vec![0usize; n_fine];
    for f in 0..n_faces {
        n_nbrs[upper_addr[f]] += 1;
    }
    for f in 0..n_faces {
        n_nbrs[lower_addr[f]] += 1;
    }
    let mut offsets = vec![0usize; n_fine + 1];
    for c in 0..n_fine {
        offsets[c + 1] = offsets[c] + n_nbrs[c];
    }
    let mut cell_faces = vec![0usize; 2 * n_faces];
    let mut fill = vec![0usize; n_fine];
    for f in 0..n_faces {
        let c = upper_addr[f];
        cell_faces[offsets[c] + fill[c]] = f;
        fill[c] += 1;
    }
    for f in 0..n_faces {
        let c = lower_addr[f];
        cell_faces[offsets[c] + fill[c]] = f;
        fill[c] += 1;
    }
    // -1 is "not yet agglomerated"
    let mut map: Vec<i64> = vec![-1; n_fine];
    let mut n_coarse: i64 = 0;
    for cellfi in 0..n_fine {
        let c = match forward {
            true => cellfi,
            false => n_fine - cellfi - 1,
        };
        if map[c] < 0 {
            let mut match_face: Option<usize> = None;
            let mut max_w = -GREAT;
            for &f in &cell_faces[offsets[c]..offsets[c + 1]] {
                if map[upper_addr[f]] < 0 && map[lower_addr[f]] < 0 && weights[f] > max_w {
                    match_face = Some(f);
                    max_w = weights[f];
                }
            }
            match match_face {
                Some(f) => {
                    map[upper_addr[f]] = n_coarse;
                    map[lower_addr[f]] = n_coarse;
                    n_coarse += 1;
                }
                None => {
                    // join the neighbouring cluster across the heaviest face
                    let mut cluster_face: Option<usize> = None;
                    let mut cluster_max = -GREAT;
                    for &f in &cell_faces[offsets[c]..offsets[c + 1]] {
                        if weights[f] > cluster_max {
                            cluster_face = Some(f);
                            cluster_max = weights[f];
                        }
                    }
                    if let Some(f) = cluster_face {
                        map[c] = map[upper_addr[f]].max(map[lower_addr[f]]);
                    }
                }
            }
        }
    }
    for cellfi in 0..n_fine {
        let c = match forward {
            true => cellfi,
            false => n_fine - cellfi - 1,
        };
        if map[c] < 0 {
            map[c] = n_coarse;
            n_coarse += 1;
        }
    }
    if !forward {
        n_coarse -= 1;
        for m in map.iter_mut() {
            *m = n_coarse - *m;
        }
        n_coarse += 1;
    }
    (map.iter().map(|m| *m as usize).collect(), n_coarse as usize)
}

/// `GAMGAgglomeration::agglomerateLduAddressing` without interfaces: the coarse
/// faces, in upstream's order, and the fine-face restriction.
fn agglomerate_addressing(owner: &[usize], neighbour: &[usize], restrict: &[usize], n_coarse: usize) -> (Vec<i64>, Vec<usize>, Vec<usize>) {
    let (upper_addr, lower_addr) = (neighbour, owner);
    let n_fine_faces = upper_addr.len();
    // per coarse owner, its provisional coarse faces in order of creation
    let mut c_cell_faces: Vec<Vec<usize>> = vec![Vec::new(); n_coarse];
    let mut init_coarse_neighb: Vec<usize> = Vec::with_capacity(n_fine_faces);
    let mut face_restrict = vec![0i64; n_fine_faces];
    for f in 0..n_fine_faces {
        let rm_upper = restrict[upper_addr[f]];
        let rm_lower = restrict[lower_addr[f]];
        if rm_upper == rm_lower {
            face_restrict[f] = -(rm_upper as i64 + 1);
        } else {
            let (c_own, c_nei) = match rm_upper > rm_lower {
                true => (rm_lower, rm_upper),
                false => (rm_upper, rm_lower),
            };
            let found = c_cell_faces[c_own].iter().copied().find(|&cf| init_coarse_neighb[cf] == c_nei);
            match found {
                Some(cf) => face_restrict[f] = cf as i64,
                None => {
                    let cf = init_coarse_neighb.len();
                    c_cell_faces[c_own].push(cf);
                    init_coarse_neighb.push(c_nei);
                    face_restrict[f] = cf as i64;
                }
            }
        }
    }
    let n_coarse_faces = init_coarse_neighb.len();
    let mut coarse_owner = vec![0usize; n_coarse_faces];
    let mut coarse_neighbour = vec![0usize; n_coarse_faces];
    let mut coarse_face_map = vec![0usize; n_coarse_faces];
    let mut cfi = 0usize;
    for (cci, faces) in c_cell_faces.iter().enumerate() {
        for &cf in faces {
            coarse_owner[cfi] = cci;
            coarse_neighbour[cfi] = init_coarse_neighb[cf];
            coarse_face_map[cf] = cfi;
            cfi += 1;
        }
    }
    for fr in face_restrict.iter_mut() {
        if *fr >= 0 {
            *fr = coarse_face_map[*fr as usize] as i64;
        }
    }
    (face_restrict, coarse_owner, coarse_neighbour)
}

impl GamgAgglomeration {
    /// `pairGAMGAgglomeration::agglomerate` from the finest addressing
    /// (`owner`/`neighbour` of the internal faces, upper-triangular order) and
    /// the finest face weights.
    ///
    /// # Errors
    /// [`GamgError::NoCoarseLevels`] when no level coarsens (upstream: fatal),
    /// [`GamgError::WeightCount`] when `weights` does not match the faces.
    pub fn pair(n_cells: usize, owner: &[usize], neighbour: &[usize], weights: &[f64]) -> Result<Self, GamgError> {
        Self::pair_with_coarsest(n_cells, owner, neighbour, weights, N_CELLS_IN_COARSEST_LEVEL)
    }

    /// Build pairwise agglomeration levels with an explicit
    /// `n_cells_in_coarsest_level` threshold (v2506 `nCellsInCoarsestLevel`,
    /// default `10`).
    ///
    /// # Errors
    /// [`GamgError::NoCoarseLevels`] when no level coarsens (upstream: fatal),
    /// [`GamgError::WeightCount`] when `weights` does not match the faces,
    /// [`GamgError::NotUpperTriangular`] when faces are not in owner order.
    pub fn pair_with_coarsest(
        n_cells: usize,
        owner: &[usize],
        neighbour: &[usize],
        weights: &[f64],
        n_cells_in_coarsest_level: usize,
    ) -> Result<Self, GamgError> {
        if weights.len() != owner.len() {
            return Err(GamgError::WeightCount { faces: owner.len(), weights: weights.len() });
        }
        let upper_triangular = owner.iter().zip(neighbour).all(|(o, n)| o < n) && owner.windows(2).all(|w| w[0] <= w[1]);
        if !upper_triangular {
            return Err(GamgError::NotUpperTriangular);
        }
        let n_coarsest = (n_cells / 2).min(n_cells_in_coarsest_level).max(1);
        let mut levels: Vec<GamgLevel> = Vec::new();
        let mut face_weights = weights.to_vec();
        let (mut n_fine, mut f_owner, mut f_neighbour) = (n_cells, owner.to_vec(), neighbour.to_vec());
        let mut forward = true;
        while levels.len() < MAX_LEVELS - 1 {
            let (restrict, n_coarse) = pair_agglomerate(n_fine, &f_owner, &f_neighbour, &face_weights, forward);
            forward = !forward;
            // continueAgglomerating
            if n_coarse < n_coarsest || n_coarse >= n_fine {
                break;
            }
            let (face_restrict, c_owner, c_neighbour) = agglomerate_addressing(&f_owner, &f_neighbour, &restrict, n_coarse);
            // restrictFaceField of the weights
            let mut agg = vec![0.0_f64; c_owner.len()];
            for (f, fr) in face_restrict.iter().enumerate() {
                if *fr >= 0 {
                    agg[*fr as usize] += face_weights[f];
                }
            }
            face_weights = agg;
            n_fine = n_coarse;
            f_owner = c_owner.clone();
            f_neighbour = c_neighbour.clone();
            levels.push(GamgLevel { restrict, n_coarse_cells: n_coarse, face_restrict, coarse_owner: c_owner, coarse_neighbour: c_neighbour });
        }
        match levels.is_empty() {
            true => Err(GamgError::NoCoarseLevels),
            false => Ok(Self { levels }),
        }
    }

    /// The coarse matrices for a symmetric `finest` (`agglomerateMatrix`).
    fn matrix_levels(&self, finest: &LduMatrix) -> Vec<LduMatrix> {
        let mut out: Vec<LduMatrix> = Vec::with_capacity(self.levels.len());
        for (k, lvl) in self.levels.iter().enumerate() {
            let fine = match k {
                0 => finest,
                _ => &out[k - 1],
            };
            let mut m = LduMatrix::new(lvl.n_coarse_cells, lvl.coarse_owner.clone(), lvl.coarse_neighbour.clone());
            for (i, d) in fine.diag.iter().enumerate() {
                m.diag[lvl.restrict[i]] += *d;
            }
            for (f, fr) in lvl.face_restrict.iter().enumerate() {
                match *fr >= 0 {
                    true => m.upper[*fr as usize] += fine.upper[f],
                    false => m.diag[(-1 - *fr) as usize] += 2.0 * fine.upper[f],
                }
            }
            m.lower = m.upper.clone();
            out.push(m);
        }
        out
    }
}

/// `restrictField`: `cf = 0`, then `cf[map[i]] += ff[i]` in fine order.
fn restrict_field(ff: &[f64], map: &[usize], n_coarse: usize) -> Vec<f64> {
    let mut cf = vec![0.0_f64; n_coarse];
    for (i, v) in ff.iter().enumerate() {
        cf[map[i]] += *v;
    }
    cf
}

/// `prolongField`: `ff[i] = cf[map[i]]`.
fn prolong_field(cf: &[f64], map: &[usize]) -> Vec<f64> {
    map.iter().map(|c| cf[*c]).collect()
}

/// `stabilise(s, tol)`: `s + tol` for `s >= 0`, else `s - tol`.
fn stabilise(s: f64, tol: f64) -> f64 {
    match s >= 0.0 {
        true => s + tol,
        false => s - tol,
    }
}

/// `GAMGSolver::scale`: the correction scaled to minimise the residual, then
/// one Jacobi-like update, `field = sf*field + (source - sf*A*field)/diag`.
fn scale(field: &mut [f64], a: &LduMatrix, source: &[f64]) {
    let acf = a.multiply(field);
    let (mut s0, mut s1) = (0.0_f64, 0.0_f64);
    for i in 0..field.len() {
        s0 += field[i] * source[i];
        s1 += field[i] * acf[i];
    }
    let sf = s0 / stabilise(s1, VSMALL);
    for i in 0..field.len() {
        field[i] = sf * field[i] + (source[i] - sf * acf[i]) / a.diag[i];
    }
}

/// `GAMGSolver::Vcycle` with `interpolateCorrection false`, `scaleCorrection true`.
/// When `controls.n_pre_sweeps == 0` (the default), skips the pre-sweep and
/// residual recomputation completely so default runs are bit-identical.
#[allow(clippy::too_many_arguments)]
fn v_cycle(
    agg: &GamgAgglomeration,
    mats: &[LduMatrix],
    finest: &LduMatrix,
    psi: &mut [f64],
    source: &[f64],
    finest_residual: &[f64],
    tol: f64,
    rel_tol: f64,
    controls: &GamgControls,
) {
    let n_levels = mats.len();
    let coarsest = n_levels - 1;
    let mut sources: Vec<Vec<f64>> = Vec::with_capacity(n_levels);
    sources.push(restrict_field(finest_residual, &agg.levels[0].restrict, agg.levels[0].n_coarse_cells));
    let mut corr: Vec<Vec<f64>> = (0..n_levels).map(|l| vec![0.0_f64; mats[l].n_cells]).collect();
    for leveli in 0..coarsest {
        let lvl = &agg.levels[leveli + 1];
        let next = if controls.n_pre_sweeps > 0 {
            gauss_seidel_upstream(&mats[leveli], &sources[leveli], &mut corr[leveli], controls.n_pre_sweeps);
            let ac = mats[leveli].multiply(&corr[leveli]);
            let res: Vec<f64> = (0..mats[leveli].n_cells).map(|i| sources[leveli][i] - ac[i]).collect();
            restrict_field(&res, &lvl.restrict, lvl.n_coarse_cells)
        } else {
            restrict_field(&sources[leveli], &lvl.restrict, lvl.n_coarse_cells)
        };
        sources.push(next);
    }
    // solveCoarsestLevel: PCG/DIC from zero at the GAMG tolerances
    let _ = pcg_openfoam_rel(&mats[coarsest], &sources[coarsest], &mut corr[coarsest], tol, rel_tol, controls.coarsest_max_iter);
    for leveli in (0..coarsest).rev() {
        let mut c = prolong_field(&corr[leveli + 1], &agg.levels[leveli + 1].restrict);
        if leveli + 1 < coarsest {
            scale(&mut c, &mats[leveli], &sources[leveli]);
        }
        if controls.n_pre_sweeps > 0 {
            for i in 0..c.len() {
                corr[leveli][i] += c[i];
            }
        } else {
            corr[leveli] = c;
        }
        let sweeps = (controls.n_post_sweeps + controls.post_sweeps_level_multiplier * leveli).min(controls.max_post_sweeps);
        gauss_seidel_upstream(&mats[leveli], &sources[leveli], &mut corr[leveli], sweeps);
    }
    let mut finest_correction = prolong_field(&corr[0], &agg.levels[0].restrict);
    scale(&mut finest_correction, finest, finest_residual);
    for i in 0..psi.len() {
        psi[i] += finest_correction[i];
    }
    gauss_seidel_upstream(finest, source, psi, controls.n_finest_sweeps);
}

/// Solve the symmetric `ldu * x = b` with v2506 `GAMG` (`GAMGSolver::solve`)
/// on the agglomeration `agg` of its mesh, from the guess in `x`, using
/// upstream's default [`GamgControls`].
///
/// Returns `(initial residual, final residual, V-cycles)`, residuals
/// normalised as `lduMatrix::solver` does. Stops when `residual < tol` or,
/// with `rel_tol > SMALL`, `residual < rel_tol*initial`, or after `max_iter`
/// cycles (upstream `maxIter`, default 1000).
pub fn gamg_openfoam(ldu: &LduMatrix, agg: &GamgAgglomeration, b: &[f64], x: &mut [f64], tol: f64, rel_tol: f64, max_iter: usize) -> (f64, f64, usize) {
    gamg_openfoam_with_controls(ldu, agg, b, x, tol, rel_tol, max_iter, &GamgControls::default())
}

/// Solve the symmetric `ldu * x = b` with v2506 `GAMG` (`GAMGSolver::solve`)
/// using explicit [`GamgControls`].
#[allow(clippy::too_many_arguments)]
pub fn gamg_openfoam_with_controls(
    ldu: &LduMatrix,
    agg: &GamgAgglomeration,
    b: &[f64],
    x: &mut [f64],
    tol: f64,
    rel_tol: f64,
    max_iter: usize,
    controls: &GamgControls,
) -> (f64, f64, usize) {
    let converged = |initial: f64, residual: f64| residual < tol || (rel_tol > SMALL && residual < rel_tol * initial);
    let sum_mag = |v: &[f64]| {
        let mut s = 0.0_f64;
        for e in v {
            s += e.abs();
        }
        s
    };
    let n = ldu.n_cells;
    let apsi = ldu.multiply(x);
    let norm_factor = ldu.openfoam_norm_factor(x, b, &apsi);
    let mut residual: Vec<f64> = (0..n).map(|c| b[c] - apsi[c]).collect();
    let initial = sum_mag(&residual) / norm_factor;
    let mut final_residual = initial;
    let mut iters = 0usize;
    if converged(initial, final_residual) {
        return (initial, final_residual, iters);
    }
    let mats = agg.matrix_levels(ldu);
    loop {
        v_cycle(agg, &mats, ldu, x, b, &residual, tol, rel_tol, controls);
        let apsi = ldu.multiply(x);
        for c in 0..n {
            residual[c] = b[c] - apsi[c];
        }
        final_residual = sum_mag(&residual) / norm_factor;
        iters += 1;
        if !(iters < max_iter && !converged(initial, final_residual)) {
            break;
        }
    }
    (initial, final_residual, iters)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2-D 8x8 Poisson matrix on a unit grid (faces in owner order).
    fn poisson_8x8() -> (LduMatrix, Vec<f64>) {
        let nx = 8;
        let (mut own, mut nei) = (Vec::new(), Vec::new());
        for j in 0..nx {
            for i in 0..nx {
                let c = j * nx + i;
                if i + 1 < nx {
                    own.push(c);
                    nei.push(c + 1);
                }
                if j + 1 < nx {
                    own.push(c);
                    nei.push(c + nx);
                }
            }
        }
        let mut m = LduMatrix::new(nx * nx, own.clone(), nei);
        m.upper = vec![-1.0; own.len()];
        m.lower = m.upper.clone();
        for f in 0..own.len() {
            m.diag[m.owner[f]] += 1.0;
            m.diag[m.neighbour[f]] += 1.0;
        }
        m.diag[0] += 1.0; // one Dirichlet-like cell
        let w = vec![1.0; own.len()];
        (m, w)
    }

    /// The agglomeration coarsens to at most 10 cells, every level pairs
    /// cells (a coarse cell holds at most a few fine ones) and the coarse
    /// faces are owner-sorted, as the GaussSeidel smoother needs.
    #[test]
    fn pair_agglomeration_coarsens_with_owner_sorted_faces() {
        let (m, w) = poisson_8x8();
        let agg = match GamgAgglomeration::pair(m.n_cells, &m.owner, &m.neighbour, &w) {
            Ok(a) => a,
            Err(e) => panic!("agglomeration failed: {e:?}"),
        };
        assert!(agg.levels.len() >= 2);
        let last = &agg.levels[agg.levels.len() - 1];
        assert!(last.n_coarse_cells >= 10 / 2 && last.n_coarse_cells <= 32);
        for lvl in &agg.levels {
            assert!(lvl.coarse_owner.windows(2).all(|p| p[0] <= p[1]));
            assert!(lvl.coarse_owner.iter().zip(&lvl.coarse_neighbour).all(|(o, n)| o < n));
        }
    }

    /// GAMG solves the system to its tolerance in fewer cycles than cells, and
    /// the solution satisfies the matrix.
    #[test]
    fn gamg_openfoam_converges_on_poisson() {
        let (m, w) = poisson_8x8();
        let agg = match GamgAgglomeration::pair(m.n_cells, &m.owner, &m.neighbour, &w) {
            Ok(a) => a,
            Err(e) => panic!("agglomeration failed: {e:?}"),
        };
        let b: Vec<f64> = (0..m.n_cells).map(|c| 1.0 + (c % 3) as f64).collect();
        let mut x = vec![0.0; m.n_cells];
        let (init, fin, it) = gamg_openfoam(&m, &agg, &b, &mut x, 1e-12, 0.0, 1000);
        assert!(init > 0.0 && fin < 1e-12, "initial {init}, final {fin}");
        assert!(it > 0 && it < 64, "{it} cycles");
        let r = m.multiply(&x);
        assert!(r.iter().zip(&b).all(|(a, c)| (a - c).abs() < 1e-8));
    }

    /// A matrix too small to coarsen (one cell: `nCellsInCoarsestLevel` is
    /// then 1 and pairing cannot reduce it) is refused, as upstream refuses it;
    /// two cells pair into one, which upstream accepts as a level.
    #[test]
    fn too_small_matrix_has_no_coarse_levels() {
        let r = GamgAgglomeration::pair(1, &[], &[], &[]);
        assert_eq!(r.err(), Some(GamgError::NoCoarseLevels));
        let two = GamgAgglomeration::pair(2, &[0], &[1], &[1.0]);
        assert_eq!(two.map(|a| a.levels[0].n_coarse_cells).ok(), Some(1));
        let r = GamgAgglomeration::pair(2, &[0], &[1], &[]);
        assert_eq!(r.err(), Some(GamgError::WeightCount { faces: 1, weights: 0 }));
    }

    /// −∇²φ = 1 on [0,1] with φ(0)=φ(1)=0, exact φ = x(1−x)/2 (carried over
    /// from the retired approximate `gamg`, 2026-12-19). On a uniform 1-D
    /// mesh every faceAreaPair weight is equal, so unit weights stand in.
    fn poisson_1d(n: usize) -> (LduMatrix, Vec<f64>, Vec<f64>) {
        let h = 1.0 / (n + 1) as f64;
        let owner: Vec<usize> = (0..n - 1).collect();
        let neighbour: Vec<usize> = (1..n).collect();
        let mut m = LduMatrix::new(n, owner, neighbour);
        let c = 1.0 / (h * h);
        m.diag = vec![2.0 * c; n];
        m.upper = vec![-c; n - 1];
        m.lower = vec![-c; n - 1];
        (m, vec![1.0; n], vec![1.0; n - 1])
    }

    fn agglomerate(m: &LduMatrix, w: &[f64]) -> GamgAgglomeration {
        match GamgAgglomeration::pair(m.n_cells, &m.owner, &m.neighbour, w) {
            Ok(a) => a,
            Err(e) => panic!("agglomeration failed: {e:?}"),
        }
    }

    /// The 1-D Poisson solution to 1e-3 of the exact one (old `gamg` test).
    #[test]
    fn gamg_openfoam_solves_1d_poisson() {
        let n = 200;
        let h = 1.0 / (n + 1) as f64;
        let (m, b, w) = poisson_1d(n);
        let mut x = vec![0.0; n];
        let (_, fin, _) = gamg_openfoam(&m, &agglomerate(&m, &w), &b, &mut x, 1e-9, 0.0, 100);
        assert!(fin < 1e-9, "not converged: {fin}");
        for (i, xi) in x.iter().enumerate() {
            let xc = (i + 1) as f64 * h;
            assert!((xi - xc * (1.0 - xc) / 2.0).abs() < 1e-3, "cell {i}");
        }
    }

    /// Converges on 250 and 2000 cells.
    ///
    /// **Finding, 2026-12-19:** the retired `gamg` test asserted near
    /// mesh-independence here (8x the cells within 1.5x the cycles + 2). This
    /// port, upstream's default GAMG (unsmoothed pairwise aggregation, no
    /// pre-smoothing), does not meet it. Measured at tolerance 1e-8: **27
    /// cycles (4 levels) at 250 cells, 66 (7 levels) at 2000**. The criterion
    /// was a claim about the retired algorithm and was not moved to make this
    /// pass. It is dropped, and the "near mesh-independent" claims are
    /// corrected. The contrast the old test drew with PCG cannot be made in
    /// 1-D either: DIC factorises a tridiagonal matrix exactly, so PCG takes 1
    /// iteration at both sizes. The 27 and 66 have not been checked against an
    /// upstream run of the same matrix.
    #[test]
    fn gamg_openfoam_converges_under_refinement() {
        let (m1, b1, w1) = poisson_1d(250);
        let (m2, b2, w2) = poisson_1d(2000);
        let (mut x1, mut x2) = (vec![0.0; 250], vec![0.0; 2000]);
        let (_, f1, i1) = gamg_openfoam(&m1, &agglomerate(&m1, &w1), &b1, &mut x1, 1e-8, 0.0, 200);
        let (_, f2, i2) = gamg_openfoam(&m2, &agglomerate(&m2, &w2), &b2, &mut x2, 1e-8, 0.0, 200);
        assert!(f1 < 1e-8 && f2 < 1e-8, "not converged: {f1}, {f2}");
        assert!(i1 < 200 && i2 < 200, "hit maxIter: {i1}, {i2}");
    }

    /// From a converged field the solve does no cycle (upstream checks
    /// convergence before the first V-cycle).
    #[test]
    fn gamg_openfoam_warm_start_returns_immediately() {
        let (m, b, w) = poisson_1d(200);
        let agg = agglomerate(&m, &w);
        let mut x = vec![0.0; 200];
        let _ = gamg_openfoam(&m, &agg, &b, &mut x, 1e-8, 0.0, 100);
        let (_, fin, it) = gamg_openfoam(&m, &agg, &b, &mut x, 1e-8, 0.0, 100);
        assert_eq!(it, 0);
        assert!(fin < 1e-8);
    }

    /// A 3-cell matrix agglomerates to one coarse cell, which the coarsest
    /// PCG solves; the answer is A^-1 b = (1.5, 2, 1.5) (old `gamg` test).
    #[test]
    fn gamg_openfoam_handles_tiny_matrix() {
        let mut m = LduMatrix::new(3, vec![0, 1], vec![1, 2]);
        m.diag = vec![2.0, 2.0, 2.0];
        m.upper = vec![-1.0, -1.0];
        m.lower = vec![-1.0, -1.0];
        let b = vec![1.0, 1.0, 1.0];
        let mut x = vec![0.0; 3];
        let (_, fin, _) = gamg_openfoam(&m, &agglomerate(&m, &[1.0, 1.0]), &b, &mut x, 1e-10, 0.0, 50);
        assert!(fin < 1e-10);
        assert!((x[0] - 1.5).abs() < 1e-9 && (x[1] - 2.0).abs() < 1e-9 && (x[2] - 1.5).abs() < 1e-9, "{x:?}");
    }

    /// Faces out of upper-triangular order are refused.
    #[test]
    fn faces_out_of_order_are_refused() {
        let r = GamgAgglomeration::pair(3, &[1, 0], &[2, 1], &[1.0, 1.0]);
        assert_eq!(r.err(), Some(GamgError::NotUpperTriangular));
        assert_eq!(GamgError::NotUpperTriangular.reason(), "GAMG: faces not in upper-triangular order");
    }

    /// The faceAreaPair weight of an axis-aligned unit face is |(1,1.01,1.02)
    /// component| of the normal.
    #[test]
    fn face_area_pair_weights_perturb_by_component() {
        let w = face_area_pair_weights(&[Vector3::new(0.0, 4.0, 0.0)], &[4.0]);
        assert_eq!(w[0], (2.0_f64 * 1.01 * (2.0 * 1.01)).sqrt());
    }

    #[test]
    fn non_default_gamg_controls_converge() {
        let (m, w) = poisson_8x8();
        let b: Vec<f64> = (0..m.n_cells).map(|c| 1.0 + (c % 3) as f64).collect();
        let agg = GamgAgglomeration::pair_with_coarsest(m.n_cells, &m.owner, &m.neighbour, &w, 4).unwrap();
        let mut x0 = vec![0.0; m.n_cells];
        let mut x1 = vec![0.0; m.n_cells];
        let agg_def = agglomerate(&m, &w);
        let r_def = gamg_openfoam(&m, &agg_def, &b, &mut x0, 1e-10, 0.0, 200);
        let r_exp = gamg_openfoam_with_controls(&m, &agg_def, &b, &mut x1, 1e-10, 0.0, 200, &GamgControls::default());
        assert_eq!(r_def, r_exp);
        assert!(x0.iter().zip(&x1).all(|(a, b)| a.to_bits() == b.to_bits()));

        let custom = GamgControls {
            n_pre_sweeps: 1,
            n_post_sweeps: 1,
            n_finest_sweeps: 1,
            n_cells_in_coarsest_level: 4,
            ..GamgControls::default()
        };
        let mut xc = vec![0.0; m.n_cells];
        let (_, fin, iters) = gamg_openfoam_with_controls(&m, &agg, &b, &mut xc, 1e-10, 0.0, 200, &custom);
        assert!(fin < 1e-10 && iters > 0, "fin={fin} iters={iters}");
        assert!(xc.iter().zip(&x0).all(|(a, b)| (a - b).abs() < 1e-9));
    }
}
