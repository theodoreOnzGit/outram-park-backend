// SPDX-License-Identifier: AGPL-3.0-only

//! **The surface-tracked Seker bed against OpenMC, bit for bit** (gh:#2234).
//!
//! Methodology: `pebble_beds::htr10::seker::bed_surface_tracked` (one layer)
//! is written as `model.xml`; OpenMC 0.16.0 (`617d35a`, PETIR maths, one
//! thread) and OutramMC (`examples/seker_bed_xml_keff.rs`) run that one file,
//! 1000 neutrons, 3 inactive and 7 active generations, seed 1, ENDF/B-VIII.0
//! HDF5. Pass: every `source`, `k`, `fission`, `next` and `gen` line equal
//! (the trailing seconds apart). The second test runs the bed built in Rust,
//! with no file read, and requires OutramMC's record again: the XML round trip.
//!
//! Results (2026-12-28): 40 of 40 lines identical; see
//! `verification_and_validation/seker_bed_surface_openmc/README.md`.

#![cfg(feature = "std")]

#[path = "../examples/seker_bed_xml_keff.rs"]
#[allow(dead_code)]
mod runner;

use outram_mc_libs::openmc_xml::{self, SourceSpace};
use outram_mc_libs::outrammc::assembly::prelude::NuclearData;
use outram_mc_libs::outrammc::{cm, Model, Settings};
use outram_mc_libs::pebble_beds::htr10::seker::{self, BedMaterials};
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::transport_csg::SourceBox;
use sha2::{Digest, Sha256};
use std::path::Path;

const OPENMC: &str = include_str!("../verification_and_validation/seker_bed_surface_openmc/openmc_petir_shim.txt");
const OUTRAMMC: &str = include_str!("../verification_and_validation/seker_bed_surface_openmc/outrammc.txt");
/// SHA-256 of the exported `model.xml`, before the one line added for OpenMC
/// (`source_rejection_fraction`).
const EXPORT_SHA256: &str = "011f74c323bf5a0d9483cd4c5642e717a8af772c32d1ea32f3ae60abc603c9a3";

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
    let (theirs, ours) = (lines(OPENMC), lines(OUTRAMMC));
    assert_eq!(theirs.len(), 40);
    assert_eq!(ours, theirs);
}

#[test]
#[ignore = "needs the ENDF/B-VIII.0 HDF5 library in OUTRAM_ICSBEP_XS"]
fn the_bed_run_without_the_file_gives_the_record() {
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(v) => v,
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let data = match NuclearData::workspace_reference() {
        Ok(d) => d,
        Err(e) => panic!("{e:?}"),
    };
    let recipes = seker::materials(seker::T_K);
    let materials = match BedMaterials::from_recipes(&recipes, &seker::reflector_materials(), &data.atomic_masses(), seker::T_K) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    };
    let bed = match seker::bed_surface_tracked(&materials, &recipes, 1) {
        Ok(b) => b,
        Err(e) => panic!("{e}"),
    };
    let corner = |p: [f64; 3]| [cm(p[0]), cm(p[1]), cm(p[2])];
    let mut settings = Settings::new(1000, 10, 3, corner(bed.source_lower), corner(bed.source_upper));
    settings.seed = 1;
    settings.options.source_only_fissionable = true;
    let lowered = bed.geometry.lower();
    let xml = match Model::new(bed.geometry, settings).model_xml() {
        Ok(x) => x,
        Err(e) => panic!("{e}"),
    };
    let digest: String = Sha256::digest(xml.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(digest, EXPORT_SHA256, "the export is the file both codes ran");

    // Nuclear data is loaded as the file runner loads it. The materials it
    // builds are first shown equal to the Rust bed's own.
    let model = match openmc_xml::read_model(&xml) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    };
    let (loaded, nuclides) = runner::materials(&model, Path::new(&library));
    assert_eq!(loaded.len(), lowered.materials.len());
    for (ours, theirs) in lowered.materials.iter().zip(&loaded) {
        let a: Vec<(&str, u64)> = ours.components.iter().map(|c| (lowered.nuclide_names[c.nuclide_idx].as_str(), c.atom_density.to_bits())).collect();
        let b: Vec<(&str, u64)> = theirs.components.iter().map(|c| (nuclides[c.nuclide_idx].name.as_str(), c.atom_density.to_bits())).collect();
        assert_eq!(a, b, "{}", theirs.name);
        // Temperatures are not compared: the XML states them on cells, so the
        // loaded materials hold the default and the cells set the value.
    }
    let Some(SourceSpace::Box { only_fissionable, .. }) = model.settings.source else {
        panic!("a box source");
    };
    let at = |p: [f64; 3]| outram_mc_libs::geometry::position::Position::new(p[0], p[1], p[2]);
    let settings = KeffSettings {
        n_particles: 1000,
        n_inactive: 3,
        n_active: 7,
        seed: 1,
        source_only_fissionable: only_fissionable,
        ..KeffSettings::default()
    };
    let source = SourceBox { lower: at(bed.source_lower), upper: at(bed.source_upper) };
    let mut record = String::new();
    runner::record(&lowered.geometry, &loaded, &nuclides, source, &settings, 0.0, &mut |line| {
        record.push_str(&line);
        record.push('\n');
    });
    assert_eq!(lines(&record), lines(OUTRAMMC));
}
