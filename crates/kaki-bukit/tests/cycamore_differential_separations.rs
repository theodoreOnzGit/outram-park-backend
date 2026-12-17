// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! CYCAMORE `Separations` against CYCLUS + CYCAMORE **built from the pinned
//! commits** (cyclus `d4faab7`, cycamore `fee8c80`), gh:#2009.
//!
//! # Methodology
//!
//! Twenty decks, `verification_and_validation/cycamore_differential/inputs/
//! separations/s01..s20.xml`, each rebuilt here facility for facility (same
//! order, same parameters, the decks' recipes in mass basis so atomic masses
//! cannot enter a recorded number). Predictions for every case were written
//! and committed in `separations.md` before any deck was run. Two reference
//! tables per case, both produced by the pinned build:
//!
//! - `cyclus_output/separations/<case>.csv` (`run_cyclus.sh`): every
//!   transaction, compared with the shared comparator
//!   (`tests/common/cycamore_diff.rs`) on time, sender, receiver, commodity,
//!   quantity and mass fractions, **bit for bit** (`assert_identical(.., 0.0)`).
//! - `cyclus_output/separations/<case>.events.csv`
//!   (`run_separations_events.sh`): every `SeparationEvents` row (feed mass
//!   popped per Tick, mass pushed into each stream), compared bit for bit and
//!   in order against [`Separations::events`]. These see the Tick arithmetic
//!   before trading blurs it.
//!
//! Cases where upstream throws (`<case>.failed` holds the message) pass when
//! the port returns an error **at the same time step**, of the same kind.
//!
//! # Results (2026-12-01)
//!
//! Full table in `verification_and_validation/cycamore_differential/
//! separations.md` ("Results"). Summary:
//!
//! - **14 running cases** (s01-s09, s11-s13, s18, s19): **472 of 472**
//!   comparable transaction rows bit-identical in quantity and in every mass
//!   fraction, and **343 of 343** `SeparationEvents` values bit-identical.
//!   Two (time, sender, receiver, commodity) groups, s09 t=8 KR and s13 t=7
//!   KW, are cut into 2 rows by the port and 1 by CYCLUS (heap-address bid
//!   order, see [`case`]); their totals agree to 3.7e-16 and 0 relative.
//! - **Upstream throws in 5 archetype cases**, and the port fails at the same
//!   step with the same error: s10 (leftover buffer overflow, t=2), s14 (zero
//!   throughput, t=1), s15 (element U + nuclide U235 over-separation, t=1),
//!   s16 (cumulative efficiency > 1, t=0). s17 (leftover commodity shared
//!   with a stream) throws upstream at t=1 only in its heap-address trade
//!   order; the port runs (see the test's doc comment), and a unit test shows
//!   the port throws the same error in upstream's order.
//! - **s20**: upstream fails in its SQLite backend (`TimeSeriessupplydefault-
//!   waste-stream` is not a valid table name: every Separations with the
//!   default `leftover_commod` crashes CYCLUS's SQLite output). No
//!   counterpart in a kernel without a database; the port runs.
//!
//! Two harness facts found here, both fixed before these numbers were taken:
//! SQLite's `printf('%.17g')` stops at 16 significant digits (now `%!.17g`
//! in `run_cyclus.sh`), and CYCLUS runs on recipes re-read from its own
//! output database, i.e. normalised mass fractions (see [`recipe`]).

mod common;

use common::cycamore_diff::{assert_identical, compare, ok, parse, port_rows};
use kaki_bukit::agent::{AgentId, AgentRole};
use kaki_bukit::agents::separations::SeparationEvent;
use kaki_bukit::agents::{AgentKind, Separations, Simulation, Sink, Source};
use kaki_bukit::comp_math::CompMap;
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::context::Context;
use kaki_bukit::error::CyclusError;
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::sim::SimInfo;

const U: i32 = 920000000;
const U235: i32 = 922350000;
const PU: i32 = 940000000;
const PU239: i32 = 942390000;
const PU241: i32 = 942410000;
const AM: i32 = 950000000;
const AM241: i32 = 952410000;
const CS: i32 = 550000000;
const SR: i32 = 380000000;
/// Upstream `CY_LARGE_DOUBLE`, the Source and Separations throughput default.
const LARGE: f64 = 1e299;

/// A deck recipe **as CYCLUS holds it during the run**: CYCLUS writes the
/// XML recipe to the output database as normalised mass fractions
/// (`Composition::Record`, `Normalize(&cm, 1)`) and the simulation then
/// re-reads every recipe from that table (`SimInit::LoadRecipes` ->
/// `LoadComposition`), so the composition agents use is the deck's values
/// times `1 / sum`, not the deck's values. Found by this differential: with
/// the raw deck values every separated quantity differed from CYCLUS by one
/// ulp; with the normalised map they are identical.
fn recipe(pairs: &[(i32, f64)]) -> Composition {
    let mut m: CompMap = pairs.iter().map(|(n, v)| (Nuc::new(*n), *v)).collect();
    kaki_bukit::comp_math::normalize(&mut m, 1.0);
    ok(Composition::from_mass(m, &AtomicMasses::MassNumber), "recipe")
}

/// The decks' two recipes, verbatim.
fn context(duration: i64) -> Context {
    let mut ctx = ok(Context::new(SimInfo::new(duration)), "context");
    let spent = recipe(&[
        (922350000, 0.8),
        (922380000, 93.5),
        (942390000, 0.6),
        (942400000, 0.25),
        (942410000, 0.1),
        (952410000, 0.05),
        (551370000, 0.2),
        (380900000, 0.1),
    ]);
    let spent2 = recipe(&[
        (922350000, 1.5),
        (922380000, 92.0),
        (942390000, 1.0),
        (952410000, 0.2),
        (551370000, 0.4),
    ]);
    ok(ctx.add_recipe("spent", spent), "spent");
    ok(ctx.add_recipe("spent2", spent2), "spent2");
    ctx
}

fn src(commod: &str, thr: f64, rec: Option<&str>) -> AgentKind {
    let s = ok(ok(Source::new(commod), "source").with_throughput(thr), "thr");
    AgentKind::Source(match rec {
        Some(r) => s.with_recipe(r),
        None => s,
    })
}

fn snk(commods: &[&str], cap: f64, pref: Option<f64>) -> AgentKind {
    let s = ok(ok(Sink::new(commods), "sink").with_capacity(cap), "cap");
    AgentKind::Sink(match pref {
        Some(p) => ok(s.with_preferences(&[p]), "pref"),
        None => s,
    })
}

type Effs = Vec<(i32, f64)>;

/// A Separations as the decks' generator writes one: leftover commodity
/// `waste` unless `lcommod` says otherwise (`None` keeps upstream's default).
#[allow(clippy::too_many_arguments)]
fn sep(
    feeds: &[&str],
    feedbuf: f64,
    streams: &[(&str, f64, Effs)],
    prefs: Option<&[f64]>,
    rec: Option<&str>,
    thr: f64,
    lcommod: Option<&str>,
    lbuf: Option<f64>,
) -> AgentKind {
    let mut s = ok(Separations::new(feeds, feedbuf), "separations").with_throughput(thr);
    if let Some(p) = prefs {
        s = ok(s.with_feed_commod_prefs(p), "prefs");
    }
    if let Some(r) = rec {
        s = s.with_feed_recipe(r);
    }
    if let Some(l) = lcommod {
        s = s.with_leftover_commod(l);
    }
    if let Some(b) = lbuf {
        s = ok(s.with_leftoverbuf_size(b), "leftoverbuf");
    }
    for (commod, buf, effs) in streams {
        let e: Vec<(Nuc, f64)> = effs.iter().map(|(n, v)| (Nuc::new(*n), *v)).collect();
        s = ok(s.with_stream(commod, *buf, &e), "stream");
    }
    AgentKind::Separations(s)
}

/// Simple form: leftover commodity `waste`, default leftover buffer.
fn sepw(feeds: &[&str], feedbuf: f64, streams: &[(&str, f64, Effs)], thr: f64) -> AgentKind {
    sep(feeds, feedbuf, streams, None, None, thr, Some("waste"), None)
}

fn build(duration: i64, facilities: Vec<(&str, AgentKind)>) -> Simulation {
    let mut sim = Simulation::new(context(duration), AtomicMasses::MassNumber);
    let r = ok(
        sim.add_agent(AgentRole::Region, "R", ":agents:NullRegion", None, AgentKind::Inert),
        "region",
    );
    let i = ok(
        sim.add_agent(AgentRole::Institution, "I", ":agents:NullInst", Some(r), AgentKind::Inert),
        "institution",
    );
    for (name, kind) in facilities {
        ok(
            sim.add_agent(AgentRole::Facility, name, ":cycamore:x", Some(i), kind),
            "facility",
        );
    }
    sim
}

/// The port's `SeparationEvents`, in upstream's dump order (agent id, then
/// insertion), as (prototype, time, event, value, type).
fn port_events(sim: &Simulation) -> Vec<(String, i64, String, f64, String)> {
    let mut out = Vec::new();
    let mut id = 0;
    loop {
        let kind = match sim.agent(AgentId(id)) {
            Ok(k) => k,
            Err(_) => break,
        };
        if let AgentKind::Separations(s) = kind {
            let proto = match sim.info(AgentId(id)) {
                Ok(info) => info.prototype.clone(),
                Err(e) => panic!("agent {id}: {e:?}"),
            };
            for SeparationEvent { time, event, value, kind } in s.events() {
                out.push((proto.clone(), *time, (*event).to_string(), *value, kind.clone()));
            }
        }
        id += 1;
    }
    out
}

fn parse_events(csv: &str) -> Vec<(String, i64, String, f64, String)> {
    csv.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.trim_end_matches('\r').split(',').collect();
            let t = match f[1].parse::<i64>() {
                Ok(t) => t,
                Err(e) => panic!("time {:?}: {e}", f[1]),
            };
            let v = match f[3].parse::<f64>() {
                Ok(v) => v,
                Err(e) => panic!("value {:?}: {e}", f[3]),
            };
            (f[0].trim_matches('"').to_string(), t, f[2].trim_matches('"').to_string(), v, f[4].trim_matches('"').to_string())
        })
        .collect()
}

/// The port's transaction rows, with one recording rule of CYCLUS's applied:
/// a recipe composition reloaded from the database (`LoadComposition`) is
/// marked `recorded_` under its original `QualId`, so its `Compositions`
/// rows are the stored mass fractions **as they are**, never renormalised;
/// every other composition is recorded as `Normalize(mass, 1)`, which is what
/// `port_rows` computes. A row whose composition is a recipe therefore
/// reports the recipe's mass map directly.
fn rows(sim: &Simulation) -> Vec<common::cycamore_diff::Row> {
    let recipes: Vec<Composition> = ["spent", "spent2"]
        .iter()
        .map(|n| ok(sim.context().recipe(n), "recipe").clone())
        .collect();
    let mut out = port_rows(sim);
    for (row, t) in out.iter_mut().zip(sim.transactions()) {
        if let Some(m) = t.resource.as_material() {
            if recipes.iter().any(|r| r == m.comp()) {
                row.comp = m.comp().mass().iter().map(|(n, v)| (n.0, *v)).collect();
            }
        }
    }
    out
}

/// A (time, sender, receiver, commodity) group of transaction rows.
type Group = (i64, &'static str, &'static str, &'static str);

fn in_group(r: &common::cycamore_diff::Row, g: &Group) -> bool {
    r.time == g.0 && r.sender == g.1 && r.receiver == g.2 && r.commodity == g.3
}

/// Total mass of each nuclide over `rows`, in kilograms.
fn nuclide_masses(rows: &[&common::cycamore_diff::Row]) -> Vec<(i32, f64)> {
    let mut m: std::collections::BTreeMap<i32, f64> = std::collections::BTreeMap::new();
    for r in rows {
        for (n, f) in &r.comp {
            *m.entry(*n).or_insert(0.0) += r.qty * f;
        }
    }
    m.into_iter().collect()
}

/// Runs a case whose upstream run succeeded and asserts bit-identity of the
/// transaction table and of the `SeparationEvents` table.
///
/// `split` names the groups where CYCLUS and the port cut one step's sale
/// into a different number of rows. That happens when a buffer holding two
/// materials bids both on one request and the greedy solver's arc order
/// decides whether one arc or two carry the match. Upstream keeps a
/// portfolio's bids in `std::set<Bid<T>*>`, ordered by **heap address**
/// (`bid_portfolio.h`), so that order is whatever glibc's allocator returned
/// that run; the port's arena order is insertion order. It cannot be
/// reproduced, and it does not change what is sold: `GetMatlTrades` pops the
/// matched total from the buffer front either way. For a named group the
/// test asserts (1) the row counts really differ (so the list cannot hide a
/// group that would have matched), (2) the total quantity and each nuclide's
/// total mass agree within 1e-12 relative (round-off of the different
/// squash/split arithmetic; measured values are in the report line), and
/// every row outside the named groups stays bit-identical.
fn case(name: &str, csv: &str, events: &str, duration: i64, f: Vec<(&str, AgentKind)>, split: &[Group]) {
    let mut sim = build(duration, f);
    ok(sim.run(), "run");
    let port = rows(&sim);
    let cy = parse(csv);
    let mut worst: f64 = 0.0;
    for g in split {
        let a: Vec<_> = port.iter().filter(|r| in_group(r, g)).collect();
        let b: Vec<_> = cy.iter().filter(|r| in_group(r, g)).collect();
        assert_ne!(a.len(), b.len(), "{name}: group {g:?} is listed as split but has equal row counts");
        let qa: f64 = a.iter().map(|r| r.qty).sum();
        let qb: f64 = b.iter().map(|r| r.qty).sum();
        let rel = |x: f64, y: f64| if x == y { 0.0 } else { ((x - y) / y.abs()).abs() };
        worst = worst.max(rel(qa, qb));
        let (ma, mb) = (nuclide_masses(&a), nuclide_masses(&b));
        assert_eq!(ma.len(), mb.len(), "{name}: group {g:?} nuclide sets differ");
        for ((na, xa), (nb, xb)) in ma.iter().zip(&mb) {
            assert_eq!(na, nb, "{name}: group {g:?} nuclide sets differ");
            worst = worst.max(rel(*xa, *xb));
        }
        eprintln!("{name}: split group {g:?}: port rows={} cyclus rows={}", a.len(), b.len());
    }
    assert!(worst <= 1e-12, "{name}: split-group totals differ by {worst:e} relative");
    if !split.is_empty() {
        eprintln!("{name}: split groups' worst total relative difference {worst:e}");
    }
    let keep = |r: &common::cycamore_diff::Row| !split.iter().any(|g| in_group(r, g));
    let pk: Vec<_> = port.iter().filter(|r| keep(r)).cloned().collect();
    let ck: Vec<_> = cy.iter().filter(|r| keep(r)).cloned().collect();
    let o = compare(&pk, &ck);
    assert_identical(name, &o, 0.0);
    let pe = port_events(&sim);
    let ce = parse_events(events);
    assert_eq!(pe.len(), ce.len(), "{name}: event count");
    let mut same = 0;
    for (a, b) in pe.iter().zip(&ce) {
        assert_eq!((&a.0, a.1, &a.2, &a.4), (&b.0, b.1, &b.2, &b.4), "{name}: event key");
        assert_eq!(a.3.to_bits(), b.3.to_bits(), "{name}: event value {a:?} vs {b:?}");
        same += 1;
    }
    eprintln!("{name}: events bit-identical={same}/{}", ce.len());
}

/// Runs a case whose upstream run threw at time step `t`, and asserts the
/// port fails at the same step with `want`.
fn failing_case(name: &str, failed: &str, t: i64, want: CyclusError, duration: i64, f: Vec<(&str, AgentKind)>) {
    assert!(!failed.trim().is_empty(), "{name}: upstream failure record is empty");
    let mut sim = build(duration, f);
    match sim.run() {
        Ok(()) => panic!("{name}: upstream threw ({failed:?}) but the port ran to completion"),
        Err(e) => {
            assert_eq!(sim.context().time(), t, "{name}: failed at a different step");
            assert_eq!(e, want, "{name}: different failure");
            eprintln!("{name}: port failed at t={t} with {e:?}; upstream: {}", failed.trim().replace('\n', " | "));
        }
    }
}

const D: &str = "../verification_and_validation/cycamore_differential/cyclus_output/separations/";

fn tx(c: &str) -> String {
    read(&format!("{D}{c}.csv"))
}
fn ev(c: &str) -> String {
    read(&format!("{D}{c}.events.csv"))
}
fn failed(c: &str) -> String {
    read(&format!("{D}{c}.failed"))
}
fn read(rel: &str) -> String {
    let p = format!("{}/tests/{rel}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) => panic!("{p}: {e}"),
    }
}

fn run_ok(c: &str, duration: i64, f: Vec<(&str, AgentKind)>) {
    case(c, &tx(c), &ev(c), duration, f, &[]);
}

fn run_split(c: &str, duration: i64, f: Vec<(&str, AgentKind)>, split: &[Group]) {
    case(c, &tx(c), &ev(c), duration, f, split);
}

#[test]
fn s01_element_efficiencies() {
    run_ok("s01", 10, vec![
        ("S", src("spent", 100.0, Some("spent"))),
        ("X", sepw(&["spent"], 200.0, &[("pu", -1.0, vec![(PU, 0.99)]), ("u", -1.0, vec![(U, 0.95)])], 50.0)),
        ("KPu", snk(&["pu"], 1e6, None)),
        ("KU", snk(&["u"], 1e6, None)),
        ("KW", snk(&["waste"], 1e6, None)),
    ]);
}

#[test]
fn s02_nuclide_efficiencies_override_element() {
    run_ok("s02", 10, vec![
        ("S", src("spent", 80.0, Some("spent"))),
        ("X", sepw(&["spent"], 100.0, &[
            ("fis", -1.0, vec![(PU239, 0.9), (PU241, 0.8), (U, 0.3), (U235, 0.6)]),
            ("am", -1.0, vec![(AM241, 0.5)]),
        ], 40.0)),
        ("KF", snk(&["fis"], 1e6, None)),
        ("KA", snk(&["am"], 1e6, None)),
        ("KW", snk(&["waste"], 1e6, None)),
    ]);
}

#[test]
fn s03_efficiencies_sum_to_one() {
    run_ok("s03", 10, vec![
        ("S", src("spent", 60.0, Some("spent"))),
        ("X", sepw(&["spent"], 60.0, &[
            ("a", -1.0, vec![(U, 0.5), (PU, 0.25), (AM, 1.0), (CS, 1.0)]),
            ("b", -1.0, vec![(U, 0.5), (PU, 0.75), (SR, 1.0)]),
        ], 60.0)),
        ("KA", snk(&["a"], 1e6, None)),
        ("KB", snk(&["b"], 1e6, None)),
        ("KW", snk(&["waste"], 1e6, None)),
    ]);
}

#[test]
fn s04_default_throughput_feedbuf_limits() {
    run_ok("s04", 10, vec![
        ("S", src("spent", LARGE, Some("spent"))),
        ("X", sepw(&["spent"], 30.0, &[("pu", -1.0, vec![(PU, 0.97)])], LARGE)),
        ("KPu", snk(&["pu"], 1e6, None)),
        ("KW", snk(&["waste"], 1e6, None)),
    ]);
}

#[test]
fn s05_two_feed_commodities_with_prefs() {
    run_ok("s05", 10, vec![
        ("SA", src("a", 30.0, Some("spent"))),
        ("SB", src("b", 25.0, Some("spent2"))),
        ("X", sep(&["a", "b"], 40.0, &[("pu", -1.0, vec![(PU, 0.9)])], Some(&[1.0, 2.0]), None, 35.0, Some("waste"), None)),
        ("KPu", snk(&["pu"], 1e6, None)),
        ("KW", snk(&["waste"], 1e6, None)),
    ]);
}

#[test]
fn s06_feed_recipe() {
    run_ok("s06", 10, vec![
        ("S", src("spent", 45.0, None)),
        ("X", sep(&["spent"], 90.0, &[("u", -1.0, vec![(U, 0.99)])], None, Some("spent2"), 30.0, Some("waste"), None)),
        ("KU", snk(&["u"], 1e6, None)),
        ("KW", snk(&["waste"], 1e6, None)),
    ]);
}

#[test]
fn s07_stream_buffer_fills_and_halts() {
    run_ok("s07", 8, vec![
        ("S", src("spent", 50.0, Some("spent"))),
        ("X", sepw(&["spent"], 100.0, &[("pu", 2.5, vec![(PU, 0.99)]), ("u", -1.0, vec![(U, 0.9)])], 50.0)),
        ("KU", snk(&["u"], 1e6, None)),
        ("KW", snk(&["waste"], 1e6, None)),
    ]);
}

#[test]
fn s08_partial_separation_every_step() {
    run_ok("s08", 12, vec![
        ("S", src("spent", 50.0, Some("spent"))),
        ("X", sepw(&["spent"], 120.0, &[("pu", 1.2, vec![(PU, 0.99)]), ("u", -1.0, vec![(U, 0.9)])], 50.0)),
        ("KPu", snk(&["pu"], 0.7, None)),
        ("KU", snk(&["u"], 1e6, None)),
        ("KW", snk(&["waste"], 7.5, None)),
    ]);
}

#[test]
fn s09_custom_leftover_commodity() {
    run_split("s09", 10, vec![
        ("S", src("spent", 40.0, Some("spent"))),
        ("X", sep(&["spent"], 40.0, &[("pu", -1.0, vec![(PU, 0.95)])], None, None, 40.0, Some("raff"), Some(500.0))),
        ("KPu", snk(&["pu"], 1e6, None)),
        ("KR", snk(&["raff"], 15.0, None)),
    ], &[(8, "X", "KR", "raff")]);
}

#[test]
fn s10_leftover_buffer_overflow_throws() {
    failing_case("s10", &failed("s10"), 2, CyclusError::Value("resource pushing breaks capacity limit"), 6, vec![
        ("S", src("spent", 40.0, Some("spent"))),
        ("X", sep(&["spent"], 40.0, &[("pu", -1.0, vec![(PU, 0.95)])], None, None, 40.0, Some("raff"), Some(50.0))),
        ("KPu", snk(&["pu"], 1e6, None)),
    ]);
}

#[test]
fn s11_chain_source_separations_separations_sinks() {
    run_ok("s11", 12, vec![
        ("S", src("spent", 60.0, Some("spent"))),
        ("X1", sepw(&["spent"], 120.0, &[("tru", -1.0, vec![(PU, 0.99), (AM, 0.9)]), ("u", -1.0, vec![(U, 0.99)])], 60.0)),
        ("X2", sep(&["tru"], 5.0, &[("pu9", -1.0, vec![(PU239, 0.8)]), ("am", -1.0, vec![(AM, 0.95)])], None, None, 0.3, Some("w2"), None)),
        ("KU", snk(&["u"], 1e6, None)),
        ("K9", snk(&["pu9"], 1e6, None)),
        ("KAm", snk(&["am"], 1e6, None)),
        ("KW", snk(&["waste", "w2"], 1e6, None)),
    ]);
}

#[test]
fn s12_two_separations_compete_for_feed() {
    run_ok("s12", 10, vec![
        ("S", src("spent", 70.0, Some("spent"))),
        ("X", sepw(&["spent"], 50.0, &[("pu", -1.0, vec![(PU, 0.9)])], 20.0)),
        ("Y", sep(&["spent"], 50.0, &[("pu", -1.0, vec![(PU, 0.8)])], Some(&[3.0]), None, 30.0, Some("waste"), None)),
        ("KPu", snk(&["pu"], 1e6, None)),
        ("KW", snk(&["waste"], 1e6, None)),
    ]);
}

#[test]
fn s13_several_sinks_on_one_stream() {
    run_split("s13", 8, vec![
        ("S", src("spent", 100.0, Some("spent"))),
        ("X", sepw(&["spent"], 100.0, &[("u", -1.0, vec![(U, 0.95)])], 100.0)),
        ("A", snk(&["u"], 30.0, Some(1.0))),
        ("B", snk(&["u"], 45.0, Some(2.0))),
        ("C", snk(&["u"], 200.0, Some(0.5))),
        ("KW", snk(&["waste"], 1.0, None)),
    ], &[(7, "X", "KW", "waste")]);
}

#[test]
fn s14_zero_throughput_throws() {
    failing_case("s14", &failed("s14"), 1, CyclusError::Generic("cannot squash zero resources together"), 4, vec![
        ("S", src("spent", 10.0, Some("spent"))),
        ("X", sepw(&["spent"], 20.0, &[("pu", -1.0, vec![(PU, 0.9)])], 0.0)),
        ("KPu", snk(&["pu"], 1e6, None)),
    ]);
}

#[test]
fn s15_element_and_nuclide_double_count_throws() {
    failing_case("s15", &failed("s15"), 1, CyclusError::Value("negative quantity in composition"), 4, vec![
        ("S", src("spent", 10.0, Some("spent"))),
        ("X", sepw(&["spent"], 20.0, &[("a", -1.0, vec![(U, 0.7)]), ("b", -1.0, vec![(U235, 0.5)])], 10.0)),
        ("KA", snk(&["a"], 1e6, None)),
        ("KB", snk(&["b"], 1e6, None)),
    ]);
}

#[test]
fn s16_cumulative_efficiency_above_one_throws() {
    failing_case(
        "s16",
        &failed("s16"),
        0,
        CyclusError::Value("a component has a cumulative separation efficiency greater than 1"),
        4,
        vec![
            ("S", src("spent", 10.0, Some("spent"))),
            ("X", sepw(&["spent"], 20.0, &[("a", -1.0, vec![(PU, 0.7)]), ("b", -1.0, vec![(PU, 0.4)])], 10.0)),
            ("KA", snk(&["a"], 1e6, None)),
        ],
    );
}

/// `leftover_commod` equal to a stream commodity. **Not comparable row for
/// row; the divergence is upstream's heap order, not the archetype.**
///
/// Upstream threw at t = 1 ("cannot squash zero resources together"). At
/// t = 1 both the `pu` stream buffer (0.179 kg) and the leftover buffer
/// (19.82 kg) bid on KPu's request, and `GetMatlTrades` answers *every* `pu`
/// trade from the leftover buffer (it tests `leftover_commod` first). If the
/// leftover bid's trade is answered first it empties the buffer and the
/// stream bid's trade then pops 0 kg, whose squash throws; in the other order
/// both trades are filled. Which comes first is the order of the two bid
/// portfolios in upstream's `std::set<BidPortfolio::Ptr>`, a heap-address
/// order. The port's order is stream-then-leftover, so it runs; the unit test
/// `separations::tests::leftover_shared_with_stream_throws_in_upstream_order`
/// feeds the trades in upstream's order and gets upstream's error.
///
/// What this asserts: upstream failed at t = 1 with that message; the port
/// runs, answers both t = 1 trades from the leftover buffer (the quirk), and
/// never draws the `pu` stream buffer down.
#[test]
fn s17_leftover_commodity_shared_with_a_stream() {
    let f = failed("s17");
    assert!(f.contains("(1/6)cannot squash zero resources together"), "s17: upstream failure changed: {f}");
    let mut sim = build(6, vec![
        ("S", src("spent", 20.0, Some("spent"))),
        ("X", sep(&["spent"], 20.0, &[("pu", -1.0, vec![(PU, 0.9)])], None, None, 20.0, Some("pu"), None)),
        ("KPu", snk(&["pu"], 30.0, None)),
    ]);
    ok(sim.run(), "run");
    let t1: Vec<_> = port_rows(&sim).into_iter().filter(|r| r.time == 1 && r.commodity == "pu").collect();
    assert_eq!(t1.len(), 2, "s17: two pu trades at t=1");
    let total: f64 = t1.iter().map(|r| r.qty).sum();
    let sep = match sim.agent(AgentId(3)) {
        Ok(AgentKind::Separations(s)) => s,
        other => panic!("agent 3 is not the separations facility: {other:?}"),
    };
    let separated: f64 = sep
        .events()
        .iter()
        .filter(|e| e.event == "Separated")
        .map(|e| e.value)
        .sum();
    assert!(separated > 0.0);
    assert!(
        (sep.stream_quantity("pu") - separated).abs() <= 1e-12 * separated,
        "s17: the pu stream buffer was drawn on"
    );
    eprintln!("s17: port t=1 pu sold {total} kg from the leftover buffer; stream buffer untouched at {} kg", sep.stream_quantity("pu"));
}

#[test]
fn s18_zero_size_stream_buffer_never_separates() {
    run_ok("s18", 6, vec![
        ("S", src("spent", 10.0, Some("spent"))),
        ("X", sepw(&["spent"], 25.0, &[("pu", 0.0, vec![(PU, 0.9)]), ("u", -1.0, vec![(U, 0.5)])], 10.0)),
        ("KPu", snk(&["pu"], 1e6, None)),
        ("KU", snk(&["u"], 1e6, None)),
        ("KW", snk(&["waste"], 1e6, None)),
    ]);
}

#[test]
fn s19_duplicated_stream_last_wins() {
    run_ok("s19", 5, vec![
        ("S", src("spent", 30.0, Some("spent"))),
        ("X", sepw(&["spent"], 30.0, &[("pu", -1.0, vec![(PU, 0.6)]), ("pu", -1.0, vec![(PU, 0.95), (AM, 0.5)])], 30.0)),
        ("KPu", snk(&["pu"], 1e6, None)),
        ("KW", snk(&["waste"], 1e6, None)),
    ]);
}

/// Upstream fails writing its SQLite output (`TimeSeriessupplydefault-waste-
/// stream` is not a valid table name), a backend defect with no counterpart
/// here; the port runs, and its transactions are the pu sales only.
#[test]
fn s20_default_leftover_commodity_upstream_backend_failure() {
    let f = failed("s20");
    assert!(f.contains("default-waste-stream"), "s20: upstream failure is not the table-name one: {f}");
    let mut sim = build(4, vec![
        ("S", src("spent", 30.0, Some("spent"))),
        ("X", sep(&["spent"], 30.0, &[("pu", -1.0, vec![(PU, 0.95)])], None, None, 30.0, None, None)),
        ("KPu", snk(&["pu"], 1e6, None)),
    ]);
    ok(sim.run(), "run");
    let rows = port_rows(&sim);
    assert!(rows.iter().all(|r| r.commodity == "spent" || r.commodity == "pu"));
    assert_eq!(rows.iter().filter(|r| r.commodity == "pu").count(), 3);
}
