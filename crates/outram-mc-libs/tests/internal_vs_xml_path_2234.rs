// SPDX-License-Identifier: AGPL-3.0-only

//! The internal-API path against the XML path, bit for bit (gh:#2234,
//! phase 4). Research, education and V&V only.
//!
//! **Methodology.** One model is built with `outrammc` and run directly. The
//! same model is written as `model.xml` (`Model::model_xml`), read back with
//! `openmc_xml` and run from what was read. Both load the same ENDF/B-VIII.0
//! HDF5 library. `k` of every generation, the combined `k` and a material
//! tally (flux, total, absorption, fission, nu-fission) must have the same
//! bits. What this does not cover: the HDF5 files themselves, which both
//! paths read (writing them from ACE is phase 3).
//!
//! **Results** (2026-12-26): see `verification_and_validation/
//! openmc_xml_export/README.md`.
//!
//! Run with `OUTRAM_ICSBEP_XS` set to the library:
//! `cargo test --release -p outram-mc-libs --test internal_vs_xml_path_2234 -- --ignored`

#![cfg(feature = "std")]

#[allow(dead_code)]
#[path = "../examples/seker_bed_xml_keff.rs"]
mod runner;

use outram_mc_libs::openmc_xml::{self, SourceSpace};
use outram_mc_libs::outrammc::data::DataLibrary;
use outram_mc_libs::outrammc::lib::KeffSettings;
use outram_mc_libs::physics::keff::KeffResult;
use outram_mc_libs::outrammc::{
    self as openmc, cm, FilterKind, HexLattice, MaterialFilter, ScoreType,
    Position, SourceBox, Tally,
};
use std::path::PathBuf;
use uom::si::f64::ThermodynamicTemperature;
use uom::si::thermodynamic_temperature::kelvin;

fn library() -> PathBuf {
    match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    }
}

/// Both materials' temperature: the XML runner picks thermal tables for
/// 300.15 K, so the built model must ask for the same.
fn room() -> ThermodynamicTemperature {
    ThermodynamicTemperature::new::<kelvin>(300.15)
}

/// A box source.
fn source_box(lower: [f64; 3], upper: [f64; 3]) -> SourceBox {
    SourceBox {
        lower: Position::new(lower[0], lower[1], lower[2]),
        upper: Position::new(upper[0], upper[1], upper[2]),
    }
}

fn material_tally(materials: usize) -> Tally {
    Tally::new(
        1,
        "materials",
        vec![FilterKind::Material(MaterialFilter { material_indices: (0..materials).collect() })],
        vec![ScoreType::Flux, ScoreType::Total, ScoreType::Absorption, ScoreType::Fission, ScoreType::NuFission],
    )
}

/// `k` by generation, the combined `k` and the tally bins, as bits.
type Bits = (Vec<u64>, Option<(u64, u64)>, Vec<(u64, u64)>);

fn bits(result: &KeffResult, tally: &Tally) -> Bits {
    (
        result.k_by_generation.iter().map(|k| k.to_bits()).collect(),
        result.k_combined.map(|(k, s)| (k.to_bits(), s.to_bits())),
        tally.bins.iter().map(|b| (b.sum.to_bits(), b.sum_sq.to_bits())).collect(),
    )
}

/// Run `geometry` both ways and require the same bits.
fn same_both_ways(geometry: openmc::Geometry, settings: openmc::Settings, materials: usize) {
    let mut built = openmc::Model::new(geometry, settings);
    let xml = match built.model_xml() {
        Ok(xml) => xml,
        Err(e) => panic!("{e}"),
    };

    let data = match DataLibrary::from_xml(library().join("cross_sections.xml"))
        .and_then(|data| built.load_data(&data))
    {
        Ok(nuclides) => nuclides,
        Err(e) => panic!("{e}"),
    };
    let mut tally = material_tally(materials);
    let result = match built.run_tallied(&data, Some(&mut tally)) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };
    let internal = bits(&result, &tally);

    let read = match openmc_xml::read_model(&xml) {
        Ok(model) => model,
        Err(e) => panic!("{e}"),
    };
    let (read_materials, nuclides) = runner::materials(&read, &library());
    let Some(SourceSpace::Box { lower, upper, only_fissionable }) = read.settings.source else {
        panic!("the model has a box source");
    };
    let keff = KeffSettings {
        n_particles: read.settings.particles,
        n_inactive: read.settings.inactive,
        n_active: read.settings.batches - read.settings.inactive,
        seed: read.settings.seed,
        source_only_fissionable: only_fissionable,
        ..KeffSettings::default()
    };
    let model = openmc::Model::from_parts(&read.geometry.geometry, &read_materials, SourceBox { lower, upper }, &keff);
    let mut tally = material_tally(materials);
    let result = match model.run_tallied(&nuclides, Some(&mut tally)) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };
    let from_xml = bits(&result, &tally);

    assert_eq!(internal.0, from_xml.0, "k by generation");
    assert_eq!(internal.1, from_xml.1, "combined k");
    assert_eq!(internal.2, from_xml.2, "tally bins");
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn a_water_pin_cell_is_the_same_both_ways() {
    let uo2 = openmc::Material::new("uo2")
        .add_nuclide("U235", 9.3e-4)
        .add_nuclide("U238", 2.2e-2)
        .add_nuclide("O16", 4.6e-2)
        .temperature(room());
    let water = openmc::Material::new("water")
        .add_nuclide("H1", 6.6e-2)
        .add_nuclide("O16", 3.3e-2)
        .add_s_alpha_beta("c_H_in_H2O")
        .temperature(room());
    let pin = openmc::ZCylinder(cm(0.41));
    let left = openmc::XPlane(cm(-0.63)).reflective();
    let right = openmc::XPlane(cm(0.63)).reflective();
    let front = openmc::YPlane(cm(-0.63)).reflective();
    let back = openmc::YPlane(cm(0.63)).reflective();
    let outside = !&pin & !&left & -&right & !&front & -&back;
    let geometry = openmc::Geometry::new(vec![openmc::Cell::new(&uo2, -&pin), openmc::Cell::new(&water, outside)]);
    let mut settings = openmc::Settings::eigenvalue(500, 6, 2);
    settings.source = source_box([-0.41, -0.41, -1.0], [0.41, 0.41, 1.0]).into();
    settings.options.source_only_fissionable = true;
    same_both_ways(geometry, settings, 2);
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn a_graphite_hex_lattice_is_the_same_both_ways() {
    let fuel = openmc::Material::new("fuel")
        .add_nuclide("U235", 4.0e-3)
        .add_nuclide("U238", 1.9e-2)
        .add_nuclide("O16", 4.6e-2)
        .temperature(room());
    let graphite = openmc::Material::new("graphite")
        .add_nuclide("C12", 8.6e-2)
        .add_nuclide("C13", 9.6e-4)
        .add_s_alpha_beta("c_Graphite")
        .temperature(room());
    let rod = openmc::ZCylinder(cm(0.6));
    let tile = openmc::Universe::new(vec![openmc::Cell::new(&fuel, -&rod), openmc::Cell::new(&graphite, !&rod)]);
    let moderator = openmc::Universe::new(vec![openmc::Cell::new(&graphite, openmc::Region::all())]);
    let lattice = HexLattice::new([cm(0.0), cm(0.0)], cm(2.5), vec![vec![tile.clone(); 6], vec![tile]]).outer(&moderator);
    let wall = openmc::ZCylinder(cm(6.0)).vacuum();
    let floor = openmc::ZPlane(cm(-8.0)).reflective();
    let top = openmc::ZPlane(cm(8.0)).vacuum();
    let geometry = openmc::Geometry::new(vec![openmc::Cell::new(&lattice, -&wall & !&floor & -&top)]);
    let mut settings = openmc::Settings::eigenvalue(500, 6, 2);
    settings.source = source_box([-3.0, -3.0, -8.0], [3.0, 3.0, 8.0]).into();
    same_both_ways(geometry, settings, 2);
}
