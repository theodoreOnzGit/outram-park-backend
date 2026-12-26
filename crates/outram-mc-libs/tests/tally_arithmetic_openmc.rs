// SPDX-License-Identifier: AGPL-3.0-only

//! `DerivedTally` arithmetic against `openmc.Tally`'s, bit for bit (gh:#2234,
//! phase 5). Research, education and V&V only.
//!
//! **Methodology.** `verification_and_validation/tally_arithmetic/
//! openmc_inputs/make_reference.py` runs four tallies with OpenMC v0.16.0
//! (`617d35a`), PETIR's maths shim and one thread, does the arithmetic in
//! Python and records the size and FNV-1a digest of every result's
//! (mean, std_dev). This test runs the same model, does the same arithmetic
//! and requires the same digests.
//!
//! **Results** (2026-12-26): all 36 identical; see
//! `verification_and_validation/tally_arithmetic/README.md`.
//!
//! `cargo test --release -p outram-mc-libs --test tally_arithmetic_openmc -- --ignored`
//! with `OUTRAM_ICSBEP_XS` set to the library.

#![cfg(feature = "std")]

use outram_mc_libs::outrammc::data::DataLibrary;
use outram_mc_libs::outrammc::stats::{PointSource, SpatialKind};
use outram_mc_libs::outrammc::{
    self as openmc, cm, EnergyFilter, FilterKind, IndependentSource, Position, ScoreType as S, Tally,
};
use outram_mc_libs::tally::derived::{DerivedTally, TallyAxis};
use outram_mc_libs::tally::filter::{CellFilter, EnergyOutFilter, NuclideFilter};
use std::path::PathBuf;

const BATCHES: usize = 12;
const INACTIVE: usize = 2;

fn model() -> openmc::Model {
    let fuel = openmc::Material::new("").add_nuclide("U235", 4.4994e-2).add_nuclide("U238", 2.4984e-3);
    let water = openmc::Material::new("")
        .add_nuclide("H1", 6.6e-2)
        .add_nuclide("O16", 3.3e-2)
        .add_s_alpha_beta("c_H_in_H2O");
    let ball = openmc::Sphere(cm(6.0));
    let out = openmc::Sphere(cm(11.0)).vacuum();
    let geometry = openmc::Geometry::new(vec![
        openmc::Cell::new(&fuel, -&ball),
        openmc::Cell::new(&water, !&ball & -&out),
    ]);
    let mut settings = openmc::Settings::eigenvalue(500, BATCHES, INACTIVE);
    settings.source = IndependentSource::new().space(SpatialKind::Point(PointSource { r: Position::ZERO })).into();
    openmc::Model::new(geometry, settings)
}

fn tallies(nuclides: &[outram_mc_libs::material::nuclide::Nuclide]) -> Vec<Tally> {
    let groups = || FilterKind::Energy(EnergyFilter { bins: vec![0.0, 0.625, 1.0e5, 20.0e6] });
    let mut fine = vec![0.0];
    fine.extend((-6..14).map(|k| petir::real::powf(10.0, f64::from(k) / 2.0)));
    fine.push(20.0e6);
    let index = |name: &str| nuclides.iter().position(|n| n.name == name);
    let pair = FilterKind::Nuclide(NuclideFilter { nuclides: vec![index("U235"), index("U238")], multiply_density: true });
    let cells = FilterKind::Cell(CellFilter { cell_indices: vec![0, 1] });
    let three = || vec![S::Flux, S::Fission, S::Absorption];
    vec![
        Tally::new(1, "", vec![cells, groups()], three()),
        Tally::new(2, "", vec![groups(), pair], vec![S::Fission, S::Absorption]),
        Tally::new(3, "", vec![groups()], three()),
        Tally::new(4, "", vec![FilterKind::Energy(EnergyFilter { bins: fine })], vec![S::Flux]),
    ]
}

fn arithmetic(t: &[DerivedTally]) -> Result<Vec<(&'static str, DerivedTally)>, String> {
    let (t1, t2, t3, t4) = (&t[0], &t[1], &t[2], &t[3]);
    let all = ["flux", "fission", "absorption"];
    let pair = ["U235", "U238"];
    // `t1`'s filters are (cell, energy), `t4`'s (energy).
    Ok(vec![
        ("t1", t1.clone()),
        ("t2", t2.clone()),
        ("t3", t3.clone()),
        ("t4", t4.clone()),
        ("t1+t3", t1 + t3),
        ("t3+t1", t3 + t1),
        ("t1-t3", t1 - t3),
        ("t1*t3", t1 * t3),
        ("t1/t3", t1 / t3),
        ("t3*t2", t3 * t2),
        ("t2/t3", t2 / t3),
        ("t2-t2", t2 - t2),
        ("t3^t3", t3.pow(t3)),
        ("t3^2", t3.powf(2.0)),
        ("t3^0.5", t3.powf(0.5)),
        ("t3^3", t3.powf(3.0)),
        ("t3^-1", t3.powf(-1.0)),
        ("t3*2.5", t3 * 2.5),
        ("t3/3", t3 / 3.0),
        ("t3+1.5", t3 + 1.5),
        ("t3-0.5", t3 - 0.5),
        ("-t3", -t3),
        ("abs(t3-1)", (t3 - 1.0).abs()),
        ("sum_fine", t4.summation(TallyAxis::Filter(0), &[])?),
        ("avg_fine", t4.average(TallyAxis::Filter(0), &[])?),
        ("sum_cell", t1.summation(TallyAxis::Filter(0), &[])?),
        ("avg_cell", t1.average(TallyAxis::Filter(0), &[])?),
        ("sum_energy", t1.summation(TallyAxis::Filter(1), &[])?),
        ("avg_energy", t1.average(TallyAxis::Filter(1), &[])?),
        ("sum_nuclides", t2.summation(TallyAxis::Nuclides(&pair), &[])?),
        ("avg_nuclides", t2.average(TallyAxis::Nuclides(&pair), &[])?),
        ("sum_scores", t1.summation(TallyAxis::Scores(&all), &[])?),
        ("avg_scores", t1.average(TallyAxis::Scores(&all[1..]), &[])?),
        ("slice_scores", t1.get_slice(TallyAxis::Scores(&["fission", "flux"]), &[])?),
        ("slice_bins", t1.get_slice(TallyAxis::Filter(1), &[0, 1])?),
        ("slice_nuclide", t2.get_slice(TallyAxis::Nuclides(&pair[1..]), &[])?),
        ("diag_default", t3.diagonalize_filter(&energy_out(), -1)?),
        ("diag_two", t1.diagonalize_filter(&energy_out(), 2)?),
    ])
}

fn energy_out() -> FilterKind {
    FilterKind::EnergyOut(EnergyOutFilter { bins: vec![0.0, 0.625, 1.0e5, 20.0e6] })
}

fn fnv(pairs: impl Iterator<Item = (f64, f64)>) -> u64 {
    pairs
        .flat_map(|(a, b)| a.to_le_bytes().into_iter().chain(b.to_le_bytes()))
        .fold(0xcbf2_9ce4_8422_2325, |h, byte| (h ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn tally_arithmetic_matches_openmc() {
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let record = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/tally_arithmetic/openmc_inputs/openmc_record.txt");
    let record = match std::fs::read_to_string(&record) {
        Ok(text) => text,
        Err(e) => panic!("committed: {}: {e}", record.display()),
    };
    let mut built = model();
    let data = DataLibrary::from_xml(library.join("cross_sections.xml")).and_then(|data| built.load_data(&data));
    let nuclides = match data {
        Ok(nuclides) => nuclides,
        Err(e) => panic!("{e}"),
    };
    let derived: Vec<DerivedTally> = tallies(&nuclides)
        .into_iter()
        .map(|mut tally| match built.run_tallied(&nuclides, Some(&mut tally)) {
            Ok(_) => DerivedTally::from_tally(&tally, &nuclides, (BATCHES - INACTIVE) as u64),
            Err(e) => panic!("{e}"),
        })
        .collect();
    let ours = match arithmetic(&derived) {
        Ok(ours) => ours,
        Err(e) => panic!("{e}"),
    };
    let ours: Vec<String> = ours
        .iter()
        .map(|(name, t)| {
            let digest = fnv(t.mean.iter().copied().zip(t.std_dev.iter().copied()));
            format!("{name} {} 0x{digest:016x}", t.mean.len())
        })
        .collect();
    let openmc: Vec<String> = record.lines().map(String::from).collect();
    let differing: Vec<(&String, &String)> = ours.iter().zip(&openmc).filter(|(a, b)| a != b).collect();
    assert_eq!(ours.len(), openmc.len(), "results");
    assert!(differing.is_empty(), "(ours, OpenMC): {differing:#?}");
}
