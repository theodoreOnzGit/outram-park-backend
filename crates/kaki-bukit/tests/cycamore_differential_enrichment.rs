// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Enrichment against CYCLUS + CYCAMORE **built from the pinned commits**
//! (cyclus `d4faab7`, cycamore `fee8c80`), through the shared comparator in
//! `tests/common/cycamore_diff.rs` (gh:#2007).
//!
//! # Methodology
//!
//! Sixteen decks (`verification_and_validation/cycamore_differential/inputs/
//! enrichment/*.xml`, written by `make_enrichment_inputs.sh`) cover every
//! Enrichment input at its default and a non-default value: feed, product and
//! tails commodities; `tails_assay`; `initial_feed`; `initial_tails`;
//! `max_feed_inventory`; `max_enrich` (including a request exactly at it);
//! `swu_capacity` finite and unlimited; `order_prefs` on and off with three
//! feed sources of different U-235 content (one with none); requests that
//! must be refused (no recipe, assay below tails, above `max_enrich`);
//! several requesters at different assays; mass- and atom-basis recipes; an
//! oxide feed carrying U-234 and O-16; tails sold whole and split; two plants
//! competing; and a two-stage chain Source -> Enrichment -> Enrichment ->
//! Sinks. Each is run by `run_cyclus.sh` (transactions) and
//! `run_enrichment_extra.sh` (upstream's `Enrichments` table: feed and SWU per
//! enrichment) and rebuilt here facility by facility in deck order. Every
//! committed reference was rerun 8 times in CYCLUS: stable (rows compared
//! sorted, as the comparator does) except e09's last enrichment row, below.
//!
//! Atomic masses are PyNE's, read from the pinned build's
//! `share/cyclus/cyclus_nuc_data.h5`, dataset `/atomic_mass` (the file
//! `run_cyclus.sh` sets as `CYCLUS_NUC_DATA`), dumped with
//! `h5dump -m %.17g`; see [`pyne_masses`].
//!
//! Pass criterion: every transaction identical in time, sender, receiver,
//! commodity, quantity (bit for bit) and mass-fraction composition (bit for
//! bit), and every `Enrichments` row identical (time, facility, feed and SWU
//! bit for bit).
//!
//! # Results (2026-12-01)
//!
//! **203 of 203 transaction rows and 98 of 98 enrichment rows bit-identical**
//! across the 16 cases (quantity, every mass fraction, feed and SWU); worst
//! relative difference 0. Getting there found:
//!
//! - **Two port defects, fixed** (found by reading upstream before the run):
//!   `Composition::{mass_frac, atom_frac}` divided by the sum where upstream
//!   multiplies by `1/sum` (ablation: reverting it fails 14 of 16 cases), and
//!   `material::DEFAULT_THRESHOLD` was 1e-14 where upstream's `ExtractComp`
//!   default is `eps_rsrc()` = 1e-6 (ablation: no case here is sensitive).
//! - **A kernel gap, filled:** the preference-adjustment phase
//!   (`Facility::adjust_matl_prefs`), without which e08 trades the U-238 feed.
//! - **A harness defect, fixed:** SQLite's `printf('%.17g')` keeps only 16
//!   significant digits (5998 of 20000 random doubles did not round-trip);
//!   the scripts now use `'%!.17g'`. It showed as 1-ulp "differences".
//! - **The recipe round trip:** the `cyclus` binary rebuilds every recipe
//!   from the output database as normalised mass fractions; see [`recipe`].
//! - **Upstream run-to-run nondeterminism**, which no port can reproduce:
//!   bids in a portfolio are a `std::set<Bid*>` and the trade executor groups
//!   by `std::map<Trader*, ..>`, so (a) when several tails pieces bid on one
//!   request, which piece the solver takes first follows heap addresses
//!   (the first e05/e10 decks gave 17 or 18 rows on identical reruns), and
//!   (b) when two suppliers deliver feed in one step, the order the plant
//!   pushes them (and so the blend's last bits) follows addresses too: e09's
//!   last `Enrichments` row differed in the last bits in 2 of 8 reruns. The
//!   e05/e10 tails Sinks were enlarged so each step offers one tails piece;
//!   e09's committed reference is the 6-of-8 majority, which the port
//!   (supplier-index order) matches. Details in `enrichment.md`.

mod common;

use common::cycamore_diff::{assert_identical, compare, ok, parse, port_rows};
use kaki_bukit::agent::AgentRole;
use kaki_bukit::agents::{AgentKind, Enrichment, Simulation, Sink, Source};
use kaki_bukit::comp_math::CompMap;
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::context::Context;
use kaki_bukit::nuclide::{nuc, Nuc};
use kaki_bukit::sim::SimInfo;

/// PyNE atomic masses (u) from the pinned build's `cyclus_nuc_data.h5`,
/// `/atomic_mass` table, `h5dump -m %.17g` on 2026-12-01. These are the
/// values `pyne::atomic_mass` returns to CYCLUS in the reference run.
fn pyne_masses() -> AtomicMasses {
    AtomicMasses::from_pairs(&[
        (Nuc::new(80160000), 15.99491461957),
        (Nuc::new(922340000), 234.04095230600001),
        (nuc::U235, 235.043930131),
        (Nuc::new(922360000), 236.04556821),
        (nuc::U238, 238.050788423),
    ])
}

/// Adds a recipe the way the `cyclus` binary ends up holding it.
///
/// The binary does not run the deck directly: `XMLFileLoader::LoadSim`
/// records it to the output database and `SimInit::Init` rebuilds the
/// simulation from there (`cli/cyclus.cc`). A recipe is recorded by
/// `Composition::Record` as its **normalised mass fractions**, and restored by
/// `SimInit::LoadComposition` with `CreateFromMass`. So whatever its basis in
/// the deck, every recipe the agents see is `from_mass(normalized_mass(c))`.
/// Using the deck's composition directly instead moved feed and product
/// quantities by 1-2 ulp in 13 of the 16 cases (first run, 2026-12-01).
fn recipe(ctx: &mut Context, name: &str, atom: bool, v: &[(i32, f64)]) {
    let m: CompMap = v.iter().map(|(n, q)| (Nuc::new(*n), *q)).collect();
    let c = if atom {
        ok(Composition::from_atom(m, &pyne_masses()), name)
    } else {
        ok(Composition::from_mass(m, &pyne_masses()), name)
    };
    let restored = ok(Composition::from_mass(c.normalized_mass(), &pyne_masses()), name);
    ok(ctx.add_recipe(name, restored), name);
}

/// The context with every recipe the decks declare, as `make_enrichment_inputs.sh`
/// writes them.
fn context(duration: i64) -> Context {
    let mut c = ok(Context::new(SimInfo::new(duration)), "context");
    let (u4, u5, u8, o16) = (922340000, 922350000, 922380000, 80160000);
    recipe(&mut c, "natu", false, &[(u5, 0.00711), (u8, 0.99289)]);
    recipe(&mut c, "natu_a", true, &[(u5, 0.0072), (u8, 0.9928)]);
    recipe(&mut c, "sen", false, &[(u5, 0.009), (u8, 0.991)]);
    recipe(&mut c, "u238", false, &[(u8, 1.0)]);
    recipe(&mut c, "natox", false, &[(u4, 0.000047), (u5, 0.00626), (u8, 0.8752), (o16, 0.118493)]);
    recipe(&mut c, "dep3", false, &[(u5, 0.003), (u8, 0.997)]);
    recipe(&mut c, "leu45", false, &[(u5, 0.045), (u8, 0.955)]);
    recipe(&mut c, "leu50", false, &[(u5, 0.05), (u8, 0.95)]);
    recipe(&mut c, "leu3a", true, &[(u5, 0.03), (u8, 0.97)]);
    recipe(&mut c, "leu4a", true, &[(u5, 0.04), (u8, 0.96)]);
    recipe(&mut c, "heu10", false, &[(u5, 0.10), (u8, 0.90)]);
    recipe(&mut c, "heu20", false, &[(u5, 0.20), (u8, 0.80)]);
    recipe(&mut c, "low2", false, &[(u5, 0.002), (u8, 0.998)]);
    c
}

/// A facility of the deck before it is built against the context.
enum Fac {
    Src(Source),
    Snk(Sink),
    Enr(Enrichment),
}

fn src(commod: &str, recipe: &str, thr: f64) -> Fac {
    let s = ok(Source::new(commod), "source").with_recipe(recipe);
    Fac::Src(ok(s.with_throughput(thr), "throughput"))
}

fn snk(commod: &str, recipe: Option<&str>, cap: f64, maxinv: Option<f64>) -> Fac {
    let mut s = ok(ok(Sink::new(&[commod]), "sink").with_capacity(cap), "capacity");
    if let Some(r) = recipe {
        s = s.with_recipe(r);
    }
    if let Some(m) = maxinv {
        s = ok(s.with_max_inventory(m), "max inventory");
    }
    Fac::Snk(s)
}

fn enr(feed: &str, recipe: &str, product: &str, tails: &str) -> Enrichment {
    ok(Enrichment::new(feed, recipe, product, tails), "enrichment")
}

fn enr_default() -> Enrichment {
    enr("natu", "natu", "leu", "tails")
}

fn run(duration: i64, facilities: Vec<(&str, Fac)>) -> Simulation {
    let ctx = context(duration);
    let masses = pyne_masses();
    let built: Vec<(&str, AgentKind)> = facilities
        .into_iter()
        .map(|(n, f)| {
            let k = match f {
                Fac::Src(s) => AgentKind::Source(s),
                Fac::Snk(s) => AgentKind::Sink(s),
                Fac::Enr(e) => AgentKind::Enrichment(ok(e.build(&ctx, &masses), "build")),
            };
            (n, k)
        })
        .collect();
    let mut sim = Simulation::new(ctx, masses);
    let r = ok(
        sim.add_agent(AgentRole::Region, "R", ":agents:NullRegion", None, AgentKind::Inert),
        "region",
    );
    let i = ok(
        sim.add_agent(AgentRole::Institution, "I", ":agents:NullInst", Some(r), AgentKind::Inert),
        "institution",
    );
    for (name, kind) in built {
        ok(sim.add_agent(AgentRole::Facility, name, ":cycamore:x", Some(i), kind), "facility");
    }
    ok(sim.run(), "run");
    sim
}

/// The port's `Enrichments` rows: (time, prototype, feed, SWU).
fn port_enrichments(sim: &Simulation) -> Vec<(i64, String, f64, f64)> {
    let mut out = Vec::new();
    for id in 0..64 {
        let aid = kaki_bukit::agent::AgentId(id);
        let kind = match sim.agent(aid) {
            Ok(k) => k,
            Err(_) => break,
        };
        if let AgentKind::Enrichment(e) = kind {
            let proto = common::cycamore_diff::prototype(sim, aid);
            for r in e.records() {
                out.push((r.time, proto.clone(), r.natural_uranium, r.swu));
            }
        }
    }
    out
}

fn parse_enrichments(csv: &str) -> Vec<(i64, String, f64, f64)> {
    csv.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.trim_end_matches('\r').split(',').collect();
            let num = |s: &str| match s.trim_matches('"').parse::<f64>() {
                Ok(v) => v,
                Err(e) => panic!("float {s:?}: {e}"),
            };
            let t = match f[0].parse::<i64>() {
                Ok(t) => t,
                Err(e) => panic!("time {:?}: {e}", f[0]),
            };
            (t, f[1].trim_matches('"').to_string(), num(f[2]), num(f[3]))
        })
        .collect()
}

fn sort_enr(v: &mut [(i64, String, f64, f64)]) {
    v.sort_by(|a, b| {
        (a.0, &a.1)
            .cmp(&(b.0, &b.1))
            .then(a.2.total_cmp(&b.2))
            .then(a.3.total_cmp(&b.3))
    });
}

fn case(name: &str, csv: &str, enr_csv: &str, duration: i64, f: Vec<(&str, Fac)>) {
    let sim = run(duration, f);
    let o = compare(&port_rows(&sim), &parse(csv));
    assert_identical(name, &o, 0.0);

    let mut p = port_enrichments(&sim);
    let mut c = parse_enrichments(enr_csv);
    sort_enr(&mut p);
    sort_enr(&mut c);
    eprintln!("{name}: enrichments port={} cyclus={}", p.len(), c.len());
    assert_eq!(p.len(), c.len(), "{name}: enrichment count differs");
    for (a, b) in p.iter().zip(&c) {
        assert_eq!((a.0, &a.1), (b.0, &b.1), "{name}: enrichment row differs");
        assert_eq!(a.2.to_bits(), b.2.to_bits(), "{name}: feed {} vs {}", a.2, b.2);
        assert_eq!(a.3.to_bits(), b.3.to_bits(), "{name}: SWU {} vs {}", a.3, b.3);
    }
}

#[test]
fn e01_basic() {
    case("e01_basic",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e01_basic.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e01_basic.enrichments.csv"),
        6,
        vec![("S", src("natu", "natu", 1000.0)), ("E", Fac::Enr(enr_default())), ("K", snk("leu", Some("leu45"), 50.0, None))]);
}

#[test]
fn e02_swu_limited() {
    case("e02_swu_limited",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e02_swu_limited.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e02_swu_limited.enrichments.csv"),
        6,
        vec![("S", src("natu", "natu", 1000.0)),
             ("E", Fac::Enr(ok(enr_default().with_swu_capacity(200.0), "swu"))),
             ("K", snk("leu", Some("leu45"), 50.0, None))]);
}

#[test]
fn e03_feed_inventory_cap() {
    case("e03_feed_inventory_cap",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e03_feed_inventory_cap.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e03_feed_inventory_cap.enrichments.csv"),
        6,
        vec![("S", src("natu", "natu", 1000.0)),
             ("E", Fac::Enr(ok(enr_default().with_max_feed_inventory(300.0), "maxinv"))),
             ("K", snk("leu", Some("leu45"), 100.0, None))]);
}

#[test]
fn e04_initial_feed_only() {
    case("e04_initial_feed_only",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e04_initial_feed_only.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e04_initial_feed_only.enrichments.csv"),
        6,
        vec![("E", Fac::Enr(ok(enr_default().with_initial_feed(1000.0), "initial feed"))),
             ("K", snk("leu", Some("leu45"), 30.0, None))]);
}

#[test]
fn e05_tails_trade() {
    let e = ok(ok(enr_default().with_tails_assay(0.0025), "tails").with_initial_tails(500.0), "initial tails");
    case("e05_tails_trade",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e05_tails_trade.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e05_tails_trade.enrichments.csv"),
        6,
        vec![("S", src("natu", "natu", 1000.0)), ("E", Fac::Enr(e)),
             ("K", snk("leu", Some("leu45"), 50.0, None)), ("T", snk("tails", None, 1000.0, None))]);
}

#[test]
fn e06_max_enrich() {
    case("e06_max_enrich",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e06_max_enrich.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e06_max_enrich.enrichments.csv"),
        4,
        vec![("S", src("natu", "natu", 2000.0)),
             ("E", Fac::Enr(ok(enr_default().with_max_enrich(0.05), "max enrich"))),
             ("K45", snk("leu", Some("leu45"), 20.0, None)),
             ("K50", snk("leu", Some("leu50"), 20.0, None)),
             ("K10", snk("leu", Some("heu10"), 20.0, None))]);
}

#[test]
fn e07_multi_requesters_swu() {
    case("e07_multi_requesters_swu",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e07_multi_requesters_swu.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e07_multi_requesters_swu.enrichments.csv"),
        6,
        vec![("S", src("natu", "natu", 5000.0)),
             ("E", Fac::Enr(ok(enr_default().with_swu_capacity(500.0), "swu"))),
             ("K3", snk("leu", Some("leu3a"), 40.0, None)),
             ("K45", snk("leu", Some("leu45"), 40.0, None)),
             ("K20", snk("leu", Some("heu20"), 40.0, None))]);
}

#[test]
fn e08_order_prefs_on() {
    case("e08_order_prefs_on",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e08_order_prefs_on.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e08_order_prefs_on.enrichments.csv"),
        6,
        vec![("Snat", src("natu", "natu", 100.0)), ("Shi", src("natu", "sen", 100.0)),
             ("S238", src("natu", "u238", 100.0)),
             ("E", Fac::Enr(ok(enr_default().with_max_feed_inventory(150.0), "maxinv"))),
             ("K", snk("leu", Some("leu45"), 5.0, None))]);
}

#[test]
fn e09_order_prefs_off() {
    let e = ok(enr_default().with_max_feed_inventory(150.0), "maxinv").with_order_prefs(false);
    case("e09_order_prefs_off",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e09_order_prefs_off.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e09_order_prefs_off.enrichments.csv"),
        6,
        vec![("Snat", src("natu", "natu", 100.0)), ("Shi", src("natu", "sen", 100.0)),
             ("S238", src("natu", "u238", 20.0)), ("E", Fac::Enr(e)),
             ("K", snk("leu", Some("leu45"), 5.0, None))]);
}

#[test]
fn e10_oxide_feed() {
    case("e10_oxide_feed",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e10_oxide_feed.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e10_oxide_feed.enrichments.csv"),
        6,
        vec![("S", src("natu", "natox", 1000.0)), ("E", Fac::Enr(enr("natu", "natox", "leu", "tails"))),
             ("K", snk("leu", Some("leu45"), 20.0, None)), ("T", snk("tails", None, 1000.0, None))]);
}

#[test]
fn e11_chain_two_stage() {
    let e2 = ok(enr("dep1", "dep3", "rnat", "dep2").with_tails_assay(0.001), "tails");
    case("e11_chain_two_stage",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e11_chain_two_stage.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e11_chain_two_stage.enrichments.csv"),
        8,
        vec![("S", src("natu", "natu", 1000.0)), ("E1", Fac::Enr(enr("natu", "natu", "leu", "dep1"))),
             ("E2", Fac::Enr(e2)), ("K", snk("leu", Some("leu45"), 40.0, None)),
             ("KR", snk("rnat", Some("natu"), 100.0, None)), ("T", snk("dep2", None, 1000.0, None))]);
}

#[test]
fn e12_two_enrichers() {
    let ea = ok(enr_default().with_swu_capacity(100.0), "swu");
    let eb = ok(ok(enr_default().with_swu_capacity(300.0), "swu").with_initial_feed(3000.0), "feed");
    case("e12_two_enrichers",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e12_two_enrichers.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e12_two_enrichers.enrichments.csv"),
        6,
        vec![("S", src("natu", "natu", 2000.0)), ("EA", Fac::Enr(ea)), ("EB", Fac::Enr(eb)),
             ("K", snk("leu", Some("leu45"), 60.0, None))]);
}

#[test]
fn e13_invalid_requests() {
    case("e13_invalid_requests",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e13_invalid_requests.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e13_invalid_requests.enrichments.csv"),
        4,
        vec![("S", src("natu", "natu", 1000.0)), ("E", Fac::Enr(enr_default())),
             ("KB", snk("leu", None, 10.0, None)), ("KL", snk("leu", Some("low2"), 10.0, None)),
             ("KT", snk("tails", None, 10.0, None))]);
}

#[test]
fn e14_source_throughput_limited() {
    case("e14_source_throughput_limited",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e14_source_throughput_limited.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e14_source_throughput_limited.enrichments.csv"),
        8,
        vec![("S", src("natu", "natu", 200.0)), ("E", Fac::Enr(enr_default())),
             ("K", snk("leu", Some("leu45"), 100.0, None))]);
}

#[test]
fn e15_atom_basis() {
    let e = ok(enr("natu", "natu_a", "leu", "tails").with_tails_assay(0.002), "tails");
    case("e15_atom_basis",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e15_atom_basis.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e15_atom_basis.enrichments.csv"),
        6,
        vec![("S", src("natu", "natu_a", 1000.0)), ("E", Fac::Enr(e)),
             ("K", snk("leu", Some("leu4a"), 25.0, None))]);
}

#[test]
fn e16_partial_tails() {
    case("e16_partial_tails",
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e16_partial_tails.csv"),
        include_str!("../verification_and_validation/cycamore_differential/cyclus_output/enrichment/e16_partial_tails.enrichments.csv"),
        6,
        vec![("S", src("natu", "natu", 1000.0)), ("E", Fac::Enr(enr_default())),
             ("K", snk("leu", Some("leu45"), 10.0, None)), ("T", snk("tails", None, 7.3, Some(30.0)))]);
}
