// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! FuelFab against CYCLUS + CYCAMORE **built from the pinned commits**
//! (cyclus `d4faab7`, cycamore `fee8c80`), through the shared comparator in
//! `tests/common/cycamore_diff.rs` (gh:#2008).
//!
//! # Methodology
//!
//! 21 decks (`verification_and_validation/cycamore_differential/inputs/fuelfab/`)
//! cover every FuelFab branch: thermal / fast / resonance-integral weights,
//! filler-, fissile-, top-up- and throughput-limited supply, the top-up swap,
//! an idle top-up, mutual fill and fiss commodities with and without
//! preferences, impossible targets on both sides, straight-fill and
//! straight-fiss supply, zero throughput, a blank fissile request, two
//! competing fabs, a two-fab MOX chain (the fab both buys and sells),
//! buffer squashing of different compositions, a nuclide absent from
//! `simple_xs`, and upstream's zero-quantity pop crash. Predictions were
//! committed before the runs (`fuelfab.md`). Each run's transaction table is
//! compared row by row on time, sender, receiver, commodity, quantity and
//! mass fractions. Pass: same row count and every quantity and every mass
//! fraction **bit-identical** (`assert_identical(.., 0.0)`); c20 passes if
//! both codes fail.
//!
//! Nuclear data (caller-supplied, as the crate requires): PyNE `simple_xs`
//! `sigma_f`/`sigma_a` and `atomic_mass` values, read with `h5dump -m %.17g`
//! from `share/cyclus/cyclus_nuc_data.h5` of the pinned CYCLUS install
//! (datasets `/neutron/simple_xs/{thermal,fission_spectrum_ave,
//! resonance_integral}` and `/atomic_mass`), 2026-12-01. Only the nuclides the
//! decks use are listed; Pu-244 is absent from `simple_xs` upstream too.
//!
//! # Results (2026-12-01)
//!
//! 230 of 230 rows bit-identical in quantity and composition over 20 cases
//! (worst relative difference 0); c20 aborts at t=1 in both codes. Per-case
//! table and findings in `fuelfab.md`. Two harness facts this needed, both
//! applied below: CYCLUS simulates each recipe as its recorded, normalised
//! mass fractions (`SimInit::LoadRecipes`), and reports a material still
//! carrying a recipe with those stored fractions (`port_rows_recorded`).

mod common;

use common::cycamore_diff::{assert_identical, compare, ok, parse, port_rows, Row};
use kaki_bukit::agent::AgentRole;
use kaki_bukit::agents::fuel_fab::{SimpleXs, Spectrum};
use kaki_bukit::agents::{AgentKind, FuelFab, Simulation, Sink, Source};
use kaki_bukit::comp_math::{self, CompMap};
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::context::Context;
use kaki_bukit::error::Result;
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::sim::SimInfo;

const U235: i32 = 922350000;
const U238: i32 = 922380000;
const PU239: i32 = 942390000;
const PU240: i32 = 942400000;
const PU241: i32 = 942410000;
const PU242: i32 = 942420000;
const PU244: i32 = 942440000;
const ZR90: i32 = 400900000;

/// PyNE `atomic_mass`, u (see the module doc for provenance).
fn masses() -> AtomicMasses {
    AtomicMasses::from_pairs(&[
        (Nuc::new(U235), 235.043930131),
        (Nuc::new(U238), 238.050788423),
        (Nuc::new(PU239), 239.052163591),
        (Nuc::new(PU240), 240.05381375),
        (Nuc::new(PU241), 241.056851661),
        (Nuc::new(PU242), 242.058742809),
        (Nuc::new(PU244), 244.06420526),
        (Nuc::new(ZR90), 89.90469765899999),
    ])
}

/// PyNE `simple_xs` `(sigma_f, sigma_a)`, barns (see the module doc).
fn xs(s: Spectrum) -> SimpleXs {
    match s {
        Spectrum::Thermal => SimpleXs::from_triples(&[
            (Nuc::new(U235), 584.4, 683.21),
            (Nuc::new(U238), 1.1769999999999999e-05, 2.71701177),
            (Nuc::new(PU239), 747.4, 1017.7),
            (Nuc::new(PU240), 0.05877, 289.45876999999996),
            (Nuc::new(PU241), 1012.0, 1373.5),
            (Nuc::new(PU242), 0.002557, 18.792557),
            (Nuc::new(ZR90), 0.0, 0.01112),
        ]),
        Spectrum::FissionSpectrumAve => SimpleXs::from_triples(&[
            (Nuc::new(U235), 1.235, 1.3356370824080002),
            (Nuc::new(U238), 0.3084, 0.38693190000000005),
            (Nuc::new(PU239), 1.8, 1.856987762176246),
            (Nuc::new(PU240), 1.357, 1.4538418662800001),
            (Nuc::new(PU241), 1.648, 1.7875880227400003),
            (Nuc::new(PU242), 1.127, 1.2215805830999997),
            (Nuc::new(ZR90), 0.0, 0.008203255028999998),
        ]),
        Spectrum::ResonanceIntegral => SimpleXs::from_triples(&[
            (Nuc::new(U235), 278.1, 411.1),
            (Nuc::new(U238), 2.02, 280.12),
            (Nuc::new(PU239), 302.5, 484.0),
            (Nuc::new(PU240), 8.938, 8111.938),
            (Nuc::new(PU241), 572.6, 752.5),
            (Nuc::new(PU242), 5.577, 1135.577),
            (Nuc::new(ZR90), 0.0, 0.1736),
        ]),
        Spectrum::ThermalMaxwellAve | Spectrum::FourteenMeV => {
            panic!("no deck uses this spectrum, so no table is transcribed")
        }
    }
}

/// The decks' recipes, all mass basis (`gen` order in `fuelfab.md`).
fn recipes() -> Vec<(&'static str, Vec<(i32, f64)>)> {
    vec![
        ("natu", vec![(U235, 0.007), (U238, 0.993)]),
        ("uox", vec![(U235, 0.04), (U238, 0.96)]),
        ("depu", vec![(U235, 0.002), (U238, 0.998)]),
        ("u238", vec![(U238, 1.0)]),
        ("pustream", vec![(PU239, 100.0), (PU240, 10.0), (PU241, 1.0), (PU242, 1.0)]),
        ("pustreamlow", vec![(PU239, 80.0), (PU240, 10.0), (PU241, 1.0), (PU242, 1.0)]),
        ("pustreambad", vec![(PU239, 1.0), (PU240, 10.0), (PU241, 1.0), (PU242, 1.0)]),
        ("mox", vec![(U235, 0.7), (U238, 100.0), (PU239, 3.3)]),
        ("moxhi", vec![(U235, 0.5), (U238, 80.0), (PU239, 20.0)]),
        ("puhi", vec![(PU239, 1.0)]),
        ("special", vec![(U235, 7.0), (U238, 86.0), (ZR90, 7.0)]),
        ("pu244mix", vec![(PU239, 90.0), (PU244, 10.0)]),
    ]
}

fn context(duration: i64) -> Context {
    let mut ctx = ok(Context::new(SimInfo::new(duration)), "context");
    for (name, nucs) in recipes() {
        // CYCLUS does not simulate the deck's recipe as written: `cyclus`
        // records it (`Composition::Record`, mass basis normalised to 1),
        // then `SimInit::LoadRecipes` rebuilds it from the recorded
        // `Compositions` rows. Normalising here reproduces that.
        let mut m: CompMap = nucs.into_iter().map(|(n, f)| (Nuc::new(n), f)).collect();
        comp_math::normalize(&mut m, 1.0);
        let c = ok(Composition::from_mass(m, &masses()), "recipe");
        ok(ctx.add_recipe(name, c), "add recipe");
    }
    ctx
}

fn build(duration: i64, facilities: Vec<(&str, AgentKind)>) -> Simulation {
    let mut sim = Simulation::new(context(duration), masses());
    let r = ok(
        sim.add_agent(AgentRole::Region, "R", ":agents:NullRegion", None, AgentKind::Inert),
        "region",
    );
    let i = ok(
        sim.add_agent(AgentRole::Institution, "I", ":agents:NullInst", Some(r), AgentKind::Inert),
        "institution",
    );
    for (name, kind) in facilities {
        ok(sim.add_agent(AgentRole::Facility, name, ":cycamore:x", Some(i), kind), "facility");
    }
    sim
}

fn run(duration: i64, facilities: Vec<(&str, AgentKind)>) -> Simulation {
    let mut sim = build(duration, facilities);
    ok(sim.run(), "run");
    sim
}

/// A recipe source of `commod`, unlimited unless `thr` is given.
fn src(commod: &str, recipe: &str, thr: Option<f64>) -> AgentKind {
    let s = ok(Source::new(commod), "source").with_recipe(recipe);
    AgentKind::Source(match thr {
        Some(t) => ok(s.with_throughput(t), "throughput"),
        None => s,
    })
}

/// A sink of `commods` at `cap` kg/step, requesting `recipe` (or blank).
fn snk(commods: &[&str], recipe: Option<&str>, cap: f64) -> AgentKind {
    let s = ok(ok(Sink::new(commods), "sink").with_capacity(cap), "capacity");
    AgentKind::Sink(match recipe {
        Some(r) => s.with_recipe(r),
        None => s,
    })
}

/// The decks' `ff(..)`: fill and fiss streams, fiss recipe set unless `None`.
#[allow(clippy::too_many_arguments)]
fn ff(
    fill: &[&str],
    fill_recipe: &str,
    fill_size: f64,
    fiss: &[&str],
    fiss_recipe: Option<&str>,
    fiss_size: f64,
    out: &str,
    spectrum: Spectrum,
) -> FuelFab {
    let f = ok(
        FuelFab::new(fill, fill_recipe, fill_size, fiss, fiss_size, out, spectrum, xs(spectrum), masses()),
        "fuelfab",
    );
    match fiss_recipe {
        Some(r) => f.with_fiss_recipe(r),
        None => f,
    }
}

fn thr(f: FuelFab, kg: f64) -> FuelFab {
    ok(f.with_throughput(kg), "fuelfab throughput")
}

fn topup(f: FuelFab, commod: &str, recipe: &str, size: f64) -> FuelFab {
    ok(f.with_topup(commod, recipe, size), "fuelfab topup")
}

/// The decks' `basic(..)`: natu filler, pustream fissile, 1000 kg each.
fn basic(spectrum: Spectrum, fill_size: f64, fiss_size: f64, fiss_recipe: Option<&str>) -> FuelFab {
    ff(&["natu"], "natu", fill_size, &["pu"], fiss_recipe, fiss_size, "fuel", spectrum)
}

fn csv(case: &str) -> String {
    let path = format!(
        "{}/verification_and_validation/cycamore_differential/cyclus_output/fuelfab/{case}.csv",
        env!("CARGO_MANIFEST_DIR")
    );
    match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => panic!("{path}: {e}"),
    }
}

/// [`port_rows`], with CYCLUS's recording rule for recipe compositions.
///
/// CYCLUS writes a composition's `Compositions` rows once, as
/// `Normalize(mass(), 1)`. A recipe is written at input load and rebuilt
/// from those rows with `recorded_ = true`, so a material still carrying the
/// recipe is reported with the recipe's mass map **as loaded** — not
/// normalised a second time, which can move the last bit. The shared
/// `port_rows` always normalises; here a material whose composition equals
/// a context recipe (the port's stand-in for upstream's pointer identity)
/// reports that recipe's mass map unchanged. Every other composition is
/// recorded fresh, as `port_rows` does.
fn port_rows_recorded(sim: &Simulation) -> Vec<Row> {
    let ctx = sim.context();
    let mut rows = port_rows(sim);
    for (row, t) in rows.iter_mut().zip(sim.transactions()) {
        let Some(m) = t.resource.as_material() else { continue };
        for name in ctx.recipe_names() {
            let r = ok(ctx.recipe(name), "recipe");
            if r == m.comp() {
                row.comp = r.mass().iter().filter(|(_, v)| **v != 0.0).map(|(n, v)| (n.0, *v)).collect();
                break;
            }
        }
    }
    rows
}

fn case(name: &str, duration: i64, f: Vec<(&str, AgentKind)>) {
    let o = compare(&port_rows_recorded(&run(duration, f)), &parse(&csv(name)));
    assert_identical(name, &o, 0.0);
}

fn fab(f: FuelFab) -> AgentKind {
    AgentKind::FuelFab(f)
}

fn natu_pu() -> Vec<(&'static str, AgentKind)> {
    vec![("Snat", src("natu", "natu", None)), ("Spu", src("pu", "pustream", None))]
}

fn with(mut a: Vec<(&'static str, AgentKind)>, b: Vec<(&'static str, AgentKind)>) -> Vec<(&'static str, AgentKind)> {
    a.extend(b);
    a
}

const TH: Spectrum = Spectrum::Thermal;

#[test]
fn c01_thermal() {
    let f = vec![("FF", fab(basic(TH, 1000.0, 1000.0, Some("pustream"))))];
    case("c01_thermal", 5, with(with(f, natu_pu()), vec![("K", snk(&["fuel"], Some("uox"), 10.0))]));
}

#[test]
fn c02_fast() {
    let f = vec![("FF", fab(basic(Spectrum::FissionSpectrumAve, 1000.0, 1000.0, Some("pustream"))))];
    case("c02_fast", 5, with(with(f, natu_pu()), vec![("K", snk(&["fuel"], Some("uox"), 10.0))]));
}

#[test]
fn c03_fill_limited() {
    let f = vec![("FF", fab(basic(TH, 5.0, 1000.0, Some("pustream"))))];
    case("c03_fill_limited", 5, with(with(f, natu_pu()), vec![("K", snk(&["fuel"], Some("uox"), 10.0))]));
}

#[test]
fn c04_fiss_limited() {
    let f = vec![("FF", fab(basic(TH, 1000.0, 0.1, Some("pustream"))))];
    case("c04_fiss_limited", 5, with(with(f, natu_pu()), vec![("K", snk(&["fuel"], Some("uox"), 10.0))]));
}

#[test]
fn c05_throughput() {
    let f = vec![("FF", fab(thr(basic(TH, 1000.0, 1000.0, Some("pustream")), 15.0)))];
    case(
        "c05_throughput",
        5,
        with(
            with(f, natu_pu()),
            vec![("A", snk(&["fuel"], Some("uox"), 10.0)), ("B", snk(&["fuel"], Some("uox"), 10.0))],
        ),
    );
}

#[test]
fn c06_fiss_prefs() {
    let f = ok(
        ff(&["natu"], "natu", 1000.0, &["puA", "puB"], Some("pustream"), 1000.0, "fuel", TH).with_fiss_prefs(&[1.0, 2.0]),
        "prefs",
    );
    case(
        "c06_fiss_prefs",
        5,
        vec![
            ("FF", fab(f)),
            ("Snat", src("natu", "natu", None)),
            ("SA", src("puA", "pustream", None)),
            ("SB", src("puB", "pustreamlow", None)),
            ("K", snk(&["fuel"], Some("uox"), 10.0)),
        ],
    );
}

#[test]
fn c07_fill_mutual() {
    let f = ff(&["natu", "depu"], "natu", 1000.0, &["pu"], Some("pustream"), 1000.0, "fuel", TH);
    case(
        "c07_fill_mutual",
        5,
        vec![
            ("FF", fab(f)),
            ("Snat", src("natu", "natu", None)),
            ("Sdep", src("depu", "depu", None)),
            ("Spu", src("pu", "pustream", None)),
            ("K", snk(&["fuel"], Some("uox"), 10.0)),
        ],
    );
}

fn swap_deck(topup_size: f64) -> Vec<(&'static str, AgentKind)> {
    let f = ff(&["natu"], "natu", 10000.0, &["pubad"], Some("pustreambad"), 10000.0, "fuel", TH);
    let f = thr(topup(f, "pu", "pustream", topup_size), 10000.0);
    vec![
        ("FF", fab(f)),
        ("Snat", src("natu", "natu", None)),
        ("Sbad", src("pubad", "pustreambad", None)),
        ("Spu", src("pu", "pustream", None)),
        ("K", snk(&["fuel"], Some("uox"), 10.0)),
    ]
}

#[test]
fn c08_topup_swap() {
    case("c08_topup_swap", 4, swap_deck(10000.0));
}

#[test]
fn c09_topup_idle() {
    let f = topup(basic(TH, 1000.0, 1000.0, Some("pustream")), "uoxc", "uox", 100.0);
    case(
        "c09_topup_idle",
        5,
        with(
            with(vec![("FF", fab(f))], natu_pu()),
            vec![("Suox", src("uoxc", "uox", None)), ("K", snk(&["fuel"], Some("uox"), 10.0))],
        ),
    );
}

#[test]
fn c10_topup_limited() {
    case("c10_topup_limited", 5, swap_deck(0.1));
}

#[test]
fn c11_impossible() {
    let f = vec![("FF", fab(basic(TH, 1000.0, 1000.0, Some("pustream"))))];
    case(
        "c11_impossible",
        4,
        with(
            with(f, natu_pu()),
            vec![("Khi", snk(&["fuel"], Some("puhi"), 10.0)), ("Klo", snk(&["fuel"], Some("depu"), 10.0))],
        ),
    );
}

#[test]
fn c12_straight_fill() {
    let f = thr(ff(&["anything"], "natu", 100.0, &["nothing"], Some("pustream"), 100.0, "recyclefuel", TH), 100.0);
    case(
        "c12_straight_fill",
        6,
        vec![
            ("FF", fab(f)),
            ("Sany", src("anything", "natu", None)),
            ("K", snk(&["recyclefuel"], Some("natu"), 100.0)),
        ],
    );
}

#[test]
fn c13_straight_fiss() {
    let f = thr(ff(&["nothing"], "natu", 100.0, &["anything"], Some("pustream"), 100.0, "recyclefuel", TH), 100.0);
    case(
        "c13_straight_fiss",
        6,
        vec![
            ("FF", fab(f)),
            ("Sany", src("anything", "pustream", None)),
            ("K", snk(&["recyclefuel"], Some("pustream"), 100.0)),
        ],
    );
}

#[test]
fn c14_zero_throughput() {
    let f = ff(&["natu"], "natu", 3.9, &["spentuox"], Some("pustream"), 3.5, "dummyout", TH);
    let f = thr(topup(f, "uoxc", "uox", 3.3), 0.0);
    case(
        "c14_zero_throughput",
        10,
        vec![
            ("FF", fab(f)),
            ("Suox", src("uoxc", "uox", Some(1.0))),
            ("Sspent", src("spentuox", "pustream", Some(1.0))),
            ("Snat", src("natu", "natu", Some(1.0))),
        ],
    );
}

#[test]
fn c15_mox_chain() {
    let f1 = ff(&["natu"], "natu", 1000.0, &["pu"], Some("pustream"), 1000.0, "moxhic", TH);
    let f2 = ff(&["depu"], "depu", 1000.0, &["moxhic"], Some("moxhi"), 50.0, "fuel", TH);
    case(
        "c15_mox_chain",
        6,
        vec![
            ("FF1", fab(f1)),
            ("FF2", fab(f2)),
            ("Snat", src("natu", "natu", None)),
            ("Spu", src("pu", "pustream", None)),
            ("Sdep", src("depu", "depu", None)),
            ("K", snk(&["fuel"], Some("mox"), 10.0)),
        ],
    );
}

#[test]
fn c16_no_fiss_recipe() {
    let f = vec![("FF", fab(basic(TH, 1000.0, 1000.0, None)))];
    case("c16_no_fiss_recipe", 5, with(with(f, natu_pu()), vec![("K", snk(&["fuel"], Some("uox"), 10.0))]));
}

#[test]
fn c17_competing() {
    let fa = thr(ff(&["natu"], "natu", 1000.0, &["pu"], Some("pustream"), 1000.0, "fuel", TH), 6.0);
    let fb = thr(ff(&["depu"], "depu", 1000.0, &["pu"], Some("pustream"), 1000.0, "fuel", TH), 6.0);
    case(
        "c17_competing",
        4,
        vec![
            ("FA", fab(fa)),
            ("FB", fab(fb)),
            ("Snat", src("natu", "natu", None)),
            ("Sdep", src("depu", "depu", None)),
            ("Spu", src("pu", "pustream", None)),
            ("K", snk(&["fuel"], Some("uox"), 10.0)),
        ],
    );
}

#[test]
fn c18_homogenous() {
    let f = thr(ff(&["u"], "u238", 40.0, &["stream1"], Some("pustream"), 4.0, "out", TH), 1e10);
    case(
        "c18_homogenous",
        5,
        vec![
            ("FF", fab(f)),
            ("S1", src("stream1", "special", Some(0.01))),
            ("S2", src("stream1", "natu", Some(3.98))),
            ("Su", src("u", "u238", None)),
            ("KA", snk(&["out"], Some("depu"), 4.0)),
            ("KB", snk(&["out"], Some("depu"), 4.0)),
        ],
    );
}

#[test]
fn c19_pu244() {
    let f = ff(&["natu"], "natu", 1000.0, &["pu"], Some("pu244mix"), 1000.0, "fuel", TH);
    case(
        "c19_pu244",
        5,
        vec![
            ("FF", fab(f)),
            ("Snat", src("natu", "natu", None)),
            ("Spu", src("pu", "pu244mix", None)),
            ("K", snk(&["fuel"], Some("uox"), 10.0)),
        ],
    );
}

/// CYCLUS aborts this deck at t=1 with "cannot squash zero resources
/// together" (no table is written). The port must fail the same way, in
/// the same step.
#[test]
fn c20_blank_sink_fails_in_both_codes() {
    let f = ff(&["u"], "u238", 1000.0, &["pu"], Some("pustream"), 1000.0, "fuel", TH);
    let mut sim = build(
        4,
        vec![
            ("FF", fab(f)),
            ("Su", src("u", "u238", None)),
            ("Spu", src("pu", "pustream", None)),
            ("K", snk(&["fuel"], None, 10.0)),
        ],
    );
    let r: Result<()> = sim.run();
    match r {
        Ok(()) => panic!("c20: the port ran a deck CYCLUS aborts"),
        Err(e) => {
            assert_eq!(e, kaki_bukit::error::CyclusError::Value("cannot squash an empty resource list"));
            assert_eq!(sim.context().time(), 1, "c20: CYCLUS aborts at t=1");
        }
    }
}

#[test]
fn c21_resonance() {
    let f = basic(Spectrum::ResonanceIntegral, 1000.0, 1000.0, Some("puhi"));
    case(
        "c21_resonance",
        5,
        vec![
            ("FF", fab(f)),
            ("Snat", src("natu", "natu", None)),
            ("Spu", src("pu", "puhi", None)),
            ("K", snk(&["fuel"], Some("uox"), 10.0)),
        ],
    );
}
