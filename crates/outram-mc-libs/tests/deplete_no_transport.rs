// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors.

//! OpenMC's `tests/regression_tests/deplete_no_transport`, and the
//! transport-free case of `deplete_decay_only` (v0.16.0, `617d35a`), written with the Python-like API (gh:#2201). Research, education
//! and V&V only.
//!
//! # Methodology
//!
//! The same fuel, flux, `micro_xs_simple.csv`, `chain_simple.xml`, time steps
//! and normalisations as the Python test, run with `outrammc::deplete`. The
//! reference is upstream's own committed result files, dumped to text by
//! `verification_and_validation/deplete_no_transport_vs_openmc/openmc_inputs/
//! dump_reference.py`. `test_against_self`: atoms and per-atom rates within
//! upstream's 1e-14 relative. `test_against_coupled`: within upstream's own
//! tolerances of the transport-coupled results.
//!
//! # Results
//!
//! Printed by each test: how many numbers are bit-identical and the worst
//! relative difference. See the README beside the reference files.
#![cfg(feature = "std")]

use outram_mc_libs::outrammc::deplete::ChainXml as DepletionChainXml;
use outram_mc_libs::outrammc::{self, deplete};
use uom::si::f64::{Power, Time, Volume};
use uom::si::power::watt;
use uom::si::time::{day, hour, second};
use uom::si::volume::cubic_centimeter;

const FLUX: f64 = 1164719970082145.0;

fn file(path: &str) -> String {
    let full = format!("{}/verification_and_validation/deplete_no_transport_vs_openmc/{path}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read_to_string(&full) {
        Ok(text) => text,
        Err(e) => panic!("{full}: {e}"),
    }
}

fn number(text: &str) -> f64 {
    match text.parse() {
        Ok(v) => v,
        Err(e) => panic!("{text}: {e}"),
    }
}

fn volume() -> f64 {
    core::f64::consts::PI * 0.42 * 0.42
}

fn operator(mode: deplete::NormalizationMode) -> deplete::IndependentOperator {
    let xml = match DepletionChainXml::parse(&file("openmc_inputs/chain_simple.xml")) {
        Ok(xml) => xml,
        Err(e) => panic!("chain: {e}"),
    };
    let chain = match deplete::Chain::from_chain_xml(&xml, 0.0253) {
        Ok(chain) => chain,
        Err(e) => panic!("chain: {e}"),
    };
    let micro = match deplete::MicroXS::from_csv(&file("openmc_inputs/micro_xs_simple.csv")) {
        Ok(micro) => micro,
        Err(e) => panic!("{e}"),
    };
    let mut fuel = outrammc::Material::new("1").volume(Volume::new::<cubic_centimeter>(volume()));
    for line in file("openmc_reference/fuel_densities.tsv").lines() {
        let Some((nuclide, density)) = line.split_once('\t') else { panic!("{line}") };
        fuel = fuel.add_nuclide(nuclide, number(density));
    }
    match deplete::IndependentOperator::new(&[fuel], vec![vec![FLUX * volume()]], vec![micro], chain) {
        Ok(op) => op.normalization_mode(mode),
        Err(e) => panic!("{e}"),
    }
}

/// Compare `results` with a reference file; `atom_tol` and `rate_tol` are
/// relative.
fn compare(name: &str, results: &deplete::Results, atom_tol: f64, rate_tol: f64) {
    let (mut compared, mut identical, mut worst_atoms, mut worst_rate) = (0, 0, 0.0f64, 0.0f64);
    let mut check = |ours: f64, theirs: f64, worst: &mut f64| {
        compared += 1;
        if ours.to_bits() == theirs.to_bits() {
            identical += 1;
        } else if theirs != 0.0 {
            *worst = worst.max(((ours - theirs) / theirs).abs());
        } else {
            *worst = f64::INFINITY;
        }
    };
    for line in file(&format!("openmc_reference/{name}.tsv")).lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.as_slice() {
            ["atoms", step, time, nuclide, value] => {
                let (times, atoms) = match results.get_atoms("1", nuclide) {
                    Ok(series) => series,
                    Err(e) => panic!("{e}"),
                };
                let i = number(step) as usize;
                assert_eq!(times[i], number(time));
                check(atoms[i], number(value), &mut worst_atoms);
            }
            ["rate", step, nuclide, reaction, value] => {
                let rates = match results.get_rates_per_atom("1", nuclide) {
                    Ok(rates) => rates,
                    Err(e) => panic!("{e}"),
                };
                let r = rates[number(step) as usize];
                let ours = if *reaction == "fission" { r.fission } else { r.gamma };
                check(ours, number(value), &mut worst_rate);
            }
            _ => panic!("bad line {line}"),
        }
    }
    println!("{name}: {identical} of {compared} bit-identical; worst atoms {worst_atoms:e}, worst rate {worst_rate:e}");
    assert!(compared >= 36, "{name}: only {compared} numbers");
    assert!(worst_atoms <= atom_tol, "{name}: atoms differ by {worst_atoms:e}");
    assert!(worst_rate <= rate_tol, "{name}: rates differ by {worst_rate:e}");
}

fn run(op: deplete::IndependentOperator, step: Time) -> deplete::Depletion {
    deplete::PredictorIntegrator(op, &[step])
}

/// `test_against_self`, both normalisations.
#[test]
fn matches_upstreams_independent_results() {
    let dt = Time::new::<second>(360.0);
    let by_rate = run(operator(deplete::NormalizationMode::SourceRate), dt).source_rates(1.0).integrate();
    let by_power = run(operator(deplete::NormalizationMode::FissionQ), dt).power(Power::new::<watt>(174.0)).integrate();
    match (by_rate, by_power) {
        (Ok(by_rate), Ok(by_power)) => {
            compare("source_rate", &by_rate, 1e-14, 1e-14);
            compare("fission_q", &by_power, 1e-14, 1e-14);
        }
        (a, b) => panic!("{:?} {:?}", a.err(), b.err()),
    }
}

/// `test_against_coupled`, all four step lengths, upstream's tolerances.
#[test]
fn is_close_to_upstreams_coupled_results() {
    for (name, step, atom_tol, rate_tol) in [
        ("coupled_minutes", Time::new::<second>(360.0), 2.0e-3, 3.0e-2),
        ("coupled_hours", Time::new::<hour>(4.0), 2.0e-3, 6.0e-2),
        ("coupled_days", Time::new::<day>(5.0), 2.0e-3, 5.0e-2),
        ("coupled_months", Time::new::<day>(100.0), 4.0e-3, 9.0e-2),
    ] {
        let results = run(operator(deplete::NormalizationMode::FissionQ), step).power(Power::new::<watt>(174.0)).integrate();
        match results {
            Ok(results) => compare(name, &results, atom_tol, rate_tol),
            Err(e) => panic!("{name}: {e}"),
        }
    }
}

/// `deplete_decay_only`, `operator_type="independent"`: `power=0`, two steps of
/// one half-life each, upstream's own assertions at its 1e-14. The coupled
/// operator case is [`coupled_decay_only_halves_the_metastables`].
#[test]
fn decay_only_halves_the_metastables() {
    let xml = match DepletionChainXml::parse(&file("openmc_inputs/chain_simple_decay.xml")) {
        Ok(xml) => xml,
        Err(e) => panic!("chain: {e}"),
    };
    let chain = match deplete::Chain::from_chain_xml(&xml, 0.0253) {
        Ok(chain) => chain,
        Err(e) => panic!("chain: {e}"),
    };
    let micro = match deplete::MicroXS::from_csv(&file("openmc_inputs/micro_xs_simple.csv")) {
        Ok(micro) => micro,
        Err(e) => panic!("{e}"),
    };
    let fuel = outrammc::Material::new("1")
        .add_nuclide("Xe135_m1", 1.0e-3)
        .add_nuclide("Cs135_m1", 1.0e-3)
        .volume(Volume::new::<cubic_centimeter>(volume()));
    let op = match deplete::IndependentOperator::new(&[fuel], vec![vec![1e15]], vec![micro], chain) {
        Ok(op) => op,
        Err(e) => panic!("{e}"),
    };
    // One Xe135_m1 half-life, then one Cs135_m1 half-life.
    let dt = [Time::new::<second>(917.4), Time::new::<second>(2262.6)];
    let results = match deplete::PredictorIntegrator(op, &dt).power(Power::new::<watt>(0.0)).integrate() {
        Ok(results) => results,
        Err(e) => panic!("{e}"),
    };
    let atoms = |nuclide: &str| match results.get_atoms("1", nuclide) {
        Ok((_, atoms)) => atoms,
        Err(e) => panic!("{e}"),
    };
    let same = |a: f64, b: f64| assert!(((a - b) / b).abs() <= 1.0e-14, "{a:e} != {b:e}");
    let (xe_m, xe, cs_m, cs) = (atoms("Xe135_m1"), atoms("Xe135"), atoms("Cs135_m1"), atoms("Cs135"));
    same(xe_m[0], xe_m[1] * 2.0);
    same(xe[1], xe_m[1]);
    same(cs_m[0], cs_m[2] * 2.0);
    same(cs[2], cs_m[2]);
}

/// `deplete_decay_only`, `operator_type="coupled"`: the same two steps at
/// `power=0` through `CoupledOperator`, which then runs no transport and
/// loads no cross sections. Upstream's four assertions at its 1e-14 (they
/// compare the run with itself, so the initial composition is free).
///
/// **Result (2026-12-24):** all four hold.
#[test]
fn coupled_decay_only_halves_the_metastables() {
    use outram_mc_libs::outrammc::deplete::Chain as DepletionChain;
    use outram_mc_libs::outrammc::deplete::{ChainNuclideData, CoupledNormalization, CoupledOperator};
    use outram_mc_libs::outrammc::{cm, BoundaryType::Reflective, Cell, Geometry, Position, SourceBox, Universe};
    use outram_mc_libs::outrammc::deplete::abc::{DepletionIntegrator, Integrator};
    use outram_mc_libs::outrammc::deplete::cram::IPFCramSolver as CramSolver;

    let fuel = outrammc::Material::new("uo2").add_nuclide("U235", 1.0e-3).add_nuclide("Xe135_m1", 1.0e-3).add_nuclide("Cs135_m1", 1.0e-3);
    // The geometry is never tracked: any closed one will do.
    let pin = outrammc::ZCylinder(cm(0.42)).boundary_type(Reflective);
    let root = Universe::new(vec![Cell::new(&fuel, -&pin)]);
    let source = SourceBox { lower: Position::default(), upper: Position::default() };
    let model = outrammc::Model::new(Geometry::from_universe(root), outrammc::Settings::from_keff(&outrammc::lib::KeffSettings::new(1000, 5, 5), source));
    let (geometry, materials) = model.parts();

    let chain = match DepletionChain::from_chain_xml_file(
        std::path::Path::new(&format!("{}/verification_and_validation/deplete_no_transport_vs_openmc/openmc_inputs/chain_simple_decay.xml", env!("CARGO_MANIFEST_DIR"))),
        0.0253,
    ) {
        Ok(chain) => chain,
        Err(e) => panic!("chain: {e}"),
    };
    let names: Vec<String> = chain.nuclide_names().iter().map(|s| (*s).to_owned()).collect();
    let n0: Vec<f64> = names.iter().map(|n| if n == "Xe135_m1" || n == "Cs135_m1" { 1.0e-3 * 1.0e24 * volume() } else { 0.0 }).collect();
    let data = vec![ChainNuclideData::default(); names.len()];
    let mut op = match CoupledOperator::new(
        std::sync::Arc::new(geometry.clone()),
        std::sync::Arc::new(Vec::new()),
        materials.to_vec(),
        source,
        outrammc::lib::KeffSettings::new(1000, 5, 5),
        vec![0],
        vec![volume()],
        chain,
        data,
        vec![1.0e-5, 2.0e7],
        CoupledNormalization::FissionQ,
    ) {
        Ok(op) => op,
        Err(e) => panic!("{e}"),
    };
    let mut integrator = match DepletionIntegrator::new(Integrator::Predictor, CramSolver::Cram48, vec![917.4, 2262.6], vec![0.0; 2]) {
        Ok(integrator) => integrator,
        Err(e) => panic!("{e}"),
    };
    let records = match integrator.integrate(&mut op, vec![n0], true) {
        Ok(records) => records,
        Err(e) => panic!("{e:?}"),
    };
    assert_eq!(op.calls, 0, "no transport at zero power");
    let atoms = |nuclide: &str| match names.iter().position(|n| n == nuclide) {
        Some(j) => records.iter().map(|r| r.n[0][j]).collect::<Vec<f64>>(),
        None => panic!("{nuclide} not in the chain"),
    };
    let same = |a: f64, b: f64| assert!(((a - b) / b).abs() <= 1.0e-14, "{a:e} != {b:e}");
    let (xe_m, xe, cs_m, cs) = (atoms("Xe135_m1"), atoms("Xe135"), atoms("Cs135_m1"), atoms("Cs135"));
    same(xe_m[0], xe_m[1] * 2.0);
    same(xe[1], xe_m[1]);
    same(cs_m[0], cs_m[2] * 2.0);
    same(cs[2], cs_m[2]);
}
