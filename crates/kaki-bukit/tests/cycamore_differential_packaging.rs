// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Packaging and transport units (gh:#2017) against CYCLUS + CYCAMORE **built
//! from the pinned commits** (cyclus `d4faab7`, cycamore `fee8c80`).
//!
//! # Methodology
//!
//! Nineteen decks, `verification_and_validation/cycamore_differential/inputs/packaging/`,
//! declare `<package>` and `<transportunit>` types in the `<simulation>` block
//! and use them on `Source`, `Storage` (sell policy, with and without
//! `sell_quantity`), `Reactor` (`keep_packaging` on assemblies) and `Sink`
//! (`keep_packaging`). They cover both package strategies that need no RNG
//! (`first`, `equal`, including `equal` with no integer solution), a fill
//! minimum that refuses a whole request, a partial trade too small to package
//! (shipped empty, unrecorded, its mass pushed back to a finite inventory),
//! all three transport-unit strategies, a transport unit cutting the trades of
//! a step, a transport unit on an unpackaged source, a quantize that cannot be
//! packaged (refused at entry by both codes) and the `uniform` strategy (the
//! port refuses it until the RNG, gh:#2016, lands). Predictions were written
//! and committed before the first run (`packaging.md`).
//!
//! `run_cyclus.sh` dumps each case's transactions (`<case>.csv`), compared on
//! time, sender, receiver, commodity, quantity and composition with the shared
//! comparator; `run_packaging_extra.sh` adds `Resources.PackageName` of every
//! transacted resource (`<case>.pkg.csv`), compared here as the exact multiset
//! of (time, sender, receiver, commodity, quantity bits, package name). Pass:
//! both identical, with zero tolerance. The decks use mass-basis recipes, so
//! the zero-data `AtomicMasses::MassNumber` table is exact for them.
//!
//! # Results (2026-12-01)
//!
//! | Case | Rows | Quantity + composition | Package names |
//! |---|---|---|---|
//! | p01_source_first | 20 | identical | identical |
//! | p02_source_equal | 16 | identical | identical |
//! | p03_equal_no_solution | 4 | identical | identical |
//! | p04_fill_min_refuses | 0 | identical | identical |
//! | p05_partial_refused | 100 | identical | identical |
//! | p06_tu_first | 36 | identical | identical |
//! | p07_tu_equal | 24 | identical | identical |
//! | p08_tu_hybrid | 16 | identical | identical |
//! | p09_tu_trade_cut | 12 | identical | identical |
//! | p10_storage_pkg | 22 | identical | identical |
//! | p11_storage_pkg_tu | 67 | identical | identical |
//! | p12_storage_quantize_pkg | 24 | identical | identical |
//! | p13_storage_quantize_bad | both refuse at entry | — | — |
//! | p14_reactor_keep | 11 | identical | identical |
//! | p15_reactor_strip | 11 | identical | identical |
//! | p16_sink_keep_false | 20 | identical | identical |
//! | p17_tu_unpackaged | 0 | identical | identical |
//! | p18_storage_strips_incoming | 17 | identical | identical |
//! | ~~p19_uniform_refused~~ | ~~port refuses (gh:#2016); CYCLUS 16 random rows~~ | — | — |
//!
//! **Added 2026-12-01 (gh:#2016, the RNG ported):** p19 (`uniform`) is now
//! compared: 16 of 16 rows bit-identical. Two `normal` decks were added
//! (predictions in `packaging.md` first): p20 (Source, seed 17) 17 of 20
//! bit-identical and p21 (Storage sell policy, seed 23) 28 of 30, the others
//! within 9.0e-16 relative. Cause, for both: upstream orders a supplier's
//! arcs by `std::set<Bid*>` heap address and the port by insertion. In p20
//! that changes the capacity remainder's subtraction order; in p21 it leaves
//! a sub-ulp leftover in the Storage's stocks that changes the next steps
//! (~~p21: capacity remainders~~ CORRECTED 2026-12-01, proven by the replay
//! in `p21_storage_normal`). See `case_remainder_order` and `packaging.md`.
//! ~~Flagged for the maintainer~~ Accepted by the maintainer 2026-12-01
//! (gh:#1614) under the 1e-9 round-off allowance.
//!
//! 400 of 400 compared rows bit-identical in quantity, composition and
//! package name; worst difference 0. Every prediction held except p11's,
//! where both codes agree and the prediction was wrong (a partial package
//! completes a transport unit every seventh step; `packaging.md`).

mod common;

use common::cycamore_diff::{assert_identical, compare, ok, parse, port_rows, prototype};
use kaki_bukit::agent::AgentRole;
use kaki_bukit::agents::reactor::{Fuel, Reactor};
use kaki_bukit::agents::{AgentKind, Simulation, Sink, Source, Storage};
use kaki_bukit::comp_math::CompMap;
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::context::Context;
use kaki_bukit::error::Result;
use kaki_bukit::limits::CY_LARGE_DOUBLE;
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::sim::{SimInfo, DEFAULT_SEED};

const OUT: &str = "verification_and_validation/cycamore_differential/cyclus_output/packaging";

fn csv(case: &str, ext: &str) -> String {
    let path = format!("{}/{OUT}/{case}.{ext}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => panic!("{path}: {e}"),
    }
}

/// A package or transport-unit declaration of a deck.
enum Decl {
    Pkg(&'static str, f64, f64, &'static str),
    Tu(&'static str, i32, i32, &'static str),
}

fn recipe(pairs: &[(i32, f64)]) -> Composition {
    let m: CompMap = pairs.iter().map(|(n, f)| (Nuc::new(*n), *f)).collect();
    ok(Composition::from_mass(m, &AtomicMasses::MassNumber), "recipe")
}

/// The decks' context: recipes A, uox_fresh, uox_spent (mass basis, as in the
/// XML), then the declared packages and transport units, with
/// `<control><seed>` (`DEFAULT_SEED` when the deck has none).
fn context_seeded(duration: i64, seed: u64, decls: &[Decl]) -> Result<Context> {
    let mut info = SimInfo::new(duration);
    info.seed = seed;
    let mut c = ok(Context::new(info), "context");
    ok(c.add_recipe("A", recipe(&[(922350000, 0.04), (922380000, 0.96)])), "A");
    ok(c.add_recipe("uox_fresh", recipe(&[(922350000, 0.04), (922380000, 0.96)])), "uox_fresh");
    ok(
        c.add_recipe(
            "uox_spent",
            recipe(&[(922350000, 0.01), (922360000, 0.005), (922380000, 0.94), (942390000, 0.01), (551370000, 0.035)]),
        ),
        "uox_spent",
    );
    for d in decls {
        let r = match d {
            Decl::Pkg(n, lo, hi, s) => c.add_package(n, *lo, *hi, s),
            Decl::Tu(n, lo, hi, s) => c.add_transport_unit(n, *lo, *hi, s),
        };
        match r {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(c)
}

fn try_run(duration: i64, decls: &[Decl], facilities: Vec<(&str, AgentKind)>) -> Result<Simulation> {
    try_run_seeded(duration, DEFAULT_SEED, decls, facilities)
}

fn try_run_seeded(duration: i64, seed: u64, decls: &[Decl], facilities: Vec<(&str, AgentKind)>) -> Result<Simulation> {
    let ctx = match context_seeded(duration, seed, decls) {
        Ok(c) => c,
        Err(e) => return Err(e),
    };
    let mut sim = Simulation::new(ctx, AtomicMasses::MassNumber);
    let r = ok(sim.add_agent(AgentRole::Region, "R", ":agents:NullRegion", None, AgentKind::Inert), "region");
    let i = ok(
        sim.add_agent(AgentRole::Institution, "I", ":agents:NullInst", Some(r), AgentKind::Inert),
        "institution",
    );
    for (name, kind) in facilities {
        ok(sim.add_agent(AgentRole::Facility, name, ":cycamore:x", Some(i), kind), "facility");
    }
    match sim.run() {
        Ok(()) => Ok(sim),
        Err(e) => Err(e),
    }
}

/// (time, sender, receiver, commodity, quantity bits, package), sorted.
type PkgRow = (i64, String, String, String, u64, String);

fn parse_pkg(text: &str) -> Vec<PkgRow> {
    let mut rows: Vec<PkgRow> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.trim_end_matches('\r').split(',').collect();
            let t = match f[0].parse::<i64>() {
                Ok(v) => v,
                Err(e) => panic!("time {:?}: {e}", f[0]),
            };
            let q = match f[4].parse::<f64>() {
                Ok(v) => v,
                Err(e) => panic!("quantity {:?}: {e}", f[4]),
            };
            (t, f[1].to_string(), f[2].to_string(), f[3].to_string(), q.to_bits(), f[5].to_string())
        })
        .collect();
    rows.sort();
    rows
}

fn port_pkg(sim: &Simulation) -> Vec<PkgRow> {
    let mut rows: Vec<PkgRow> = sim
        .transactions()
        .iter()
        .map(|t| {
            (
                t.time,
                prototype(sim, t.sender),
                prototype(sim, t.receiver),
                t.commodity.clone(),
                t.amt.to_bits(),
                t.resource.package_name().to_string(),
            )
        })
        .collect();
    rows.sort();
    rows
}

/// Runs a case and compares both tables with zero tolerance.
fn case(name: &str, duration: i64, decls: &[Decl], facilities: Vec<(&str, AgentKind)>) {
    case_seeded(name, duration, DEFAULT_SEED, decls, facilities);
}

/// [`case`] with `<control><seed>`.
fn case_seeded(name: &str, duration: i64, seed: u64, decls: &[Decl], facilities: Vec<(&str, AgentKind)>) {
    let sim = ok(try_run_seeded(duration, seed, decls, facilities), "run");
    let o = compare(&port_rows(&sim), &parse(&csv(name, "csv")));
    assert_identical(name, &o, 0.0);
    let want = parse_pkg(&csv(name, "pkg.csv"));
    let got = port_pkg(&sim);
    assert_eq!(got.len(), want.len(), "{name}: package rows");
    for (g, w) in got.iter().zip(&want) {
        assert_eq!(g, w, "{name}: package row");
    }
}

/// `<Source>`; omitted throughput and inventory are the deck default
/// `CY_LARGE_DOUBLE`.
fn src(commod: &str, recipe: &str, thr: Option<f64>, inv: Option<f64>, pkg: &str, tu: &str) -> AgentKind {
    let s = ok(Source::new(commod), "source").with_recipe(recipe);
    let t = match thr {
        Some(t) => t,
        None => CY_LARGE_DOUBLE,
    };
    let v = match inv {
        Some(v) => v,
        None => CY_LARGE_DOUBLE,
    };
    let s = ok(s.with_throughput(t), "throughput");
    let s = ok(s.with_inventory(v), "inventory");
    AgentKind::Source(s.with_packaging(pkg, tu))
}

fn snk(commod: &str, cap: Option<f64>, keep: bool) -> AgentKind {
    let s = ok(Sink::new(&[commod]), "sink");
    let s = match cap {
        Some(c) => ok(s.with_capacity(c), "capacity"),
        None => s,
    };
    AgentKind::Sink(s.with_keep_packaging(keep))
}

fn sto(pkg: &str, tu: &str, sellq: f64) -> AgentKind {
    let s = ok(Storage::new(&["u"], "s"), "storage");
    AgentKind::Storage(s.with_sell_quantity(sellq).with_packaging(pkg, tu))
}

fn lwr(keep: bool) -> AgentKind {
    let fuels = vec![Fuel::new("uox", "uox_fresh", "spent", "uox_spent")];
    let r = ok(Reactor::new(&fuels, 100.0, 1), "reactor");
    let r = ok(r.with_inventories(3, 0, 1_000_000_000), "inventories");
    let r = ok(r.with_cycle(3, 1), "cycle");
    AgentKind::Reactor(r.with_keep_packaging(keep))
}

const U: &str = "unpackaged";
const R: &str = "unrestricted";

#[test]
fn p01_source_first() {
    case("p01_source_first", 4, &[Decl::Pkg("crate", 1.0, 7.7, "first")],
        vec![("S", src("u", "A", Some(33.3), None, "crate", R)), ("K", snk("u", Some(100.0), true))]);
}

#[test]
fn p02_source_equal() {
    case("p02_source_equal", 4, &[Decl::Pkg("crate", 20.0, 30.0, "equal")],
        vec![("S", src("u", "A", Some(100.0), None, "crate", R)), ("K", snk("u", Some(100.0), true))]);
}

#[test]
fn p03_equal_no_solution() {
    case("p03_equal_no_solution", 4, &[Decl::Pkg("crate", 3.0, 4.0, "equal")],
        vec![("S", src("u", "A", Some(5.0), None, "crate", R)), ("K", snk("u", Some(5.0), true))]);
}

#[test]
fn p04_fill_min_refuses() {
    case("p04_fill_min_refuses", 4, &[Decl::Pkg("crate", 50.0, 60.0, "first")],
        vec![("S", src("u", "A", None, None, "crate", R)), ("K", snk("u", Some(40.0), true))]);
}

#[test]
fn p05_partial_refused() {
    case("p05_partial_refused", 60, &[Decl::Pkg("crate", 8.0, 10.0, "first")],
        vec![
            ("S", src("u", "A", Some(25.0), Some(1000.3), "crate", R)),
            ("A", snk("u", Some(30.0), true)),
            ("B", snk("u", Some(30.0), true)),
        ]);
}

#[test]
fn p06_tu_first() {
    case("p06_tu_first", 4, &[Decl::Pkg("crate", 1.0, 10.0, "first"), Decl::Tu("truck", 2, 3, "first")],
        vec![("S", src("u", "A", Some(100.0), None, "crate", "truck")), ("K", snk("u", Some(100.0), true))]);
}

#[test]
fn p07_tu_equal() {
    case("p07_tu_equal", 4, &[Decl::Pkg("crate", 1.0, 10.0, "first"), Decl::Tu("truck", 2, 4, "equal")],
        vec![("S", src("u", "A", Some(70.0), None, "crate", "truck")), ("K", snk("u", Some(100.0), true))]);
}

#[test]
fn p08_tu_hybrid() {
    case("p08_tu_hybrid", 4, &[Decl::Pkg("crate", 1.0, 10.0, "first"), Decl::Tu("truck", 3, 4, "hybrid")],
        vec![("S", src("u", "A", Some(50.0), None, "crate", "truck")), ("K", snk("u", Some(100.0), true))]);
}

#[test]
fn p09_tu_trade_cut() {
    case("p09_tu_trade_cut", 4, &[Decl::Pkg("crate", 1.0, 10.0, "first"), Decl::Tu("truck", 1, 3, "first")],
        vec![
            ("S", src("u", "A", Some(50.0), None, "crate", "truck")),
            ("A", snk("u", Some(40.0), true)),
            ("B", snk("u", Some(40.0), true)),
        ]);
}

#[test]
fn p10_storage_pkg() {
    case("p10_storage_pkg", 8, &[Decl::Pkg("crate", 2.0, 7.0, "first")],
        vec![
            ("S", src("u", "A", Some(10.0), None, U, R)),
            ("T", sto("crate", R, 0.0)),
            ("K", snk("s", Some(20.0), true)),
        ]);
}

#[test]
fn p11_storage_pkg_tu() {
    case("p11_storage_pkg_tu", 16, &[Decl::Pkg("crate", 1.0, 3.0, "first"), Decl::Tu("truck", 1, 3, "first")],
        vec![
            ("S", src("u", "A", Some(10.0), None, U, R)),
            ("T", sto("crate", "truck", 0.0)),
            ("K", snk("s", Some(20.0), true)),
        ]);
}

#[test]
fn p12_storage_quantize_pkg() {
    case("p12_storage_quantize_pkg", 8, &[Decl::Pkg("crate", 1.0, 5.0, "first")],
        vec![
            ("S", src("u", "A", Some(12.0), None, U, R)),
            ("T", sto("crate", R, 5.0)),
            ("K", snk("s", Some(20.0), true)),
        ]);
}

/// CYCLUS refuses the deck at entry ("Quantize 10 is not fully packagable");
/// so must the port.
#[test]
fn p13_storage_quantize_bad() {
    let failed = csv("p13_storage_quantize_bad", "failed");
    assert!(failed.contains("not fully packagable"), "{failed}");
    let r = try_run(4, &[Decl::Pkg("crate", 1.0, 5.0, "first")], vec![
        ("S", src("u", "A", Some(12.0), None, U, R)),
        ("T", sto("crate", R, 10.0)),
        ("K", snk("s", Some(20.0), true)),
    ]);
    match r {
        Ok(_) => panic!("p13: the port accepted a quantize CYCLUS refuses"),
        Err(e) => assert!(format!("{e:?}").contains("not fully packagable"), "{e:?}"),
    }
}

#[test]
fn p14_reactor_keep() {
    case("p14_reactor_keep", 16, &[Decl::Pkg("assembly", 100.0, 100.0, "first")],
        vec![
            ("S", src("uox", "uox_fresh", None, None, "assembly", R)),
            ("LWR", lwr(true)),
            ("K", snk("spent", None, true)),
        ]);
}

#[test]
fn p15_reactor_strip() {
    case("p15_reactor_strip", 16, &[Decl::Pkg("assembly", 100.0, 100.0, "first")],
        vec![
            ("S", src("uox", "uox_fresh", None, None, "assembly", R)),
            ("LWR", lwr(false)),
            ("K", snk("spent", None, true)),
        ]);
}

#[test]
fn p16_sink_keep_false() {
    case("p16_sink_keep_false", 4, &[Decl::Pkg("crate", 1.0, 7.7, "first")],
        vec![("S", src("u", "A", Some(33.3), None, "crate", R)), ("K", snk("u", Some(100.0), false))]);
}

#[test]
fn p17_tu_unpackaged() {
    case("p17_tu_unpackaged", 4, &[Decl::Tu("truck", 1, 2, "first")],
        vec![("S", src("u", "A", Some(10.0), None, U, "truck")), ("K", snk("u", Some(100.0), true))]);
}

#[test]
fn p18_storage_strips_incoming() {
    case("p18_storage_strips_incoming", 6, &[Decl::Pkg("crate", 1.0, 7.0, "first")],
        vec![
            ("S", src("u", "A", Some(10.0), None, "crate", R)),
            ("T", sto(U, R, 0.0)),
            ("K", snk("s", Some(20.0), true)),
        ]);
}

/// A `uniform` package: fills drawn from `UniformDoubleDist(1, 3)` on the
/// simulation's stream, both in the Source's bids and in its packaging of
/// each trade (gh:#2016). The case keeps its original name: before the RNG
/// was ported the port refused it.
#[test]
fn p19_uniform_refused() {
    case("p19_uniform_refused", 3, &[Decl::Pkg("crate", 1.0, 3.0, "uniform")], vec![
        ("S", src("u", "A", Some(10.0), None, "crate", R)),
        ("K", snk("u", Some(100.0), true)),
    ]);
}

/// Runs a case whose only differences may come from upstream's
/// heap-address arc order (below): compositions and package names must be identical, every row's
/// quantity identical or within `1e-9` relative, and at most `max_diff` rows
/// may differ. Returns the run and the CYCLUS rows (table order).
///
/// Why such rows can differ (found 2026-12-01, gh:#2016): when a supplier's
/// bids carry distinct random fills, the greedy solver's last match on that
/// supplier is its remaining capacity, `cap - m1 - m2 - ...`, subtracted in
/// arc order. Upstream builds the arcs by iterating `BidPortfolio::bids_`, a
/// `std::set<Bid*>`, i.e. in **heap-address** order; the port uses insertion
/// (draw) order. Equal fills (`first`, `equal`) make the order irrelevant;
/// random fills do not, and the remainder moves by a few ulp. Through a
/// buffer the same order can also leave a sub-ulp leftover that moves later
/// steps (p21).
fn case_remainder_order(
    name: &str,
    duration: i64,
    seed: u64,
    decls: &[Decl],
    facilities: Vec<(&str, AgentKind)>,
    max_diff: usize,
) -> (Simulation, Vec<common::cycamore_diff::Row>) {
    let sim = ok(try_run_seeded(duration, seed, decls, facilities), "run");
    let cy = parse(&csv(name, "csv"));
    let o = compare(&port_rows(&sim), &cy);
    common::cycamore_diff::report(name, &o);
    assert_eq!(o.port_rows, o.cyclus_rows, "{name}: rows");
    assert_eq!(o.matched_keys, o.cyclus_rows, "{name}: keys");
    assert_eq!(o.comp_identical, o.cyclus_rows, "{name}: compositions");
    assert!(o.qty_identical + max_diff >= o.cyclus_rows, "{name}: {} rows differ", o.cyclus_rows - o.qty_identical);
    assert!(o.worst_qty_rel < 1e-9, "{name}: worst {}", o.worst_qty_rel);
    // Package names: compared on (time, sender, receiver, commodity, name).
    let names = |v: Vec<PkgRow>| -> Vec<(i64, String, String, String, String)> {
        let mut k: Vec<_> = v.into_iter().map(|r| (r.0, r.1, r.2, r.3, r.5)).collect();
        k.sort();
        k
    };
    assert_eq!(names(port_pkg(&sim)), names(parse_pkg(&csv(name, "pkg.csv"))), "{name}: package names");
    (sim, cy)
}

/// A `normal` Source package, `NormalDoubleDist(2, 1/3, 1, 3)`, seed 17.
///
/// Result (2026-12-01): 17 of 20 rows bit-identical; the 3 others are the
/// capacity remainders of steps 0, 1 and 3, worst 6.1e-16 relative (1 ulp
/// to a few). The cause is checked, not assumed: in every step CYCLUS's
/// remainder equals `10 - m1 - m2 - m3 - m4` subtracted in the order CYCLUS
/// recorded the trades, and the port's equals the same subtraction in the
/// port's (draw) order.
#[test]
fn p20_source_normal() {
    let (sim, cy) = case_remainder_order("p20_source_normal", 4, 17, &[Decl::Pkg("crate", 1.0, 3.0, "normal")], vec![
        ("S", src("u", "A", Some(10.0), None, "crate", R)),
        ("K", snk("u", Some(100.0), true)),
    ], 3);
    let port: Vec<(i64, f64)> = sim.transactions().iter().map(|t| (t.time, t.amt)).collect();
    let cyc: Vec<(i64, f64)> = cy.iter().map(|r| (r.time, r.qty)).collect();
    for (label, rows) in [("cyclus", &cyc), ("port", &port)] {
        for t in 0..4 {
            let q: Vec<f64> = rows.iter().filter(|r| r.0 == t).map(|r| r.1).collect();
            let mut c = 10.0;
            for x in &q[..q.len() - 1] {
                c -= x;
            }
            assert_eq!(c.to_bits(), q[q.len() - 1].to_bits(), "{label} step {t}: remainder is capacity minus the others in match order");
        }
    }
}

/// Replays a Storage's sales of `steps` steps with the port's own pieces
/// (the RNG, [`Package::get_fill_mass`](kaki_bukit::package::Package::get_fill_mass),
/// `ResBuf::pop_qty_eps`, `squash_all`, `Resource::package`) and upstream's
/// order of operations, matching the bids in a **given** order: each step the
/// 10 kg received the step before is pushed behind whatever is left, the
/// sell policy bids `GetFillMass(stocks)`, the greedy solver matches each bid
/// in arc order as `min(bid, capacity left)` against a capacity of the stock
/// quantity, and each match is popped (`Pop(amt, eps_rsrc)`), squashed and
/// packaged. `order(t, bids)` returns the bids in the arc order to use.
/// Returns the shipped quantities per step, in that order.
fn replay_sales<F: Fn(i64, Vec<f64>) -> Vec<f64>>(
    seed: u64,
    pkg: &kaki_bukit::package::Package,
    steps: i64,
    order: F,
) -> Vec<(i64, f64)> {
    use kaki_bukit::material::Material;
    use kaki_bukit::random::RandomNumberGenerator;
    use kaki_bukit::resource::Resource;
    use kaki_bukit::toolkit::res_buf::{squash_all, ResBuf};
    let mut rng = RandomNumberGenerator::with_seed(seed);
    let comp = recipe(&[(922350000, 0.04), (922380000, 0.96)]);
    let mut stocks = ResBuf::new();
    let mut out = Vec::new();
    for t in 1..steps {
        match stocks.push(Resource::from(ok(Material::new(10.0, comp.clone()), "material"))) {
            Ok(()) => {}
            Err(_) => panic!("push"),
        }
        let limit = stocks.quantity();
        let bids = ok(pkg.get_fill_mass(limit, &mut rng), "fills");
        let mut cap = limit;
        for b in order(t, bids) {
            let m = if b < cap { b } else { cap };
            cap -= m;
            let pieces = ok(stocks.pop_qty_eps(m, kaki_bukit::limits::EPS_RSRC), "pop");
            let mut popped = ok(squash_all(pieces, &AtomicMasses::MassNumber), "squash");
            let pkgd = ok(popped.package(pkg, &mut rng), "package");
            match pkgd.first() {
                Some(r) => out.push((t, r.quantity())),
                None => panic!("step {t}: nothing packaged"),
            }
        }
    }
    out
}

/// The bids reordered to follow `recorded` (the quantities CYCLUS recorded
/// for one step, in TransactionId order): each recorded quantity takes the
/// nearest remaining bid.
fn in_recorded_order(recorded: &[f64], bids: Vec<f64>) -> Vec<f64> {
    let mut left = bids;
    let mut out = Vec::new();
    for c in recorded {
        let mut best = 0;
        for (j, b) in left.iter().enumerate() {
            if (b - c).abs() < (left[best] - c).abs() {
                best = j;
            }
        }
        out.push(left.remove(best));
    }
    out
}

/// A `normal` sell-policy package on a Storage, `NormalDoubleDist(1.5, 1/3,
/// 0.5, 2.5)`, seed 23.
///
/// ~~Result (2026-12-01): 28 of 30 rows bit-identical; the 2 others are
/// Storage→Sink rows, worst 9.0e-16 relative, attributed to the same
/// heap-address arc order as p20~~ **CORRECTED 2026-12-01:** that
/// attribution was wrong (the coordinator showed no subtraction order of the
/// step-2 rows gives CYCLUS's 1.9729869879911175, and CYCLUS ships
/// 10.000000000000002 kg that step). Investigated: 28 of 30 rows
/// bit-identical; the two others (steps 2 and 4) come from a **sub-ulp
/// leftover carried in the Storage's stocks**. CYCLUS matches a supplier's
/// bids in `std::set<Bid*>` heap-address order, so the sale of step 1 pops
/// the 10 kg in an order different from the draw order; the last pop then
/// leaves 1.55e-15 kg behind (the remainder bid was computed in draw order).
/// At step 2 the stock is 10 + 1.55e-15 = 10.000000000000002, so
/// `GetFillMass` yields a remainder of 1.9729869879911175 instead of the
/// port's ...157. At step 3 a 6.7e-16 kg leftover is popped together with
/// the next piece at step 4, and their squash, 1.7389931501199492, is not
/// the drawn 1.7389931501199498. Proven by replay: the port's own RNG,
/// `ResBuf` and packaging, with the bids matched in the order CYCLUS
/// recorded them, reproduce **all 25** Storage→Sink rows bit for bit, and in
/// draw order reproduce the port's rows. The difference is therefore the
/// heap-address arc order alone; accepted below 1e-9 and flagged.
#[test]
fn p21_storage_normal() {
    let (sim, cy) = case_remainder_order("p21_storage_normal", 5, 23, &[Decl::Pkg("crate", 0.5, 2.5, "normal")], vec![
        ("S", src("u", "A", Some(10.0), None, U, R)),
        ("T", sto("crate", R, 0.0)),
        ("K", snk("s", Some(100.0), true)),
    ], 2);
    let pkg = ok(kaki_bukit::package::Package::create("crate", 0.5, 2.5, "normal"), "package");
    let recorded = |t: i64| -> Vec<f64> { cy.iter().filter(|r| r.time == t && r.sender == "T").map(|r| r.qty).collect() };
    // Upstream's arc order (as recorded) through the port's own pieces:
    // every CYCLUS row, bit for bit.
    let replay_cy = replay_sales(23, &pkg, 5, |t, bids| in_recorded_order(&recorded(t), bids));
    let want_cy: Vec<(i64, f64)> = cy.iter().filter(|r| r.sender == "T").map(|r| (r.time, r.qty)).collect();
    assert_eq!(replay_cy.len(), want_cy.len());
    for (g, w) in replay_cy.iter().zip(&want_cy) {
        assert_eq!((g.0, g.1.to_bits()), (w.0, w.1.to_bits()), "replay in CYCLUS's order: {g:?} vs {w:?}");
    }
    // The port's arc order (draw order): the port's own rows.
    let replay_port = replay_sales(23, &pkg, 5, |_, bids| bids);
    let tid = sim.transactions().iter().find(|t| t.time == 1 && prototype(&sim, t.sender) == "T").map(|t| t.sender);
    let port: Vec<(i64, f64)> = sim.transactions().iter().filter(|t| Some(t.sender) == tid).map(|t| (t.time, t.amt)).collect();
    assert_eq!(replay_port.len(), port.len());
    for (g, w) in replay_port.iter().zip(&port) {
        assert_eq!((g.0, g.1.to_bits()), (w.0, w.1.to_bits()), "replay in draw order: {g:?} vs {w:?}");
    }
}
