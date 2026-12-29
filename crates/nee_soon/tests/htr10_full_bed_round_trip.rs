// SPDX-License-Identifier: AGPL-3.0-only

//! **The HTR-10 full bed run from its XML gives OpenMC's record** (gh:#2234).
//!
//! Methodology: `assemble_explicit_triso(8, 9, MAX)` and `htr10_material_set`
//! are written as `model.xml` text, read back and run as `seker_bed_xml_keff`
//! runs it: 2000 neutrons, 3 inactive and 7 active generations, seed 1. The
//! record is compared with shimmed OpenMC v0.16.0's on the same model
//! (`short_n09/`). Pass: every `source`, `k`, `fission`, `next` and `gen` line
//! equal (the trailing seconds apart), and the file's densities equal to the
//! assembled ones to the bit.
//!
//! Results (2026-12-28): passes.
//!
//! The assembled geometry, run without the file, gives a different record (`k`
//! of generation 1 differs by 3e-8). The writer puts one wrapper universe
//! round the TRISO lattice, which 12530 cells share, and adding that wrapper to
//! the assembled geometry reproduces the file's `k`, so the extra coordinate
//! level is the cause. ~~Which of the two OpenMC agrees with without the
//! wrapper is not yet measured~~ **CORRECTED 2026-12-29:** shimmed OpenMC
//! without the wrapper (`short_n09_unwrapped/`) agrees with the run from the
//! Rust objects line for line, so the difference is the same in both codes.
//! This test still runs the file's geometry.

#![cfg(feature = "std")]

#[path = "../../outram-mc-libs/examples/seker_bed_xml_keff.rs"]
#[allow(dead_code)]
mod runner;

use nee_soon::htr10_rmc::core_model::assemble_explicit_triso;
use nee_soon::htr10_rmc::data::{Htr10DataConfig, Htr10NuclideLayout};
use nee_soon::htr10_rmc::materials::{htr10_material_set, Htr10MaterialConfig};
use nee_soon::htr10_rmc::openmc_export::materials_xml;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::openmc_xml::{self, write_geometry, SourceSpace};
use outram_mc_libs::pebble_beds::htr10::BoronReading;
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::transport_csg::SourceBox;
use std::path::Path;

const OUTRAMMC: &str = include_str!("../../outram-mc-libs/verification_and_validation/seker_bed_openmc/short_n09/outrammc.txt");
const OPENMC: &str = include_str!("../../outram-mc-libs/verification_and_validation/seker_bed_openmc/short_n09/openmc_petir_shim.txt");
const UNWRAPPED_OUTRAMMC: &str = include_str!("../../outram-mc-libs/verification_and_validation/seker_bed_openmc/short_n09_unwrapped/outrammc.txt");
const UNWRAPPED_OPENMC: &str = include_str!("../../outram-mc-libs/verification_and_validation/seker_bed_openmc/short_n09_unwrapped/openmc_petir_shim.txt");

/// The compared lines of a record, without the wall time.
fn lines(record: &str) -> Vec<String> {
    record
        .lines()
        .filter(|l| ["source ", "k ", "fission ", "next ", "gen "].iter().any(|p| l.starts_with(p)))
        .map(|l| match (l.starts_with("gen "), l.rsplit_once(' ')) {
            (true, Some((head, _seconds))) => head.to_string(),
            _ => l.to_string(),
        })
        .collect()
}

#[test]
fn the_committed_records_are_bit_identical() {
    assert_eq!(lines(OPENMC).len(), 40);
    assert_eq!(lines(OUTRAMMC), lines(OPENMC));
    assert_eq!(lines(UNWRAPPED_OPENMC).len(), 40);
    assert_eq!(lines(UNWRAPPED_OUTRAMMC), lines(UNWRAPPED_OPENMC));
}

#[test]
#[ignore = "needs the ENDF/B-VIII.0 HDF5 library in OUTRAM_ICSBEP_XS"]
fn the_model_run_from_its_xml_gives_the_record() {
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(v) => v,
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let layout = match Htr10NuclideLayout::plan(&Htr10DataConfig::default()) {
        Ok(layout) => layout,
        Err(e) => panic!("{e}"),
    };
    let materials = htr10_material_set(
        &layout,
        Htr10MaterialConfig {
            temperature_k: 300.15,
            boron: BoronReading::Natural,
            reflector_zone: 22,
            reflector_carbon_scale: 1.0,
        },
    );
    let core = assemble_explicit_triso(8, 9, usize::MAX);
    let (geometry_xml, used) = match write_geometry(&core.geometry) {
        Ok(written) => written,
        Err(e) => panic!("{e}"),
    };
    let mut xml = match materials_xml(&used, &materials, &layout) {
        Ok(xml) => xml,
        Err(e) => panic!("{e}"),
    };
    xml.push_str(&geometry_xml);
    let (r, h) = (core.bed_radius, core.bed_half_height);
    xml.push_str(&format!(
        "<settings><run_mode>eigenvalue</run_mode><particles>2000</particles><batches>10</batches>\
         <inactive>3</inactive><source><space type=\"box\"><parameters>{} {} {} {r} {r} {h}</parameters></space>\
         <constraints><fissionable>true</fissionable></constraints></source>\
         <temperature_default>300.15</temperature_default><temperature_method>nearest</temperature_method>\
         <resonance_scattering><enable>true</enable><method>rvs</method></resonance_scattering></settings></model>",
        -r, -r, -h
    ));
    let model = match openmc_xml::read_model(&xml) {
        Ok(model) => model,
        Err(e) => panic!("{e}"),
    };
    let (loaded, nuclides) = runner::materials(&model, Path::new(&library));

    // The assembled materials, slots merged by name, against the loaded ones.
    assert_eq!(loaded.len(), used.len());
    for (theirs, &m) in loaded.iter().zip(&used) {
        let mut mine: Vec<(&str, f64)> = Vec::new();
        for c in materials[m].components.iter().filter(|c| c.atom_density > 0.0) {
            let name = layout.slots[c.nuclide_idx].name;
            match mine.iter_mut().find(|(n, _)| *n == name) {
                Some(entry) => entry.1 += c.atom_density,
                None => mine.push((name, c.atom_density)),
            }
        }
        // OpenMC stores a "sum" density as x / S * S.
        let sum: f64 = mine.iter().map(|e| e.1).sum();
        let a: Vec<(&str, u64)> = mine.iter().map(|(n, d)| (*n, (d / sum * sum).to_bits())).collect();
        let b: Vec<(&str, u64)> = theirs.components.iter().map(|c| (nuclides[c.nuclide_idx].name.as_str(), c.atom_density.to_bits())).collect();
        assert_eq!(a, b, "{}", materials[m].name);
    }

    let Some(SourceSpace::Box { only_fissionable, .. }) = model.settings.source else {
        panic!("a box source");
    };
    let settings = KeffSettings {
        n_particles: 2000,
        n_inactive: 3,
        n_active: 7,
        seed: 1,
        source_only_fissionable: only_fissionable,
        ..KeffSettings::default()
    };
    let source = SourceBox { lower: Position::new(-r, -r, -h), upper: Position::new(r, r, h) };
    let mut record = String::new();
    runner::record(&model.geometry.geometry, &loaded, &nuclides, source, &settings, 0.0, &mut |line| {
        record.push_str(&line);
        record.push('\n');
    });
    assert_eq!(lines(&record), lines(OUTRAMMC));
}
