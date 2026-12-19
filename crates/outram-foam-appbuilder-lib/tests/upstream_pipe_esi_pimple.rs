// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors

//! `PimpleFoam::step_esi` against OpenFOAM.com (ESI) v2506 `pimpleFoam` on
//! the gh:#1161 pipe O-grid: `Gauss linear corrected` Laplacian with 0 and
//! 1 non-orthogonal correctors (gh:#2148 step B, gh:#1167).
//!
//! # Method
//! `verification_and_validation/pimple_foam_esi_gh2148/pipe/` holds the
//! case: the stage 0 pipe (D = 20 mm, L = 200 mm, nu = 1e-6, uniform inlet
//! 5 mm/s, `zeroGradient`-U / p = 0 outlet, `noSlip` wall, from rest) on
//! the `PipeOGrid` 6/4/40 mesh (5 280 cells, blockMesh'd by upstream),
//! dt = 2 s (axial Courant 4 on the developed centreline), Euler, `Gauss
//! upwind`, `Gauss linear corrected` Laplacian, laminar Stokes, PIMPLE 1 x 2
//! with `nNonOrthogonalCorrectors` 0 or 1, U `symGaussSeidel` and p
//! `PCG`/`DIC` at 1e-14. The reference (`reference/pipe_5k_nno*.txt.gz`,
//! `residuals_5k_nno*.txt`) is U, p and phi per cell and phi per inlet and
//! outlet face at steps 1, 2, 5, 10 and 20, and every initial residual over
//! 200 steps, written by the real v2506 `pimpleFoam` built here
//! (`scripts/run_pipe.sh`). Predictions were written before the runs
//! (`pipe/PREDICTIONS.md`).
//!
//! # Results
//! See `verification_and_validation/pimple_foam_vs_openfoam.md`, section
//! "ESI v2506 pimpleFoam: pipe O-grid".

#![cfg(feature = "std")]
use miniz_oxide::inflate::decompress_to_vec;
use outram_foam_appbuilder_lib::error::AppBuilderError;
use outram_foam_appbuilder_lib::io::control_dict::{ControlDict, StartControl, StopControl};
use outram_foam_appbuilder_lib::io::field_reader::{read_vol_scalar_field_full, read_vol_vector_field_full};
use outram_foam_appbuilder_lib::io::fv_schemes::{DdtScheme, DivScheme, FvSchemes, LaplacianScheme};
use outram_foam_appbuilder_lib::io::fv_solution::{FvSolution, LinearSolverConfig, LinearSolverType};
use outram_foam_appbuilder_lib::io::poly_mesh::read_poly_mesh;
use outram_foam_appbuilder_lib::solvers::pimple_foam::esi::{esi_flux_of, PSolver};
use outram_foam_appbuilder_lib::solvers::pimple_foam::{PimpleFoam, PressureSolver};
use outram_foam_basic_lib::prelude::{SolverSettings, VolScalarField};
use outram_foam_mesh::block_primitives::PipeOGrid;
use std::collections::BTreeMap;
use std::sync::Arc;
use uom::si::f64::Length;
use uom::si::length::meter;
use std::path::PathBuf;

/// Time step of the 5k run (axial Courant 4 on the developed centreline).
const DT: f64 = 2.0;

fn case_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("verification_and_validation/pimple_foam_esi_gh2148/pipe")
}

fn gunzip(path: &PathBuf) -> String {
    let bytes = std::fs::read(path).expect("read reference");
    let raw = decompress_to_vec(&bytes[10..bytes.len() - 8]).expect("inflate");
    String::from_utf8(raw).expect("utf8")
}

/// One upstream snapshot, as named columns ("Ux", "p", "phi", "phi inlet"…).
type Snapshot = BTreeMap<String, Vec<f64>>;

fn read_reference(name: &str, dt: f64) -> BTreeMap<usize, Snapshot> {
    let text = gunzip(&case_dir().join("reference").join(name));
    let mut out: BTreeMap<usize, Snapshot> = BTreeMap::new();
    let mut step = 0usize;
    for line in text.lines() {
        let tok: Vec<&str> = line.split_whitespace().collect();
        if tok[0] == "#time" {
            step = (tok[1].parse::<f64>().unwrap() / dt).round() as usize;
            out.insert(step, Snapshot::new());
            continue;
        }
        if tok[2] == "uniform" {
            continue;
        }
        let snap = out.get_mut(&step).unwrap();
        let v: Vec<f64> = tok[2..].iter().map(|s| s.parse().unwrap()).collect();
        let key = |c: &str| match tok[1] {
            "internal" => c.to_string(),
            patch => format!("{c} {patch}"),
        };
        match tok[0] {
            "U" => {
                for (k, c) in ["Ux", "Uy", "Uz"].iter().enumerate() {
                    snap.entry(key(c)).or_default().push(v[k]);
                }
            }
            f => snap.entry(key(f)).or_default().push(v[0]),
        }
    }
    out
}

fn read_residuals(name: &str) -> Vec<Vec<f64>> {
    let text = std::fs::read_to_string(case_dir().join("reference").join(name)).unwrap();
    text.lines().map(|l| l.split_whitespace().skip(1).map(|s| s.parse().unwrap()).collect()).collect()
}

const TIGHT: SolverSettings = SolverSettings { tolerance: 1e-14, max_iter: 10_000 };

/// What a case changes from the step B pipe (gh:#2148 step C).
#[derive(Clone, Copy)]
enum Variant {
    /// `Gauss linear corrected`, every solve at tolerance 1e-14, relTol 0.
    Plain,
    /// `Gauss linear limited c`.
    Limited(f64),
    /// `pipe/system/fvSolution.relTol`: p relTol 0.05 / pFinal 0, U relTol
    /// 0.1 / UFinal 0, all at tolerance 1e-14.
    RelTol,
    /// `ddtSchemes backward` (gh:#2148 step C2).
    Backward,
    /// `pipe/system/fvSolution.gamg`: p `GAMG`/`GaussSeidel` at tolerance
    /// 1e-10, relTol 0.01 / pFinal 0, `maxIter` at its default 1000; U as
    /// [`Variant::Plain`].
    Gamg,
}

/// One `fvSolution` solver entry, as `pipe/system/fvSolution.relTol` has it.
fn solver_entry(solver: LinearSolverType, rel_tol: f64) -> LinearSolverConfig {
    LinearSolverConfig { solver, tolerance: 1e-14, rel_tol, max_iter: 10_000, ..LinearSolverConfig::default() }
}

fn build_variant(n_non_orth: usize, div: DivScheme, variant: Variant) -> PimpleFoam {
    let case = case_dir();
    let mesh = read_poly_mesh(&case.join("constant/polyMesh")).expect("polyMesh");
    let control = ControlDict {
        start: StartControl::StartTime(0.0),
        stop: StopControl::EndTime(1.0e9),
        delta_t: DT,
        ..ControlDict::default()
    };
    let mut schemes = FvSchemes::default();
    schemes.default_div = div;
    schemes.default_laplacian = match variant {
        Variant::Limited(c) => LaplacianScheme::GaussLinearLimited(c),
        Variant::Plain | Variant::RelTol | Variant::Backward | Variant::Gamg => LaplacianScheme::GaussLinearCorrected,
    };
    if let Variant::Backward = variant {
        schemes.ddt = DdtScheme::Backward;
    }
    let mut solution = FvSolution::default();
    solution.pimple.n_outer_correctors = 1;
    solution.pimple.n_correctors = 2;
    solution.pimple.n_non_orthogonal_correctors = n_non_orth;
    if let Variant::RelTol = variant {
        solution.solvers.insert("p".into(), solver_entry(LinearSolverType::Pcg, 0.05));
        solution.solvers.insert("pFinal".into(), solver_entry(LinearSolverType::Pcg, 0.0));
        solution.solvers.insert("U".into(), solver_entry(LinearSolverType::SmoothSolver, 0.1));
        solution.solvers.insert("UFinal".into(), solver_entry(LinearSolverType::SmoothSolver, 0.0));
    }
    if let Variant::Gamg = variant {
        let gamg = |rel_tol: f64| LinearSolverConfig {
            solver: LinearSolverType::Gamg,
            smoother: Some("GaussSeidel".into()),
            tolerance: 1e-10,
            rel_tol,
            max_iter: 1000,
            ..LinearSolverConfig::default()
        };
        solution.solvers.insert("p".into(), gamg(0.01));
        solution.solvers.insert("pFinal".into(), gamg(0.0));
        solution.solvers.insert("U".into(), solver_entry(LinearSolverType::SmoothSolver, 0.0));
        solution.solvers.insert("UFinal".into(), solver_entry(LinearSolverType::SmoothSolver, 0.0));
    }
    let mut s = PimpleFoam::new(mesh.clone(), control, schemes, solution).with_solve_log();
    s.u = read_vol_vector_field_full(&case.join("0/U"), &mesh).expect("0/U");
    s.p = read_vol_scalar_field_full(&case.join("0/p"), &mesh).expect("0/p");
    s.nu = VolScalarField::uniform("nu", mesh, 1.0e-6);
    s.u_linear_solver = TIGHT;
    s.p_linear_solver = TIGHT;
    if !matches!(variant, Variant::RelTol | Variant::Gamg) {
        s.apply_esi_pcg_solvers();
    }
    // upstream createPhi: phi = fvc::flux(U)
    s.phi = esi_flux_of(&s).expect("flux");
    s
}

fn snapshot_of(s: &PimpleFoam) -> Snapshot {
    let mut m = Snapshot::new();
    m.insert("Ux".into(), s.u.internal.iter().map(|v| v.x).collect());
    m.insert("Uy".into(), s.u.internal.iter().map(|v| v.y).collect());
    m.insert("Uz".into(), s.u.internal.iter().map(|v| v.z).collect());
    m.insert("p".into(), s.p.internal.iter().copied().collect());
    m.insert("phi".into(), s.phi.internal.iter().copied().collect());
    for (pi, patch) in s.mesh.patches.iter().enumerate() {
        m.insert(format!("phi {}", patch.name), s.phi.boundary[pi].values.iter().copied().collect());
    }
    m
}

/// (values compared, bit-identical, worst |diff|/max|ref| over all columns)
fn compare_all(ours: &BTreeMap<usize, Snapshot>, up: &BTreeMap<usize, Snapshot>) -> (usize, usize, f64) {
    let (mut n, mut same, mut worst) = (0usize, 0usize, 0.0_f64);
    for (step, cols) in up {
        for (name, b) in cols {
            let a = &ours[step][name];
            assert_eq!(a.len(), b.len(), "step {step} {name}");
            let max = b.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            let mut first = None;
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                n += 1;
                if x.to_bits() == y.to_bits() {
                    same += 1;
                } else if first.is_none() {
                    first = Some((i, *x, *y));
                }
                if max > 0.0 {
                    worst = worst.max((x - y).abs() / max);
                }
            }
            if let Some((i, x, y)) = first {
                let w = a.iter().zip(b).fold(0.0_f64, |m, (x, y)| m.max((x - y).abs()));
                println!("step {step} {name}: first difference at {i}: {x:e} vs {y:e}; worst {:e} of max {max:e}", w / max);
            }
        }
    }
    (n, same, worst)
}

/// Steps with the ESI step, comparing every snapshot and every initial
/// residual (Ux, Uy, Uz, then each p solve) with upstream's.
fn check_bit_identical(tag: &str, n_non_orth: usize, div: DivScheme, steps: usize) {
    check_variant(tag, n_non_orth, div, Variant::Plain, steps);
}

fn check_variant(tag: &str, n_non_orth: usize, div: DivScheme, variant: Variant, steps: usize) {
    let up = read_reference(&format!("pipe_5k_{tag}.txt.gz"), DT);
    let res = read_residuals(&format!("residuals_5k_{tag}.txt"));
    let mut s = build_variant(n_non_orth, div, variant);
    let mut ours = BTreeMap::new();
    for step in 1..=steps {
        s.step_esi().expect("ESI step");
        if up.contains_key(&step) {
            ours.insert(step, snapshot_of(&s));
        }
    }
    let up: BTreeMap<usize, Snapshot> = up.into_iter().filter(|(k, _)| *k <= steps).collect();
    let (n, same, worst) = compare_all(&ours, &up);
    println!("nNonOrth {n_non_orth}: {same}/{n} bit-identical, worst {worst:e}");
    let log = s.solve_log.take().unwrap();
    let per = 3 + 2 * (n_non_orth + 1);
    assert_eq!(log.len(), per * steps);
    let mut rsame = 0usize;
    for (i, row) in res.iter().take(steps).enumerate() {
        assert_eq!(row.len(), per);
        for k in 0..per {
            let rec = &log[per * i + k];
            assert_eq!(rec.field, if k < 3 { ["Ux", "Uy", "Uz"][k] } else { "p" });
            if rec.initial_residual.to_bits() == row[k].to_bits() {
                rsame += 1;
            } else if rsame + 5 > per * i {
                println!("step {} solve {k}: {:e} vs {:e}", i + 1, rec.initial_residual, row[k]);
            }
        }
    }
    println!("residuals: {rsame}/{} bit-identical", per * steps);
    assert_eq!(same, n, "fields not bit-identical (worst {worst:e})");
    assert_eq!(rsame, per * steps, "residuals not bit-identical");
}

/// P1, upstream's default `nNonOrthogonalCorrectors 0`: bit-identical
/// over 200 steps (every residual) and the 5 snapshots to step 20.
#[test]
fn pipe_5k_corrected_nno0_is_bit_identical_to_pimplefoam() {
    check_bit_identical("nno0", 0, DivScheme::GaussUpwind, 200);
}

/// P1 with one non-orthogonal corrector (two p solves per PISO corrector).
#[test]
fn pipe_5k_corrected_nno1_is_bit_identical_to_pimplefoam() {
    check_bit_identical("nno1", 1, DivScheme::GaussUpwind, 200);
}

/// `Gauss linearUpwind grad(U)` convection (explicit correction `(Cf -
/// C_upwind) & grad(U)_upwind` times phi, in the source), one
/// non-orthogonal corrector: bit-identical over 200 steps.
#[test]
fn pipe_5k_linear_upwind_nno1_is_bit_identical_to_pimplefoam() {
    check_bit_identical("lu_nno1", 1, DivScheme::GaussLinearUpwind("grad(U)".into()), 200);
}

/// P4 (gh:#2148 step C): `Gauss linear limited 0.333`, one non-orthogonal
/// corrector, against `reference/pipe_5k_lim0333_nno1.txt.gz`.
#[test]
fn pipe_5k_limited_0333_nno1_is_bit_identical_to_pimplefoam() {
    check_variant("lim0333_nno1", 1, DivScheme::GaussUpwind, Variant::Limited(0.333), 200);
}

/// P5 (gh:#2148 step C): `Gauss linear limited 1`, which `esi.rs` runs as
/// plain corrected; upstream still applies `min(|snGrad|/SMALL, 1)`.
#[test]
fn pipe_5k_limited_1_nno1_is_bit_identical_to_pimplefoam() {
    check_variant("lim1_nno1", 1, DivScheme::GaussUpwind, Variant::Limited(1.0), 200);
}

/// P6 (gh:#2148 step C, gh:#1291): p `relTol 0.05` on the non-final solves
/// and pFinal `relTol 0` on the last; every U solve reads UFinal (the one
/// outer iteration is the final one).
#[test]
fn pipe_5k_rel_tol_nno1_is_bit_identical_to_pimplefoam() {
    check_variant("rel_nno1", 1, DivScheme::GaussUpwind, Variant::RelTol, 200);
}

/// P7 (gh:#2148 step C2): `ddtSchemes backward`, one non-orthogonal
/// corrector, against `reference/pipe_5k_bw_nno1.txt.gz`.
#[test]
fn pipe_5k_backward_nno1_is_bit_identical_to_pimplefoam() {
    check_variant("bw_nno1", 1, DivScheme::GaussUpwind, Variant::Backward, 200);
}

/// P8 (gh:#2148): p on `GAMG` (`faceAreaPair`, `GaussSeidel`, every other
/// control at its default) at tolerance 1e-10, relTol 0.01 / pFinal 0,
/// against `reference/pipe_5k_gamg_nno1.txt.gz`, the port in
/// `outram_foam_basic_lib::ldu_matrix::solvers::gamg_openfoam`.
#[test]
fn pipe_5k_gamg_nno1_is_bit_identical_to_pimplefoam() {
    check_variant("gamg_nno1", 1, DivScheme::GaussUpwind, Variant::Gamg, 200);
}

/// A GAMG smoother other than `GaussSeidel` is refused before the step
/// changes anything (GAMG with no smoother is refused too:
/// `esi_refuses_gamg_and_missing_final_entries`); PCG entries select PCG.
#[test]
fn gamg_with_an_unported_smoother_is_refused() {
    let mut s = build_variant(1, DivScheme::GaussUpwind, Variant::Gamg);
    let mut entry = s.solution.solvers["p"].clone();
    entry.smoother = Some("DIC".into());
    s.solution.solvers.insert("p".into(), entry);
    let u0: Vec<f64> = s.u.internal.iter().map(|v| v.x).collect();
    match s.step() {
        Err(AppBuilderError::UnsupportedScheme { .. }) => {}
        other => panic!("expected UnsupportedScheme, got {other:?}"),
    }
    assert!(s.u.internal.iter().map(|v| v.x).eq(u0.iter().copied()));
    // the legacy `pressure_solver` switch is refused, not ignored
    let mut g = build_variant(1, DivScheme::GaussUpwind, Variant::Plain);
    g.pressure_solver = PressureSolver::Gamg;
    assert!(matches!(g.step(), Err(AppBuilderError::UnsupportedScheme { .. })));
    let d = build_variant(1, DivScheme::GaussUpwind, Variant::Plain);
    assert!(matches!(d.p_solver(false), Ok(PSolver::Pcg { .. })));
    assert!(matches!(d.p_solver(true), Ok(PSolver::Pcg { .. })));
}

/// Upstream refuses a limited coefficient outside [0, 1] (FatalIOError in
/// the `limitedSnGrad` constructor); the ESI step returns
/// `UnsupportedScheme` instead of running it.
#[test]
fn limited_coefficient_outside_unit_interval_is_refused() {
    let mut s = build_variant(1, DivScheme::GaussUpwind, Variant::Limited(1.5));
    match s.step_esi() {
        Err(AppBuilderError::UnsupportedScheme { .. }) => {}
        other => panic!("expected UnsupportedScheme, got {other:?}"),
    }
}

/// `Gauss linear limited 0.5` Laplacian (`limitedSnGrad::correction`) with
/// `linearUpwind grad(U)` and one non-orthogonal corrector: bit-identical to
/// fresh ESI v2506 over 20 steps (5 snapshots, 140 residuals).
#[test]
fn pipe_5k_limited05_nno1_is_bit_identical_to_pimplefoam() {
    check_variant("lim05_nno1", 1, DivScheme::GaussLinearUpwind("grad(U)".into()), Variant::Limited(0.5), 20);
}

/// Steps of `nno` correctors to the stage 0 steady criterion (max cell
/// |dU|/U per flow-through time < 1e-3) on the 20k O-grid (8/6/80, built
/// by the blockMesh port, which is bit-identical to upstream's on this dict,
/// gh:#1364), dt = 1 s, 1e-14 solver tolerances; `None` with the step at
/// which U went non-finite, if it did.
fn steady_count_20k(esi: bool, nno: usize) -> (Option<usize>, Option<usize>) {
    let case = case_dir();
    let g = PipeOGrid::new(Length::new::<meter>(0.01), Length::new::<meter>(0.2), 8, 6, 80);
    let mesh = Arc::new(g.mesh().expect("O-grid").to_fv_mesh().expect("FvMesh"));
    let control = ControlDict { start: StartControl::StartTime(0.0), stop: StopControl::EndTime(1.0e9), delta_t: 1.0, ..ControlDict::default() };
    let mut schemes = FvSchemes::default();
    schemes.default_div = DivScheme::GaussUpwind;
    schemes.default_laplacian = LaplacianScheme::GaussLinearCorrected;
    let mut solution = FvSolution::default();
    solution.pimple.n_outer_correctors = 1;
    solution.pimple.n_correctors = 2;
    solution.pimple.n_non_orthogonal_correctors = nno;
    let mut s = PimpleFoam::new(mesh.clone(), control, schemes, solution);
    s.u = read_vol_vector_field_full(&case.join("0/U"), &mesh).expect("0/U");
    s.p = read_vol_scalar_field_full(&case.join("0/p"), &mesh).expect("0/p");
    s.nu = VolScalarField::uniform("nu", mesh, 1.0e-6);
    s.u_linear_solver = TIGHT;
    s.p_linear_solver = TIGHT;
    s.apply_esi_pcg_solvers();
    s.phi = esi_flux_of(&s).expect("flux");
    for step in 1..=600 {
        let before: Vec<_> = s.u.internal.iter().copied().collect();
        match esi {
            true => s.step_esi().expect("ESI step"),
            // the deprecated pre-gh:#2148 step, measured on purpose
            #[allow(deprecated)]
            false => s.step_legacy().expect("step"),
        }
        let du = before.iter().zip(s.u.internal.iter()).fold(0.0_f64, |a, (b, c)| {
            let d = (*c - *b).mag();
            if a.is_nan() || !d.is_finite() { f64::NAN } else { a.max(d) }
        });
        let metric = du / 0.005 * (0.2 / 0.005) / 1.0;
        if !metric.is_finite() {
            return (None, Some(step));
        }
        if metric < 1e-3 {
            return (Some(step), None);
        }
    }
    (None, None)
}

/// gh:#1167 on the 20k O-grid: upstream v2506 with 0 non-orthogonal
/// correctors **diverges** (last finite step 75, floating-point exception
/// at step 76; `reference/steady_20k_nno0.txt`, `log.pimpleFoam_20k_nno0.gz`)
/// and with 1 corrector is steady at step 34 (`steady_20k_nno1.txt`).
///
/// Measured 2026-12-19 (release): the ESI step goes non-finite at step 76
/// with 0 correctors and is steady at 34 with 1, as upstream; the legacy
/// `step()` goes non-finite at step 60 with 0 correctors and is steady at
/// 34 with 1. Ignored: about four minutes.
#[test]
#[ignore = "minutes; the gh:#1167 20k step counts"]
fn measure_20k_steady_counts_against_upstream() {
    let esi0 = steady_count_20k(true, 0);
    let esi1 = steady_count_20k(true, 1);
    let leg0 = steady_count_20k(false, 0);
    let leg1 = steady_count_20k(false, 1);
    println!("ESI nno0 {esi0:?}, ESI nno1 {esi1:?}, legacy nno0 {leg0:?}, legacy nno1 {leg1:?}");
    // upstream: diverges at step 76 with 0 correctors, steady at 34 with 1
    assert_eq!(esi0, (None, Some(76)));
    assert_eq!(esi1, (Some(34), None));
}

#[test]
fn esi_refuses_gamg_and_missing_final_entries() {
    let mut s = build_variant(1, DivScheme::GaussUpwind, Variant::Plain);
    s.solution.solvers.remove("UFinal");
    assert!(
        matches!(s.step_esi(), Err(outram_foam_appbuilder_lib::error::AppBuilderError::UnsupportedScheme { .. })),
        "missing UFinal must be refused"
    );

    let mut s = build_variant(1, DivScheme::GaussUpwind, Variant::Plain);
    s.solution.solvers.remove("pFinal");
    assert!(
        matches!(s.step_esi(), Err(outram_foam_appbuilder_lib::error::AppBuilderError::UnsupportedScheme { .. })),
        "missing pFinal must be refused"
    );

    let mut s = build_variant(1, DivScheme::GaussUpwind, Variant::Plain);
    s.solution.solvers.insert("p".into(), solver_entry(LinearSolverType::Gamg, 0.01));
    assert!(
        matches!(s.step_esi(), Err(outram_foam_appbuilder_lib::error::AppBuilderError::UnsupportedScheme { .. })),
        "GAMG p with no smoother must be refused (upstream requires one)"
    );

    let mut s = build_variant(1, DivScheme::GaussUpwind, Variant::Plain);
    s.solution.solvers.insert("pFinal".into(), solver_entry(LinearSolverType::Gamg, 0.0));
    assert!(
        matches!(s.step_esi(), Err(outram_foam_appbuilder_lib::error::AppBuilderError::UnsupportedScheme { .. })),
        "GAMG pFinal with no smoother must be refused (upstream requires one)"
    );
}

#[test]
fn esi_outer_correctors_and_refusals() {
    let mut s0 = build_variant(1, DivScheme::GaussUpwind, Variant::Plain);
    s0.solution.pimple.n_outer_correctors = 0;
    assert!(
        matches!(s0.step_esi(), Err(outram_foam_appbuilder_lib::error::AppBuilderError::UnsupportedScheme { .. })),
        "nOuterCorrectors == 0 must be refused"
    );

    let mut sm = build_variant(1, DivScheme::GaussUpwind, Variant::Plain);
    sm.solution.pimple.n_outer_correctors = 2;
    sm.solution.solvers.remove("U");
    assert!(
        matches!(sm.step_esi(), Err(outram_foam_appbuilder_lib::error::AppBuilderError::UnsupportedScheme { .. })),
        "missing U with nOuterCorrectors > 1 must be refused"
    );

    let mut s1 = build_variant(1, DivScheme::GaussUpwind, Variant::Plain);
    s1.step_esi().expect("nOuterCorrectors 1");
    let mut s2 = build_variant(1, DivScheme::GaussUpwind, Variant::Plain);
    s2.solution.pimple.n_outer_correctors = 2;
    s2.step_esi().expect("nOuterCorrectors 2");
    assert!(s2.u.internal.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
    let n_log = s2.solve_log.as_ref().expect("log").len();
    // 2 outer iterations x (3 U components + 2 PISO * 2 non-orth p solves) = 14 solves
    assert_eq!(n_log, 14, "expected 14 linear solves for 2 outer correctors");
    assert_ne!(s1.u.internal[0].z.to_bits(), s2.u.internal[0].z.to_bits());
}

#[test]
fn esi_cell_limited_grad_u_and_refusal() {
    use outram_foam_appbuilder_lib::io::fv_schemes::GradScheme;
    let mut s_bad = build_variant(1, DivScheme::GaussLinearUpwind("grad(U)".into()), Variant::Plain);
    s_bad.schemes.grad_u = Some(GradScheme::CellLimitedGaussLinear(1.5));
    assert!(
        matches!(s_bad.step_esi(), Err(outram_foam_appbuilder_lib::error::AppBuilderError::UnsupportedScheme { .. })),
        "cellLimited k > 1 must be refused"
    );

    let mut s_unlim = build_variant(1, DivScheme::GaussLinearUpwind("grad(U)".into()), Variant::Plain);
    let mut s_lim = build_variant(1, DivScheme::GaussLinearUpwind("grad(U)".into()), Variant::Plain);
    s_lim.schemes.grad_u = Some(GradScheme::CellLimitedGaussLinear(1.0));
    for _ in 0..3 {
        s_unlim.step_esi().expect("unlimited linearUpwind");
        s_lim.step_esi().expect("cellLimited linearUpwind");
    }
    assert!(s_lim.u.internal.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));
    let max_diff = s_lim
        .u
        .internal
        .iter()
        .zip(s_unlim.u.internal.iter())
        .fold(0.0_f64, |m, (a, b)| m.max((*a - *b).mag()));
    assert!(max_diff > 0.0, "cellLimited Gauss linear 1 must affect linearUpwind");
}
