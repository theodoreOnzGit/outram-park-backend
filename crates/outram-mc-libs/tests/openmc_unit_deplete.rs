// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors.
//
// Ported from OpenMC v0.16.0 (617d35a), MIT licence:
// tests/unit_tests/test_deplete_cram.py, test_deplete_integrator.py,
// test_deplete_decay.py and tests/dummy_operator.py.

//! OpenMC's depletion unit tests on the Python-like `outrammc.deplete` API
//! (gh:#2201). Research, education and V&V only.
//!
//! Methodology: each test is upstream's, with its inputs and reference values.
//! `pytest.approx` is relative 1e-6 (absolute 1e-12), as there; where upstream
//! asks for bit equality or a tighter bound, so do we.
//!
//! Results, 2026-12-24: all pass.
//!
//! Upstream tests in these files that are not ported, because the class they
//! test is not: `test_results_save*` (the `depletion_results.h5` writer),
//! `test_timesteps` (the `MWd/kg` and per-step unit strings; timesteps here are
//! `uom` times), and the parts of `test_bad_integrator_inputs` that check
//! Python types.
#![cfg(feature = "std")]

use njoy_outram_park_fork::hdf5::depletion_chain_xml::DepletionChainXml;
use outram_mc_libs::outrammc::{self, deplete};
use deplete::abc::{AverageRates, DepSystemSolver, DepletionIntegrator, DepletionMatrix, Integrator, Keff, SolverResult, TransportOperator};
use deplete::cram::{IPFCramSolver, CRAM16, CRAM48};
use uom::si::f64::{Time, Volume};
use uom::si::time::{day, second};
use uom::si::volume::cubic_centimeter;

#[track_caller]
fn approx(ours: f64, expected: f64) {
    let bound = (1e-6 * expected.abs()).max(1e-12);
    assert!((ours - expected).abs() <= bound, "{ours} != {expected}");
}

fn matrix() -> DepletionMatrix {
    let mut a = DepletionMatrix::zeros(2);
    for (i, j, v) in [(0, 0, -1.0), (1, 0, -2.0), (1, 1, -3.0)] {
        a.set(i, j, v).expect("in range: a 2x2 matrix");
    }
    a
}

fn solve(solver: IPFCramSolver, x: &[f64], dt: f64, substeps: usize) -> Vec<f64> {
    match solver.solve(&matrix(), x, dt, substeps) {
        Ok(z) => z,
        Err(e) => panic!("CRAM: {e:?}"),
    }
}

/// `test_CRAM16` and `test_CRAM48`: against Mathematica.
#[test]
fn cram16_and_cram48_match_mathematica() {
    for z in [CRAM16(&matrix(), &[1.0, 1.0], 0.1), CRAM48(&matrix(), &[1.0, 1.0], 0.1)] {
        approx(z[0], 0.904837418035960);
        approx(z[1], 0.576799023327476);
    }
}

/// `test_substeps1_matches_original`: bit for bit.
#[test]
fn one_substep_is_the_plain_solve() {
    assert_eq!(solve(IPFCramSolver::Cram48, &[1.0, 1.0], 0.1, 1), CRAM48(&matrix(), &[1.0, 1.0], 0.1));
}

/// `test_substeps2_matches_two_half_steps`.
#[test]
fn two_substeps_are_two_half_steps() {
    let half = CRAM48(&matrix(), &[1.0, 1.0], 0.5);
    let two = CRAM48(&matrix(), &half, 0.5);
    let sub = solve(IPFCramSolver::Cram48, &[1.0, 1.0], 1.0, 2);
    for (s, t) in sub.iter().zip(&two) {
        assert!((s - t).abs() <= 1e-12 * t.abs(), "{s} != {t}");
    }
}

/// `test_invalid_substeps` (a negative count has no `usize`).
#[test]
fn zero_substeps_are_refused() {
    assert!(IPFCramSolver::Cram48.solve(&matrix(), &[1.0, 1.0], 0.1, 0).is_err());
}

/// `test_substeps_self_convergence`.
#[test]
fn more_substeps_converge_on_the_reference() {
    let norm = |v: &[f64]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let reference = solve(IPFCramSolver::Cram16, &[1.0, 1.0], 50.0, 128);
    let mut previous = f64::INFINITY;
    for substeps in [1, 2, 4, 8, 16] {
        let n = solve(IPFCramSolver::Cram16, &[1.0, 1.0], 50.0, substeps);
        let diff: Vec<f64> = n.iter().zip(&reference).map(|(a, b)| a - b).collect();
        let err = norm(&diff) / norm(&reference);
        assert!(err < previous, "substeps={substeps}: {err:e} not below {previous:e}");
        previous = err;
    }
}

// ---------------------------------------------------------------------------
// dummy_operator.py
// ---------------------------------------------------------------------------

/// The dummy operator's reaction rates: `rates[0, 0]` and `rates[1, 0]`.
#[derive(Debug, Clone, PartialEq)]
struct Rates([f64; 2]);

impl AverageRates for Rates {
    fn weighted_sum(a: f64, x: &Self, b: f64, y: &Self) -> Self {
        Rates([a * x.0[0] + b * y.0[0], a * x.0[1] + b * y.0[1]])
    }
}

/// `y1' = sin(y2) y1 + cos(y1) y2`, `y2' = -cos(y2) y1 + sin(y1) y2`.
struct DummyOperator;

impl TransportOperator for DummyOperator {
    type Rates = Rates;
    type Error = core::convert::Infallible;

    fn evaluate(&mut self, n: &[Vec<f64>], _source_rate: f64) -> Result<deplete::OperatorResult<Rates>, Self::Error> {
        Ok(deplete::OperatorResult { k: Keff { value: 0.0, std_dev: 0.0 }, rates: Rates([n[0][0], n[0][1]]) })
    }

    fn form_matrix(&self, rates: &Rates, _material: usize) -> Result<DepletionMatrix, Self::Error> {
        let [y1, y2] = rates.0;
        let mut a = DepletionMatrix::zeros(2);
        for (i, j, v) in [(0, 0, y2.sin()), (0, 1, y1.cos()), (1, 0, -y2.cos()), (1, 1, y1.sin())] {
            a.set(i, j, v).expect("in range: a 2x2 matrix");
        }
        Ok(a)
    }
}

fn integrator<S: DepSystemSolver>(method: Integrator, solver: S, steps: usize) -> DepletionIntegrator<S, Rates> {
    match DepletionIntegrator::new(method, solver, vec![0.75; steps], vec![1.0; steps]) {
        Ok(i) => i,
        Err(e) => panic!("{e:?}"),
    }
}

/// `test_integrator[...]`: the eight schemes on two 0.75 s steps.
#[test]
fn the_eight_integrators_give_openmc_s_dummy_operator_values() {
    let cases: [(Integrator, [f64; 3], [f64; 3]); 8] = [
        (Integrator::Predictor, [1.0, 2.46847546272295, 4.11525874568034], [1.0, 0.986431226850467, 0.0]),
        (Integrator::CeCm, [1.0, 1.86872629872102, 2.18097439443550], [1.0, 1.395525772416039, 2.69429754646747]),
        (Integrator::Cf4, [1.0, 2.06101629, 2.57241318], [1.0, 1.37783588, 2.63731630]),
        (Integrator::EpcRk4, [1.0, 2.01978516, 2.05246421], [1.0, 1.42038037, 3.06177191]),
        (Integrator::CeLi, [1.0, 1.82078767, 2.68441779], [1.0, 0.97122898, 0.05125966]),
        (Integrator::SiCeLi, [1.0, 2.03325094, 2.69291933], [1.0, 1.16826254, 0.37907772]),
        (Integrator::LeQi, [1.0, 1.82078767, 2.74526197], [1.0, 0.97122898, 0.23339915]),
        (Integrator::SiLeQi, [1.0, 2.03325094, 2.92711288], [1.0, 1.16826254, 0.53753236]),
    ];
    for (method, atoms_1, atoms_2) in cases {
        let mut scheme = integrator(method, IPFCramSolver::Cram48, 2);
        let records = match scheme.integrate(&mut DummyOperator, vec![vec![1.0, 1.0]], true) {
            Ok(records) => records,
            Err(e) => panic!("{method:?}: {e:?}"),
        };
        let times: Vec<f64> = records.iter().map(|r| r.time[0]).collect();
        assert_eq!(times, [0.0, 0.75, 1.5], "{method:?}");
        for (i, record) in records.iter().enumerate() {
            approx(record.n[0][0], atoms_1[i]);
            approx(record.n[0][1], atoms_2[i]);
        }
    }
}

/// `mock_good_solver`, `mock_good_solver_substeps` and
/// `mock_unsupported_substeps_solver`.
enum Mock {
    Copy,
    AddSubsteps,
    NoSubsteps,
}

impl DepSystemSolver for Mock {
    fn solve(&self, _a: &DepletionMatrix, n0: &[f64], _dt: f64, substeps: usize) -> SolverResult<Vec<f64>> {
        match self {
            Mock::Copy => Ok(n0.to_vec()),
            Mock::AddSubsteps => Ok(n0.iter().map(|n| n + substeps as f64).collect()),
            Mock::NoSubsteps if substeps > 1 => CustomSolverError::refuse(),
            Mock::NoSubsteps => Ok(n0.to_vec()),
        }
    }
}

struct CustomSolverError;

impl CustomSolverError {
    /// A real solver error, standing for upstream's `NotImplementedError`.
    fn refuse() -> SolverResult<Vec<f64>> {
        IPFCramSolver::Cram48.solve(&matrix(), &[1.0], 1.0, 0)
    }
}

fn one_predictor_step(solver: Mock, substeps: usize) -> Result<Vec<f64>, String> {
    let mut scheme = integrator(Integrator::Predictor, solver, 1);
    scheme.substeps = substeps;
    match scheme.integrate(&mut DummyOperator, vec![vec![1.0, 1.0]], true) {
        Ok(records) => Ok(records[1].n[0].clone()),
        Err(e) => Err(format!("{e:?}")),
    }
}

/// `test_custom_solver_with_default_substeps`,
/// `test_substep_aware_custom_solver_receives_substeps` and
/// `test_custom_solver_propagates_substeps_error`.
#[test]
fn a_custom_solver_is_used_and_receives_the_substeps() {
    assert_eq!(one_predictor_step(Mock::Copy, 1), Ok(vec![1.0, 1.0]));
    assert_eq!(one_predictor_step(Mock::AddSubsteps, 3), Ok(vec![4.0, 4.0]));
    assert!(one_predictor_step(Mock::NoSubsteps, 2).is_err());
}

/// `test_bad_integrator_inputs`: as many source rates as time steps, and at
/// least one substep.
#[test]
fn bad_integrator_inputs_are_refused() {
    assert!(DepletionIntegrator::<IPFCramSolver, Rates>::new(Integrator::Predictor, IPFCramSolver::Cram48, vec![1.0], vec![1.0, 2.0]).is_err());
    let mut scheme = integrator(Integrator::Predictor, IPFCramSolver::Cram48, 1);
    scheme.substeps = 0;
    assert!(scheme.integrate(&mut DummyOperator, vec![vec![1.0, 1.0]], true).is_err());
}

// ---------------------------------------------------------------------------
// test_deplete_decay.py
// ---------------------------------------------------------------------------

fn chain(text: &str) -> deplete::Chain {
    let xml = match DepletionChainXml::parse(text) {
        Ok(xml) => xml,
        Err(e) => panic!("chain: {e}"),
    };
    match deplete::Chain::from_chain_xml(&xml, 0.0253) {
        Ok(chain) => chain,
        Err(e) => panic!("chain: {e}"),
    }
}

fn no_cross_sections() -> deplete::MicroXS {
    match deplete::MicroXS::from_csv("nuclides,reactions,groups,xs\n") {
        Ok(micro) => micro,
        Err(e) => panic!("{e}"),
    }
}

/// `test_deplete_decay_products`: Li5 decays into H1 and He4.
#[test]
fn decay_products_are_made() {
    let chain = chain(
        r#"<depletion_chain>
  <nuclide name="H1" reactions="0"/>
  <nuclide name="He4" reactions="0"/>
  <nuclide name="Li5" half_life="3.06868e-22" decay_modes="1" decay_energy="1965000.0" reactions="0">
    <decay type="alpha" target="H1" branching_ratio="1.0"/>
  </nuclide>
</depletion_chain>"#,
    );
    // 1e24 atoms of Li5: 1 atom/b-cm in 1 cm3.
    let material = outrammc::Material::new("1").volume(Volume::new::<cubic_centimeter>(1.0)).add_nuclide("Li5", 1.0);
    let op = match deplete::IndependentOperator::new(&[material], vec![vec![0.0]], vec![no_cross_sections()], chain) {
        Ok(op) => op.normalization_mode(deplete::NormalizationMode::SourceRate),
        Err(e) => panic!("{e}"),
    };
    let results = match deplete::PredictorIntegrator(op, &[Time::new::<day>(1.0)]).source_rates(0.0).integrate() {
        Ok(results) => results,
        Err(e) => panic!("{e}"),
    };
    for nuclide in ["H1", "He4"] {
        match results.get_atoms("1", nuclide) {
            Ok((_, atoms)) => approx(atoms[1], 1e24),
            Err(e) => panic!("{e}"),
        }
    }
}

/// `test_deplete_decay_step_fissionable`: zero power with a fissionable
/// material computes no power, and U238 does not decay in this chain.
#[test]
fn a_zero_power_step_on_fissionable_material_changes_nothing() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../upstream/openmc/tests/chain_simple.xml");
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => panic!("{path}: {e}"),
    };
    // 1 g/cc of pure U238 in 10 cm3.
    let density = 0.602214076 / 238.05078826;
    let material = outrammc::Material::new("I do not decay.").volume(Volume::new::<cubic_centimeter>(10.0)).add_nuclide("U238", density);
    let op = match deplete::IndependentOperator::new(&[material], vec![vec![1.0]], vec![no_cross_sections()], chain(&text)) {
        Ok(op) => op,
        Err(e) => panic!("{e}"),
    };
    let results = match deplete::PredictorIntegrator(op, &[Time::new::<second>(1.0)]).source_rates(0.0).integrate() {
        Ok(results) => results,
        Err(e) => panic!("{e}"),
    };
    match results.get_atoms("I do not decay.", "U238") {
        Ok((_, atoms)) => approx(atoms[1], density * 1e24 * 10.0),
        Err(e) => panic!("{e}"),
    }
}
