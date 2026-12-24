// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors.
//
// Ported from OpenMC v0.16.0 (617d35a), MIT licence:
// tests/unit_tests/test_deplete_transfer_rates.py,
// test_deplete_external_source_rates.py and
// test_deplete_independent_operator.py.

//! OpenMC's transfer-rate, external-source and independent-operator unit
//! tests on the Python-like `outrammc.deplete` API (gh:#2201). Research,
//! education and V&V only.
//!
//! Methodology: upstream's cases, inputs and error messages; `pytest.approx`
//! is relative 1e-6. The model's three depletable materials are ids
//! `"1"`, `"2"`, `"3"`. Upstream also addresses a material by object or name;
//! here a material is its id. Atomic masses are whatever the caller's function
//! returns, so the source-rate formula is what is tested, with mass numbers.
//! Upstream's `test_transfer` and `test_external_source` run a
//! `CoupledOperator` at zero power, which is the decay matrix plus the rate
//! terms; that is what is solved here.
//!
//! Results, 2026-12-24: all pass.
#![cfg(feature = "std")]

use njoy_outram_park_fork::hdf5::depletion_chain_xml::DepletionChainXml;
use outram_mc_libs::outrammc::{self, deplete};
use deplete::cram::CRAM48;
use deplete::transfer_rates::{deplete_with_external_rates, ExternalSourceRates, MassRateUnit, RateUnit, TransferRates};
use uom::si::f64::Volume;
use uom::si::volume::cubic_centimeter;

const AVOGADRO: f64 = 6.02214076e23;
const DAY: f64 = 86400.0;

#[track_caller]
fn approx(ours: f64, expected: f64) {
    let bound = (1e-6 * expected.abs()).max(1e-12);
    assert!((ours - expected).abs() <= bound, "{ours} != {expected}");
}

fn upstream(name: &str) -> String {
    let path = format!("{}/../../upstream/openmc/tests/{name}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => panic!("{path}: {e}"),
    }
}

fn chain() -> deplete::Chain {
    let xml = match DepletionChainXml::parse(&upstream("chain_simple.xml")) {
        Ok(xml) => xml,
        Err(e) => panic!("chain: {e}"),
    };
    match deplete::Chain::from_chain_xml(&xml, 0.0253) {
        Ok(chain) => chain,
        Err(e) => panic!("chain: {e}"),
    }
}

fn names(chain: &deplete::Chain) -> Vec<String> {
    chain.nuclide_names().iter().map(|s| s.to_string()).collect()
}

fn burnable() -> Vec<String> {
    ["1", "2", "3"].map(String::from).to_vec()
}

fn transfer() -> TransferRates {
    TransferRates::new(burnable(), names(&chain()), 2)
}

/// The mass number stands for the atomic mass.
fn mass(nuclide: &str) -> Option<f64> {
    let digits: String = nuclide.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// `test_transfer_rates.py::test_get_set`, the valid cases.
#[test]
fn transfer_rates_are_set_and_read_back() {
    let elements: &[(&str, f64)] = &[("U", 0.01), ("Xe", 0.1)];
    let nuclides: &[(&str, f64)] = &[("I135", 0.01), ("Gd156", 0.1), ("Gd157", 0.01)];
    let nuclides_elements: Vec<(&str, f64)> = [nuclides, elements].concat();
    let elements_nuclides: Vec<(&str, f64)> = [elements, nuclides].concat();
    for (rates, steps, multiple) in [
        (elements, &[0, 1][..], false),
        (nuclides, &[0, 1][..], false),
        (&nuclides_elements[..], &[0, 1][..], false),
        (&elements_nuclides[..], &[0, 1][..], false),
        (&elements_nuclides[..], &[0, 1][..], true),
        (elements, &[1][..], false),
    ] {
        let mut transfer = transfer();
        for destination in [None, Some("2")] {
            for &(component, rate) in rates {
                if let Err(e) = transfer.set_transfer_rate("1", &[component], rate, RateUnit::PerSecond, Some(steps), destination) {
                    panic!("{component}: {e}");
                }
                assert_eq!(transfer.rates().get_external_rate("1", component, steps[0], destination).map(|r| r[0]), Ok(rate));
                assert_eq!(transfer.rates().external_timesteps(), steps);
            }
            let expected: Vec<String> = rates.iter().map(|(c, _)| c.to_string()).collect();
            for &step in steps {
                assert_eq!(transfer.rates().get_components("1", step, destination), Ok(expected.clone()));
            }
            if multiple {
                for &(component, rate) in rates {
                    assert!(transfer.set_transfer_rate("1", &[component], rate, RateUnit::PerSecond, None, Some("3")).is_ok());
                    assert_eq!(transfer.rates().get_external_rate("1", component, 0, None).map(|r| r[0]), Ok(rate));
                }
            }
        }
    }
}

/// `test_get_set`, `rates_invalid_1..4`.
#[test]
fn invalid_transfer_rates_are_refused_with_openmc_s_messages() {
    for (components, message) in [
        (&["Gd", "Gd157"][..], "Cannot add transfer rate for nuclide Gd157 to material 1 where element Gd already has a transfer rate."),
        (&["Gd156", "Gd157", "Gd"][..], "Cannot add transfer rate for element Gd to material 1 with transfer rate(s) for nuclide(s) Gd156, Gd157."),
        (&["Gb156"][..], "Gb156 is not a valid nuclide or element."),
        (&["Gb"][..], "Gb is not a valid nuclide or element."),
    ] {
        let mut transfer = transfer();
        let mut error = Ok(());
        for &component in components {
            error = transfer.set_transfer_rate("1", &[component], 0.01, RateUnit::PerSecond, Some(&[0, 1]), None);
        }
        assert_eq!(error, Err(message.to_string()));
    }
}

/// `test_transfer_rates.py::test_units`.
#[test]
fn transfer_rate_units() {
    let year = 365.25 * DAY;
    let mut transfer = transfer();
    for (unit, seconds) in [
        (RateUnit::PerSecond, 1.0),
        (RateUnit::PerMinute, 60.0),
        (RateUnit::PerHour, 3600.0),
        (RateUnit::PerDay, DAY),
        (RateUnit::PerJulianYear, year),
    ] {
        for component in ["Xe", "U235"] {
            let mut one = transfer.clone();
            assert!(one.set_transfer_rate("1", &[component], 1e-5 * seconds, unit, None, None).is_ok());
            for step in 0..2 {
                assert_eq!(one.rates().get_external_rate("1", component, step, None).map(|r| r[0]), Ok(1e-5 * seconds / seconds));
                approx(one.rates().get_external_rate("1", component, step, None).map(|r| r[0]).unwrap_or(0.0), 1e-5);
            }
        }
        assert!(transfer.set_transfer_rate("1", &["Xe"], 1e-5 * seconds, unit, None, None).is_ok());
    }
}

/// `test_transfer_rates.py::test_redox`.
#[test]
fn redox_is_set_and_checked() {
    let ox: &[(&str, i32)] = &[("Gd", 3), ("U", 4)];
    for destination in 0..3 {
        let mut transfer = transfer();
        assert!(transfer.set_redox("1", &[("Gd157", 1.0)], ox, None).is_ok(), "{destination}");
        match transfer.redox("1") {
            Some(redox) => {
                assert_eq!(redox.buffer, [("Gd157".to_string(), 1.0)]);
                assert_eq!(redox.oxidation_states, [("Gd".to_string(), 3), ("U".to_string(), 4)]);
            }
            None => panic!("no redox"),
        }
        assert_eq!(transfer.set_redox("1", &[("Gd158", 1.0)], ox, None), Err("Gd158 is not a valid nuclide.".to_string()));
        assert_eq!(transfer.set_redox("1", &[("Gd157", 1.0)], &[("Gb", 3), ("U", 4)], None), Err("Gb is not a valid element.".to_string()));
    }
}

/// Atoms of the fuel of upstream's model: 4.25 % enriched UO2 at 10.4 g/cc in
/// a 0.42 cm radius sphere cross-section (its `volume`, pi r^2).
fn fuel(chain: &deplete::Chain) -> Vec<f64> {
    let atoms = 10.4 / 270.0 * AVOGADRO * core::f64::consts::PI * 0.42 * 0.42;
    let mut n = vec![0.0; chain.nuclide_names().len()];
    for (name, fraction) in [("U235", 0.0425), ("U238", 0.9575), ("O16", 2.0)] {
        if let Some(i) = chain.index_of(name) {
            n[i] = atoms * fraction;
        }
    }
    n
}

fn two_days(transfer: Option<&TransferRates>, sources: Option<&ExternalSourceRates>) -> Vec<Vec<f64>> {
    let chain = chain();
    let mut states = vec![fuel(&chain)];
    for step in 0..2 {
        let n = states[step].clone();
        match deplete_with_external_rates(CRAM48, &names(&chain), vec![chain.decay_matrix()], vec![n], DAY, step, transfer, sources) {
            Ok(mut out) => states.push(out.remove(0)),
            Err(e) => panic!("{e}"),
        }
    }
    states
}

/// `test_transfer_rates.py::test_transfer`.
#[test]
fn a_transfer_rate_removes_u238_exponentially() {
    let chain = chain();
    let mut transfer = TransferRates::new(vec!["1".into()], names(&chain), 2);
    assert!(transfer.set_transfer_rate("1", &["U"], 1e-5, RateUnit::PerSecond, None, None).is_ok());
    let states = two_days(Some(&transfer), None);
    let u238 = chain.index_of("U238").unwrap_or(0);
    approx(states[1][u238], states[0][u238] * (-1e-5 * DAY).exp());
    approx(states[2][u238], states[1][u238] * (-1e-5 * DAY).exp());
}

fn sources() -> ExternalSourceRates {
    ExternalSourceRates::new(burnable(), 2)
}

/// `test_external_source_rates.py::test_get_set`, the valid cases.
#[test]
fn external_source_rates_are_set_and_read_back() {
    let elements: &[(&str, f64)] = &[("U", 0.9), ("Xe", 0.1)];
    let nuclides: &[(&str, f64)] = &[("I135", 0.1), ("Gd156", 0.3), ("Gd157", 0.6)];
    let mixed: &[(&str, f64)] = &[("I135", 0.01), ("Gd156", 0.1), ("Gd157", 0.01), ("U", 0.8), ("Xe", 0.08)];
    let reversed: &[(&str, f64)] = &[("U", 0.78), ("Xe", 0.1), ("I135", 0.01), ("Gd156", 0.1), ("Gd157", 0.01)];
    let (uranium, xenon): (&[(&str, f64)], &[(&str, f64)]) = (&[("U", 1.0)], &[("Xe", 1.0)]);
    for (vectors, steps) in [
        (vec![elements], &[0, 1][..]),
        (vec![nuclides], &[0, 1][..]),
        (vec![mixed], &[0, 1][..]),
        (vec![reversed], &[0, 1][..]),
        (vec![uranium, xenon], &[0, 1][..]),
        (vec![elements], &[1][..]),
    ] {
        let mut sources = sources();
        for vector in vectors {
            if let Err(e) = sources.set_external_source_rate("1", vector, 1.0, MassRateUnit::GramPerSecond, Some(steps), mass) {
                panic!("{e}");
            }
            let total: f64 = vector.iter().map(|(_, p)| p).sum();
            for &(component, percent) in vector {
                let percent = percent / total;
                let isotopes: Vec<(String, f64)> = if component.chars().any(|c| c.is_ascii_digit()) {
                    vec![(component.to_string(), 1.0)]
                } else {
                    natural(component)
                };
                for (nuclide, fraction) in isotopes {
                    let value = percent * fraction * AVOGADRO / mass(&nuclide).unwrap_or(1.0);
                    approx(sources.rates().get_external_rate("1", &nuclide, steps[0], None).map(|r| r[0]).unwrap_or(0.0), value);
                }
            }
            assert_eq!(sources.rates().external_timesteps(), steps);
        }
    }
}

fn natural(element: &str) -> Vec<(String, f64)> {
    match (1..=118u8).filter_map(outrammc::data::Element::from_z).find(|e| e.symbol() == element) {
        Some(e) => e.natural_abundance().into_iter().map(|(i, f)| (i.name(), f)).collect(),
        None => panic!("no element {element}"),
    }
}

/// `test_get_set`, `rates_invalid_1` and `rates_invalid_2`.
#[test]
fn invalid_external_sources_are_refused_with_openmc_s_messages() {
    for (element, message) in [("Gb", "Gb is not a valid nuclide or element."), ("Pu", "Cannot add element Pu")] {
        let out = sources().set_external_source_rate("1", &[(element, 1.0)], 1.0, MassRateUnit::GramPerSecond, None, mass);
        match out {
            Err(e) => assert!(e.starts_with(message), "{e}"),
            Ok(()) => panic!("{element} accepted"),
        }
    }
}

/// `test_external_source_rates.py::test_units`.
#[test]
fn external_source_units() {
    for (unit, seconds) in [
        (MassRateUnit::GramPerSecond, 1.0),
        (MassRateUnit::GramPerMinute, 60.0),
        (MassRateUnit::GramPerHour, 3600.0),
        (MassRateUnit::GramPerDay, DAY),
        (MassRateUnit::GramPerJulianYear, 365.25 * DAY),
    ] {
        for component in ["Xe135", "U235"] {
            let mut sources = sources();
            let rate = 1.0 * seconds * mass(component).unwrap_or(1.0) / AVOGADRO;
            assert!(sources.set_external_source_rate("1", &[(component, 1.0)], rate, unit, None, mass).is_ok());
            approx(sources.rates().get_external_rate("1", component, 0, None).map(|r| r[0]).unwrap_or(0.0), 1.0);
        }
    }
}

/// `test_external_source_rates.py::test_external_source`: 10 g of U235 a day.
#[test]
fn an_external_source_adds_u235() {
    let chain = chain();
    let mut sources = ExternalSourceRates::new(vec!["1".into()], 2);
    assert!(sources.set_external_source_rate("1", &[("U235", 1.0)], 10.0 / DAY, MassRateUnit::GramPerSecond, None, mass).is_ok());
    let states = two_days(None, Some(&sources));
    let u235 = chain.index_of("U235").unwrap_or(0);
    let added = 10.0 * AVOGADRO / 235.0;
    approx(states[1][u235] - states[0][u235], added);
    approx(states[2][u235] - states[1][u235], added);
}

fn micro_xs() -> deplete::MicroXS {
    match deplete::MicroXS::from_csv(&upstream("micro_xs_simple.csv")) {
        Ok(micro) => micro,
        Err(e) => panic!("{e}"),
    }
}

/// `test_deplete_independent_operator.py`: `test_operator_init` (from a
/// material) and `test_error_handling`.
#[test]
fn independent_operator_construction() {
    let fuel = outrammc::Material::new("uo2").volume(Volume::new::<cubic_centimeter>(1.0)).add_nuclide("U235", 1e-3).add_nuclide("U238", 2.2e-2);
    assert!(deplete::IndependentOperator::new(&[fuel.clone()], vec![vec![1.0]], vec![micro_xs()], chain()).is_ok());
    assert!(deplete::IndependentOperator::new(&[fuel], vec![vec![1.0], vec![2.0]], vec![micro_xs()], chain()).is_err());
}
