// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors.

//! The HTTR in pieces, then whole, against OpenMC bit for bit (gh:#2234).
//! Research, education and V&V only.
//!
//! Methodology: each rung is built by `nee_soon::httr` as surface-tracked
//! `openmc.Geometry` with materials by name, written to `model.xml` by
//! `outrammc`, and run by OpenMC v0.16.0 (`617d35a`, PETIR maths shim, one
//! thread) with `outram-mc-libs`' `openmc_regression_decks/openmc_inputs/
//! run_deck.py`. Both read ENDF/B-VIII.0 HDF5 data. Pass: the same XML as the
//! reference was made from (a digest), then k by generation, the combined k,
//! the source bank after each generation but the last, and the tracks of the
//! first histories, all equal to the bit. The same XML is then read back and
//! run (the XML round trip): k by generation and those source banks must be
//! the reference's too.
//!
//! Results, 2026-12-28 (500 particles, 2 inactive + 3 active batches):
//! all four identical, the XML round trip included: one fuel pin in a reflecting box, one fuel block in a
//! reflecting hexagonal prism, the 7-column cluster with the central control
//! column, and the full core.
//!
//! ~~The block and the full core differed by one last bit.~~ The cause was
//! atom densities, found with an OpenMC build that printed each event: with
//! `units="sum"` OpenMC stores x / S * S, and this crate stored x as written.
//!
//! The XML digests were re-pinned on 2026-12-28, when the exporter was made to
//! flatten `halfspace & intersection` as `openmc.Halfspace.__and__` does;
//! OpenMC's results on the new files are the same as before, and each file now
//! reads and writes back through OpenMC 0.16.0 byte for byte.
//!
//! To remake a reference: `HTTR_LADDER_EXPORT=<dir> cargo test --release -p
//! nee_soon --test httr_ladder_openmc -- --include-ignored`, run `run_deck.py`
//! on each file written, and copy its `K`, `KCOMBINED`, `BANK` and `TRACKS`
//! lines here.

#![cfg(feature = "std")]

/// `seker_bed_xml_keff`'s reader of a `model.xml`, for the run from the file.
#[path = "../../outram-mc-libs/examples/seker_bed_xml_keff.rs"]
#[allow(dead_code)]
mod runner;

use nee_soon::httr::geometry::{httr_block_rung, httr_cluster_rung, httr_openmc_geometry, httr_pin_rung, CompactTracking};
use nee_soon::httr::materials::{httr_openmc_material_set, HttrMaterialConfig};
use nee_soon::httr::spec::{self, RodPositions};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::outrammc as openmc;
use outram_mc_libs::outrammc::data::DataLibrary;
use outram_mc_libs::outrammc::lib::{BankedSite, CsgPowerIteration, KeffSettings, TrackLog, TrackState};
use outram_mc_libs::outrammc::SourceBox;

/// Track states compared, and recorded, as in `run_deck.py`.
const STATES: usize = 100_000;

/// What OpenMC printed for one rung.
struct Reference {
    xml: u64,
    k: &'static [u64],
    combined: (u64, u64),
    banks: &'static [u64],
    tracks: (usize, u64),
}

fn fnv_bytes(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

fn fnv(values: &[f64]) -> u64 {
    fnv_bytes(values.iter().flat_map(|x| x.to_le_bytes()))
}

fn bank_digest(sites: &[BankedSite]) -> u64 {
    fnv(&sites.iter().flat_map(|s| [s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.e, s.wgt]).collect::<Vec<_>>())
}

fn track_digest(states: &[TrackState], n: usize) -> u64 {
    fnv(&states[..n].iter().flat_map(|s| [s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.energy, s.time]).collect::<Vec<_>>())
}

fn settings(particles: usize, half: [f64; 3]) -> (KeffSettings, SourceBox) {
    let keff = KeffSettings { n_particles: particles, n_inactive: 2, n_active: 3, seed: 7, temperature_k: 300.0, ..KeffSettings::default() };
    let source = SourceBox { lower: Position::new(-half[0], -half[1], -half[2]), upper: Position::new(half[0], half[1], half[2]) };
    (keff, source)
}

fn model(geometry: openmc::Geometry, settings: openmc::Settings) -> (openmc::Model, Vec<openmc::data::Nuclide>) {
    let dir = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => std::path::PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let mut model = openmc::Model::new(geometry, settings);
    let nuclides = match DataLibrary::from_xml(&dir.join("cross_sections.xml")).and_then(|library| model.load_data(&library)) {
        Ok(nuclides) => nuclides,
        Err(e) => panic!("{e}"),
    };
    (model, nuclides)
}

fn run(name: &str, geometry: openmc::Geometry, particles: usize, half: [f64; 3], reference: Option<Reference>) {
    let (keff, source) = settings(particles, half);
    let plain = openmc::Settings::from_keff(&keff, source);
    let xml = match openmc::model_xml(&geometry, &plain) {
        Ok(xml) => xml,
        Err(e) => panic!("{name}: {e}"),
    };
    if let Ok(dir) = std::env::var("HTTR_LADDER_EXPORT") {
        let path = std::path::Path::new(&dir).join(format!("{name}.xml"));
        if let Err(e) = std::fs::write(&path, &xml) {
            panic!("{}: {e}", path.display());
        }
        println!("{name} XML 0x{:016x}", fnv_bytes(xml.bytes()));
        return;
    }
    let Some(reference) = reference else { panic!("{name}: no OpenMC reference yet") };
    assert_eq!(fnv_bytes(xml.bytes()), reference.xml, "{name}: model.xml changed since OpenMC ran it");

    let log = TrackLog::new(STATES, STATES);
    let mut tracked = keff.clone();
    tracked.track_log = Some(log.clone());
    let (mut traced, nuclides) = model(geometry.clone(), openmc::Settings::from_keff(&tracked, source));
    let result = match traced.run(&nuclides) {
        Ok(result) => result,
        Err(e) => panic!("{name}: {e}"),
    };
    let states = log.states();
    if let Ok(dir) = std::env::var("HTTR_LADDER_DUMP") {
        let bytes: Vec<u8> = states.iter().flat_map(|s| [s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.energy, s.time]).flat_map(f64::to_le_bytes).collect();
        if let Err(e) = std::fs::write(format!("{dir}/{name}.ours"), bytes) {
            panic!("{e}");
        }
    }
    assert!(states.len() >= reference.tracks.0, "{name}: {} track states", states.len());
    assert_eq!(track_digest(&states, reference.tracks.0), reference.tracks.1, "{name}: particle tracks");
    let k: Vec<u64> = result.k_by_generation.iter().map(|k| k.to_bits()).collect();
    assert_eq!(k, reference.k, "{name}: k by generation");
    assert_eq!(result.k_combined.map(|(k, std)| (k.to_bits(), std.to_bits())), Some(reference.combined), "{name}: combined k");

    // The XML round trip: the written file, read back and run.
    let back = match outram_mc_libs::openmc_xml::read_model(&xml) {
        Ok(back) => back,
        Err(e) => panic!("{name}: {e}"),
    };
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => std::path::PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let (file_materials, file_nuclides) = runner::materials(&back, &library);
    let file_geometry = &back.geometry.geometry;
    let mut iteration = CsgPowerIteration::new(file_geometry, &file_materials, &file_nuclides, source, &keff);
    for (batch, expected) in reference.banks.iter().enumerate() {
        assert!(iteration.step(file_geometry, &file_materials, &file_nuclides).is_some(), "{name}: file batch {}", batch + 1);
        assert_eq!(bank_digest(&iteration.source_sites()), *expected, "{name}: file run, source bank after batch {}", batch + 1);
    }
    let mut k = Vec::new();
    runner::record(file_geometry, &file_materials, &file_nuclides, source, &keff, 0.0, &mut |line| {
        if let ["k", _, bits, _] = line.split(' ').collect::<Vec<_>>()[..] {
            k.push(u64::from_str_radix(bits, 16).ok());
        }
    });
    let expected: Vec<Option<u64>> = reference.k.iter().map(|k| Some(*k)).collect();
    assert_eq!(k, expected, "{name}: file run, k by generation");

    let (model, nuclides) = model(geometry, plain);
    let mut iteration = CsgPowerIteration::new(&model.geometry, &model.materials, &nuclides, source, &keff);
    for (batch, expected) in reference.banks.iter().enumerate() {
        assert!(iteration.step(&model.geometry, &model.materials, &nuclides).is_some(), "{name}: batch {}", batch + 1);
        assert_eq!(bank_digest(&iteration.source_sites()), *expected, "{name}: source bank after batch {}", batch + 1);
    }
}

fn materials() -> Vec<openmc::Material> {
    httr_openmc_material_set(HttrMaterialConfig::benchmark(300.0))
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn pin_matches_openmc() {
    let h = spec::PIN_PITCH / 2.0;
    run("pin", httr_pin_rung(&materials()), 500, [h, h, spec::COMPACT_HALF_HEIGHT], PIN);
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn block_matches_openmc() {
    let h = spec::BLOCK_APOTHEM;
    run("block", httr_block_rung(&materials()), 500, [h, h, spec::BLOCK_HEIGHT / 2.0], BLOCK);
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn cluster_matches_openmc() {
    let h = spec::COLUMN_PITCH;
    run("cluster", httr_cluster_rung(RodPositions::CRITICAL, &materials()), 500, [h, h, spec::FUEL_BOTTOM_Z.abs()], CLUSTER);
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn core_matches_openmc() {
    // The named geometry without the slot list: data loading numbers its own.
    let geometry = httr_openmc_geometry(RodPositions::CRITICAL, CompactTracking::Surface, &materials()).without_nuclide_slots();
    run("core", geometry, 500, [130.0, 130.0, spec::FUEL_BOTTOM_Z.abs()], CORE);
}

const PIN: Option<Reference> = Some(Reference {
    xml: 0xde334252a056ecce,
    k: &[0x3ff6d6b5e0d3ebba, 0x3ff403faa1e2a3b0, 0x3ff6ed35bb38fd38, 0x3ff6d20378c929d0, 0x3ff37733080973d7],
    combined: (0x3ff5bccebeae88f5, 0x3fb22e8fb51a65c6),
    banks: &[0x7929f9fc3359402a, 0x03663b71f2049c6b, 0x21985d292268044a, 0x47a587db5d885058],
    tracks: (4525915, 0xeba67c59ee85fecc),
});
const BLOCK: Option<Reference> = Some(Reference {
    xml: 0x7ccc35783816bf71,
    k: &[0x3ff376c14c5f8b89, 0x3ff544c066601a5f, 0x3ff2d42f47d8d15a, 0x3ff373630c79d1a2, 0x3ff29b17f5a81c35],
    combined: (0x3ff2f638c3539510, 0x3f902dd77ebe96e1),
    banks: &[0xe25362bb1c588652, 0x92d6a731e4de3ad4, 0x5aaadc1d07a3f914, 0x4bb23addd2a4c0bf],
    tracks: (3795740, 0x5f8938d219a3ef1f),
});
const CLUSTER: Option<Reference> = Some(Reference {
    xml: 0x133d2b77f9d230ae,
    k: &[0x3fd79287dfd5a822, 0x3fd6e5dbb3d86b9e, 0x3fd9f3b3b5c5c7f6, 0x3fd79b091430518a, 0x3fd782f034a56b7e],
    combined: (0x3fd85b39aa33d700, 0x3f898b6ae44aa6d4),
    banks: &[0x623d87ecf2e2fd8d, 0xf7bf60a708f6b25a, 0x7d7b84b4b498984e, 0x925af845ef83079c],
    tracks: (1684304, 0x7b4d02205da96676),
});
const CORE: Option<Reference> = Some(Reference {
    xml: 0xaae65e6e21c837a0,
    k: &[0x3fe73d9900c6ab8a, 0x3feb545302ba35ad, 0x3feecd755a762aab, 0x3fef729544bad079, 0x3ff04e7cec750a9a],
    combined: (0x3fef9f017d5e5ac8, 0x3f90f4621608eafb),
    banks: &[0x544c5c9679c41bb4, 0x5a24bce951804dcc, 0x24d5fdc1062036a8, 0xa2f1924ac0dbb29a],
    tracks: (2154628, 0x71cd991d6b3f2778),
});
