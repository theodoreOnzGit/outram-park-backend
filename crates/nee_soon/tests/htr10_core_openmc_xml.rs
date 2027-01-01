// SPDX-License-Identifier: AGPL-3.0-only

//! **The HTR-10 core as `openmc.Geometry`, written by `model_xml`** (gh:#2234).
//!
//! Methodology: `htr10_openmc_core_geometry(8, 9, materials)` with the
//! default data layout at 300.15 K is lowered and compared, surfaces, cells,
//! universes and lattices, with `assemble_explicit_triso(8, 9, MAX)`; then it
//! is written with `model_xml`. Pass: identical geometry, no cell id used
//! twice (OpenMC refuses that), and a file.
//!
//! With `HTR10_XML_EXPORT=<file>` the XML is kept there, for OpenMC to read
//! and write back (`openmc.Model.from_model_xml` / `export_to_model_xml`).

#![cfg(feature = "std")]

use nee_soon::htr10_rmc::core_model::{assemble_explicit_triso, htr10_openmc_core_geometry};
use nee_soon::htr10_rmc::data::{Htr10DataConfig, Htr10NuclideLayout};
use nee_soon::htr10_rmc::materials::{htr10_openmc_material_set, Htr10MaterialConfig};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::outrammc as openmc;
use outram_mc_libs::outrammc::lib::KeffSettings;
use outram_mc_libs::outrammc::SourceBox;
use outram_mc_libs::pebble_beds::htr10::BoronReading;

#[test]
fn the_openmc_core_is_the_assembled_core_and_writes_to_xml() {
    let layout = match Htr10NuclideLayout::plan(&Htr10DataConfig::default()) {
        Ok(layout) => layout,
        Err(e) => panic!("{e}"),
    };
    let materials = htr10_openmc_material_set(
        &layout,
        Htr10MaterialConfig {
            temperature_k: 300.15,
            boron: BoronReading::Natural,
            reflector_zone: 22,
            reflector_carbon_scale: 1.0,
        },
    );
    let geometry = htr10_openmc_core_geometry(8, 9, &materials);
    let lowered = geometry.clone().lower().geometry;
    let core = assemble_explicit_triso(8, 9, usize::MAX);
    assert_eq!(format!("{:?}", lowered.surfaces), format!("{:?}", core.geometry.surfaces), "surfaces");
    assert_eq!(format!("{:?}", lowered.cells), format!("{:?}", core.geometry.cells), "cells");
    assert_eq!(format!("{:?}", lowered.universes), format!("{:?}", core.geometry.universes), "universes");
    assert_eq!(format!("{:?}", lowered.lattices), format!("{:?}", core.geometry.lattices), "lattices");

    let mut ids = std::collections::BTreeSet::new();
    for cell in &lowered.cells {
        assert!(ids.insert(cell.id), "cell id {} is used twice", cell.id);
    }

    let (r, h) = (core.bed_radius, core.bed_half_height);
    let keff = KeffSettings { n_particles: 2000, n_inactive: 3, n_active: 7, temperature_k: 300.15, ..KeffSettings::default() };
    let source = SourceBox { lower: Position::new(-r, -r, -h), upper: Position::new(r, r, h) };
    let xml = match openmc::model_xml(&geometry, &openmc::Settings::from_keff(&keff, source)) {
        Ok(xml) => xml,
        Err(e) => panic!("{e}"),
    };
    if let Ok(path) = std::env::var("HTR10_XML_EXPORT") {
        if let Err(e) = std::fs::write(&path, &xml) {
            panic!("{path}: {e}");
        }
    }
}
