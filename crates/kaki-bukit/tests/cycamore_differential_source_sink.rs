// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Source/Sink against CYCLUS + CYCAMORE **built from the pinned commits**
//! (cyclus `d4faab7`, cycamore `fee8c80`), through the shared comparator in
//! `tests/common/cycamore_diff.rs`.
//!
//! # Methodology
//!
//! The five gh:#1431 scenarios (`inputs/source_sink/*.xml`; one unused recipe
//! added because the pinned schema requires at least one `<recipe>`) are run
//! by `verification_and_validation/cycamore_differential/run_cyclus.sh`
//! against the source build described in that directory's `README.md`. Each
//! transaction is compared on time, sender, receiver, commodity, quantity
//! (bit for bit) and composition (bit for bit). Pass: same row count, every
//! row identical after sorting.
//!
//! # Results (2026-12-01)
//!
//! 173 of 173 rows identical (quantity and composition), the same numbers as
//! the 1.6.0 run of gh:#1431: the pinned build's tables equal the 1.6.0
//! tables row for row, which closes that record's "not a run at the pins"
//! caveat for Source/Sink.

mod common;

use common::cycamore_diff::{assert_identical, compare, parse, port_rows};
use kaki_bukit::agent::AgentRole;
use kaki_bukit::agents::{AgentKind, Simulation, Sink, Source};
use kaki_bukit::composition::AtomicMasses;
use kaki_bukit::context::Context;
use kaki_bukit::sim::SimInfo;

fn run(facilities: Vec<(&str, AgentKind)>) -> Simulation {
    let ctx = Context::new(SimInfo::new(24)).unwrap();
    let mut sim = Simulation::new(ctx, AtomicMasses::MassNumber);
    let r = sim
        .add_agent(AgentRole::Region, "R", ":agents:NullRegion", None, AgentKind::Inert)
        .unwrap();
    let i = sim
        .add_agent(AgentRole::Institution, "I", ":agents:NullInst", Some(r), AgentKind::Inert)
        .unwrap();
    for (name, kind) in facilities {
        sim.add_agent(AgentRole::Facility, name, ":cycamore:x", Some(i), kind)
            .unwrap();
    }
    sim.run().unwrap();
    sim
}

fn src(thr: f64, inv: Option<f64>) -> AgentKind {
    let s = Source::new("u").unwrap().with_throughput(thr).unwrap();
    AgentKind::Source(match inv {
        Some(v) => s.with_inventory(v).unwrap(),
        None => s,
    })
}

fn snk(cap: f64, maxinv: Option<f64>, pref: Option<f64>) -> AgentKind {
    let mut s = Sink::new(&["u"]).unwrap().with_capacity(cap).unwrap();
    if let Some(m) = maxinv {
        s = s.with_max_inventory(m).unwrap();
    }
    if let Some(p) = pref {
        s = s.with_preferences(&[p]).unwrap();
    }
    AgentKind::Sink(s)
}

fn case(name: &str, csv: &str, f: Vec<(&str, AgentKind)>) {
    let o = compare(&port_rows(&run(f)), &parse(csv));
    assert_identical(name, &o, 0.0);
}



#[test]
fn c1a() {
    case("c1a", include_str!("../verification_and_validation/cycamore_differential/cyclus_output/source_sink/c1a.csv"),
        vec![("S", src(100.0, Some(1000.0))), ("K", snk(80.0, None, None))]);

}

#[test]
fn c1b() {
    case("c1b", include_str!("../verification_and_validation/cycamore_differential/cyclus_output/source_sink/c1b.csv"),
        vec![("S", src(33.3, None)), ("K", snk(100.0, Some(500.0), None))]);
}

#[test]
fn c2a() {
    case("c2a", include_str!("../verification_and_validation/cycamore_differential/cyclus_output/source_sink/c2a.csv"),
        vec![("S", src(100.0, None)), ("A", snk(60.0, None, None)), ("B", snk(70.0, None, None))]);
}

#[test]
fn c2b() {
    case("c2b", include_str!("../verification_and_validation/cycamore_differential/cyclus_output/source_sink/c2b.csv"),
        vec![("S", src(100.0, None)), ("A", snk(60.0, None, Some(1.0))), ("B", snk(70.0, None, Some(2.0)))]);
}

#[test]
fn c2c() {
    case("c2c", include_str!("../verification_and_validation/cycamore_differential/cyclus_output/source_sink/c2c.csv"),
        vec![("P", src(60.0, None)), ("Q", src(70.0, None)), ("K", snk(100.0, None, None))]);
}
