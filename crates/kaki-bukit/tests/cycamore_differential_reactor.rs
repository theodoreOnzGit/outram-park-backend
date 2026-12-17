// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! CYCAMORE `Reactor` against CYCLUS `d4faab7` + CYCAMORE `fee8c80` built
//! from source, through the shared comparator in
//! `tests/common/cycamore_diff.rs` (gh:#2006, parent gh:#1432).
//!
//! # Methodology
//!
//! Sixteen decks (`verification_and_validation/cycamore_differential/inputs/reactor/`),
//! one per configuration branch: single and multiple fuels, preferences and
//! their changes (including a negative one), recipe changes, fresh and spent
//! inventory limits, `refuel_time` 0, non-integer `assem_size`, fuel
//! shortage, initial core/fresh/spent inventories, `cycle_step`, power and
//! side products, lifetimes with half and full decommission transmutation,
//! competing reactors with and without a preference tie, and a 120-step
//! once-through chain. Every recipe is mass basis, so no atomic-mass table
//! enters. `run_cyclus.sh <pin> reactor` gives the transaction tables and
//! `agents.csv`; `run_cyclus_reactor_extra.sh <pin>` gives `ReactorEvents`,
//! `TimeSeriesPower` and `ReactorSideProducts`. The port runs the same
//! configuration through the public API.
//!
//! Pass: transactions identical after sorting, quantity and every mass
//! fraction bit for bit (`assert_identical(case, &o, 0.0)`); each reactor's
//! events, power series and side-product series equal in record order,
//! values bit for bit; a reactor decommissioned in the port iff CYCLUS
//! records an exit for it. Prediction for every case was written in
//! `reactor.md` before the first run.
//!
//! # Results (2026-12-01)
//!
//! **16 of 16 cases identical; 377 of 377 transaction rows bit-identical
//! in quantity and composition** (worst relative difference 0 on both);
//! 758 of 758 reactor events, every power and side-product row, and every
//! decommission (r09, r10, r14's L2, r16; none elsewhere) agree. No
//! tolerance was used anywhere.
//!
//! **Negative control (2026-12-01):** with the port's two retirement and
//! initial-inventory quirks deliberately "fixed" (transmute the whole core at
//! retirement; index initial assemblies as fuel 1), r09, r11, r14 and r15
//! fail, so the comparison does bite on those branches. Upstream quirks reproduced
//! and visible in the tables: the recipe-change re-labelling of fuel already
//! loaded (r07), fresh-composition fuel leaving on the spent commodity after
//! a half-core retirement transmute (r09), and initial-inventory assemblies
//! taking fuel index 0 (r11: the initial mox core assembly burns to
//! `uox_spent`, the initial `mox_spent` is offered on `spent_uox`). The
//! order-sensitive cases (r05, r06, r13) agree. Per-case counts are in
//! `reactor.md`.

mod common;

use common::cycamore_diff::{assert_identical, compare, ok, parse, port_rows};
use kaki_bukit::agent::{AgentId, AgentRole};
use kaki_bukit::agents::reactor::{Fuel, Reactor};
use kaki_bukit::agents::{AgentKind, Simulation, Sink, Source};
use kaki_bukit::comp_math::CompMap;
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::context::Context;
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::sim::SimInfo;

const OUT: &str = "verification_and_validation/cycamore_differential/cyclus_output/reactor";

/// The decks' recipes, mass basis, as written in `inputs/reactor/*.xml`.
fn recipes() -> Vec<(&'static str, Vec<(i32, f64)>)> {
    vec![
        ("uox_fresh", vec![(922350000, 0.04), (922380000, 0.96)]),
        (
            "uox_spent",
            vec![(922350000, 0.01), (922360000, 0.005), (922380000, 0.94), (942390000, 0.01), (551370000, 0.035)],
        ),
        ("mox_fresh", vec![(922380000, 0.93), (942390000, 0.07)]),
        ("mox_spent", vec![(922380000, 0.9), (942390000, 0.04), (942400000, 0.02), (551370000, 0.04)]),
        ("uox_fresh5", vec![(922350000, 0.05), (922380000, 0.95)]),
        ("uox_spent5", vec![(922350000, 0.012), (922380000, 0.938), (942390000, 0.011), (551370000, 0.039)]),
    ]
}

fn context(duration: i64) -> Context {
    let mut c = ok(Context::new(SimInfo::new(duration)), "context");
    for (name, nucs) in recipes() {
        let m: CompMap = nucs.into_iter().map(|(n, f)| (Nuc::new(n), f)).collect();
        // Mass basis: the masses only fill the unused atom view.
        let comp = ok(Composition::from_mass(m, &AtomicMasses::MassNumber), "recipe");
        ok(c.add_recipe(name, comp), "add recipe");
    }
    c
}

fn run(duration: i64, facilities: Vec<(&str, AgentKind)>) -> (Simulation, Vec<(String, AgentId)>) {
    let mut sim = Simulation::new(context(duration), AtomicMasses::MassNumber);
    let r = ok(sim.add_agent(AgentRole::Region, "R", ":agents:NullRegion", None, AgentKind::Inert), "region");
    let i = ok(
        sim.add_agent(AgentRole::Institution, "I", ":agents:NullInst", Some(r), AgentKind::Inert),
        "institution",
    );
    let mut ids = Vec::new();
    for (name, kind) in facilities {
        let id = ok(sim.add_agent(AgentRole::Facility, name, ":cycamore:x", Some(i), kind), "facility");
        ids.push((name.to_string(), id));
    }
    ok(sim.run(), "run");
    (sim, ids)
}

fn src(commod: &str, recipe: Option<&str>, thr: Option<f64>) -> AgentKind {
    let mut s = ok(Source::new(commod), "source");
    if let Some(r) = recipe {
        s = s.with_recipe(r);
    }
    if let Some(t) = thr {
        s = ok(s.with_throughput(t), "throughput");
    }
    AgentKind::Source(s)
}

fn snk(commods: &[&str], cap: Option<f64>, maxinv: Option<f64>) -> AgentKind {
    let mut s = ok(Sink::new(commods), "sink");
    if let Some(c) = cap {
        s = ok(s.with_capacity(c), "capacity");
    }
    if let Some(m) = maxinv {
        s = ok(s.with_max_inventory(m), "max inventory");
    }
    AgentKind::Sink(s)
}

fn u1() -> Vec<Fuel> {
    vec![Fuel::new("uox", "uox_fresh", "spent", "uox_spent")]
}

fn m2() -> Vec<Fuel> {
    vec![
        Fuel::new("uox", "uox_fresh", "spent_uox", "uox_spent"),
        Fuel::new("mox", "mox_fresh", "spent_mox", "mox_spent"),
    ]
}

const SPENT_DEFAULT: i64 = 1_000_000_000;

/// The reactor parameters every deck sets.
#[allow(clippy::too_many_arguments)]
fn reactor(
    fuels: &[Fuel],
    assem: f64,
    batch: i64,
    core: i64,
    fresh: i64,
    spent: i64,
    cycle: i64,
    refuel: i64,
) -> Reactor {
    let r = ok(Reactor::new(fuels, assem, batch), "reactor");
    let r = ok(r.with_inventories(core, fresh, spent), "inventories");
    ok(r.with_cycle(cycle, refuel), "cycle")
}

fn csv(case: &str, ext: &str) -> String {
    let path = format!("{}/{OUT}/{case}.{ext}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => panic!("{path}: {e}"),
    }
}

fn parse_f64(s: &str) -> f64 {
    match s.parse::<f64>() {
        Ok(v) => v,
        Err(e) => panic!("float {s:?}: {e}"),
    }
}

fn parse_i64(s: &str) -> i64 {
    match s.parse::<i64>() {
        Ok(v) => v,
        Err(e) => panic!("integer {s:?}: {e}"),
    }
}

/// `(time, event, value)` rows of `proto` from `<case>.events.csv`.
fn cyclus_events(case: &str, proto: &str) -> Vec<(i64, String, String)> {
    csv(case, "events.csv")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(4, ',').collect();
            if f[1].trim_matches('"') != proto {
                return None;
            }
            Some((parse_i64(f[0]), f[2].trim_matches('"').to_string(), f[3].trim_matches('"').to_string()))
        })
        .collect()
}

/// `(time, columns after the prototype...)` rows of `proto` from a series.
fn cyclus_series(case: &str, ext: &str, proto: &str) -> Vec<Vec<String>> {
    csv(case, ext)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split(',').map(|x| x.trim_matches('"').to_string()).collect::<Vec<_>>())
        .filter(|f| f[1] == proto)
        .collect()
}

/// `true` if CYCLUS records an exit for `proto` in `<case>.agents.csv`.
fn cyclus_exited(case: &str, proto: &str) -> bool {
    csv(case, "agents.csv")
        .lines()
        .map(|l| l.split(',').map(|x| x.trim_matches('"').to_string()).collect::<Vec<_>>())
        .any(|f| f.len() == 4 && f[0] == proto && f[3] != "-1")
}

/// Compares one case: transactions, then every reactor's side tables.
/// Returns (rows, events) compared, for the record.
fn case(name: &str, duration: i64, facilities: Vec<(&str, AgentKind)>) -> (usize, usize) {
    let (sim, ids) = run(duration, facilities);
    let o = compare(&port_rows(&sim), &parse(&csv(name, "csv")));
    assert_identical(name, &o, 0.0);
    let mut n_events = 0;
    for (proto, id) in &ids {
        let agent = ok(sim.agent(*id), "agent");
        let decommissioned = ok(sim.info(*id), "info").decommissioned;
        assert_eq!(decommissioned, cyclus_exited(name, proto), "{name}/{proto}: decommissioning differs");
        let AgentKind::Reactor(r) = agent else { continue };

        let port_ev: Vec<(i64, String, String)> =
            r.events().iter().map(|e| (e.time, e.event.to_string(), e.value.clone())).collect();
        let cy_ev = cyclus_events(name, proto);
        assert_eq!(port_ev, cy_ev, "{name}/{proto}: ReactorEvents differ");
        n_events += cy_ev.len();

        let cy_pw: Vec<(i64, f64)> = cyclus_series(name, "power.csv", proto)
            .iter()
            .map(|f| (parse_i64(&f[0]), parse_f64(&f[2])))
            .collect();
        let port_pw = r.power().to_vec();
        assert_eq!(port_pw.len(), cy_pw.len(), "{name}/{proto}: power row count differs");
        for (a, b) in port_pw.iter().zip(&cy_pw) {
            assert!(a.0 == b.0 && a.1.to_bits() == b.1.to_bits(), "{name}/{proto}: power {a:?} vs {b:?}");
        }

        let cy_side: Vec<(i64, String, f64)> = cyclus_series(name, "side.csv", proto)
            .iter()
            .map(|f| (parse_i64(&f[0]), f[2].clone(), parse_f64(&f[3])))
            .collect();
        let port_side = r.side_products_log().to_vec();
        assert_eq!(port_side.len(), cy_side.len(), "{name}/{proto}: side-product row count differs");
        for (a, b) in port_side.iter().zip(&cy_side) {
            assert!(
                a.0 == b.0 && a.1 == b.1 && a.2.to_bits() == b.2.to_bits(),
                "{name}/{proto}: side product {a:?} vs {b:?}"
            );
        }
    }
    eprintln!("{name}: {} transaction rows, {n_events} reactor events identical", o.cyclus_rows);
    (o.cyclus_rows, n_events)
}

fn rk(r: Reactor) -> AgentKind {
    AgentKind::Reactor(r)
}

#[test]
fn r01_basic() {
    case("r01_basic", 30, vec![
        ("S", src("uox", Some("uox_fresh"), None)),
        ("LWR", rk(reactor(&u1(), 100.0, 1, 3, 0, SPENT_DEFAULT, 3, 1))),
        ("K", snk(&["spent"], None, None)),
    ]);
}

#[test]
fn r02_jit_refuel0() {
    case("r02_jit_refuel0", 30, vec![
        ("S", src("uox", Some("uox_fresh"), None)),
        ("LWR", rk(reactor(&u1(), 100.0, 1, 3, 0, SPENT_DEFAULT, 4, 0))),
        ("K", snk(&["spent"], None, None)),
    ]);
}

#[test]
fn r03_fresh_buffer() {
    case("r03_fresh_buffer", 40, vec![
        ("S", src("uox", Some("uox_fresh"), None)),
        ("LWR", rk(reactor(&u1(), 50.5, 2, 4, 2, SPENT_DEFAULT, 5, 2))),
        ("K", snk(&["spent"], None, None)),
    ]);
}

#[test]
fn r04_short_supply() {
    case("r04_short_supply", 40, vec![
        ("S", src("uox", Some("uox_fresh"), Some(150.0))),
        ("Z", src("uox", Some("uox_fresh"), Some(99.9))),
        ("LWR", rk(reactor(&u1(), 100.0, 1, 3, 1, SPENT_DEFAULT, 2, 1))),
        ("K", snk(&["spent"], None, None)),
    ]);
}

#[test]
fn r05_multi_fuel() {
    let r = ok(reactor(&m2(), 100.0, 1, 3, 3, SPENT_DEFAULT, 3, 1).with_preferences(&[1.0, 2.0]), "prefs");
    case("r05_multi_fuel", 40, vec![
        ("U", src("uox", Some("uox_fresh"), None)),
        ("M", src("mox", Some("mox_fresh"), Some(100.0))),
        ("LWR", rk(r)),
        ("KU", snk(&["spent_uox"], None, None)),
        ("KM", snk(&["spent_mox"], None, None)),
    ]);
}

#[test]
fn r06_pref_change() {
    let r = reactor(&m2(), 100.0, 1, 3, 1, SPENT_DEFAULT, 3, 1);
    let r = ok(r.with_pref_change(10, "mox", 2.0), "pref change");
    let r = ok(r.with_pref_change(25, "uox", -1.0), "pref change");
    case("r06_pref_change", 40, vec![
        ("U", src("uox", Some("uox_fresh"), None)),
        ("M", src("mox", Some("mox_fresh"), Some(100.0))),
        ("LWR", rk(r)),
        ("KU", snk(&["spent_uox"], None, None)),
        ("KM", snk(&["spent_mox"], None, None)),
    ]);
}

#[test]
fn r07_recipe_change() {
    let r = reactor(&u1(), 100.0, 1, 3, 0, SPENT_DEFAULT, 3, 1).with_recipe_change(7, "uox", "uox_fresh5", "uox_spent5");
    case("r07_recipe_change", 30, vec![
        ("S", src("uox", None, None)),
        ("LWR", rk(r)),
        ("K", snk(&["spent"], None, None)),
    ]);
}

#[test]
fn r08_spent_full() {
    case("r08_spent_full", 30, vec![
        ("S", src("uox", Some("uox_fresh"), None)),
        ("LWR", rk(reactor(&u1(), 100.0, 1, 3, 0, 3, 2, 1))),
        ("K", snk(&["spent"], Some(100.0), Some(300.0))),
    ]);
}

#[test]
fn r09_decom_half() {
    let r = ok(reactor(&u1(), 100.0, 1, 3, 1, SPENT_DEFAULT, 4, 1).with_lifetime(17), "lifetime");
    case("r09_decom_half", 30, vec![
        ("S", src("uox", Some("uox_fresh"), None)),
        ("LWR", rk(r)),
        ("K", snk(&["spent"], Some(100.0), None)),
    ]);
}

#[test]
fn r10_decom_all() {
    let r = ok(reactor(&u1(), 100.0, 1, 3, 1, SPENT_DEFAULT, 4, 0).with_lifetime(17), "lifetime")
        .with_decom_transmute_all(true);
    case("r10_decom_all", 30, vec![
        ("S", src("uox", Some("uox_fresh"), None)),
        ("LWR", rk(r)),
        ("K", snk(&["spent"], Some(200.0), None)),
    ]);
}

#[test]
fn r11_initial_inv() {
    let r = reactor(&m2(), 100.0, 1, 3, 1, SPENT_DEFAULT, 3, 1);
    let r = ok(r.with_initial_core(&[("uox_fresh", 2), ("mox_fresh", 1)]), "initial core");
    let r = ok(r.with_initial_fresh(&[("mox_fresh", 1)]), "initial fresh");
    let r = ok(r.with_initial_spent(&[("mox_spent", 2)]), "initial spent");
    case("r11_initial_inv", 30, vec![
        ("U", src("uox", Some("uox_fresh"), None)),
        ("M", src("mox", Some("mox_fresh"), None)),
        ("LWR", rk(r)),
        ("KU", snk(&["spent_uox"], None, None)),
        ("KM", snk(&["spent_mox"], None, None)),
    ]);
}

#[test]
fn r12_competing() {
    let a = ok(reactor(&u1(), 100.0, 1, 3, 1, SPENT_DEFAULT, 3, 1).with_preferences(&[2.0]), "prefs");
    let b = ok(reactor(&u1(), 100.0, 1, 3, 1, SPENT_DEFAULT, 3, 1).with_preferences(&[1.0]), "prefs");
    case("r12_competing", 40, vec![
        ("S", src("uox", Some("uox_fresh"), Some(300.0))),
        ("A", rk(a)),
        ("B", rk(b)),
        ("K", snk(&["spent"], None, None)),
    ]);
}

#[test]
fn r13_competing_tie() {
    case("r13_competing_tie", 40, vec![
        ("S", src("uox", Some("uox_fresh"), Some(200.0))),
        ("A", rk(reactor(&u1(), 100.0, 1, 3, 1, SPENT_DEFAULT, 3, 1))),
        ("B", rk(reactor(&u1(), 100.0, 1, 3, 1, SPENT_DEFAULT, 3, 1))),
        ("K", snk(&["spent"], None, None)),
    ]);
}

#[test]
fn r14_once_through() {
    let l2 = ok(reactor(&u1(), 120.0, 1, 4, 0, SPENT_DEFAULT, 9, 0).with_lifetime(90), "lifetime");
    let l2 = ok(l2.with_power(900.0, "power"), "power");
    case("r14_once_through", 120, vec![
        ("S", src("uox", Some("uox_fresh"), Some(1000.0))),
        ("L1", rk(reactor(&u1(), 80.0, 2, 6, 2, SPENT_DEFAULT, 12, 2))),
        ("L2", rk(l2)),
        ("K", snk(&["spent"], Some(250.0), None)),
        ("K2", snk(&["spent"], Some(100.0), Some(1000.0))),
    ]);
}

#[test]
fn r15_cycle_step_power() {
    let r = ok(reactor(&u1(), 100.0, 1, 3, 0, SPENT_DEFAULT, 4, 1).with_cycle_step(2), "cycle step");
    let r = ok(r.with_initial_core(&[("uox_fresh", 3)]), "initial core");
    let r = ok(r.with_power(500.0, "power"), "power").with_side_products(&[("steam", 10.0)]);
    case("r15_cycle_step_power", 30, vec![
        ("S", src("uox", Some("uox_fresh"), None)),
        ("LWR", rk(r)),
        ("K", snk(&["spent"], None, None)),
    ]);
}

#[test]
fn r16_no_fuel_lifetime() {
    let r = ok(reactor(&u1(), 100.0, 1, 3, 0, SPENT_DEFAULT, 3, 1).with_lifetime(5), "lifetime");
    let r = ok(r.with_power(100.0, "power"), "power");
    case("r16_no_fuel_lifetime", 10, vec![
        ("S", src("uox", Some("uox_fresh"), Some(50.0))),
        ("LWR", rk(r)),
        ("K", snk(&["spent"], None, None)),
    ]);
}
