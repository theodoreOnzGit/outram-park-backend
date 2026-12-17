// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! A Reactor built by a DeployInst with a kernel lifetime, against CYCLUS
//! d4faab7 + CYCAMORE fee8c80 built at the pins.
//!
//! # Methodology
//!
//! Decks `verification_and_validation/cycamore_differential/inputs/reactor_deployed/q0*.xml`
//! (r09's reactor and recipes; Source `S`, Sink `K`; one DeployInst builds
//! everything): q01 a DeployInst lifetime of 9 on the first LWR; q02 a
//! prototype `<lifetime>` of 7 that the DeployInst's `-1` entries override
//! to forever (upstream semantics, as gh:#2012's d06); q03 prototype 5 with
//! the first LWR overridden to forever and the second to 11; q04 the
//! prototype lifetime of 7 inherited by both LWRs (no `<lifetimes>`). Run with `run_cyclus.sh`; compared with
//! the shared comparator (quantity and composition bit for bit) and the
//! agent table (prototype, spec, enter, exit). Predictions:
//! `reactor_deployed.md` beside the decks, written before the port ran.
//!
//! The port side gives the lifetimes the way the deck does: through the
//! DeployInst and the prototype, never `Reactor::with_lifetime`, so the
//! kernel must hand the lifetime to the reactor (`Facility::adopt_lifetime`)
//! and consult its `decommission_condition`.
//!
//! # Results (2026-12-01)
//!
//! q01 22/22, q02 28/28, q03 24/24, q04 16/16 rows bit-identical in
//! quantity and composition; agent tables equal (q01's first LWR: lifetime
//! ends at t=9, decommissioned at t=13 once its discharged spent fuel has
//! gone to the Sink; q04's LWRs leave at t=13 and t=12). Negative control:
//! with the `adopt_lifetime` hand-over disabled, q01, q03 and q04 fail (the
//! retiring LWRs never discharge and never leave); q02 passes either way,
//! as it should, since no LWR there has a finite lifetime.

mod common;
#[path = "common/hierarchy_deck.rs"]
mod hierarchy_deck;

use common::cycamore_diff::ok;
use hierarchy_deck::{check, hier, null_region, proto};
use kaki_bukit::agents::reactor::{Fuel, Reactor};
use kaki_bukit::agents::{AgentKind, DeployInst, Hierarchy, Simulation, Sink, Source};
use kaki_bukit::comp_math::CompMap;
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::context::Context;
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::sim::SimInfo;

const OUT: &str = "verification_and_validation/cycamore_differential/cyclus_output/reactor_deployed/";

fn read(case: &str, ext: &str) -> String {
    let p = format!("{}/{OUT}{case}.{ext}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) => panic!("{p}: {e}"),
    }
}

/// r09's recipes, mass basis, as written in the decks.
fn sim() -> Simulation {
    let mut c = ok(Context::new(SimInfo::starting(30, 2000, 1)), "context");
    let recipes: [(&str, Vec<(i32, f64)>); 2] = [
        ("uox_fresh", vec![(922350000, 0.04), (922380000, 0.96)]),
        (
            "uox_spent",
            vec![(922350000, 0.01), (922360000, 0.005), (922380000, 0.94), (942390000, 0.01), (551370000, 0.035)],
        ),
    ];
    for (name, nucs) in recipes {
        let m: CompMap = nucs.into_iter().map(|(n, f)| (Nuc::new(n), f)).collect();
        let comp = ok(Composition::from_mass(m, &AtomicMasses::MassNumber), "recipe");
        ok(c.add_recipe(name, comp), "add recipe");
    }
    Simulation::new(c, AtomicMasses::MassNumber)
}

fn lwr() -> AgentKind {
    let fuels = [Fuel::new("uox", "uox_fresh", "spent", "uox_spent")];
    let r = ok(Reactor::new(&fuels, 100.0, 1), "reactor");
    let r = ok(r.with_inventories(3, 1, 1_000_000_000), "inventories");
    AgentKind::Reactor(ok(r.with_cycle(4, 1), "cycle"))
}

fn run(case: &str, proto_lifetime: i64, deploy_lifetimes: Option<&[i64]>) {
    let mut s = sim();
    let src = ok(Source::new("uox"), "source").with_recipe("uox_fresh");
    proto(&mut s, "S", -1, AgentKind::Source(src));
    proto(&mut s, "LWR", proto_lifetime, lwr());
    let k = ok(ok(Sink::new(&["spent"]), "sink").with_capacity(100.0), "capacity");
    proto(&mut s, "K", -1, AgentKind::Sink(k));
    let d = DeployInst::new(&["S", "LWR", "K", "LWR"], &[1, 1, 1, 3], &[1, 1, 1, 1]);
    let d = match deploy_lifetimes {
        Some(l) => d.with_lifetimes(l),
        None => d,
    };
    let r = null_region(&mut s, "R");
    match hier(&mut s, "I", Some(r), Hierarchy::DeployInst(d)) {
        Ok(_) => {}
        Err(e) => panic!("{case}: {e:?}"),
    }
    check(case, s, &read(case, "csv"), &read(case, "agents.csv"));
}

#[test]
fn q01_deploy_lifetime() {
    run("q01_deploy_lifetime", -1, Some(&[-1, 9, -1, -1]));
}

#[test]
fn q02_proto_lifetime() {
    run("q02_proto_lifetime", 7, Some(&[-1, -1, -1, -1]));
}

#[test]
fn q03_both_lifetimes() {
    run("q03_both_lifetimes", 5, Some(&[-1, -1, -1, 11]));
}

#[test]
fn q04_proto_lifetime_inherited() {
    run("q04_proto_lifetime_inherited", 7, None);
}
