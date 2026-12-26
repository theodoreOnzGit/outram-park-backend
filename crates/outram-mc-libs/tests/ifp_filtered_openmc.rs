// SPDX-License-Identifier: AGPL-3.0-only

//! IFP tallies behind cell, energy, material, delayed-group and mesh filters,
//! against OpenMC bit for bit (gh:#2234, phase 5). Research, education and V&V
//! only.
//!
//! **Methodology.** `verification_and_validation/ifp_filtered/openmc_inputs/
//! make_reference.py` builds the model with OpenMC v0.16.0 (`617d35a`), writes
//! `model.xml` and runs it through libopenmc with PETIR's maths shim on one
//! thread. This test builds the same model with `outrammc`, requires the same
//! `model.xml` byte for byte, runs it on the same ENDF/B-VIII.0 HDF5 library
//! and requires the same `k` of every generation and the same FNV-1a digest of
//! every tally bin's (sum, sum of squares).
//!
//! **Results** (2026-12-26): identical; see
//! `verification_and_validation/ifp_filtered/README.md`.
//!
//! `cargo test --release -p outram-mc-libs --test ifp_filtered_openmc -- --ignored`
//! with `OUTRAM_ICSBEP_XS` set to the library.

#![cfg(feature = "std")]

use outram_mc_libs::outrammc::data::DataLibrary;
use outram_mc_libs::outrammc::stats::{BoxSource, SpatialKind};
use outram_mc_libs::outrammc::{
    self as openmc, cm, EnergyFilter, FilterKind, IndependentSource, MaterialFilter, MeshFilter, MeshKind, Position,
    RegularMesh, ScoreType as S, Tally,
};
use outram_mc_libs::tally::filter::{CellFilter, DelayedGroupFilter};
use std::path::PathBuf;

fn text(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/ifp_filtered/openmc_inputs")
        .join(name);
    match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => panic!("committed: {}: {e}", path.display()),
    }
}

fn tallies() -> Vec<Tally> {
    let ifp = vec![S::IfpTimeNumerator, S::IfpBetaNumerator, S::IfpDenominator];
    let mesh = MeshKind::Regular(RegularMesh { lower_left: [-11.0; 3], upper_right: [11.0; 3], dimension: [2, 2, 2] });
    vec![
        Tally::new(1, "", vec![FilterKind::Cell(CellFilter { cell_indices: vec![0, 1] })], ifp.clone()),
        Tally::new(2, "", vec![FilterKind::Energy(EnergyFilter { bins: vec![0.0, 0.625, 1.0e5, 20.0e6] })], ifp),
        Tally::new(
            3,
            "",
            vec![
                FilterKind::Material(MaterialFilter { material_indices: vec![0] }),
                FilterKind::DelayedGroup(DelayedGroupFilter { groups: vec![0, 1, 2, 3, 4, 5] }),
            ],
            vec![S::IfpBetaNumerator],
        ),
        Tally::new(4, "", vec![FilterKind::Mesh(MeshFilter { mesh })], vec![S::IfpDenominator]),
    ]
}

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
    let mut settings = openmc::Settings::eigenvalue(500, 18, 12);
    settings.source = IndependentSource::new()
        .space(SpatialKind::Box(BoxSource {
            lower_left: Position::new(-4.0, -4.0, -4.0),
            upper_right: Position::new(4.0, 4.0, 4.0),
        }))
        .into();
    openmc::Model::new(geometry, settings)
}

fn fnv(bins: impl Iterator<Item = (f64, f64)>) -> u64 {
    bins.flat_map(|(a, b)| a.to_le_bytes().into_iter().chain(b.to_le_bytes()))
        .fold(0xcbf2_9ce4_8422_2325, |h, byte| (h ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn filtered_ifp_tallies_match_openmc() {
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let record = text("openmc_record.txt");
    let field = |line: &str, i: usize| line.split_whitespace().nth(i).map(str::to_string);
    let openmc_k: Vec<String> = record.lines().filter(|l| l.starts_with("K ")).filter_map(|l| field(l, 1)).collect();
    let openmc_tallies: Vec<String> =
        record.lines().filter(|l| l.starts_with("TALLY ")).filter_map(|l| field(l, 2)).collect();

    let mut built = model();
    built.tallies = tallies();
    match built.model_xml() {
        Ok(xml) => {
            for (ours, openmc) in xml.lines().zip(text("model.xml").lines()) {
                assert_eq!(ours, openmc, "model.xml");
            }
            assert_eq!(xml, text("model.xml"), "model.xml");
        }
        Err(e) => panic!("{e}"),
    }
    let data = DataLibrary::from_xml(library.join("cross_sections.xml")).and_then(|data| built.load_data(&data));
    let nuclides = match data {
        Ok(nuclides) => nuclides,
        Err(e) => panic!("{e}"),
    };
    // One IFP tally per run: each leaves `k` as it is.
    assert_eq!(openmc_tallies.len(), tallies().len(), "tallies in the record");
    for (mut tally, expected) in tallies().into_iter().zip(&openmc_tallies) {
        let result = match built.run_tallied(&nuclides, Some(&mut tally)) {
            Ok(result) => result,
            Err(e) => panic!("{e}"),
        };
        let ours: Vec<String> = result.k_by_generation.iter().map(|k| format!("0x{:016x}", k.to_bits())).collect();
        assert_eq!(ours, openmc_k, "k by generation");
        assert!(tally.bins.iter().any(|b| b.sum != 0.0), "tally {} scored nothing", tally.id);
        let digest = format!("0x{:016x}", fnv(tally.bins.iter().map(|b| (b.sum, b.sum_sq))));
        assert_eq!(&digest, expected, "tally {}", tally.id);
    }
}
