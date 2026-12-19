// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors

//! `PimpleFoam` against OpenFOAM.com (ESI) v2506 `pimpleFoam` on the
//! lid-driven cavity, per cell (gh:#1363).
//!
//! # Method
//! `verification_and_validation/upstream_openfoam_gh1363/cavity_esi/` holds
//! the case: the gh:#1363 cavity mesh (20 x 20 x 1, read from `../cavity`),
//! nu = 0.01, dt = 0.005, 100 steps, Euler, `Gauss linear` convection,
//! `Gauss linear orthogonal` Laplacian, laminar `Stokes`, PIMPLE with one
//! outer and two pressure correctors, `U` `smoothSolver`/`symGaussSeidel`
//! and `p` `PCG`/`DIC`, both at tolerance 1e-14, `relTol 0`, `maxIter 10000`.
//! The committed reference (`reference/`) is U, p and phi per cell at steps
//! 1, 2, 5, 10, 25, 50 and 100 at 17 significant digits (round-trips) and the
//! initial residual of every linear solve, written by the real v2506
//! `pimpleFoam` built here; `scripts/run_cavity_esi.sh` regenerates them.
//! Predictions were written before any run (`cavity_esi/PREDICTIONS.md`).
//!
//! Two forms of the port run the same case:
//! - [`PimpleFoam::step_esi`], the ESI-order step: **bit-identical** in every
//!   value of every snapshot, and every one of the 400 initial residuals;
//! - ~~[`PimpleFoam::step`], the solver's ordinary step~~ **CHANGED
//!   2026-12-19** (gh:#2148: `step` is now the ESI path):
//!   `PimpleFoam::step_legacy`, the pre-gh:#2148 step: the same equations,
//!   rounding differently (matrix assembly with boundary terms folded in,
//!   forward Gauss-Seidel on all three components, PCG stopped on an L2
//!   test); bounded at round-off.
//!
//! # Results (2026-12-19, release, x86_64)
//! See `verification_and_validation/pimple_foam_vs_openfoam.md`, section
//! "ESI v2506 pimpleFoam".

// Reads OpenFOAM case files: `std` only (gh:#1633).
#![cfg(feature = "std")]
use miniz_oxide::inflate::decompress_to_vec;
use outram_foam_appbuilder_lib::io::control_dict::{ControlDict, StartControl, StopControl};
use outram_foam_appbuilder_lib::io::field_reader::{
    read_vol_scalar_field_full, read_vol_vector_field_full,
};
use outram_foam_appbuilder_lib::io::fv_schemes::{DivScheme, FvSchemes, LaplacianScheme};
use outram_foam_appbuilder_lib::io::fv_solution::FvSolution;
use outram_foam_appbuilder_lib::io::poly_mesh::read_poly_mesh;
use outram_foam_appbuilder_lib::solvers::pimple_foam::{PimpleFoam, SolveRecord};
use outram_foam_basic_lib::prelude::{SolverSettings, VolScalarField};
use std::collections::BTreeMap;
use std::path::PathBuf;

const SNAPSHOT_STEPS: [usize; 7] = [1, 2, 5, 10, 25, 50, 100];

fn case_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/upstream_openfoam_gh1363/cavity_esi")
}

fn gunzip(path: &PathBuf) -> String {
    let bytes = std::fs::read(path).expect("read reference");
    // gzip written with `-n`: 10-byte header, 8-byte trailer.
    let raw = decompress_to_vec(&bytes[10..bytes.len() - 8]).expect("inflate");
    String::from_utf8(raw).expect("utf8")
}

/// Upstream U (x, y, z) and p per cell at one snapshot.
struct Snapshot {
    u: Vec<[f64; 3]>,
    p: Vec<f64>,
    phi: Vec<f64>,
}

fn read_reference() -> BTreeMap<usize, Snapshot> {
    let text = gunzip(&case_dir().join("reference/cavity_esi_pimpleFoam.txt.gz"));
    let mut out = BTreeMap::new();
    let mut cur: Option<Snapshot> = None;
    let mut step = 0usize;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("#time") => {
                if let Some(s) = cur.take() {
                    out.insert(step, s);
                }
                let t: f64 = it.next().unwrap().parse().unwrap();
                step = (t / 0.005).round() as usize;
                cur = Some(Snapshot { u: Vec::new(), p: Vec::new(), phi: Vec::new() });
            }
            Some("U") => {
                let v: Vec<f64> = it.map(|s| s.parse().unwrap()).collect();
                cur.as_mut().unwrap().u.push([v[0], v[1], v[2]]);
            }
            Some("p") => cur.as_mut().unwrap().p.push(it.next().unwrap().parse().unwrap()),
            Some("phi") => cur.as_mut().unwrap().phi.push(it.next().unwrap().parse().unwrap()),
            _ => {}
        }
    }
    if let Some(s) = cur.take() {
        out.insert(step, s);
    }
    out
}

/// Upstream initial residuals per step: (Ux, Uy, p corrector 1, p corrector 2).
fn read_residuals() -> Vec<[f64; 4]> {
    let text = std::fs::read_to_string(case_dir().join("reference/residuals.txt")).unwrap();
    text.lines()
        .map(|l| {
            let v: Vec<f64> = l.split_whitespace().skip(1).map(|s| s.parse().unwrap()).collect();
            [v[0], v[1], v[2], v[3]]
        })
        .collect()
}

/// The upstream fvSolution: tolerance 1e-14, `maxIter 10000`.
const TIGHT: SolverSettings = SolverSettings { tolerance: 1e-14, max_iter: 10_000 };

/// Build the cavity solver as the upstream case defines it (laminar, with the
/// explicit `dev2(T(grad U))` stress term, the default).
fn build_solver() -> PimpleFoam {
    let case = case_dir();
    let mesh = read_poly_mesh(&case.join("../cavity/constant/polyMesh")).expect("polyMesh");
    let control = ControlDict {
        start: StartControl::StartTime(0.0),
        stop: StopControl::EndTime(0.5),
        delta_t: 0.005,
        ..ControlDict::default()
    };
    let mut schemes = FvSchemes::default();
    schemes.default_div = DivScheme::GaussLinear;
    schemes.default_laplacian = LaplacianScheme::GaussLinearOrthogonal;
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
    s
}

/// Comparison of one field: bit-identical count, worst |difference| over the
/// upstream field's max |value|, and worst per-cell relative difference over
/// cells where the upstream value is above 1e-6 of the field max.
#[derive(Debug, Clone, Copy)]
struct Cmp {
    identical: usize,
    worst_vs_max: f64,
    worst_cell_rel: f64,
}

fn compare(port: &[f64], up: &[f64]) -> Cmp {
    let max = up.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    let mut c = Cmp { identical: 0, worst_vs_max: 0.0, worst_cell_rel: 0.0 };
    for (a, b) in port.iter().zip(up) {
        if a.to_bits() == b.to_bits() {
            c.identical += 1;
        }
        let d = (a - b).abs();
        c.worst_vs_max = c.worst_vs_max.max(d / max);
        if b.abs() > 1e-6 * max {
            c.worst_cell_rel = c.worst_cell_rel.max(d / b.abs());
        }
    }
    c
}

struct Run {
    snaps: BTreeMap<usize, (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>)>,
    log: Vec<SolveRecord>,
}

fn run_port(esi: bool) -> Run {
    let mut s = build_solver();
    let mut snaps = BTreeMap::new();
    for step in 1..=100 {
        if esi {
            s.step_esi().expect("ESI step");
        } else {
            // the deprecated pre-gh:#2148 step, measured on purpose
            #[allow(deprecated)]
            s.step_legacy().expect("step");
        }
        if SNAPSHOT_STEPS.contains(&step) {
            let ux = s.u.internal.iter().map(|v| v.x).collect();
            let uy = s.u.internal.iter().map(|v| v.y).collect();
            let uz = s.u.internal.iter().map(|v| v.z).collect();
            let p = s.p.internal.iter().copied().collect();
            let phi = s.phi.internal.iter().copied().collect();
            snaps.insert(step, (ux, uy, uz, p, phi));
        }
    }
    Run { snaps, log: s.solve_log.take().unwrap() }
}

fn reference_columns(up: &Snapshot) -> [Vec<f64>; 5] {
    [
        up.u.iter().map(|v| v[0]).collect(),
        up.u.iter().map(|v| v[1]).collect(),
        up.u.iter().map(|v| v[2]).collect(),
        up.p.clone(),
        up.phi.clone(),
    ]
}

/// The ESI-order step reproduces upstream bit for bit: Ux, Uy, Uz, p and phi
/// in every cell (face) of every snapshot.
///
/// Prediction P3 (`PREDICTIONS.md`): bit-identity reachable once the
/// smoother, the ddtCorr order and every assembled coefficient follow
/// upstream; held. Measured 2026-12-19: 7 snapshots x (3 x 400 + 400 + 760)
/// = 16 520 values, all bit-identical (Uz is exactly 0 on both sides: the
/// empty direction is not solved).
#[test]
fn esi_step_is_bit_identical_to_pimplefoam() {
    let reference = read_reference();
    let run = run_port(true);
    let mut checked = 0usize;
    for (step, up) in &reference {
        let (ux, uy, uz, p, phi) = &run.snaps[step];
        let ours = [ux, uy, uz, p, phi];
        for (k, (a, b)) in ours.iter().zip(reference_columns(up).iter()).enumerate() {
            assert_eq!(a.len(), b.len(), "step {step} column {k}");
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                assert_eq!(x.to_bits(), y.to_bits(), "step {step} column {k} index {i}: {x:e} vs {y:e}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 7 * (3 * 400 + 400 + 760));
}

/// Every initial residual the ESI-order step computes is the one upstream's
/// log prints (Ux, Uy, p corrector 1, p corrector 2; 100 steps, 400 values).
#[test]
fn esi_step_initial_residuals_are_upstreams() {
    let up = read_residuals();
    assert_eq!(up.len(), 100);
    let run = run_port(true);
    assert_eq!(run.log.len(), 400);
    for (i, row) in up.iter().enumerate() {
        for k in 0..4 {
            let r = &run.log[4 * i + k];
            assert_eq!(r.field, ["Ux", "Uy", "p", "p"][k]);
            assert_eq!(r.initial_residual.to_bits(), row[k].to_bits(), "step {} solve {k}: {:e} vs {:e}", i + 1, r.initial_residual, row[k]);
        }
    }
}

/// The pre-gh:#2148 step (`step_legacy`, deprecated; until 2026-12-19 the
/// solver's ordinary `step`) against the same reference: round-off, not
/// bit-identical.
///
/// Prediction P1 (before the explicit stress term existed in the port):
/// 1e-4..1e-2 of the field maximum. Measured 2026-12-19: **8.3e-2** at step 2
/// (Uy), larger than predicted. With the term (now the default) the worst over
/// all quantities and steps is pinned below; prediction P2 (round-off, not
/// bit-identical) held.
#[test]
fn ordinary_step_against_pimplefoam_is_round_off() {
    let reference = read_reference();
    let run = run_port(false);
    let mut worst = 0.0_f64;
    for (step, up) in &reference {
        let (ux, uy, _uz, p, phi) = &run.snaps[step];
        let cols = reference_columns(up);
        for (name, a, b) in [("Ux", ux, &cols[0]), ("Uy", uy, &cols[1]), ("p", p, &cols[3]), ("phi", phi, &cols[4])] {
            let c = compare(a, b);
            println!("step {step:3} {name:3} {c:?}");
            worst = worst.max(c.worst_vs_max);
        }
    }
    println!("worst over all quantities and steps: {worst:e}");
    // Bound (2026-12-19): measured worst 5.774039010689655e-13 of the field
    // maximum over 100 steps; the bound is the 1e-12 round-off class, not a
    // fit to that number.
    assert!(worst < 1e-12, "worst {worst:e}");
}
