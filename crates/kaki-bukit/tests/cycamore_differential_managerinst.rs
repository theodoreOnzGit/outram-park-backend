// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! `ManagerInst` against CYCLUS + CYCAMORE at the pinned commits (cyclus
//! `d4faab7`, cycamore `fee8c80`) **built with `-DDEFAULT_ALLOW_MILPS=TRUE`**:
//! a `ManagerInst` only acts through a `GrowthRegion`, which needs COIN
//! (`growthregion.md`). gh:#2012.
//!
//! # Methodology
//!
//! 9 decks (`inputs/managerinst/`, predicted in `managerinst.md` before they
//! ran) cover: a non-producing prototype in the list (`m01`), initial
//! facilities counted as supply (`m02`), two `ManagerInst`s under one region
//! (`m03`), a prototype listed twice (`m04`), a `ManagerInst` under a
//! `NullRegion` (`m05`), an unknown prototype (`m06`), lifetime expiry
//! unregistering producers and triggering rebuilds (`m07`), a `DeployInst`'s
//! builds counting as supply (`m08`, upstream's own
//! `input/growth/deploy_and_manager_insts.xml`), and a `DeployInst`'s
//! initial facilities **not** counting (`m09`, an upstream quirk).
//! Comparison and pass criterion as in
//! `tests/cycamore_differential_deployinst.rs`.
//!
//! # Results (2026-12-01)
//!
//! 8 running decks: every transaction row bit-identical (quantity and
//! composition) and every agent table identical; `m03` builds `B` before
//! `A` at t=1 in CYCLUS (heap-address order of the `Builder` sets), so its
//! id order differs within that step, as `common/hierarchy_deck.rs`
//! explains. `m06` fails in both before the first step. Worst difference:
//! none (0.0).

mod common;
#[path = "common/hierarchy_deck.rs"]
mod hierarchy_deck;

use hierarchy_deck::{assert_same_failure, check, hier, initial, null_region, proto, sim, sink, source};
use kaki_bukit::agent::AgentId;
use kaki_bukit::agents::{DeployInst, GrowthRegion, Hierarchy, ManagerInst, Simulation};

const OUT: &str = "verification_and_validation/cycamore_differential/cyclus_output/managerinst/";

fn read(case: &str, ext: &str) -> String {
    let p = format!("{}/{OUT}{case}.{ext}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) => panic!("{p}: {e}"),
    }
}

fn ok<T>(r: kaki_bukit::error::Result<T>, what: &str) -> T {
    common::cycamore_diff::ok(r, what)
}

/// `A` = 1, `B` = 2 (sources of `c`), `K` an unlimited sink of `c`.
fn ab12(duration: i64, a_life: i64) -> Simulation {
    let mut s = sim(duration, 1, 2000);
    proto(&mut s, "A", a_life, source("c", 1.0));
    proto(&mut s, "B", -1, source("c", 2.0));
    proto(&mut s, "K", -1, sink(&["c"], None));
    s
}

fn region(s: &mut Simulation, commod: &str, pieces: &[(i64, &str, &str)]) -> AgentId {
    let g = ok(GrowthRegion::new(&[(commod, pieces)]), "growth region");
    ok(hier(s, "G", None, Hierarchy::GrowthRegion(g)), "region")
}

fn manager(s: &mut Simulation, name: &str, parent: AgentId, protos: &[&str]) -> AgentId {
    ok(hier(s, name, Some(parent), Hierarchy::ManagerInst(ManagerInst::new(protos))), "manager")
}

fn done(case: &str, s: Simulation) {
    check(case, s, &read(case, "csv"), &read(case, "agents.csv"));
}

#[test]
fn m01_sink_prototype_ignored() {
    let mut s = ab12(6, -1);
    let g = region(&mut s, "c", &[(0, "linear", "0 3")]);
    let i = manager(&mut s, "I", g, &["K", "A"]);
    initial(&mut s, i, "K", 1);
    done("m01_sink_prototype_ignored", s);
}

#[test]
fn m02_initial_facilities_counted() {
    let mut s = ab12(6, -1);
    let g = region(&mut s, "c", &[(0, "linear", "0 5")]);
    let i = manager(&mut s, "I", g, &["A", "B"]);
    initial(&mut s, i, "K", 1);
    initial(&mut s, i, "B", 2);
    done("m02_initial_facilities_counted", s);
}

#[test]
fn m03_two_managers() {
    let mut s = sim(7, 1, 2000);
    proto(&mut s, "A", -1, source("c", 3.0));
    proto(&mut s, "B", -1, source("c", 5.0));
    proto(&mut s, "K", -1, sink(&["c"], None));
    let g = region(&mut s, "c", &[(0, "linear", "4 7")]);
    let i = manager(&mut s, "I", g, &["A"]);
    initial(&mut s, i, "K", 1);
    manager(&mut s, "J", g, &["B"]);
    done("m03_two_managers", s);
}

#[test]
fn m04_duplicate_prototype() {
    let mut s = ab12(6, -1);
    let g = region(&mut s, "c", &[(0, "linear", "1 3")]);
    let i = manager(&mut s, "I", g, &["A", "A"]);
    initial(&mut s, i, "K", 1);
    done("m04_duplicate_prototype", s);
}

#[test]
fn m05_null_region() {
    let mut s = ab12(6, -1);
    let r = null_region(&mut s, "R");
    let i = manager(&mut s, "I", r, &["A", "B"]);
    initial(&mut s, i, "K", 1);
    initial(&mut s, i, "A", 1);
    done("m05_null_region", s);
}

#[test]
fn m06_missing_prototype() {
    let mut s = ab12(6, -1);
    let g = region(&mut s, "c", &[(0, "linear", "0 3")]);
    let i = manager(&mut s, "I", g, &["A", "X"]);
    initial(&mut s, i, "K", 1);
    let got = s.run();
    assert_eq!(s.context().time(), 0, "upstream fails while the deck loads");
    assert!(s.transactions().is_empty());
    assert_same_failure("m06", got, &read("m06_missing_prototype", "error"), "Invalid prototype name");
}

#[test]
fn m07_lifetime_decommission_rebuild() {
    let mut s = ab12(11, 3);
    let g = region(&mut s, "c", &[(0, "linear", "0 2")]);
    let i = manager(&mut s, "I", g, &["A"]);
    initial(&mut s, i, "K", 1);
    done("m07_lifetime_decommission_rebuild", s);
}

#[test]
fn m08_deployinst_supply_counts() {
    let mut s = sim(10, 1, 2018);
    proto(&mut s, "Source1", -1, source("commodity1", 1.0));
    proto(&mut s, "Source2", -1, source("commodity1", 1.0));
    proto(&mut s, "Sink", -1, sink(&["commodity1"], None));
    let g = region(&mut s, "commodity1", &[(5, "linear", "0 5")]);
    let first = manager(&mut s, "First", g, &["Source2"]);
    initial(&mut s, first, "Sink", 1);
    ok(hier(&mut s, "Second", Some(g), Hierarchy::DeployInst(DeployInst::new(&["Source1"], &[1], &[1]))), "deploy");
    done("m08_deployinst_supply_counts", s);
}

#[test]
fn m09_deployinst_initial_not_counted() {
    let mut s = sim(5, 1, 2000);
    proto(&mut s, "A", -1, source("c", 2.0));
    proto(&mut s, "K", -1, sink(&["c"], None));
    let g = region(&mut s, "c", &[(0, "linear", "0 4")]);
    let d = ok(hier(&mut s, "D", Some(g), Hierarchy::DeployInst(DeployInst::new(&["A"], &[1], &[1]))), "deploy");
    initial(&mut s, d, "A", 1);
    let m = manager(&mut s, "M", g, &["A"]);
    initial(&mut s, m, "K", 1);
    done("m09_deployinst_initial_not_counted", s);
}
