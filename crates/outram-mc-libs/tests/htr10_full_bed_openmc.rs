// SPDX-License-Identifier: AGPL-3.0-only

//! **The full HTR-10 model, batch by batch, against OpenMC v0.16.0** (step 4 of
//! the pebble ladder, gh:#2231).
//!
//! **Methodology.** `full_bed/model.xml.zz` is `assemble_explicit_triso(8, 12)`
//! as written by `nee_soon`'s `htr10_openmc_xml_export` (500 particles, 3
//! inactive + 5 active, seed 1), zlib-compressed. OpenMC ran it with PETIR's
//! maths, one thread, ENDF/B-VIII.0 HDF5: `openmc_record.txt` holds its source
//! and fission banks and its collision, absorption, track-length and combined
//! `k` per batch, `openmc_tally.txt` the sum and sum of squares of flux, total,
//! absorption, fission and nu-fission in every material. The port runs the same
//! file through the same code as the `seker_bed_xml_keff` example. Pass: every
//! record line, every tally bin and the first 1000 histories' track states are
//! bit-identical.
//!
//! **Results (2026-12-25):** identical: 16 banks, 8 `k` lines, 180 tally bins
//! (107 non-zero), 1 662 012 track states. A separate 5000-particle, 20-batch
//! run matched the same way (40 banks, 20 `k` lines, 180 bins).
//!
//! Until 2026-12-25 the two codes differed from batch 1: OpenMC misreads
//! `~(a | b c)`, which the writer used for the rod and absorber-ball slots.
//! Method and pictures: `verification_and_validation/pebble_ladder_2231/`.

#![cfg(feature = "std")]

#[allow(dead_code)]
#[path = "../examples/seker_bed_xml_keff.rs"]
mod runner;

use outram_mc_libs::openmc_xml::{self, SourceSpace};
use outram_mc_libs::outrammc;
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::track_output::TrackLog;
use outram_mc_libs::physics::transport_csg::SourceBox;
use outram_mc_libs::tally::filter::{FilterKind, MaterialFilter};
use outram_mc_libs::tally::tally::{ScoreType, Tally};

/// `(states, FNV-1a)` of OpenMC's track file, as `run_deck.py` digests it.
const OPENMC_TRACKS: (usize, u64) = (1_662_012, 0xd6c6_5db3_6f27_ea58);

fn text(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/pebble_ladder_2231/full_bed")
        .join(name);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => panic!("committed: {}: {e}", path.display()),
    };
    let bytes = if name.ends_with(".zz") {
        match miniz_oxide::inflate::decompress_to_vec_zlib(&bytes) {
            Ok(bytes) => bytes,
            Err(e) => panic!("{name}: {e}"),
        }
    } else {
        bytes
    };
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => panic!("{name}: {e}"),
    }
}

/// The record's physics lines, without the header and the timings.
fn physics(lines: &[String]) -> Vec<String> {
    let starts = |l: &str, p: &str| l.starts_with(p);
    lines
        .iter()
        .filter(|l| ["source ", "k ", "fission ", "next ", "gen "].iter().any(|p| starts(l, p)))
        .map(|l| match l.rsplit_once(' ') {
            Some((head, _seconds)) if l.starts_with("gen ") => head.to_string(),
            _ => l.clone(),
        })
        .collect()
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn the_full_bed_matches_openmc_in_every_batch() {
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(library) => library,
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let model = match openmc_xml::read_model(&text("model.xml.zz")) {
        Ok(model) => model,
        Err(e) => panic!("{e}"),
    };
    let (materials, nuclides) = runner::materials(&model, std::path::Path::new(&library));
    let Some(SourceSpace::Box { lower, upper, only_fissionable }) = model.settings.source else {
        panic!("the deck has a box source");
    };
    let settings = KeffSettings {
        n_particles: model.settings.particles,
        n_inactive: model.settings.inactive,
        n_active: model.settings.batches - model.settings.inactive,
        seed: model.settings.seed,
        source_only_fissionable: only_fissionable,
        ..KeffSettings::default()
    };
    let geometry = &model.geometry.geometry;
    let source = SourceBox { lower, upper };

    let mut ours = Vec::new();
    runner::record(geometry, &materials, &nuclides, source, &settings, 0.0, &mut |l| ours.push(l));
    let openmc: Vec<String> = text("openmc_record.txt").lines().map(String::from).collect();
    let (ours, openmc) = (physics(&ours), physics(&openmc));
    assert_eq!(ours.len(), openmc.len(), "record lines");
    for (ours, openmc) in ours.iter().zip(&openmc) {
        assert_eq!(ours, openmc);
    }

    let log = TrackLog::new(1000, 1_000_000);
    let mut traced = settings.clone();
    traced.track_log = Some(log.clone());
    let mut tally = Tally::new(
        1,
        "materials",
        vec![FilterKind::Material(MaterialFilter { material_indices: (0..materials.len()).collect() })],
        vec![ScoreType::Flux, ScoreType::Total, ScoreType::Absorption, ScoreType::Fission, ScoreType::NuFission],
    );
    // The same deck through `openmc.Model.from_model_xml`, which reads files.
    let deck = match tempfile::NamedTempFile::new() {
        Ok(f) => f,
        Err(e) => panic!("temporary deck: {e}"),
    };
    if let Err(e) = std::fs::write(deck.path(), text("model.xml.zz")) {
        panic!("temporary deck: {e}");
    }
    let mut run = match outrammc::Model::from_model_xml(deck.path()) {
        Ok(run) => run,
        Err(e) => panic!("{e}"),
    };
    run.materials = materials.clone();
    run.settings = outrammc::Settings::from_keff(&traced, source);
    if let Err(e) = run.run_tallied(&nuclides, Some(&mut tally)) {
        panic!("{e}");
    }
    let bins: Vec<String> = tally.bins.iter().map(|b| format!("{:?} {:?}", b.sum, b.sum_sq)).collect();
    // Compared as bits: Python writes some floats in another spelling.
    let bits = |l: &str| l.split(' ').map(|v| v.parse::<f64>().map(f64::to_bits)).collect::<Vec<_>>();
    let expected = text("openmc_tally.txt");
    assert_eq!(bins.len(), expected.lines().count(), "tally bins");
    for (i, (ours, openmc)) in bins.iter().zip(expected.lines()).enumerate() {
        assert_eq!(bits(ours), bits(openmc), "tally bin {i}: {ours} / {openmc}");
    }

    let states = log.states();
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    for s in states.iter().take(OPENMC_TRACKS.0) {
        for v in [s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.energy, s.time] {
            for byte in v.to_le_bytes() {
                digest = (digest ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    assert_eq!((states.len().min(OPENMC_TRACKS.0), digest), OPENMC_TRACKS, "particle tracks");
}
