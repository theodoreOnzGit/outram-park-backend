// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Deck building and agent-table comparison for the hierarchy differentials
//! (`DeployInst`, `ManagerInst`, `GrowthRegion`; gh:#2012). Included by path
//! from each of those test files, beside `common::cycamore_diff`.
//!
//! The agent table is `run_cyclus.sh`'s `<case>.agents.csv`:
//! `prototype,spec,enter,exit` (exit -1 = never decommissioned), one row per
//! `AgentEntry`. Rows are compared after sorting by (enter, prototype, exit,
//! spec): within one step, CYCLUS builds in the order its `Builder` and
//! `CommodityProducerManager` sets hold their pointers, i.e. heap-address
//! order (cases `g06`, `m03` build `B` before `A` although `A` is listed
//! first), which carries no meaning, the same reason transaction order is not
//! asserted. Whether the id order also agrees is reported.

#![allow(dead_code)]

use kaki_bukit::agent::{AgentId, AgentRole, Lifetime};
use kaki_bukit::agents::{AgentKind, Hierarchy, Simulation, Sink, Source};
use kaki_bukit::comp_math::CompMap;
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::context::Context;
use kaki_bukit::nuclide::nuc;
use kaki_bukit::sim::SimInfo;

use crate::common::cycamore_diff::{assert_identical, compare, ok, parse, port_rows};

/// One `AgentEntry` row: prototype, spec, enter, exit (-1 = none).
pub type AgentRow = (String, String, i64, i64);

/// A simulation of `duration` steps from `y0`-`m0`, with the decks' one
/// recipe `r` (mass basis: U235 0.711, U238 99.289).
pub fn sim(duration: i64, m0: i32, y0: i32) -> Simulation {
    let mut c = ok(Context::new(SimInfo::starting(duration, y0, m0)), "context");
    let m: CompMap = [(nuc::U235, 0.711), (nuc::U238, 99.289)].into_iter().collect();
    let comp = ok(Composition::from_mass(m, &AtomicMasses::MassNumber), "recipe");
    ok(c.add_recipe("r", comp), "add recipe");
    Simulation::new(c, AtomicMasses::MassNumber)
}

/// A `Source` of `commod` at `thr` kg/step supplying recipe `r`.
pub fn source(commod: &str, thr: f64) -> AgentKind {
    AgentKind::Source(ok(ok(Source::new(commod), "source").with_throughput(thr), "throughput").with_recipe("r"))
}

/// As [`source`], with a lifetime inventory.
pub fn source_inv(commod: &str, thr: f64, inv: f64) -> AgentKind {
    let s = ok(ok(Source::new(commod), "source").with_throughput(thr), "throughput").with_recipe("r");
    AgentKind::Source(ok(s.with_inventory(inv), "inventory"))
}

/// A `Sink` of `commods` at `cap` kg/step, or unlimited.
pub fn sink(commods: &[&str], cap: Option<f64>) -> AgentKind {
    let s = ok(Sink::new(commods), "sink");
    AgentKind::Sink(match cap {
        Some(c) => ok(s.with_capacity(c), "capacity"),
        None => s,
    })
}

/// Registers a facility prototype; `lifetime` in upstream's encoding.
pub fn proto(sim: &mut Simulation, name: &str, lifetime: i64, kind: AgentKind) {
    let spec = match &kind {
        AgentKind::Source(_) => ":cycamore:Source",
        AgentKind::Sink(_) => ":cycamore:Sink",
        AgentKind::Reactor(_) => ":cycamore:Reactor",
        _ => ":unknown",
    };
    ok(
        sim.add_prototype(name, spec, Lifetime::from_upstream_int_unchecked(lifetime), kind),
        "prototype",
    );
}

/// A `NullRegion`.
pub fn null_region(sim: &mut Simulation, name: &str) -> AgentId {
    ok(sim.add_agent(AgentRole::Region, name, ":agents:NullRegion", None, AgentKind::Inert), "region")
}

/// A `NullInst`.
pub fn null_inst(sim: &mut Simulation, name: &str, region: AgentId) -> AgentId {
    ok(
        sim.add_agent(AgentRole::Institution, name, ":agents:NullInst", Some(region), AgentKind::Inert),
        "institution",
    )
}

/// A region or institution with behaviour; errors are returned, since some
/// cases expect upstream's deck-load failure here.
pub fn hier(
    sim: &mut Simulation,
    name: &str,
    parent: Option<AgentId>,
    h: Hierarchy,
) -> kaki_bukit::error::Result<AgentId> {
    let spec = match &h {
        Hierarchy::DeployInst(_) => ":cycamore:DeployInst",
        Hierarchy::ManagerInst(_) => ":cycamore:ManagerInst",
        Hierarchy::GrowthRegion(_) => ":cycamore:GrowthRegion",
    };
    sim.add_hierarchy_agent(name, spec, parent, h)
}

/// `n` initial facilities of prototype `p` under `inst`.
pub fn initial(sim: &mut Simulation, inst: AgentId, p: &str, n: usize) {
    for _ in 0..n {
        ok(sim.build_prototype(p, inst), "initial facility");
    }
}

/// Parses `<case>.agents.csv`.
pub fn parse_agents(csv: &str) -> Vec<AgentRow> {
    csv.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.trim_end_matches('\r').split(',').collect();
            let num = |s: &str| match s.parse::<i64>() {
                Ok(v) => v,
                Err(e) => panic!("{s:?}: {e}"),
            };
            (f[0].trim_matches('"').to_string(), f[1].trim_matches('"').to_string(), num(f[2]), num(f[3]))
        })
        .collect()
}

/// The port's agent table in id order.
pub fn port_agents(sim: &Simulation) -> Vec<AgentRow> {
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        match sim.info(AgentId(i)) {
            Ok(info) => out.push((
                info.prototype.clone(),
                info.spec.clone(),
                info.enter_time,
                match info.decommission_time {
                    Some(t) => t,
                    None => -1,
                },
            )),
            Err(_) => return out,
        }
        i += 1;
    }
}

fn sorted(v: &[AgentRow]) -> Vec<AgentRow> {
    let mut s = v.to_vec();
    s.sort_by(|a, b| (a.2, &a.0, a.3, &a.1).cmp(&(b.2, &b.0, b.3, &b.1)));
    s
}

/// Asserts the agent tables agree as multisets; returns whether the id
/// order agrees too.
pub fn assert_agents(case: &str, port: &[AgentRow], cy: &[AgentRow]) -> bool {
    assert_eq!(sorted(port), sorted(cy), "{case}: agent tables differ");
    let same_order = port == cy;
    eprintln!("{case}: agents={} identical (id order {})", cy.len(), if same_order { "identical" } else { "differs within a step" });
    same_order
}

/// Runs `sim` and compares transactions (bit for bit) and agents.
pub fn check(case: &str, mut sim: Simulation, csv: &str, agents_csv: &str) {
    ok(sim.run(), "run");
    let o = compare(&port_rows(&sim), &parse(csv));
    assert_identical(case, &o, 0.0);
    assert_agents(case, &port_agents(&sim), &parse_agents(agents_csv));
}

/// Asserts a failure that upstream also has: `got` is an error, and both
/// its message and upstream's `.error` text contain `phrase`.
pub fn assert_same_failure<T: core::fmt::Debug>(case: &str, got: kaki_bukit::error::Result<T>, upstream: &str, phrase: &str) {
    match got {
        Ok(v) => panic!("{case}: port succeeded ({v:?}) where CYCLUS failed with {upstream:?}"),
        Err(e) => {
            let msg = format!("{e:?}");
            assert!(msg.contains(phrase), "{case}: port error {msg} lacks {phrase:?}");
            assert!(upstream.contains(phrase), "{case}: CYCLUS error {upstream:?} lacks {phrase:?}");
            eprintln!("{case}: both fail: port {msg}; CYCLUS {}", upstream.trim());
        }
    }
}
