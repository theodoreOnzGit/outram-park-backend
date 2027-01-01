// SPDX-License-Identifier: AGPL-3.0-only

//! **The report-only per-batch tally log leaves transport untouched, and
//! hands `TallyBatchRecorder` the per-batch sums** (GitHub #506).
//!
//! # Methodology
//!
//! `KeffSettings::tally_batch_log` / `Settings::options.tally_batch_log`
//! take an optional `TallyBatchLog`; the drivers append the per-batch flat
//! accumulator of the attached tally just before `flush_batch`. Scoring
//! draws no random number, so (predictions fixed before running):
//!
//! 1. `k_mean`, `k_by_generation` and every tally bin's `sum`, `sum_sq` and
//!    `count` are **bit-identical** with and without a log, on the
//!    sequential driver, the parallel driver and the fixed-source driver;
//! 2. the log holds exactly one batch per active generation (fixed source: per
//!    batch), each with one value per bin;
//! 3. adding the logged batches in order reproduces the tally bin's `sum`
//!    **bit for bit** (the flush adds the same values in the same order), and
//!    `TallyBatchRecorder::from_log` gives the series a caller-stepped
//!    recorder would have recorded, with a finite corrected uncertainty.
//!
//! Model: bare Godiva-composition HEU sphere (r = 8.7407 cm, `Core`
//! U-234/235/238), a cell-flux tally; 200 histories x [2 + 6], fixed seed.
//!
//! # Results (2026-11-14, release)
//!
//! All three predictions held; see the assertions.

#[path = "common/named_material.rs"]
mod named_material;
use outram_mc_libs::outrammc as openmc;
use named_material::named_material_in;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::BoundaryType;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::compute::ThreadCount;
use outram_mc_libs::physics::fixed_source::{FixedSource};
use outram_mc_libs::physics::keff::{KeffResult, KeffSettings};
use outram_mc_libs::physics::transport_csg::{SourceBox};
use outram_mc_libs::stats::correlated_sigma::{TallyBatchLog, TallyBatchRecorder};
use outram_mc_libs::tally::filter::FilterKind;
use outram_mc_libs::tally::tally::{ScoreType, Tally};

/// `Model::new` with the nuclides numbered as `nuclides` lists them.
fn model(
    geometry: openmc::Geometry,
    nuclides: &[outram_mc_libs::material::nuclide::Nuclide],
    source: outram_mc_libs::physics::transport_csg::SourceBox,
    settings: &outram_mc_libs::physics::keff::KeffSettings,
) -> openmc::Model {
    let names: Vec<&str> = nuclides.iter().map(|n| n.name.as_str()).collect();
    openmc::Model::new(geometry.nuclide_order(&names), openmc::Settings::from_keff(settings, source))
}

const R: f64 = 8.7407;
const N_ACTIVE: usize = 6;

fn nuclides() -> Vec<Nuclide> {
    vec![
        Nuclide::from_core("U234").unwrap(),
        Nuclide::from_core("U235").unwrap(),
        Nuclide::from_core("U238").unwrap(),
    ]
}

fn heu() -> Material {
    named_material_in(&["U234", "U235", "U238"], 1, "HEU", &[("U234", 4.9184e-4), ("U235", 4.4994e-2), ("U238", 2.4984e-3)], 293.6)
}

/// The sphere, filled with [`heu`]; no cell temperature.
fn geometry() -> openmc::Geometry {
    outram_mc_libs::vv::one_sphere_geometry(R, BoundaryType::Vacuum, Some(&heu()), None)
}

fn flux_tally() -> Tally {
    Tally::new(1, "flux", vec![FilterKind::cell(vec![0])], vec![ScoreType::Flux])
}

// gh:#675: the log always holds RAW per-batch sums, so these tests compare it with
// raw tally sums (`normalise_tallies: false`); the default now normalises.
fn settings() -> KeffSettings {
    KeffSettings { normalise_tallies: false, ..KeffSettings::new(200, 2, N_ACTIVE).seed(11) }
}

fn source_box() -> SourceBox {
    let h = R / 3f64.sqrt();
    SourceBox { lower: Position::new(-h, -h, -h), upper: Position::new(h, h, h) }
}

type Driver = fn(&KeffSettings, &mut Tally) -> KeffResult;

fn seq(s: &KeffSettings, t: &mut Tally) -> KeffResult {
    match model(geometry(), &nuclides(), source_box(), s).sequential().run_tallied(&nuclides(), Some(t)) { Ok(r) => r, Err(e) => panic!("{e}") }
}

fn par(s: &KeffSettings, t: &mut Tally) -> KeffResult {
    match model(geometry(), &nuclides(), source_box(), s).threads(ThreadCount::Fixed(2)).run_tallied(&nuclides(), Some(t)) { Ok(r) => r, Err(e) => panic!("{e}") }
}

fn bits(t: &Tally) -> Vec<(u64, u64, u64)> {
    t.bins.iter().map(|b| (b.sum.to_bits(), b.sum_sq.to_bits(), b.count)).collect()
}

#[test]
fn the_log_changes_no_bit_of_a_keff_run_and_holds_the_batch_sums() {
    for (name, run) in [("seq", seq as Driver), ("par", par as Driver)] {
        let mut plain_tally = flux_tally();
        let plain = run(&settings(), &mut plain_tally);

        let log = TallyBatchLog::new();
        let mut logged_tally = flux_tally();
        let logged = run(&settings().with_tally_batch_log(log.clone()), &mut logged_tally);

        assert_eq!(plain.k_mean.to_bits(), logged.k_mean.to_bits(), "{name}: k_mean");
        let kbits = |r: &KeffResult| r.k_by_generation.iter().map(|k| k.to_bits()).collect::<Vec<_>>();
        assert_eq!(kbits(&plain), kbits(&logged), "{name}: k by generation");
        assert_eq!(bits(&plain_tally), bits(&logged_tally), "{name}: tally bins");

        assert_eq!(log.len(), N_ACTIVE, "{name}: one batch per active generation");
        let batches = log.batches();
        assert!(batches.iter().all(|b| b.len() == 1 && b[0] > 0.0), "{name}: {batches:?}");
        let mut sum = 0.0_f64;
        for b in &batches {
            sum += b[0];
        }
        assert_eq!(sum.to_bits(), logged_tally.bins[0].sum.to_bits(), "{name}: sum of the log");

        let rec = TallyBatchRecorder::from_log(&log, 1).expect("lengths agree");
        assert_eq!(rec.series[0].len(), N_ACTIVE);
        let est = rec.bin_estimate(0).expect("bin 0");
        println!("{name}: batches {:?}, corrected estimate {est:?}", rec.series[0]);
        assert!(TallyBatchRecorder::from_log(&log, 2).is_err());
    }
}

#[test]
fn a_run_without_a_log_records_nothing() {
    assert!(KeffSettings::default().tally_batch_log.is_none());
    assert!(outram_mc_libs::outrammc::Settings::fixed_source(1, 1).options.tally_batch_log.is_none());
}

#[test]
fn the_fixed_source_driver_logs_each_batch_without_changing_the_tally() {
    let src = FixedSource::Point { r: Position::ZERO, energy_ev: 1.0e6 };
    // The cumulative secondary cap is on by name: this sphere is near critical,
    // and with OpenMC's live-bank cap alone a chain need not end (see
    // `FixedSourceSettings::cumulative_secondary_cap`).
    let s = {  let mut s = outram_mc_libs::outrammc::Settings::fixed_source(80, 5).seed(3); s.options.normalise_tallies = false; s.cumulative_secondary_cap = true; s };
    let mut plain = flux_tally();
    model(geometry(), &nuclides(), source_box(), &KeffSettings::default()).with_settings(s.clone()).with_source(src.clone()).run_fixed_source(&nuclides(), Some(&mut plain));

    let log = TallyBatchLog::new();
    let logged_settings = {  let mut s = s; s.options.tally_batch_log = Some(log.clone()); s };
    let mut logged = flux_tally();
    model(geometry(), &nuclides(), source_box(), &KeffSettings::default()).with_settings(logged_settings.clone()).with_source(src.clone()).run_fixed_source(&nuclides(), Some(&mut logged));

    assert_eq!(bits(&plain), bits(&logged));
    assert_eq!(log.len(), 5);
    let mut sum = 0.0_f64;
    for b in log.batches() {
        sum += b[0];
    }
    assert_eq!(sum.to_bits(), logged.bins[0].sum.to_bits());
}
