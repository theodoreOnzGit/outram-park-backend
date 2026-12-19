// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
// Derived from OpenFOAM (www.openfoam.com) v2506
//   applications/solvers/incompressible/pimpleFoam/{pimpleFoam.C,UEqn.H,pEqn.H}
//   src/finiteVolume/fvMatrices/fvMatrix/{fvMatrix.C,fvMatrixSolve.C}
//   src/finiteVolume/finiteVolume/ddtSchemes/EulerDdtScheme/EulerDdtScheme.C
//   src/finiteVolume/finiteVolume/ddtSchemes/ddtScheme/ddtScheme.C
//   src/finiteVolume/finiteVolume/convectionSchemes/gaussConvectionScheme/gaussConvectionScheme.C
//   src/finiteVolume/finiteVolume/laplacianSchemes/gaussLaplacianScheme/gaussLaplacianScheme{,s}.C
//   src/finiteVolume/finiteVolume/gradSchemes/gaussGrad/gaussGrad.C
//   src/OpenFOAM/matrices/lduMatrix/lduMatrix/{lduMatrixOperations.C,lduMatrixTemplates.C}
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

//! An ESI v2506 `pimpleFoam` time step in upstream's operation order
//! ([`PimpleFoam::step_esi`], gh:#1363).
//!
//! [`PimpleFoam::step_flow`] solves the same equations, but assembles its
//! matrices with the boundary terms folded into the diagonal and source,
//! solves all three velocity components with forward Gauss-Seidel and stops
//! PCG on an L2 test. Each of those is a rounding difference (worst 2e-13 of
//! the field maximum on the cavity), so it cannot be bit-identical to
//! upstream. This step keeps upstream's `fvMatrix` structure (`diag`,
//! `upper`, `lower`, `source`, and per patch `internalCoeffs` and
//! `boundaryCoeffs`) and follows each operation in order:
//!
//! 1. `UEqn = fvm::ddt(U) + fvm::div(phi, U) + turbulence->divDevReff(U)`,
//!    the laminar stress being `- fvc::div(nu*dev2(T(grad(U)))) -
//!    fvm::laplacian(nu, U)`;
//! 2. `solve(UEqn == -fvc::grad(p))`: per valid component (not the `empty`
//!    direction), `addBoundaryDiag`, `addBoundarySource`, then
//!    `smoothSolver`/`symGaussSeidel` ([`sym_gauss_seidel`]);
//! 3. per PISO corrector: `rAU = 1/A()`, `HbyA = rAU*H()`, `phiHbyA =
//!    fvc::flux(HbyA) + interpolate(rAU)*ddtCorr(U, phi)`, `pEqn =
//!    fvm::laplacian(rAU, p) == fvc::div(phiHbyA)`, `setReference`, PCG/DIC
//!    ([`pcg_openfoam`]), `phi = phiHbyA - pEqn.flux()`, `U = HbyA -
//!    rAU*fvc::grad(p)`.
//!
//! # Scope (an unsupported case is an error, never a silent fallback)
//!
//! ~~`Euler` ddt, `Gauss linear` convection, `Gauss linear orthogonal`
//! Laplacian, laminar closure (with the explicit stress term), one outer
//! corrector with the momentum predictor, no non-orthogonal correctors,
//! velocity patches that fix the value (`fixedValue`, `noSlip`) or are
//! `empty`, pressure patches `zeroGradient` or `empty` (so `p` needs a
//! reference, set in cell 0 to 0, and `adjustPhi` changes nothing on a
//! closed domain). No cyclic, AMI or processor patches.~~
//! **CHANGED 2026-12-19** (gh:#2148 step A): `Euler` ddt; `Gauss linear` or
//! `Gauss upwind` convection (step B adds `Gauss linearUpwind grad(U)`, its
//! explicit correction in the source; every gradient scheme `Gauss linear`); ~~`Gauss linear orthogonal` Laplacian~~
//! (**CHANGED 2026-12-19**, step B: `Gauss linear orthogonal`, `uncorrected`
//! or `corrected` Laplacian, the last with upstream's explicit correction:
//! `nonOrthCorrectionVectors & linear(grad)` times `gammaMagSf`, in the
//! source for U and as `faceFluxCorrection` for p, which `flux()` adds);
//! laminar closure (with the explicit stress term); one outer corrector with
//! the momentum predictor; ~~no non-orthogonal correctors~~ any number of
//! non-orthogonal correctors (step B). Velocity patches
//! `fixedValue`, `noSlip`, `zeroGradient` or `empty`; pressure patches
//! `zeroGradient`, `fixedValue` or `empty`. With no fixed-value `p` patch,
//! `p` needs a reference (set in cell 0 to 0), and then every velocity patch
//! must fix the value (`adjustPhi` is not ported, and changes nothing on a
//! closed domain). On a `zeroGradient` U patch the `ddtCorr` coupling
//! coefficient is upstream's standard one (zero only where U fixes the
//! value), `HbyA_b = rAU_P*H_P` and the boundary value is the owner value.
//! No cyclic, AMI or processor patches. Bit-identical to v2506 on the
//! lid-driven cavity (`tests/upstream_cavity_esi_pimple.rs`), on an open
//! channel with upwind convection (`tests/upstream_channel_esi_pimple.rs`)
//! and on the non-orthogonal pipe O-grid with the corrected Laplacian and 0
//! or 1 non-orthogonal correctors (`tests/upstream_pipe_esi_pimple.rs`).
//! **CHANGED 2026-12-19** (gh:#2148 step C): also `Gauss linear limited c`
//! for c in [0, 1] (upstream's `limitedSnGrad` on both corrections), and the
//! `relTol`, `UFinal` and `pFinal` controls ([`PimpleFoam::step_esi`]); on
//! the pipe, `limited 0.333`, `limited 1` and p relTol 0.05 / pFinal 0 are
//! bit-identical to v2506 (same test file).
//! **CHANGED 2026-12-19** (gh:#2148 step C2): also `backward` ddt
//! (`backwardDdtScheme.C`: `fvmDdt`, and `fvcDdtPhiCorr` with the coupling
//! coefficient from the Euler-form `phiCorr`; `deltaT0 = GREAT = 1e15` on the
//! first step, U00 and phi00 copies of the old level there). The step keeps
//! `u_old_old`/`phi_old_old` rolled. Bit-identical to v2506 on the channel
//! (dt 0.002) and on the pipe (one non-orthogonal corrector). The
//! Euler-only `ddtCorr` ablation is refused with backward. Missing
//! `UFinal`/`pFinal`/required `p` entries, or a `p`/`pFinal` entry naming a
//! solver other than `PCG` ~~(e.g. `GAMG`)~~ or `GAMG`, are refused with
//! [`AppBuilderError::UnsupportedScheme`], matching upstream.
//! **CHANGED 2026-12-19** (gh:#2148): also p on `GAMG` with `smoother
//! GaussSeidel` and the other controls at their defaults, through the
//! v2506 port `outram_foam_basic_lib::ldu_matrix::solvers::gamg_openfoam`
//! ([`PimpleFoam::p_solver`]). Bit-identical to v2506 on the pipe at
//! tolerance 1e-10, relTol 0.01 / pFinal 0. GAMG with another smoother, or
//! with none (upstream requires one), is refused.
//! **CHANGED 2026-12-19** (gh:#2148): also `nOuterCorrectors >= 1` (requiring
//! `solvers["U"]` when `> 1`, keeping old-time `ddt`/`ddtCorr` levels fixed
//! across outer iterations) and `cellLimited Gauss linear k` (`k` in `[0, 1]`)
//! for `grad(U)` in `linearUpwind` (via `schemes::cell_limited_grad_vec`).
//! Not yet compared against a live v2506 run (v2506 is not installed on the
//! host that added them).
//!
//! `phi` is taken as given at the start of the first step: upstream starts
//! from `fvc::flux(U)` ([`esi_flux_of`] computes it); the cavity starts from
//! `U = 0` inside, so both are zero.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use super::{PimpleFoam, PressureSolver, SolveRecord};
use crate::error::AppBuilderError;
use crate::io::fv_schemes::{DdtScheme, DivScheme, GradScheme, LaplacianScheme};
use crate::io::fv_solution::LinearSolverType;
use crate::turbulence::TurbulenceClosure;
use crate::solvers::schemes::DdtCorrForm;
use outram_foam_basic_lib::fv_operators::fvm::DeltaCoeff;
use outram_foam_basic_lib::prelude::*;

/// upstream `SMALL` (double precision), the `ddtCouplingCoeff` guard.
const SMALL: f64 = 1.0e-15;

/// What a velocity patch is to the ESI step.
#[derive(Clone, Copy, PartialEq)]
enum UPatch {
    /// Fixes the value (`fixedValue`, `noSlip`): coefficient form of
    /// `fixedValueFvPatchField` (`valueInternalCoeffs = 0`,
    /// `gradientInternalCoeffs = -deltaCoeffs`).
    Fixed,
    /// `zeroGradient`: `valueInternalCoeffs = 1`, every other coefficient 0;
    /// the boundary value is the owner value.
    ZeroGradient,
    /// `empty`: a zero-sized field upstream.
    Empty,
}

/// What a pressure patch is to the ESI step.
#[derive(Clone, Copy, PartialEq)]
enum PPatch {
    /// `fixedValue`: the Laplacian's `gradientInternalCoeffs = -deltaCoeffs`,
    /// `gradientBoundaryCoeffs = deltaCoeffs*p_b`.
    Fixed,
    /// `zeroGradient`: no coefficients; the boundary value is the owner value.
    ZeroGradient,
    /// `empty`.
    Empty,
}

/// Upstream's `fvMatrix<vector>` for one mesh: LDU coefficients, source and
/// the per-patch boundary coefficients kept apart.
struct EsiVectorMatrix {
    diag: Vec<f64>,
    upper: Vec<f64>,
    lower: Vec<f64>,
    source: Vec<Vector3>,
    int_coeffs: Vec<Vec<Vector3>>,
    bou_coeffs: Vec<Vec<Vector3>>,
}

/// The velocity and pressure patch kinds, or the reason the ESI step cannot
/// run.
fn patch_kinds(s: &PimpleFoam) -> Result<(Vec<UPatch>, Vec<PPatch>), AppBuilderError> {
    let mut uk = Vec::with_capacity(s.mesh.patches.len());
    let mut pk = Vec::with_capacity(s.mesh.patches.len());
    for (pi, patch) in s.mesh.patches.iter().enumerate() {
        let u = match (&patch.kind, &s.u.boundary[pi].bc) {
            (PatchKind::Empty, _) | (_, BoundaryCondition::Empty) => UPatch::Empty,
            (PatchKind::Cyclic, _) | (PatchKind::CyclicAmi, _) => {
                return Err(unsupported("cyclic or AMI patch"));
            }
            (_, BoundaryCondition::FixedValue(_))
            | (_, BoundaryCondition::FixedField(_))
            | (_, BoundaryCondition::NoSlip) => UPatch::Fixed,
            (_, BoundaryCondition::ZeroGradient) => UPatch::ZeroGradient,
            _ => return Err(unsupported("a U patch other than fixedValue, noSlip, zeroGradient or empty")),
        };
        let p = match (u, &s.p.boundary[pi].bc) {
            (UPatch::Empty, _) | (_, BoundaryCondition::Empty) => PPatch::Empty,
            (_, BoundaryCondition::ZeroGradient) => PPatch::ZeroGradient,
            (_, BoundaryCondition::FixedValue(_)) | (_, BoundaryCondition::FixedField(_)) => PPatch::Fixed,
            _ => return Err(unsupported("a p patch other than zeroGradient, fixedValue or empty")),
        };
        uk.push(u);
        pk.push(p);
    }
    // `p.needReference()` with a patch whose U is not fixed: upstream
    // `adjustPhi` would rescale its flux (not ported).
    let needs_ref = !pk.iter().any(|k| *k == PPatch::Fixed);
    if needs_ref && uk.iter().any(|k| *k == UPatch::ZeroGradient) {
        return Err(unsupported("p needs a reference and a U patch is zeroGradient (adjustPhi)"));
    }
    Ok((uk, pk))
}

/// The old-old time level and the `backwardDdtScheme` coefficients of one
/// step (gh:#2148 step C2).
struct BackwardLevels {
    /// `1 + deltaT/(deltaT + deltaT0)`.
    coefft: f64,
    /// `deltaT*deltaT/(deltaT0*(deltaT + deltaT0))`.
    coefft00: f64,
    /// `coefft + coefft00`.
    coefft0: f64,
    /// U00 per cell.
    u00: Vec<Vector3>,
    /// phi00 per internal face.
    phi00: Vec<f64>,
    /// phi00 per boundary face, by patch.
    phi00_b: Vec<Vec<f64>>,
}

/// OpenFOAM's `GREAT` for double precision (`doubleScalar.H`: 1e15, not
/// `VGREAT` = 1e300): `backwardDdtScheme::deltaT0_(vf)` on the first step.
const GREAT: f64 = 1.0e15;

impl PimpleFoam {
    /// The old-old level and coefficients `backwardDdtScheme` uses.
    ///
    /// `deltaT0` is `GREAT` while no step has completed (`u_old_old` is
    /// `None`; upstream: `timeIndex < 2`), so the first step is Euler to a
    /// few ulp but not exactly; afterwards it is `control.delta_t` (the ESI
    /// step keeps a fixed time step). Before the first step, U00 and phi00
    /// are the old level itself, as `oldTime().oldTime()` copies it.
    fn backward_levels(&self, u_old: &[Vector3], phi_old: &[f64], phi_old_b: &[Vec<f64>]) -> BackwardLevels {
        let delta_t = self.control.delta_t;
        let (delta_t0, u00, phi00, phi00_b) = match (&self.u_old_old, &self.phi_old_old) {
            (Some(u), Some(phi)) => (
                delta_t,
                u.internal.iter().copied().collect(),
                phi.internal.iter().copied().collect(),
                phi.boundary.iter().map(|b| b.values.iter().copied().collect()).collect(),
            ),
            _ => (GREAT, u_old.to_vec(), phi_old.to_vec(), phi_old_b.to_vec()),
        };
        let coefft = 1.0 + delta_t / (delta_t + delta_t0);
        let coefft00 = delta_t * delta_t / (delta_t0 * (delta_t + delta_t0));
        let coefft0 = coefft + coefft00;
        BackwardLevels { coefft, coefft00, coefft0, u00, phi00, phi00_b }
    }

    /// (tolerance, relTol, maxIter) of a non-final p solve: `solvers["p"]`
    /// when it names `PCG`, as upstream's `p.select(false)` reads it
    /// (gh:#2148 step C, bit-identical on the pipe at relTol 0.05:
    /// `tests/upstream_pipe_esi_pimple.rs`).
    ///
    /// The step itself chooses the solver with [`Self::p_solver`], which
    /// also runs GAMG (**CHANGED 2026-12-19**, gh:#2148).
    ///
    /// # Errors
    /// [`AppBuilderError::UnsupportedScheme`] when `solvers["p"]` is missing
    /// or names a solver other than `PCG` (~~e.g. `GAMG`, not ported yet~~
    /// GAMG included: these are PCG controls).
    pub fn p_non_final_controls(&self) -> Result<(f64, f64, usize), AppBuilderError> {
        match self.solution.solvers.get("p") {
            Some(cfg) if cfg.solver == LinearSolverType::Pcg => Ok((cfg.tolerance, cfg.rel_tol, cfg.max_iter)),
            Some(_) => Err(unsupported("p solver other than PCG")),
            None => Err(unsupported("missing p entry in fvSolution.solvers")),
        }
    }

    /// The linear solver and its (tolerance, relTol, maxIter) for a p solve:
    /// `solvers["pFinal"]` when `is_final` (the last PISO corrector's last
    /// non-orthogonal iteration), `solvers["p"]` otherwise, as upstream's
    /// `p.select(finalInnerIter)` reads them (gh:#2148, the GAMG port).
    ///
    /// `PCG` runs PCG/DIC. `GAMG` with `smoother GaussSeidel` runs
    /// [`gamg_openfoam`](outram_foam_basic_lib::ldu_matrix::solvers::gamg_openfoam()),
    /// every other GAMG control at its default.
    ///
    /// # Errors
    /// [`AppBuilderError::UnsupportedScheme`] for a missing entry, `GAMG`
    /// with a smoother other than `GaussSeidel` or with none (upstream
    /// requires `smoother`; `FvSolution::default()` writes none), or any
    /// other solver.
    pub fn p_solver(&self, is_final: bool) -> Result<PSolver, AppBuilderError> {
        let entry = match is_final {
            true => self.solution.solvers.get("pFinal"),
            false => self.solution.solvers.get("p"),
        };
        match entry {
            None => match is_final {
                true => Err(unsupported("missing pFinal entry in fvSolution.solvers")),
                false => Err(unsupported("missing p entry in fvSolution.solvers")),
            },
            Some(cfg) => match (&cfg.solver, cfg.smoother.as_deref()) {
                (LinearSolverType::Pcg, _) => {
                    Ok(PSolver::Pcg { tolerance: cfg.tolerance, rel_tol: cfg.rel_tol, max_iter: cfg.max_iter })
                }
                (LinearSolverType::Gamg, Some("GaussSeidel")) => {
                    Ok(PSolver::Gamg { tolerance: cfg.tolerance, rel_tol: cfg.rel_tol, max_iter: cfg.max_iter })
                }
                (LinearSolverType::Gamg, _) => {
                    Err(unsupported("GAMG without smoother GaussSeidel (the only smoother ported)"))
                }
                _ => Err(unsupported("p solver other than PCG or GAMG")),
            },
        }
    }

    /// Populate `solution.solvers` entries `UFinal` (`smoothSolver`/
    /// `symGaussSeidel`), `p` (`PCG`/`DIC`), and `pFinal` (`PCG`/`DIC`) with
    /// `relTol 0` from `self.u_linear_solver` and `self.p_linear_solver`
    /// (gh:#2148).
    ///
    /// Call explicitly after constructing from `FvSolution::default()` (which
    /// names `GAMG` for `p` and omits `UFinal`/`pFinal`).
    pub fn apply_esi_pcg_solvers(&mut self) {
        use crate::io::fv_solution::LinearSolverConfig;
        let u_cfg = LinearSolverConfig {
            solver: LinearSolverType::SmoothSolver,
            preconditioner: None,
            tolerance: self.u_linear_solver.tolerance,
            rel_tol: 0.0,
            max_iter: self.u_linear_solver.max_iter,
            smoother: Some(String::from("symGaussSeidel")),
            n_sweep: 1,
        };
        self.solution.solvers.insert(String::from("U"), u_cfg.clone());
        self.solution.solvers.insert(String::from("UFinal"), u_cfg);
        let p_cfg = LinearSolverConfig {
            solver: LinearSolverType::Pcg,
            preconditioner: Some(String::from("DIC")),
            tolerance: self.p_linear_solver.tolerance,
            rel_tol: 0.0,
            max_iter: self.p_linear_solver.max_iter,
            smoother: None,
            n_sweep: 1,
        };
        self.solution.solvers.insert(String::from("p"), p_cfg.clone());
        self.solution.solvers.insert(String::from("pFinal"), p_cfg);
    }

    /// Builder form of [`Self::apply_esi_pcg_solvers`].
    pub fn with_esi_pcg_solvers(mut self) -> Self {
        self.apply_esi_pcg_solvers();
        self
    }
}

/// The linear solver of one p solve, chosen by [`PimpleFoam::p_solver`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PSolver {
    /// v2506 `PCG` with `DIC`.
    Pcg {
        /// `tolerance`.
        tolerance: f64,
        /// `relTol`.
        rel_tol: f64,
        /// `maxIter`.
        max_iter: usize,
    },
    /// v2506 `GAMG`, `faceAreaPair` agglomeration, `GaussSeidel` smoother,
    /// every other control at its default.
    Gamg {
        /// `tolerance`.
        tolerance: f64,
        /// `relTol`.
        rel_tol: f64,
        /// `maxIter`.
        max_iter: usize,
    },
}

fn unsupported(reason: &'static str) -> AppBuilderError {
    AppBuilderError::UnsupportedScheme { family: "PimpleFoam::step_esi", scheme: String::from("case"), reason }
}

/// The fixed boundary value of `U` on face `fi` of patch `pi`.
fn u_fixed(s: &PimpleFoam, pi: usize, fi: usize) -> Vector3 {
    match s.u.boundary[pi].bc {
        BoundaryCondition::NoSlip => Vector3::ZERO,
        _ => s.u.boundary[pi].values[fi],
    }
}

/// The boundary value of `U` on face `fi` of patch `pi` as upstream holds it
/// after `correctBoundaryConditions`: the fixed value, or the owner value of
/// `u` on a `zeroGradient` patch.
fn u_boundary(s: &PimpleFoam, kinds: &[UPatch], u: &[Vector3], pi: usize, fi: usize) -> Vector3 {
    match kinds[pi] {
        UPatch::ZeroGradient => u[s.mesh.owner[s.mesh.patches[pi].start + fi]],
        _ => u_fixed(s, pi, fi),
    }
}

/// The fixed boundary value of `p` on face `fi` of patch `pi`.
fn p_fixed(s: &PimpleFoam, pi: usize, fi: usize) -> f64 {
    s.p.boundary[pi].values[fi]
}

/// Boundary `deltaCoeffs`: `1/|n*(n & (Cf - C_P))|`, `n = Sf/|Sf|`
/// (`fvPatch::delta`, `basicFvGeometryScheme::makeDeltaCoeffs`).
fn boundary_delta_coeff(mesh: &FvMesh, gf: usize) -> f64 {
    let sf = mesh.face_area_vectors[gf];
    let n = sf / sf.mag();
    let d = n * n.dot(mesh.face_centres[gf] - mesh.cell_centres[mesh.owner[gf]]);
    1.0 / d.mag()
}

/// `fvc::flux(U)` with fixed-value boundaries: `Sf & (w*(U_P - U_N) + U_N)`
/// inside, `Sf & U_b` on every other patch (`U_b` the owner value on a
/// `zeroGradient` patch), nothing on `empty`. The flux
/// upstream's `createPhi.H` starts from.
pub fn esi_flux_of(s: &PimpleFoam) -> Result<SurfaceScalarField, AppBuilderError> {
    let kinds = match patch_kinds(s) {
        Ok((k, _)) => k,
        Err(e) => return Err(e),
    };
    let mesh = &s.mesh;
    let u_int: Vec<Vector3> = s.u.internal.iter().copied().collect();
    let mut phi = SurfaceScalarField::zeros("phi", mesh.clone());
    for f in 0..mesh.n_internal_faces {
        let w = fvc::linear_weight(mesh, f);
        let (o, n) = (mesh.owner[f], mesh.neighbour[f]);
        phi.internal[f] = mesh.face_area_vectors[f].dot((s.u.internal[o] - s.u.internal[n]) * w + s.u.internal[n]);
    }
    for (pi, patch) in mesh.patches.iter().enumerate() {
        if kinds[pi] != UPatch::Empty {
            for fi in 0..patch.size {
                let ub = u_boundary(s, &kinds, &u_int, pi, fi);
                phi.boundary[pi].values[fi] = mesh.face_area_vectors[patch.start + fi].dot(ub);
            }
        }
    }
    Ok(phi)
}

/// `fvc::grad(p)`, `Gauss linear` (`gaussGrad::gradf`): the face value is
/// the linear interpolate inside, the fixed value on a `fixedValue` patch and
/// the owner value on a `zeroGradient` one.
fn grad_p(s: &PimpleFoam, pk: &[PPatch], p: &[f64]) -> Vec<Vector3> {
    let mesh = &s.mesh;
    let mut g = vec![Vector3::ZERO; mesh.n_cells];
    for f in 0..mesh.n_internal_faces {
        let w = fvc::linear_weight(mesh, f);
        let (o, n) = (mesh.owner[f], mesh.neighbour[f]);
        let pf = w * (p[o] - p[n]) + p[n];
        let c = mesh.face_area_vectors[f] * pf;
        g[o] += c;
        g[n] -= c;
    }
    for (pi, patch) in mesh.patches.iter().enumerate() {
        if pk[pi] == PPatch::Empty {
            continue;
        }
        for fi in 0..patch.size {
            let gf = patch.start + fi;
            let c = mesh.owner[gf];
            let pb = match pk[pi] {
                PPatch::Fixed => p_fixed(s, pi, fi),
                _ => p[c],
            };
            g[c] += mesh.face_area_vectors[gf] * pb;
        }
    }
    (0..mesh.n_cells).map(|c| g[c] / mesh.cell_volumes[c]).collect()
}

/// `cmptAv` of a vector: `(x + y + z)/3`.
fn cmpt_av(v: Vector3) -> f64 {
    (v.x + v.y + v.z) / 3.0
}

fn cmpt(v: Vector3, k: usize) -> f64 {
    match k {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

fn set_cmpt(v: &mut Vector3, k: usize, x: f64) {
    match k {
        0 => v.x = x,
        1 => v.y = x,
        _ => v.z = x,
    }
}

/// The solved velocity components: upstream `validComponents` drops the
/// direction normal to the `empty` patches of a 2-D mesh.
fn valid_components(mesh: &FvMesh) -> [bool; 3] {
    let mut valid = [true; 3];
    for patch in mesh.patches.iter() {
        if patch.kind != PatchKind::Empty || patch.size == 0 {
            continue;
        }
        let sf = mesh.face_area_vectors[patch.start];
        let a = [sf.x.abs(), sf.y.abs(), sf.z.abs()];
        let k = if a[0] >= a[1] && a[0] >= a[2] { 0 } else if a[1] >= a[2] { 1 } else { 2 };
        valid[k] = false;
    }
    valid
}

impl PimpleFoam {
    /// One ESI v2506 `pimpleFoam` time step, in upstream's operation order
    /// (module documentation: [`crate::solvers::pimple_foam::esi`]).
    ///
    /// Uses this solver's fields, `nu`, `control.delta_t`,
    /// `solution.pimple.n_correctors` and the two linear-solver settings
    /// (tolerance, `max_iter`; `relTol 0`). The `U` solver is
    /// `smoothSolver`/`symGaussSeidel`, the `p` solver `PCG`/`DIC` (or `GAMG`,
    /// see below).
    ///
    /// **CHANGED 2026-12-19** (gh:#2148 step C, `44db9777e` and after): the
    /// solver controls follow upstream's selection from `solution.solvers`.
    /// Every U solve reads `UFinal` (the one outer iteration is the final
    /// one). The p solve on the last PISO corrector's last non-orthogonal
    /// iteration reads `pFinal`; every other p solve reads `p`
    /// ([`Self::p_non_final_controls`]). A missing `UFinal`, `pFinal`, or
    /// required `p` entry, or a `p`/`pFinal` entry naming a solver other than
    /// `PCG` ~~(e.g. `GAMG`, not ported yet)~~ or `GAMG`, returns
    /// [`AppBuilderError::UnsupportedScheme`], matching upstream's refusal.
    /// **CHANGED 2026-12-19** (gh:#2148): a `GAMG` entry with `smoother
    /// GaussSeidel` runs the v2506 GAMG port ([`Self::p_solver`]).
    ///
    /// # Errors
    /// [`AppBuilderError::UnsupportedScheme`] for a case outside the scope
    /// listed in the module documentation.
    pub fn step_esi(&mut self) -> Result<(), AppBuilderError> {
        // Euler, or backward (gh:#2148 step C2, `backwardDdtScheme.C`)
        let backward = match self.schemes.ddt {
            DdtScheme::Euler => false,
            DdtScheme::Backward => true,
            _ => return Err(unsupported("ddt other than Euler or backward")),
        };
        // the Euler-only ddtCorr is an explicit ablation the legacy step
        // carries (gh:#1067); with Euler ddt it is the same term, with
        // backward the ESI step would otherwise ignore it silently
        if backward && self.ddt_corr_form == DdtCorrForm::EulerOnly {
            return Err(unsupported("the Euler-only ddtCorr ablation with backward ddt (legacy step only)"));
        }
        // (upwind weights, linearUpwind explicit correction)
        let (upwind, linear_upwind) = match &self.schemes.default_div {
            DivScheme::GaussLinear => (false, false),
            DivScheme::GaussUpwind => (true, false),
            DivScheme::GaussLinearUpwind(_) => (true, true),
            _ => return Err(unsupported("div(phi,U) other than Gauss linear, upwind or linearUpwind")),
        };
        if !matches!(self.schemes.default_grad, GradScheme::GaussLinear)
            && !matches!(self.schemes.default_grad, GradScheme::CellLimitedGaussLinear(k) if (0.0..=1.0).contains(&k))
        {
            return Err(unsupported("a gradient scheme other than Gauss linear or cellLimited Gauss linear (k in [0, 1])"));
        }
        let grad_u_limit = match self.schemes.grad_u_scheme() {
            GradScheme::GaussLinear => None,
            GradScheme::CellLimitedGaussLinear(k) if (0.0..=1.0).contains(k) => Some(*k),
            GradScheme::CellLimitedGaussLinear(_) => {
                return Err(unsupported("a cellLimited Gauss linear coefficient outside [0, 1]"));
            }
            _ => return Err(unsupported("a grad(U) scheme other than Gauss linear or cellLimited Gauss linear")),
        };
        // (non-orthogonal deltaCoeffs, explicit correction, limitedSnGrad psi)
        let (non_orth_delta, corrected, limit_psi) = match self.schemes.default_laplacian {
            LaplacianScheme::GaussLinearOrthogonal => (false, false, None),
            LaplacianScheme::GaussLinearUncorrected => (true, false, None),
            LaplacianScheme::GaussLinearCorrected => (true, true, None),
            // ~~`c <= 0` as uncorrected and `c >= 1` as corrected~~ CHANGED
            // 2026-12-19 (gh:#2148 step C): `limitedSnGrad` is `corrected()`
            // for every coefficient and always applies
            // `min(c*|snGrad|/((1 - c)*|corr| + SMALL), 1)`, which at c = 1
            // is below 1 where `|snGrad| < SMALL` (measured: the pipe at
            // `limited 1` was not bit-identical as plain corrected). Outside
            // [0, 1] upstream stops with a FatalIOError.
            LaplacianScheme::GaussLinearLimited(c) if (0.0..=1.0).contains(&c) => (true, true, Some(c)),
            LaplacianScheme::GaussLinearLimited(_) => {
                return Err(unsupported("a limited Laplacian coefficient outside [0, 1]"));
            }
        };
        if !matches!(self.turbulence, TurbulenceClosure::Laminar) || !self.explicit_laminar_stress {
            return Err(unsupported("a closure other than laminar Stokes"));
        }
        let n_outer = self.solution.pimple.n_outer_correctors;
        if n_outer == 0 {
            return Err(unsupported("nOuterCorrectors must be >= 1"));
        }
        // `consistent` (SIMPLEC, `rAtU`) and `frozenFlow` change the step
        // and are not ported here: refuse rather than ignore them
        if self.solution.pimple.consistent || self.solution.pimple.frozen_flow {
            return Err(unsupported("PIMPLE consistent or frozenFlow"));
        }
        // Solver entries required by upstream (`U.select(final)`,
        // `U.select(false)` when nOuterCorrectors > 1, `p.select(final)`,
        // and `p.select(false)` when any non-final p solve runs).
        let (u_final_tol, u_final_rel, u_final_max) = match self.solution.solvers.get("UFinal") {
            Some(cfg) => (cfg.tolerance, cfg.rel_tol, cfg.max_iter),
            None => return Err(unsupported("missing UFinal entry in fvSolution.solvers")),
        };
        let u_non_final = if n_outer > 1 {
            match self.solution.solvers.get("U") {
                Some(cfg) => Some((cfg.tolerance, cfg.rel_tol, cfg.max_iter)),
                None => return Err(unsupported("missing U entry in fvSolution.solvers (required when nOuterCorrectors > 1)")),
            }
        } else {
            None
        };
        // `pressure_solver` is the legacy step's switch; this step reads the
        // fvSolution entries, so a GAMG request there would be ignored
        if self.pressure_solver == PressureSolver::Gamg {
            return Err(unsupported("pressure_solver Gamg: the ESI step reads solvers p/pFinal, name GAMG there"));
        }
        let p_final_solver = match self.p_solver(true) {
            Ok(ps) => ps,
            Err(e) => return Err(e),
        };
        let p_non_final = if n_outer > 1 || self.solution.pimple.n_correctors > 1 || self.solution.pimple.n_non_orthogonal_correctors > 0 {
            Some(match self.p_solver(false) {
                Ok(ps) => ps,
                Err(e) => return Err(e),
            })
        } else {
            None
        };
        let (kinds, pk) = match patch_kinds(self) {
            Ok(k) => k,
            Err(e) => return Err(e),
        };
        let needs_ref = !pk.iter().any(|k| *k == PPatch::Fixed);
        let mesh = self.mesh.clone();
        let n = mesh.n_cells;
        let nf = mesh.n_internal_faces;
        let vol = &mesh.cell_volumes;
        let r_dt = 1.0 / self.control.delta_t;
        let w: Vec<f64> = (0..nf).map(|f| fvc::linear_weight(&mesh, f)).collect();
        let mag_sf: Vec<f64> = (0..nf).map(|f| mesh.face_area_vectors[f].mag()).collect();
        let mut gamg_agg: Option<GamgAgglomeration> = None;
        // the snGrad scheme's deltaCoeffs: `deltaCoeffs` (1/|d|) for
        // orthogonal, `nonOrthDeltaCoeffs` for corrected and uncorrected
        let dc: Vec<f64> = match non_orth_delta {
            true => (0..nf).map(|f| DeltaCoeff::NonOrthogonal.interior_delta_coeff(&mesh, f)).collect(),
            false => (0..nf)
                .map(|f| 1.0 / (mesh.cell_centres[mesh.neighbour[f]] - mesh.cell_centres[mesh.owner[f]]).mag())
                .collect(),
        };
        // `nonOrthCorrectionVectors`, internal faces (zero on a non-coupled
        // patch, so the boundary carries no correction)
        let ncv: Vec<Vector3> = match corrected {
            true => fvc::non_orth_correction_vectors(&mesh),
            false => Vec::new(),
        };
        let valid = valid_components(&mesh);
        let u_old: Vec<Vector3> = self.u.internal.iter().copied().collect();
        let phi_old: Vec<f64> = self.phi.internal.iter().copied().collect();
        let phi_old_b: Vec<Vec<f64>> = self.phi.boundary.iter().map(|b| b.values.iter().copied().collect()).collect();
        // the old fields as a whole, rolled into `u_old_old`/`phi_old_old`
        // at the end of the step for the next backward step
        let (u_roll, phi_roll) = (self.u.clone(), self.phi.clone());
        // backward: the old-old level (a copy of the old one before the first
        // step, as `oldTime().oldTime()` creates it) and the coefficients
        let bw = match backward {
            true => Some(self.backward_levels(&u_old, &phi_old, &phi_old_b)),
            false => None,
        };
        let nu = &self.nu;
        // the non-empty patches, which upstream sizes (an `empty` fvPatch has
        // no faces)
        let live: Vec<bool> = kinds.iter().map(|k| *k != UPatch::Empty).collect();

        // ── fvm::ddt(U): Euler `diag = rDeltaT*V`, `source = rDeltaT*U0*V`;
        // backward `diag = (coefft*rDeltaT)*V`,
        // `source = rDeltaT*V*(coefft0*U0 - coefft00*U00)` ─────────────────
        let (ddt_diag, ddt_source): (Vec<f64>, Vec<Vector3>) = match &bw {
            None => ((0..n).map(|c| r_dt * vol[c]).collect(), (0..n).map(|c| (u_old[c] * r_dt) * vol[c]).collect()),
            Some(b) => (
                (0..n).map(|c| (b.coefft * r_dt) * vol[c]).collect(),
                (0..n).map(|c| (u_old[c] * b.coefft0 - b.u00[c] * b.coefft00) * (r_dt * vol[c])).collect(),
            ),
        };
        for outer in 0..n_outer {
            let is_final_outer = outer + 1 == n_outer;
            let (u_tol, u_rel, u_max) = match (is_final_outer, u_non_final) {
                (false, Some(u)) => u,
                _ => (u_final_tol, u_final_rel, u_final_max),
            };
            let u_iter: Vec<Vector3> = if outer == 0 { u_old.clone() } else { self.u.internal.iter().copied().collect() };
            let phi_iter: Vec<f64> = if outer == 0 { phi_old.clone() } else { self.phi.internal.iter().copied().collect() };
            let phi_iter_b: Vec<Vec<f64>> = if outer == 0 {
                phi_old_b.clone()
            } else {
                self.phi.boundary.iter().map(|b| b.values.iter().copied().collect()).collect()
            };
            let mut m = EsiVectorMatrix {
                diag: ddt_diag.clone(),
                upper: vec![0.0; nf],
                lower: vec![0.0; nf],
                source: ddt_source.clone(),
                int_coeffs: mesh.patches.iter().map(|p| vec![Vector3::ZERO; p.size]).collect(),
                bou_coeffs: mesh.patches.iter().map(|p| vec![Vector3::ZERO; p.size]).collect(),
            };

        // ── + fvm::div(phi, U), Gauss linear or Gauss upwind ────────────────
        {
            // upwind::weights() = pos0(phi)
            let cw: Vec<f64> = match upwind {
                true => (0..nf).map(|f| if phi_iter[f] >= 0.0 { 1.0 } else { 0.0 }).collect(),
                false => w.clone(),
            };
            let lower: Vec<f64> = (0..nf).map(|f| -cw[f] * phi_iter[f]).collect();
            let upper: Vec<f64> = (0..nf).map(|f| lower[f] + phi_iter[f]).collect();
            let mut diag = vec![0.0_f64; n];
            for f in 0..nf {
                diag[mesh.owner[f]] -= lower[f];
                diag[mesh.neighbour[f]] -= upper[f];
            }
            for c in 0..n {
                m.diag[c] += diag[c];
            }
            for f in 0..nf {
                m.upper[f] += upper[f];
                m.lower[f] += lower[f];
            }
            // linearUpwind: fvm += fvc::surfaceIntegrate(phi*correction(U)),
            // correction = (Cf - C_upwind) & grad(U)_upwind (zero on a
            // non-coupled patch), i.e. source -= V*(div/V)
            if linear_upwind {
                let g = fvc::grad_vec_corrected(&self.u);
                let g = match grad_u_limit {
                    Some(k) => crate::solvers::schemes::cell_limited_grad_vec(&self.u, g, k),
                    None => g,
                };
                let mut div = vec![Vector3::ZERO; n];
                for f in 0..nf {
                    let c = if phi_iter[f] > 0.0 { mesh.owner[f] } else { mesh.neighbour[f] };
                    let d = mesh.face_centres[f] - mesh.cell_centres[c];
                    let t = g.internal[c];
                    let corr = Vector3::new(
                        d.x * t.xx + d.y * t.yx + d.z * t.zx,
                        d.x * t.xy + d.y * t.yy + d.z * t.zy,
                        d.x * t.xz + d.y * t.yz + d.z * t.zz,
                    );
                    let fl = corr * phi_iter[f];
                    div[mesh.owner[f]] += fl;
                    div[mesh.neighbour[f]] -= fl;
                }
                for (pi, patch) in mesh.patches.iter().enumerate() {
                    if live[pi] {
                        for fi in 0..patch.size {
                            div[mesh.owner[patch.start + fi]] += Vector3::ZERO * phi_iter_b[pi][fi];
                        }
                    }
                }
                for c in 0..n {
                    let conv_source = Vector3::ZERO - (div[c] / vol[c]) * vol[c];
                    m.source[c] = m.source[c] + conv_source;
                }
            }
            for (pi, patch) in mesh.patches.iter().enumerate() {
                for fi in 0..patch.size {
                    let pf = phi_iter_b[pi][fi];
                    match kinds[pi] {
                        // valueInternalCoeffs = 0, valueBoundaryCoeffs = U_b
                        UPatch::Fixed => {
                            m.int_coeffs[pi][fi] += Vector3::ZERO * pf;
                            m.bou_coeffs[pi][fi] += u_fixed(self, pi, fi) * (-pf);
                        }
                        // valueInternalCoeffs = 1, valueBoundaryCoeffs = 0
                        UPatch::ZeroGradient => {
                            m.int_coeffs[pi][fi] += Vector3::new(1.0, 1.0, 1.0) * pf;
                            m.bou_coeffs[pi][fi] += Vector3::ZERO * (-pf);
                        }
                        UPatch::Empty => {}
                    }
                }
            }
        }

        // ── + (- fvc::div(nu*dev2(T(grad(U)))) - fvm::laplacian(nu, U)) ────
        {
            let d = fvc::div_dev2_t_grad(&self.u, nu);
            let nu_f = fvc::interpolate(nu);
            // fvm::laplacian(nu, U): upper = deltaCoeffs*gammaMagSf, negSumDiag
            let upper: Vec<f64> = (0..nf).map(|f| dc[f] * (nu_f.internal[f] * mag_sf[f])).collect();
            let mut diag = vec![0.0_f64; n];
            for f in 0..nf {
                diag[mesh.owner[f]] -= upper[f];
                diag[mesh.neighbour[f]] -= upper[f];
            }
            // corrected: source -= V*fvc::div(gammaMagSf*correction(U)),
            // correction = nonOrthCorrectionVectors & linear(grad(U))
            let mut lap_source = vec![Vector3::ZERO; n];
            if corrected {
                let g = fvc::grad_vec_corrected(&self.u);
                let mut div = vec![Vector3::ZERO; n];
                for f in 0..nf {
                    let (o, nb) = (mesh.owner[f], mesh.neighbour[f]);
                    let gf = (g.internal[o] - g.internal[nb]) * w[f] + g.internal[nb];
                    let k = ncv[f];
                    let corr = Vector3::new(
                        k.x * gf.xx + k.y * gf.yx + k.z * gf.zx,
                        k.x * gf.xy + k.y * gf.yy + k.z * gf.zy,
                        k.x * gf.xz + k.y * gf.yz + k.z * gf.zz,
                    );
                    let corr = match limit_psi {
                        Some(psi) => {
                            let sn = ((u_iter[nb] - u_iter[o]) * dc[f]).mag();
                            let lim = (psi * sn / ((1.0 - psi) * corr.mag() + SMALL)).min(1.0);
                            corr * lim
                        }
                        None => corr,
                    };
                    let flux = corr * (nu_f.internal[f] * mag_sf[f]);
                    div[o] += flux;
                    div[nb] -= flux;
                }
                for c in 0..n {
                    lap_source[c] = lap_source[c] - (div[c] / vol[c]) * vol[c];
                }
            }
            // then negated (operator-(volField, fvMatrix)), source -= V*(-D)
            for c in 0..n {
                m.diag[c] += -diag[c];
                let s = -lap_source[c] - (-d.internal[c]) * vol[c];
                m.source[c] = m.source[c] + s;
            }
            for f in 0..nf {
                m.upper[f] += -upper[f];
                m.lower[f] += -upper[f];
            }
            for (pi, patch) in mesh.patches.iter().enumerate() {
                for fi in 0..patch.size {
                    let gf = patch.start + fi;
                    let nu_b = match nu.boundary[pi].bc {
                        BoundaryCondition::ZeroGradient => nu.internal[mesh.owner[gf]],
                        _ => nu.boundary[pi].values[fi],
                    };
                    let p_gamma = nu_b * mesh.face_area_vectors[gf].mag();
                    let (ic, bc) = match kinds[pi] {
                        // gradientInternalCoeffs = -one*dc,
                        // gradientBoundaryCoeffs = dc*U_b
                        UPatch::Fixed => {
                            let dcb = boundary_delta_coeff(&mesh, gf);
                            (Vector3::new(-1.0, -1.0, -1.0) * dcb * p_gamma, (u_fixed(self, pi, fi) * dcb) * (-p_gamma))
                        }
                        // both gradient coefficients are zero
                        UPatch::ZeroGradient => (Vector3::ZERO * p_gamma, Vector3::ZERO * (-p_gamma)),
                        UPatch::Empty => continue,
                    };
                    // then negate()
                    m.int_coeffs[pi][fi] += -ic;
                    m.bou_coeffs[pi][fi] += -bc;
                }
            }
        }

        // ── solve(UEqn == -fvc::grad(p)) ────────────────────────────────────
        let p_now: Vec<f64> = self.p.internal.iter().copied().collect();
        let gp = grad_p(self, &pk, &p_now);
        let mut total_source: Vec<Vector3> = (0..n).map(|c| m.source[c] + (-gp[c]) * vol[c]).collect();
        for (pi, patch) in mesh.patches.iter().enumerate() {
            if live[pi] {
                for fi in 0..patch.size {
                    let c = mesh.owner[patch.start + fi];
                    total_source[c] += m.bou_coeffs[pi][fi];
                }
            }
        }
        let mut ldu = LduMatrix::new(n, mesh.owner[..nf].to_vec(), mesh.neighbour.clone());
        ldu.upper = m.upper.clone();
        ldu.lower = m.lower.clone();
        let mut u_new: Vec<Vector3> = u_iter.clone();
        let names = ["Ux", "Uy", "Uz"];
        for k in 0..3 {
            if !valid[k] {
                continue;
            }
            let mut diag = m.diag.clone();
            for (pi, patch) in mesh.patches.iter().enumerate() {
                if live[pi] {
                    for fi in 0..patch.size {
                        diag[mesh.owner[patch.start + fi]] += cmpt(m.int_coeffs[pi][fi], k);
                    }
                }
            }
            ldu.diag = diag;
            let b: Vec<f64> = (0..n).map(|c| cmpt(total_source[c], k)).collect();
            let mut x: Vec<f64> = (0..n).map(|c| cmpt(u_new[c], k)).collect();
            let (init, _, _) = sym_gauss_seidel_rel(&ldu, &b, &mut x, u_tol, u_rel, u_max);
            if let Some(log) = self.solve_log.as_mut() {
                log.push(SolveRecord { field: names[k], initial_residual: init });
            }
            for c in 0..n {
                set_cmpt(&mut u_new[c], k, x[c]);
            }
        }
        // H() below uses the equation's own source, without -grad(p)

        // ── PISO correctors ─────────────────────────────────────────────────
        // A() and the boundary-diagonal terms of H() do not change with U.
        let mut d_cmpt_av = m.diag.clone();
        for (pi, patch) in mesh.patches.iter().enumerate() {
            if live[pi] {
                for fi in 0..patch.size {
                    d_cmpt_av[mesh.owner[patch.start + fi]] += cmpt_av(m.int_coeffs[pi][fi]);
                }
            }
        }
        let r_au: Vec<f64> = (0..n).map(|c| 1.0 / (d_cmpt_av[c] / vol[c])).collect();
        let mut bd = vec![Vector3::ZERO; n];
        for k in 0..3 {
            let mut col = vec![0.0_f64; n];
            for (pi, patch) in mesh.patches.iter().enumerate() {
                if live[pi] {
                    for fi in 0..patch.size {
                        col[mesh.owner[patch.start + fi]] += cmpt(m.int_coeffs[pi][fi], k);
                    }
                }
            }
            for c in 0..n {
                col[c] = -col[c];
            }
            for (pi, patch) in mesh.patches.iter().enumerate() {
                if live[pi] {
                    for fi in 0..patch.size {
                        col[mesh.owner[patch.start + fi]] += cmpt_av(m.int_coeffs[pi][fi]);
                    }
                }
            }
            for c in 0..n {
                set_cmpt(&mut bd[c], k, col[c]);
            }
        }
        let r_au_f: Vec<f64> = (0..nf)
            .map(|f| w[f] * (r_au[mesh.owner[f]] - r_au[mesh.neighbour[f]]) + r_au[mesh.neighbour[f]])
            .collect();
        // ddtCorr(U, phi): (coeff*rDeltaT)*phiCorr, from the old time level;
        // backward: (coeff*rDeltaT)*((coefft0*phi0 - coefft00*phi00)
        //   - (Sf & linear(coefft0*U0 - coefft00*U00))), the coefficient
        // still from the Euler-form phiCorr (`fvcDdtPhiCoeff(U0, phi0)`)
        let u_comb: Vec<Vector3> = match &bw {
            Some(b) => (0..n).map(|c| u_old[c] * b.coefft0 - b.u00[c] * b.coefft00).collect(),
            None => Vec::new(),
        };
        let ddt_corr: Vec<f64> = (0..nf)
            .map(|f| {
                let (o, nb) = (mesh.owner[f], mesh.neighbour[f]);
                let uf = (u_old[o] - u_old[nb]) * w[f] + u_old[nb];
                let phi_corr = phi_old[f] - mesh.face_area_vectors[f].dot(uf);
                let coeff = 1.0 - (phi_corr.abs() / (phi_old[f].abs() + SMALL)).min(1.0);
                match &bw {
                    None => (coeff * r_dt) * phi_corr,
                    Some(b) => {
                        let cf = (u_comb[o] - u_comb[nb]) * w[f] + u_comb[nb];
                        let bracket = (b.coefft0 * phi_old[f] - b.coefft00 * b.phi00[f]) - mesh.face_area_vectors[f].dot(cf);
                        (coeff * r_dt) * bracket
                    }
                }
            })
            .collect();
        // on the boundary the coupling coefficient is 0 where U fixes the
        // value (fvcDdtPhiCoeff); U_old_b is the owner value on zeroGradient
        let ddt_corr_b: Vec<Vec<f64>> = mesh
            .patches
            .iter()
            .enumerate()
            .map(|(pi, patch)| {
                (0..patch.size)
                    .map(|fi| {
                        let gf = patch.start + fi;
                        let ub = u_boundary(self, &kinds, &u_old, pi, fi);
                        let phi_corr = phi_old_b[pi][fi] - mesh.face_area_vectors[gf].dot(ub);
                        let coeff = match kinds[pi] {
                            UPatch::ZeroGradient => 1.0 - (phi_corr.abs() / (phi_old_b[pi][fi].abs() + SMALL)).min(1.0),
                            _ => 0.0,
                        };
                        match &bw {
                            None => (coeff * r_dt) * phi_corr,
                            Some(b) => {
                                let ub00 = u_boundary(self, &kinds, &b.u00, pi, fi);
                                let cb = ub * b.coefft0 - ub00 * b.coefft00;
                                let bracket = (b.coefft0 * phi_old_b[pi][fi] - b.coefft00 * b.phi00_b[pi][fi])
                                    - mesh.face_area_vectors[gf].dot(cb);
                                (coeff * r_dt) * bracket
                            }
                        }
                    })
                    .collect()
            })
            .collect();
        // pressure Laplacian coefficients do not change between correctors
        let p_upper: Vec<f64> = (0..nf).map(|f| dc[f] * (r_au_f[f] * mag_sf[f])).collect();
        let mut p_diag = vec![0.0_f64; n];
        for f in 0..nf {
            p_diag[mesh.owner[f]] -= p_upper[f];
            p_diag[mesh.neighbour[f]] -= p_upper[f];
        }
        // per patch: internalCoeffs = pGamma*gradientInternalCoeffs,
        // boundaryCoeffs = -pGamma*gradientBoundaryCoeffs, pGamma = rAU_b*|Sf|
        let mut p_ic: Vec<Vec<f64>> = mesh.patches.iter().map(|p| vec![0.0; p.size]).collect();
        let mut p_bc: Vec<Vec<f64>> = mesh.patches.iter().map(|p| vec![0.0; p.size]).collect();
        for (pi, patch) in mesh.patches.iter().enumerate() {
            for fi in 0..patch.size {
                let gf = patch.start + fi;
                let p_gamma = r_au[mesh.owner[gf]] * mesh.face_area_vectors[gf].mag();
                match pk[pi] {
                    PPatch::Fixed => {
                        let dcb = boundary_delta_coeff(&mesh, gf);
                        p_ic[pi][fi] = p_gamma * (-1.0 * dcb);
                        p_bc[pi][fi] = -p_gamma * (dcb * p_fixed(self, pi, fi));
                    }
                    PPatch::ZeroGradient => {
                        p_ic[pi][fi] = p_gamma * 0.0;
                        p_bc[pi][fi] = -p_gamma * 0.0;
                    }
                    PPatch::Empty => {}
                }
            }
        }
        let mut p = p_now;
        let mut phi_b: Vec<Vec<f64>> = phi_iter_b.clone();
        let mut phi = phi_iter.clone();
        let n_piso = self.solution.pimple.n_correctors.max(1);
        for piso in 0..n_piso {
            // H(): boundaryDiag*psi + (lduH(psi) + source) + boundarySource, /V
            let mut h: Vec<Vector3> = (0..n)
                .map(|c| Vector3::new(bd[c].x * u_new[c].x, bd[c].y * u_new[c].y, bd[c].z * u_new[c].z))
                .collect();
            let mut ldu_h = vec![Vector3::ZERO; n];
            for f in 0..nf {
                let (l, u) = (mesh.owner[f], mesh.neighbour[f]);
                ldu_h[u] -= u_new[l] * m.lower[f];
                ldu_h[l] -= u_new[u] * m.upper[f];
            }
            for c in 0..n {
                h[c] += ldu_h[c] + m.source[c];
            }
            for (pi, patch) in mesh.patches.iter().enumerate() {
                if live[pi] {
                    for fi in 0..patch.size {
                        h[mesh.owner[patch.start + fi]] += m.bou_coeffs[pi][fi];
                    }
                }
            }
            for c in 0..n {
                h[c] = h[c] / vol[c];
                for k in 0..3 {
                    if !valid[k] {
                        set_cmpt(&mut h[c], k, 0.0);
                    }
                }
            }
            let hbya: Vec<Vector3> = (0..n).map(|c| h[c] * r_au[c]).collect();
            // phiHbyA = fvc::flux(HbyA) + interpolate(rAU)*ddtCorr
            let mut phi_hbya: Vec<f64> = (0..nf)
                .map(|f| {
                    let (o, nb) = (mesh.owner[f], mesh.neighbour[f]);
                    mesh.face_area_vectors[f].dot((hbya[o] - hbya[nb]) * w[f] + hbya[nb])
                })
                .collect();
            for f in 0..nf {
                phi_hbya[f] += r_au_f[f] * ddt_corr[f];
            }
            // constrainHbyA: HbyA_b = U_b where U fixes the value; elsewhere
            // HbyA_b = rAU_P*H_P (both extrapolatedCalculated)
            let mut phi_hbya_b: Vec<Vec<f64>> = mesh.patches.iter().map(|p| vec![0.0; p.size]).collect();
            for (pi, patch) in mesh.patches.iter().enumerate() {
                for fi in 0..patch.size {
                    let gf = patch.start + fi;
                    let c = mesh.owner[gf];
                    let hb = match kinds[pi] {
                        UPatch::Fixed => u_fixed(self, pi, fi),
                        UPatch::ZeroGradient => hbya[c],
                        UPatch::Empty => continue,
                    };
                    phi_hbya_b[pi][fi] = mesh.face_area_vectors[gf].dot(hb) + r_au[c] * ddt_corr_b[pi][fi];
                }
            }
            // pEqn: fvm::laplacian(rAU, p) == fvc::div(phiHbyA), per
            // non-orthogonal corrector
            let mut div = vec![0.0_f64; n];
            for f in 0..nf {
                div[mesh.owner[f]] += phi_hbya[f];
                div[mesh.neighbour[f]] -= phi_hbya[f];
            }
            for (pi, patch) in mesh.patches.iter().enumerate() {
                if live[pi] {
                    for fi in 0..patch.size {
                        div[mesh.owner[patch.start + fi]] += phi_hbya_b[pi][fi];
                    }
                }
            }
            let n_non_orth = self.solution.pimple.n_non_orthogonal_correctors;
            for non_orth in 0..=n_non_orth {
                // corrected: faceFluxCorrection = gammaMagSf*correction(p),
                // source -= V*fvc::div(faceFluxCorrection)
                let mut corr_flux = vec![0.0_f64; nf];
                let mut b = vec![0.0_f64; n];
                if corrected {
                    let gp = grad_p(self, &pk, &p);
                    let mut cdiv = vec![0.0_f64; n];
                    for f in 0..nf {
                        let (o, nb) = (mesh.owner[f], mesh.neighbour[f]);
                        let gf = (gp[o] - gp[nb]) * w[f] + gp[nb];
                        let corr = ncv[f].dot(gf);
                        let corr = match limit_psi {
                            Some(psi) => {
                                let sn = ((p[nb] - p[o]) * dc[f]).abs();
                                let lim = (psi * sn / ((1.0 - psi) * corr.abs() + SMALL)).min(1.0);
                                lim * corr
                            }
                            None => corr,
                        };
                        corr_flux[f] = (r_au_f[f] * mag_sf[f]) * corr;
                        cdiv[o] += corr_flux[f];
                        cdiv[nb] -= corr_flux[f];
                    }
                    for c in 0..n {
                        b[c] = b[c] - vol[c] * (cdiv[c] / vol[c]);
                    }
                }
                for c in 0..n {
                    b[c] = b[c] + vol[c] * (div[c] / vol[c]);
                }
                let mut pl = LduMatrix::new(n, mesh.owner[..nf].to_vec(), mesh.neighbour.clone());
                pl.upper = p_upper.clone();
                pl.lower = p_upper.clone();
                pl.diag = p_diag.clone();
                // setReference(0, 0), only when p needs a reference:
                // source += diag*value; diag += diag
                if needs_ref {
                    b[0] += pl.diag[0] * 0.0;
                    pl.diag[0] += pl.diag[0];
                }
                // solveSegregated: addBoundaryDiag, addBoundarySource
                for (pi, patch) in mesh.patches.iter().enumerate() {
                    if pk[pi] != PPatch::Empty {
                        for fi in 0..patch.size {
                            let c = mesh.owner[patch.start + fi];
                            pl.diag[c] += p_ic[pi][fi];
                            b[c] += p_bc[pi][fi];
                        }
                    }
                }
                let is_final = is_final_outer && piso + 1 == n_piso && non_orth == n_non_orth;
                let p_solver = match (is_final, p_non_final) {
                    (false, Some(ps)) => ps,
                    _ => p_final_solver,
                };
                let init = match p_solver {
                    PSolver::Pcg { tolerance, rel_tol, max_iter } => {
                        pcg_openfoam_rel(&pl, &b, &mut p, tolerance, rel_tol, max_iter).0
                    }
                    PSolver::Gamg { tolerance, rel_tol, max_iter } => {
                        // built once per step; upstream caches it per mesh,
                        // and with the alternating sweep starting forward on
                        // the first build the result is the same
                        if gamg_agg.is_none() {
                            let weights = face_area_pair_weights(&mesh.face_area_vectors[..nf], &mag_sf);
                            match GamgAgglomeration::pair(n, &mesh.owner[..nf], &mesh.neighbour, &weights) {
                                Ok(a) => gamg_agg = Some(a),
                                Err(_) => return Err(unsupported("GAMG on a mesh too small to agglomerate")),
                            }
                        }
                        match gamg_agg.as_ref() {
                            Some(agg) => gamg_openfoam(&pl, agg, &b, &mut p, tolerance, rel_tol, max_iter).0,
                            None => return Err(unsupported("GAMG on a mesh too small to agglomerate")),
                        }
                    }
                };
                if let Some(log) = self.solve_log.as_mut() {
                    log.push(SolveRecord { field: "p", initial_residual: init });
                }
                if non_orth == n_non_orth {
                    // phi = phiHbyA - pEqn.flux(); faceH = upper*p[u] -
                    // lower*p[l], plus faceFluxCorrection; boundary
                    // internalCoeffs*p_P - boundaryCoeffs
                    for f in 0..nf {
                        let (l, u) = (mesh.owner[f], mesh.neighbour[f]);
                        let mut fl = pl.upper[f] * p[u] - pl.lower[f] * p[l];
                        if corrected {
                            fl += corr_flux[f];
                        }
                        phi[f] = phi_hbya[f] - fl;
                    }
                    for (pi, patch) in mesh.patches.iter().enumerate() {
                        if pk[pi] == PPatch::Empty {
                            continue;
                        }
                        for fi in 0..patch.size {
                            let c = mesh.owner[patch.start + fi];
                            phi_b[pi][fi] = phi_hbya_b[pi][fi] - (p_ic[pi][fi] * p[c] - p_bc[pi][fi]);
                        }
                    }
                }
            }
            // U = HbyA - rAU*fvc::grad(p)
            let gp = grad_p(self, &pk, &p);
            for c in 0..n {
                u_new[c] = hbya[c] - gp[c] * r_au[c];
            }
        }

        for c in 0..n {
            self.u.internal[c] = u_new[c];
            self.p.internal[c] = p[c];
        }
        for f in 0..nf {
            self.phi.internal[f] = phi[f];
        }
        // correctBoundaryConditions: zeroGradient takes the owner value
        for (pi, patch) in mesh.patches.iter().enumerate() {
            for fi in 0..patch.size {
                let c = mesh.owner[patch.start + fi];
                if pk[pi] != PPatch::Empty {
                    self.phi.boundary[pi].values[fi] = phi_b[pi][fi];
                }
                if pk[pi] == PPatch::ZeroGradient {
                    self.p.boundary[pi].values[fi] = p[c];
                }
                if kinds[pi] == UPatch::ZeroGradient {
                    self.u.boundary[pi].values[fi] = u_new[c];
                }
            }
        }
        } // end for outer in 0..n_outer
        // roll the time levels (`storeOldTimes`) for a backward next step
        self.u_old_old = Some(u_roll);
        self.phi_old_old = Some(phi_roll);
        Ok(())
    }
}
