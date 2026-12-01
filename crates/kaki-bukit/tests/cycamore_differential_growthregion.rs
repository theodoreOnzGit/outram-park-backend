// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! `GrowthRegion` (with `ManagerInst` builders) against CYCLUS + CYCAMORE at
//! the pinned commits (cyclus `d4faab7`, cycamore `fee8c80`) **built with
//! `-DDEFAULT_ALLOW_MILPS=TRUE`**, so that `BuildingManager` solves its
//! build decision with COIN-OR Cbc (`growthregion.md`; the default pinned
//! build cannot construct a `GrowthRegion`). gh:#2012.
//!
//! # Methodology
//!
//! 13 decks (`inputs/growthregion/`, predicted in `growthregion.md` before
//! they ran): upstream's own regression input `tests/input/growth.xml`
//! (`g01`: linear demand, two commodities, a `Sink` in the build list,
//! non-dyadic capacities 1.1 and 2), exponential demand without and with an
//! intercept (`g02`, `g03`), a three-piece continuous piecewise curve mixing
//! `linear`/`lin`/`exponential` (`g04`), a curve starting late (`g05`), two
//! prototypes with a unique optimum at every step, including a two-column
//! order (`g06`), a genuine tie (`g07`), two commodities with two builders
//! (`g08`), no builder at all (`g09`), falling demand (`g10`), an unknown
//! function type and an out-of-order piece (`g11`, `g12`), and a non-dyadic
//! capacity 0.7 whose supply sums are inexact (`g13`). Comparison and pass
//! criterion as in `tests/cycamore_differential_deployinst.rs`.
//!
//! # Results (2026-12-01)
//!
//! 10 of 11 running decks: every transaction row bit-identical (quantity
//! and composition) and every agent table identical (`g06` differs in id
//! order within t=1 only: CYCLUS builds `B` before `A`, heap-address order).
//! `g11`, `g12` fail in both while the deck loads, with upstream's messages.
//!
//! **`g07` is the one documented divergence: a tie in the build decision.**
//! At t=0 the unmet demand is 2 with prototypes `A` (capacity = cost = 1)
//! and `B` (2): `{A, A}` and `{B}` both cost 2. CYCLUS (Cbc) builds one `B`;
//! the port's exact branch and bound keeps the first optimum it finds,
//! `{A, A}`, a rule fixed and written down before the run (`growthregion.md`,
//! `toolkit::building_manager`). Both are optimal; which one Cbc returns
//! depends on its simplex and branching order, which the port does not
//! reproduce. The test pins both outcomes so a change on either side shows.
//! Every other deck was chosen with a unique optimum at every step.

mod common;
#[path = "common/hierarchy_deck.rs"]
mod hierarchy_deck;

use hierarchy_deck::{assert_same_failure, check, hier, initial, parse_agents, port_agents, proto, sim, sink, source};
use kaki_bukit::agent::AgentId;
use kaki_bukit::agents::{DeployInst, GrowthRegion, Hierarchy, ManagerInst, Simulation};

const OUT: &str = "verification_and_validation/cycamore_differential/cyclus_output/growthregion/";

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

/// Prototype `A` (source of `c` at `cap`) and an unlimited sink `K`.
fn a_k(duration: i64, cap: f64) -> Simulation {
    let mut s = sim(duration, 1, 2000);
    proto(&mut s, "A", -1, source("c", cap));
    proto(&mut s, "K", -1, sink(&["c"], None));
    s
}

/// Region `G` with `demands`, one `ManagerInst` `I` of `protos` holding one `K`.
fn one_manager(mut s: Simulation, demands: &[(&str, &[(i64, &str, &str)])], protos: &[&str]) -> Simulation {
    let g = ok(GrowthRegion::new(demands), "growth region");
    let g = ok(hier(&mut s, "G", None, Hierarchy::GrowthRegion(g)), "region");
    let i = ok(hier(&mut s, "I", Some(g), Hierarchy::ManagerInst(ManagerInst::new(protos))), "manager");
    initial(&mut s, i, "K", 1);
    s
}

fn done(case: &str, s: Simulation) {
    check(case, s, &read(case, "csv"), &read(case, "agents.csv"));
}

#[test]
fn g01_upstream_growth_xml() {
    let mut s = sim(4, 1, 2000);
    proto(&mut s, "Source1", -1, source("commodity1", 1.1));
    proto(&mut s, "Source2", -1, source("commodity1", 2.0));
    proto(&mut s, "Source3", -1, source("commodity2", 1.0));
    proto(&mut s, "Sink", -1, sink(&["commodity1", "commodity2"], None));
    let g = ok(
        GrowthRegion::new(&[("commodity1", &[(0, "linear", "1 2")]), ("commodity2", &[(1, "linear", "0 3")])]),
        "growth region",
    );
    let g = ok(hier(&mut s, "G", None, Hierarchy::GrowthRegion(g)), "region");
    let i = ok(
        hier(&mut s, "SingleInstitution", Some(g), Hierarchy::ManagerInst(ManagerInst::new(&["Sink", "Source1", "Source2", "Source3"]))),
        "manager",
    );
    initial(&mut s, i, "Sink", 1);
    done("g01_upstream_growth_xml", s);
}

#[test]
fn g02_exponential() {
    done("g02_exponential", one_manager(a_k(8, 1.0), &[("c", &[(0, "exponential", "1 0.5")])], &["A"]));
}

#[test]
fn g03_exponential_intercept() {
    done("g03_exponential_intercept", one_manager(a_k(8, 2.0), &[("c", &[(0, "exp", "2 0.3 1")])], &["A"]));
}

#[test]
fn g04_piecewise_continuous() {
    let pieces: &[(i64, &str, &str)] = &[(0, "linear", "1 1"), (3, "lin", "2 0"), (5, "exponential", "1 0.5")];
    done("g04_piecewise_continuous", one_manager(a_k(9, 1.0), &[("c", pieces)], &["A"]));
}

#[test]
fn g05_piecewise_late_start() {
    done("g05_piecewise_late_start", one_manager(a_k(6, 2.0), &[("c", &[(2, "linear", "0 3")])], &["A"]));
}

fn a3_b5(duration: i64) -> Simulation {
    let mut s = sim(duration, 1, 2000);
    proto(&mut s, "A", -1, source("c", 3.0));
    proto(&mut s, "B", -1, source("c", 5.0));
    proto(&mut s, "K", -1, sink(&["c"], None));
    s
}

#[test]
fn g06_two_prototypes_unique_optimum() {
    done("g06_two_prototypes_unique_optimum", one_manager(a3_b5(7), &[("c", &[(0, "linear", "4 7")])], &["A", "B"]));
}

#[test]
fn g07_tie_between_prototypes() {
    let mut s = sim(4, 1, 2000);
    proto(&mut s, "A", -1, source("c", 1.0));
    proto(&mut s, "B", -1, source("c", 2.0));
    proto(&mut s, "K", -1, sink(&["c"], None));
    let mut s = one_manager(s, &[("c", &[(0, "linear", "0 2")])], &["A", "B"]);
    ok(s.run(), "run");
    let built = |rows: &[(String, String, i64, i64)]| -> Vec<String> {
        rows.iter().filter(|r| r.2 == 1).map(|r| r.0.clone()).collect()
    };
    let port = built(&port_agents(&s));
    let cy = built(&parse_agents(&read("g07_tie_between_prototypes", "agents.csv")));
    // The documented divergence (module docs): both optimal, total 2.
    assert_eq!(cy, vec!["B".to_string()], "CYCLUS/Cbc's choice changed");
    assert_eq!(port, vec!["A".to_string(), "A".to_string()], "the port's tie rule changed");
    eprintln!("g07: tie, CYCLUS builds {cy:?}, port builds {port:?} (documented divergence)");
}

#[test]
fn g08_two_commodities_two_managers() {
    let mut s = sim(6, 1, 2000);
    proto(&mut s, "A", -1, source("c1", 2.0));
    proto(&mut s, "B", -1, source("c2", 3.0));
    proto(&mut s, "K", -1, sink(&["c1", "c2"], None));
    let mut s = one_manager(s, &[("c1", &[(0, "linear", "1 1")]), ("c2", &[(0, "linear", "0 5")])], &["A"]);
    ok(hier(&mut s, "J", Some(AgentId(0)), Hierarchy::ManagerInst(ManagerInst::new(&["B"]))), "manager J");
    done("g08_two_commodities_two_managers", s);
}

#[test]
fn g09_no_builder() {
    let mut s = a_k(5, 1.0);
    let g = ok(GrowthRegion::new(&[("c", &[(0, "linear", "0 5")])]), "growth region");
    let g = ok(hier(&mut s, "G", None, Hierarchy::GrowthRegion(g)), "region");
    ok(hier(&mut s, "I", Some(g), Hierarchy::DeployInst(DeployInst::new(&["A", "K"], &[1, 1], &[1, 1]))), "deploy");
    done("g09_no_builder", s);
}

#[test]
fn g10_decreasing_demand() {
    done("g10_decreasing_demand", one_manager(a_k(6, 1.0), &[("c", &[(0, "linear", "-1 3")])], &["A"]));
}

#[test]
fn g11_unknown_function_type() {
    let got = GrowthRegion::new(&[("c", &[(0, "quadratic", "1 2 3")])]);
    assert_same_failure("g11", got, &read("g11_unknown_function_type", "error"), "is not a registered function type of the basic function factory.");
}

#[test]
fn g12_piecewise_out_of_order() {
    let got = GrowthRegion::new(&[("c", &[(2, "linear", "0 1"), (2, "linear", "0 2")])]);
    assert_same_failure("g12", got, &read("g12_piecewise_out_of_order", "error"), "Cannot append a function before the last registered function");
}

#[test]
fn g13_noninteger_capacity_sum() {
    done("g13_noninteger_capacity_sum", one_manager(a_k(8, 0.7), &[("c", &[(0, "linear", "0.83 0.4")])], &["A"]));
}
