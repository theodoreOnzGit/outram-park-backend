// SPDX-License-Identifier: AGPL-3.0-only
//! **`Material`'s composition against `openmc.Material`, bit for bit**
//! (gh:#2234). Research, education and V&V only.
//!
//! Methodology: eight materials built with `add_element` (natural, uranium
//! enrichment, two-isotope enrichment by atom and by weight), `add_nuclide`,
//! atom and weight percents, and each `set_density` unit, are written here in
//! `outrammc` as `openmc_inputs/reference.py` writes them in Python. The
//! reference is OpenMC v0.16.0's `get_nuclide_atom_densities()` with no
//! `cross_sections.xml` configured (numpy 2.5.5, CPython 3.13). Pass: the same
//! nuclides in the same order, every density the same `f64`.
//!
//! Results, 2026-12-26: all eight materials identical.

use outram_mc_libs::outrammc::{DensityUnits, Enrichment, Material, PercentType};
use PercentType::{Ao, Wo};

const REFERENCE: &str = include_str!("../verification_and_validation/material_composition/reference.txt");

fn element(m: Material, name: &str, percent: f64, kind: PercentType) -> Material {
    m.add_element(name, percent, kind, Enrichment::None)
}

fn cases() -> Vec<(&'static str, Material)> {
    let m = || Material::new("m");
    let target = |percent, nuclide, percent_type| Enrichment::Target { percent, nuclide, percent_type };
    let steel = [("Fe", 0.68), ("Cr", 0.17), ("Ni", 0.12), ("Mo", 0.025), ("Mn", 0.005)];
    vec![
        ("uo2_enriched", element(m().add_element("U", 1.0, Ao, Enrichment::Uranium(17.0)), "O", 2.0, Ao).set_density(DensityUnits::GramPerCm3, 10.4)),
        ("zircaloy_wo", element(element(element(m(), "Zr", 0.98, Wo), "Sn", 0.015, Wo), "Fe", 0.005, Wo).set_density(DensityUnits::GramPerCm3, 6.55)),
        ("water", element(element(m(), "H", 2.0, Ao), "O", 1.0, Ao).set_density(DensityUnits::KilogramPerM3, 997.0)),
        ("b4c_b10_ao", element(m().add_element("B", 1.0, Ao, target(90.0, "B10", Ao)), "C", 0.25, Ao).set_density(DensityUnits::AtomPerBarnCm, 0.11)),
        ("lif_li6_wo", element(m().add_element("Li", 1.0, Ao, target(7.0, "Li6", Wo)), "F", 1.0, Ao).set_density(DensityUnits::AtomPerCm3, 6.0e22)),
        ("sum_units", element(m().add_nuclide("C12", 0.9893).add_nuclide("C13", 0.0107), "Si", 1.0, Ao).set_density(DensityUnits::Sum, 0.0)),
        ("sum_wo", m().add_nuclide_percent("U235", 4.0, Wo).add_nuclide_percent("U238", 96.0, Wo)),
        ("steel_316", steel.iter().fold(m(), |m, &(el, x)| element(m, el, x, Wo)).set_density(DensityUnits::GramPerCm3, 8.0)),
    ]
}

#[test]
fn every_composition_matches_openmc_bit_for_bit() {
    let mut reference: Vec<(&str, Vec<(String, u64)>)> = Vec::new();
    for line in REFERENCE.lines() {
        match line.split_once(' ') {
            Some(("case", name)) => reference.push((name, Vec::new())),
            Some((nuclide, value)) => {
                let value: f64 = match value.parse() {
                    Ok(v) => v,
                    Err(e) => panic!("the reference file is this repository's: {line}: {e}"),
                };
                match reference.last_mut() {
                    Some(case) => case.1.push((nuclide.into(), value.to_bits())),
                    None => panic!("the reference starts with a case line"),
                }
            }
            None => panic!("unreadable reference line: {line}"),
        }
    }
    let built = cases();
    assert_eq!(built.len(), reference.len());
    for ((name, material), (expected_name, expected)) in built.into_iter().zip(reference) {
        assert_eq!(name, expected_name);
        let got: Vec<(String, u64)> = material.atom_densities().into_iter().map(|(n, v)| (n, v.to_bits())).collect();
        assert_eq!(got, expected, "{name}");
    }
}
