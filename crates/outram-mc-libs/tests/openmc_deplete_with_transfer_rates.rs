// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors.

//! OpenMC's `tests/regression_tests/deplete_with_transfer_rates` (v0.16.0,
//! `617d35a`), all twelve parametrisations, with the Python-like API
//! (gh:#2201). Research, education and V&V only.
//!
//! **Methodology.** A fuel sphere in water, both depletable, 150 particles, 10
//! active batches, one 1-day Predictor/CRAM48 step on `chain_simple.xml` with
//! OpenMC's removal, feed, transfer, redox and external-source terms
//! (`depletion::external_rates`). Reference: OpenMC itself on ENDF/B-VIII.0
//! with PETIR's maths preloaded
//! (`verification_and_validation/transfer_rates_coupled_vs_openmc/`). `k` is
//! compared bit for bit; atoms and reaction rates within 1e-9 relative.
//!
//! **Results:** see that folder's `README.md`.
#![cfg(feature = "std")]

use std::path::PathBuf;
use std::sync::Arc;

use outram_mc_libs::outrammc::data::read_nuclide_selected;
use outram_mc_libs::outrammc::deplete::Chain as DepletionChain;
use outram_mc_libs::outrammc::deplete::ChainNuclideData;
use outram_mc_libs::outrammc::deplete::CoupledNormalization;
use outram_mc_libs::outrammc::deplete::CoupledOperator;
use outram_mc_libs::outrammc::deplete::transfer_rates::deplete_with_external_rates;
use outram_mc_libs::outrammc::deplete::transfer_rates::ExternalSourceRates;
use outram_mc_libs::outrammc::deplete::transfer_rates::MassRateUnit;
use outram_mc_libs::outrammc::deplete::transfer_rates::RateUnit;
use outram_mc_libs::outrammc::deplete::transfer_rates::TransferRates;
use outram_mc_libs::outrammc::data::Nuclide;
use outram_mc_libs::outrammc::{self, cm, BoundaryType::Reflective, Cell, Geometry, Position, SourceBox, Universe};
use outram_mc_libs::outrammc::deplete::abc::TransportOperator;
use outram_mc_libs::outrammc::deplete::abc::DepSystemSolver;
use outram_mc_libs::outrammc::deplete::cram::IPFCramSolver as CramSolver;

const V: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/verification_and_validation/transfer_rates_coupled_vs_openmc/openmc_outputs");
const CHAIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../upstream/openmc/tests/chain_simple.xml");

/// What one parametrisation adds to the step.
#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    /// `add_transfer_rate('f', ['Xe'], rate, destination)`; 0 for none.
    rate: f64,
    to_water: bool,
    power: f64,
    redox: bool,
    source: bool,
    /// `add_transfer_rate('f', ['U235'], 0.1, 'w')`.
    u235_to_water: bool,
}

const fn case(name: &'static str, rate: f64, to_water: bool, power: f64) -> Case {
    Case { name, rate, to_water, power, redox: false, source: false, u235_to_water: false }
}

fn hex(text: &str) -> f64 {
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text),
    };
    let parsed = text.strip_prefix("0x").and_then(|t| t.split_once('p')).and_then(|(m, e)| {
        let (whole, fraction) = m.split_once('.')?;
        let bits = u64::from_str_radix(&format!("{whole}{fraction}"), 16).ok()?;
        Some(bits as f64 * 2.0_f64.powi(e.parse::<i32>().ok()? - 4 * fraction.len() as i32))
    });
    match parsed {
        Some(v) => sign * v,
        None => panic!("not a hex float: {text}"),
    }
}

fn index(text: &str) -> usize {
    match text.parse() {
        Ok(v) => v,
        Err(e) => panic!("{text}: {e}"),
    }
}

#[derive(Default)]
struct Reference {
    volumes: Vec<f64>,
    /// `(material, nuclide, atoms)` of the operator's initial state.
    number: Vec<(usize, String, f64)>,
    mass: Vec<(String, f64)>,
    k: Vec<f64>,
    atoms: Vec<(usize, usize, String, f64)>,
    rates: Vec<(usize, usize, String, String, f64)>,
}

fn reference(name: &str) -> Reference {
    let text = match std::fs::read_to_string(format!("{V}/{name}.txt")) {
        Ok(text) => text,
        Err(e) => panic!("{name}: {e}"),
    };
    let mut r = Reference::default();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f[0] {
            "VOLUME" => r.volumes.push(hex(f[2])),
            "NUMBER" => r.number.push((index(f[1]) - 1, f[2].to_owned(), hex(f[3]))),
            "MASS" => r.mass.push((f[1].to_owned(), hex(f[2]))),
            "K" => r.k.push(hex(f[2])),
            "ATOMS" => r.atoms.push((index(f[1]), index(f[2]) - 1, f[3].to_owned(), hex(f[4]))),
            "RATE" => r.rates.push((index(f[1]), index(f[2]) - 1, f[3].to_owned(), f[4].to_owned(), hex(f[5]))),
            other => panic!("unknown line {other}"),
        }
    }
    r
}

fn library() -> PathBuf {
    match std::env::var_os("OUTRAM_ICSBEP_XS") {
        Some(p) => PathBuf::from(p),
        None => panic!("set OUTRAM_ICSBEP_XS"),
    }
}

fn nuclide(name: &str) -> Nuclide {
    let path = library().join("neutron").join(format!("{name}.h5"));
    let read = match read_nuclide_selected(&path, Some("294K"), &[]) {
        Ok(read) => read,
        Err(e) => panic!("{}: {e}", path.display()),
    };
    match Nuclide::from_hdf5(&read, name) {
        Ok(built) => built,
        Err(e) => panic!("{name}: {e}"),
    }
}

fn check(what: &str, ours: f64, theirs: f64, worst: &mut f64) {
    let relative = if ours == theirs { 0.0 } else { (ours - theirs).abs() / ours.abs().max(theirs.abs()) };
    if relative > *worst {
        *worst = relative;
        if relative >= 1.0e-9 {
            println!("{what}: {ours:e} against {theirs:e}");
        }
    }
}

fn run(case: Case) {
    if !std::path::Path::new(CHAIN).exists() || std::env::var_os("OUTRAM_ICSBEP_XS").is_none() {
        eprintln!("skipped: needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule");
        return;
    }
    let r = reference(case.name);
    let chain = match DepletionChain::from_chain_xml_file(std::path::Path::new(CHAIN), 0.0253) {
        Ok(chain) => chain,
        Err(e) => panic!("chain: {e}"),
    };
    let names: Vec<String> = chain.nuclide_names().iter().map(|s| (*s).to_owned()).collect();
    // The fuel and the water, with the nuclides they start with in the
    // operator's order and at the operator's densities.
    let material = |d: usize, id: &str| {
        r.number.iter().filter(|n| n.0 == d && n.2 > 0.0).fold(outrammc::Material::new(id), |m, (_, nuclide, atoms)| {
            m.add_nuclide(nuclide, 1.0e-24 * (atoms / r.volumes[d]))
        })
    };
    let (fuel, water) = (material(0, "f"), material(1, "w"));
    let surf_f = outrammc::Sphere(cm(0.42));
    let surf_w = outrammc::Sphere(cm(0.45)).boundary_type(Reflective);
    let root = Universe::new(vec![Cell::new(&fuel, -&surf_f), Cell::new(&water, !&surf_f & -&surf_w)]);
    let settings = outrammc::lib::KeffSettings::new(150, 0, 10);
    let source = SourceBox { lower: Position::default(), upper: Position::default() };
    let chain_nuclides: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut model = outrammc::Model::new(Geometry::from_universe(root), outrammc::Settings::from_keff(&settings, source))
        .also_load(&chain_nuclides);
    let nuclides = match model.load::<core::convert::Infallible>(|name, _, _| Ok(nuclide(name))) {
        Ok(nuclides) => nuclides,
        Err(e) => panic!("{e}"),
    };
    let (geom, materials) = model.parts();
    let data: Vec<ChainNuclideData> = chain
        .nuclides()
        .iter()
        .map(|n| ChainNuclideData {
            transport: nuclides.iter().position(|t| t.name == n.name),
            fission_q: n.fission_q_ev.unwrap_or(0.0),
            ..ChainNuclideData::default()
        })
        .collect();
    let mut op = match CoupledOperator::new(
        Arc::new(geom.clone()),
        Arc::new(nuclides),
        materials.to_vec(),
        source,
        settings,
        vec![0, 1],
        r.volumes.clone(),
        chain,
        data,
        vec![1.0e-5, 2.0e7],
        CoupledNormalization::FissionQ,
    ) {
        Ok(op) => op.with_direct_rates().with_round_number().with_upstream_seed(),
        Err(e) => panic!("{e}"),
    };

    let ids = vec!["1".to_owned(), "2".to_owned()];
    let transfer = (case.rate != 0.0 || case.redox || case.u235_to_water).then(|| {
        let mut t = TransferRates::new(ids.clone(), names.clone(), 1);
        let mut set = |components: &[&str], rate: f64, to: Option<&str>| {
            if let Err(e) = t.set_transfer_rate("1", components, rate, RateUnit::PerSecond, None, to) {
                panic!("{e}");
            }
        };
        if case.rate != 0.0 {
            set(&["Xe"], case.rate, case.to_water.then_some("2"));
        }
        if case.u235_to_water {
            set(&["U235"], 1e-1, Some("2"));
        }
        if case.redox {
            if let Err(e) = t.set_redox("1", &[("Gd157", 1.0)], &[("I", -1), ("Xe", 0), ("Cs", 1), ("Gd", 3), ("U", 4)], None) {
                panic!("{e}");
            }
        }
        t
    });
    let sources = case.source.then(|| {
        let mut s = ExternalSourceRates::new(ids.clone(), 1);
        let mass = |n: &str| r.mass.iter().find(|m| m.0 == n).map(|m| m.1);
        if let Err(e) = s.set_external_source_rate("1", &[("U", 1.0)], 1e-1, MassRateUnit::GramPerSecond, None, mass) {
            panic!("{e}");
        }
        s
    });

    let n0: Vec<Vec<f64>> = (0..2)
        .map(|d| names.iter().map(|name| r.number.iter().find(|n| n.0 == d && &n.1 == name).map_or(0.0, |n| n.2)).collect())
        .collect();
    let first = match op.evaluate(&n0, case.power) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };
    let matrices = (0..2)
        .map(|d| match op.form_matrix(&first.rates, d) {
            Ok(matrix) => matrix,
            Err(e) => panic!("{e}"),
        })
        .collect();
    let solve = |a: &outram_mc_libs::outrammc::deplete::abc::DepletionMatrix, n: &[f64], dt: f64| match CramSolver::Cram48.solve(a, n, dt, 1) {
        Ok(out) => out,
        Err(e) => panic!("{e:?}"),
    };
    let n1 = match deplete_with_external_rates(solve, &names, matrices, n0.clone(), 86400.0, 0, transfer.as_ref(), sources.as_ref()) {
        Ok(n1) => n1,
        Err(e) => panic!("{e}"),
    };
    let last = match op.evaluate(&n1, case.power) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };

    let results = [&first, &last];
    let n = [&n0, &n1];
    let k: Vec<f64> = results.iter().map(|res| res.k.value).collect();
    let (mut atoms_worst, mut rate_worst) = (0.0, 0.0);
    let position = |nuclide: &str| match names.iter().position(|n| n == nuclide) {
        Some(j) => j,
        None => panic!("{nuclide} not in the chain"),
    };
    for (step, d, nuclide, atoms) in &r.atoms {
        check(&format!("atoms {step} {d} {nuclide}"), n[*step][*d][position(nuclide)], *atoms, &mut atoms_worst);
    }
    for (step, d, nuclide, reaction, rate) in &r.rates {
        let ours = results[*step].rates.0[*d].rate_for(nuclide);
        let ours = match reaction.as_str() {
            "(n;gamma)" => ours.gamma,
            "fission" => ours.fission,
            other => panic!("unknown reaction {other}"),
        };
        check(&format!("rate {step} {d} {nuclide} {reaction}"), ours, *rate, &mut rate_worst);
    }
    println!("{}: k {k:?} / {:?}, atoms worst {atoms_worst:e}, rates worst {rate_worst:e}", case.name, r.k);
    for (ours, theirs) in k.iter().zip(&r.k) {
        assert_eq!(ours.to_bits(), theirs.to_bits(), "{}: k", case.name);
    }
    assert!(atoms_worst < 1.0e-9 && rate_worst < 1.0e-9, "{}", case.name);
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn no_depletion_only_removal() {
    run(case("no_depletion_only_removal", 1e-5, false, 0.0));
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn no_depletion_only_feed() {
    run(case("no_depletion_only_feed", -1e-5, false, 0.0));
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn depletion_with_removal() {
    run(case("depletion_with_removal", 1e-5, false, 174.0));
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn depletion_with_feed() {
    run(case("depletion_with_feed", -1e-5, false, 174.0));
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn no_depletion_with_transfer() {
    run(case("no_depletion_with_transfer", -1e-5, true, 0.0));
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn depletion_with_transfer() {
    run(case("depletion_with_transfer", 1e-5, true, 174.0));
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn depletion_with_redox() {
    run(Case { redox: true, ..case("depletion_with_redox", 0.0, false, 174.0) });
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn depletion_with_removal_and_redox() {
    run(Case { redox: true, ..case("depletion_with_removal_and_redox", 1e-5, false, 174.0) });
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn depletion_with_transfer_and_redox() {
    run(Case { redox: true, ..case("depletion_with_transfer_and_redox", 1e-5, true, 174.0) });
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn no_depletion_with_ext_source() {
    run(Case { source: true, ..case("no_depletion_with_ext_source", 0.0, false, 0.0) });
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn depletion_with_ext_source() {
    run(Case { source: true, ..case("depletion_with_ext_source", 0.0, false, 174.0) });
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn depletion_with_ext_source_and_transfer() {
    run(Case { source: true, u235_to_water: true, ..case("depletion_with_ext_source_and_transfer", 0.0, false, 174.0) });
}
