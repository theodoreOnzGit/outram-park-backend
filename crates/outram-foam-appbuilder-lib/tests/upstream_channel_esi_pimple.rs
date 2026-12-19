// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors

//! `PimpleFoam::step_esi` against OpenFOAM.com (ESI) v2506 `pimpleFoam` on
//! an open channel: fixed-value inlet, zeroGradient-U / fixed-p outlet,
//! `Gauss upwind` convection (gh:#2148 step A, gh:#1162).
//!
//! # Method
//! `verification_and_validation/pimple_foam_esi_gh2148/channel/` holds the
//! case: a 1 x 0.1 x 0.01 channel, 50 x 20 x 1 cells, inlet `fixedValue`
//! (0.1 0 0) with `zeroGradient` p, outlet `zeroGradient` U with `fixedValue`
//! p = 0, `noSlip` walls, nu = 0.01, Euler, `Gauss upwind` for `div(phi,U)`,
//! `Gauss linear orthogonal` Laplacian, laminar `Stokes`, PIMPLE 1 x 2 x 0,
//! `smoothSolver`/`symGaussSeidel` U and `PCG`/`DIC` p, both 1e-14, `relTol
//! 0`. Two time steps: dt = 0.002 (100 steps, Courant max 0.2) and dt = 0.02
//! (the gh:#1162 setting, where upstream itself diverges; compared to
//! t = 0.4). The reference (`reference/`) is U, p and phi per cell and phi
//! per inlet/outlet face at 17 significant digits, and every initial
//! residual, written by the real v2506 `pimpleFoam` built here
//! (`scripts/run_channel.sh`). Predictions were written before the runs
//! (`channel/PREDICTIONS.md`).
//!
//! # Results
//! See `verification_and_validation/pimple_foam_vs_openfoam.md`, section
//! "ESI v2506 pimpleFoam: open channel".

#![cfg(feature = "std")]
use miniz_oxide::inflate::decompress_to_vec;
use outram_foam_appbuilder_lib::io::control_dict::{ControlDict, StartControl, StopControl};
use outram_foam_appbuilder_lib::io::field_reader::{read_vol_scalar_field_full, read_vol_vector_field_full};
use outram_foam_appbuilder_lib::error::AppBuilderError;
use outram_foam_appbuilder_lib::solvers::schemes::DdtCorrForm;
use outram_foam_appbuilder_lib::io::fv_schemes::{DdtScheme, DivScheme, FvSchemes, LaplacianScheme};
use outram_foam_appbuilder_lib::io::fv_solution::FvSolution;
use outram_foam_appbuilder_lib::io::poly_mesh::read_poly_mesh;
use outram_foam_appbuilder_lib::solvers::pimple_foam::esi::esi_flux_of;
use outram_foam_appbuilder_lib::solvers::pimple_foam::{PimpleFoam, SolveRecord};
use outram_foam_basic_lib::prelude::{SolverSettings, VolScalarField};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn case_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("verification_and_validation/pimple_foam_esi_gh2148/channel")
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

fn read_residuals(name: &str) -> Vec<[f64; 4]> {
    let text = std::fs::read_to_string(case_dir().join("reference").join(name)).unwrap();
    text.lines()
        .map(|l| {
            let v: Vec<f64> = l.split_whitespace().skip(1).map(|s| s.parse().unwrap()).collect();
            [v[0], v[1], v[2], v[3]]
        })
        .collect()
}

const TIGHT: SolverSettings = SolverSettings { tolerance: 1e-14, max_iter: 10_000 };

fn build_solver(dt: f64) -> PimpleFoam {
    build_solver_ddt(dt, DdtScheme::Euler)
}

fn build_solver_ddt(dt: f64, ddt: DdtScheme) -> PimpleFoam {
    let case = case_dir();
    let mesh = read_poly_mesh(&case.join("constant/polyMesh")).expect("polyMesh");
    let control = ControlDict {
        start: StartControl::StartTime(0.0),
        stop: StopControl::EndTime(1.0),
        delta_t: dt,
        ..ControlDict::default()
    };
    let mut schemes = FvSchemes::default();
    schemes.default_div = DivScheme::GaussUpwind;
    schemes.default_laplacian = LaplacianScheme::GaussLinearOrthogonal;
    schemes.ddt = ddt;
    let mut solution = FvSolution::default();
    solution.pimple.n_outer_correctors = 1;
    solution.pimple.n_correctors = 2;
    let mut s = PimpleFoam::new(mesh.clone(), control, schemes, solution).with_solve_log();
    s.u = read_vol_vector_field_full(&case.join("0/U"), &mesh).expect("0/U");
    s.p = read_vol_scalar_field_full(&case.join("0/p"), &mesh).expect("0/p");
    s.nu = VolScalarField::uniform("nu", mesh, 0.01);
    s.u_linear_solver = TIGHT;
    s.p_linear_solver = TIGHT;
    s.apply_esi_pcg_solvers();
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

/// Run `steps` steps with the ESI step (or the legacy one), snapshotting at
/// the reference's steps.
fn run(dt: f64, steps: usize, esi: bool, at: &[usize]) -> (BTreeMap<usize, Snapshot>, Vec<SolveRecord>) {
    run_ddt(dt, DdtScheme::Euler, steps, esi, at)
}

fn run_ddt(dt: f64, ddt: DdtScheme, steps: usize, esi: bool, at: &[usize]) -> (BTreeMap<usize, Snapshot>, Vec<SolveRecord>) {
    let mut s = build_solver_ddt(dt, ddt);
    let mut snaps = BTreeMap::new();
    for step in 1..=steps {
        match esi {
            true => s.step_esi().expect("ESI step"),
            // the deprecated pre-gh:#2148 step, measured on purpose
            #[allow(deprecated)]
            false => s.step_legacy().expect("step"),
        }
        if at.contains(&step) {
            snaps.insert(step, snapshot_of(&s));
        }
    }
    (snaps, s.solve_log.take().unwrap())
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

fn check_bit_identical(dt: f64, file: &str, res: &str, steps: usize) {
    check_bit_identical_ddt(dt, DdtScheme::Euler, file, res, steps);
}

fn check_bit_identical_ddt(dt: f64, ddt: DdtScheme, file: &str, res: &str, steps: usize) {
    let up = read_reference(file, dt);
    let at: Vec<usize> = up.keys().copied().filter(|s| *s <= steps).collect();
    let up: BTreeMap<usize, Snapshot> = up.into_iter().filter(|(s, _)| *s <= steps).collect();
    let (ours, log) = run_ddt(dt, ddt, steps, true, &at);
    let (n, same, worst) = compare_all(&ours, &up);
    println!("dt {dt}: {same}/{n} bit-identical, worst {worst:e}");
    let r = read_residuals(res);
    let mut rsame = 0usize;
    for (i, row) in r.iter().take(steps).enumerate() {
        for k in 0..4 {
            let rec = &log[4 * i + k];
            assert_eq!(rec.field, ["Ux", "Uy", "p", "p"][k]);
            if rec.initial_residual.to_bits() == row[k].to_bits() {
                rsame += 1;
            } else {
                println!("step {} solve {k}: {:e} vs {:e}", i + 1, rec.initial_residual, row[k]);
            }
        }
    }
    println!("residuals: {rsame}/{} bit-identical", 4 * steps);
    assert_eq!(same, n, "fields not bit-identical (worst {worst:e})");
    assert_eq!(rsame, 4 * steps, "residuals not bit-identical");
}

/// Q1: at dt = 0.002 the ESI step is bit-identical to upstream in every
/// field value (U, p, phi inside and on the inlet and outlet) of every
/// snapshot to t = 0.2, and in every initial residual.
#[test]
fn channel_dt0002_is_bit_identical_to_pimplefoam() {
    check_bit_identical(0.002, "channel_dt0002.txt.gz", "residuals_dt0002.txt", 100);
}

/// Q5 (gh:#2148 step C2): `ddtSchemes backward` at dt = 0.002, 100 steps,
/// against `reference/channel_ch_bw_dt0002.txt.gz`. The first step uses
/// `deltaT0 = GREAT = 1e15`, as upstream.
#[test]
fn channel_backward_dt0002_is_bit_identical_to_pimplefoam() {
    check_bit_identical_ddt(0.002, DdtScheme::Backward, "channel_ch_bw_dt0002.txt.gz", "residuals_ch_bw_dt0002.txt", 100);
}

/// The ESI step refuses the Euler-only `ddtCorr` ablation (gh:#1067) with
/// backward ddt instead of ignoring it.
#[test]
fn esi_step_refuses_euler_only_ddt_corr_with_backward() {
    let mut s = build_solver_ddt(0.002, DdtScheme::Backward);
    s.ddt_corr_form = DdtCorrForm::EulerOnly;
    match s.step_esi() {
        Err(AppBuilderError::UnsupportedScheme { .. }) => {}
        other => panic!("expected UnsupportedScheme, got {other:?}"),
    }
}

/// Q3: at dt = 0.02 (gh:#1162; upstream diverges from about t = 0.3) the ESI
/// step follows upstream bit for bit to t = 0.4.
#[test]
fn channel_dt002_is_bit_identical_to_pimplefoam_while_upstream_diverges() {
    check_bit_identical(0.02, "channel_dt002.txt.gz", "residuals_dt002.txt", 20);
}

/// Q4: the legacy step (`PimpleFoam::step_legacy`, deprecated; `step` until
/// it became the ESI path, gh:#2148) against upstream at dt = 0.002.
///
/// Prediction Q4 (round-off below 1e-11 throughout) was **falsified**.
/// Measured 2026-12-19: step 1 is round-off (worst 2.0e-12 of the field
/// maximum, Uy), but from step 2 the legacy step differs by up to 2.6e-4 of
/// the field maximum (p; Ux 2.4e-4), decaying to 1.7e-6 at step 10 and
/// 2e-11 at step 100 as the flow settles. Cause, tested: the legacy
/// `fvc::ddt_corr` zeroes the `ddtCorr` coupling coefficient on every
/// boundary face, where upstream `fvcDdtPhiCoeff` zeroes it only where U
/// fixes the value, so the zeroGradient outlet loses its `rAU*ddtCorr` flux.
/// Zeroing that coefficient in the ESI step reproduces the legacy
/// differences to 1e-9 of themselves (step 2 Ux 2.44553424710e-4 against
/// 2.44553424695e-4). The coefficient matters only while `phi_old` differs
/// from `Sf.U_old` at the outlet, hence the decay. `Uz` is left out of the
/// comparison: upstream's is round-off (at most 1e-14), so a ratio to its
/// maximum measures nothing.
///
/// This test asserts the step-1 round-off only; the later difference is the
/// defect above, recorded rather than bounded (the legacy step is deprecated
/// in favour of the ESI step, gh:#2148).
#[test]
fn channel_legacy_step_against_pimplefoam() {
    let up = read_reference("channel_dt0002.txt.gz", 0.002);
    let at: Vec<usize> = up.keys().copied().collect();
    let (ours, _) = run(0.002, 100, false, &at);
    let mut by_step: BTreeMap<usize, f64> = BTreeMap::new();
    for (step, cols) in &up {
        let one: BTreeMap<usize, Snapshot> =
            [(*step, cols.iter().filter(|(k, _)| k.as_str() != "Uz").map(|(k, v)| (k.clone(), v.clone())).collect())].into();
        let (_, _, worst) = compare_all(&ours, &one);
        by_step.insert(*step, worst);
    }
    println!("legacy dt 0.002, worst per snapshot step (Uz excluded): {by_step:?}");
    // Bound: the 1e-11 round-off class of prediction Q4, not a fit.
    assert!(by_step[&1] < 1e-11, "step 1 worst {:e}", by_step[&1]);
}


/// Outside its scope the ESI step refuses with `UnsupportedScheme`, never
/// falling back: `consistent` (SIMPLEC) and `frozenFlow` are not ported.
#[test]
fn esi_step_refuses_consistent_and_frozen_flow() {

    for which in 0..2 {
        let mut s = build_solver(0.002);
        match which {
            0 => s.solution.pimple.consistent = true,
            _ => s.solution.pimple.frozen_flow = true,
        }
        match s.step_esi() {
            Err(AppBuilderError::UnsupportedScheme { .. }) => {}
            other => panic!("case {which}: expected UnsupportedScheme, got {other:?}"),
        }
    }
}
