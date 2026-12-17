// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! `DeployInst`, and the build/lifetime/decommission kernel under it, against
//! CYCLUS + CYCAMORE **built from the pinned commits** (cyclus `d4faab7`,
//! cycamore `fee8c80`; the default, non-MILP build). gh:#2012.
//!
//! # Methodology
//!
//! 17 decks (`verification_and_validation/cycamore_differential/inputs/deployinst/`)
//! cover every `DeployInst` input at default and non-default values:
//! `build_times` (including 0, past the end, and repeated prototypes),
//! `n_build` (including 0), `lifetimes` (absent, equal to the prototype's,
//! -1 over a finite prototype lifetime, 0 and -2, beyond the end),
//! `deployyear` (with a non-January start, and before the start), initial
//! facilities with prototype lifetimes, two `DeployInst`s, a missing
//! prototype, and an exhausted `Source`. Each deck was predicted before it
//! was run (`deployinst.md`). `run_cyclus.sh` dumps the transactions and the
//! agent table, `run_cyclus_errors.sh` the error of a failing run. The port
//! builds the same deck through `Simulation::add_prototype`,
//! `add_hierarchy_agent` and `build_prototype`.
//!
//! Pass: transactions identical bit for bit (quantity and composition) after
//! sorting (`common::cycamore_diff`); agent tables (prototype, spec, enter,
//! exit) identical as multisets (`common/hierarchy_deck.rs` explains the
//! sort); for a deck CYCLUS rejects, the port fails at the same point with
//! the same message.
//!
//! # Results (2026-12-01)
//!
//! 13 running decks: every transaction row bit-identical (quantity and
//! composition), every agent table identical, in id order too. 4 failing
//! decks (`d08`, `d09`, `d13`, `d14`) fail in both, at deck load or (d14) at
//! step 2, with the same message. Worst difference: none (0.0).
//!
//! Kernel defects found and fixed on the way (each pinned by a case here):
//! an agent was dropped from trading on its exit step (`AgentInfo::alive`;
//! `d04`, `d05`, `d11`, `d12` have exit-step transactions upstream); a
//! build at or before the current step was silently moved to the next step
//! instead of failing (`Context::sched_build`; `d08`); an exhausted `Source`
//! decommissioned itself, which upstream never does (`d15`); and scheduled
//! builds were dropped (`Simulation::do_build`).

mod common;
#[path = "common/hierarchy_deck.rs"]
mod hierarchy_deck;

use hierarchy_deck::{assert_same_failure, check, hier, initial, null_region, proto, sim, sink, source, source_inv};
use kaki_bukit::agents::{DeployInst, Hierarchy, Simulation};

const OUT: &str = "verification_and_validation/cycamore_differential/cyclus_output/deployinst/";

fn read(case: &str, ext: &str) -> String {
    let p = format!("{}/{OUT}{case}.{ext}", env!("CARGO_MANIFEST_DIR"));
    match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) => panic!("{p}: {e}"),
    }
}

/// The two-prototype deck: `S` (10 kg/step of `u`, lifetime `s_life`) and
/// `K` (100 kg/step of `u`).
fn base(duration: i64, m0: i32, s_life: i64) -> Simulation {
    let mut s = sim(duration, m0, 2000);
    proto(&mut s, "S", s_life, source("u", 10.0));
    proto(&mut s, "K", -1, sink(&["u"], Some(100.0)));
    s
}

fn deploy(p: &[&str], t: &[i64], n: &[i64]) -> DeployInst {
    DeployInst::new(p, t, n)
}

/// A NullRegion over one DeployInst `I`; returns the sim and `I`'s result.
fn one(mut s: Simulation, d: DeployInst) -> (Simulation, kaki_bukit::error::Result<kaki_bukit::agent::AgentId>) {
    let r = null_region(&mut s, "R");
    let i = hier(&mut s, "I", Some(r), Hierarchy::DeployInst(d));
    (s, i)
}

fn ok_case(case: &str, s: Simulation) {
    check(case, s, &read(case, "csv"), &read(case, "agents.csv"));
}

fn run_one(case: &str, s: Simulation, d: DeployInst) {
    let (s, i) = one(s, d);
    match i {
        Ok(_) => ok_case(case, s),
        Err(e) => panic!("{case}: {e:?}"),
    }
}

#[test]
fn d01_basic() {
    run_one("d01_basic", base(8, 1, -1), deploy(&["S", "K"], &[1, 2], &[1, 1]));
}

#[test]
fn d02_n_build() {
    run_one("d02_n_build", base(6, 1, -1), deploy(&["S", "K"], &[1, 1], &[3, 2]));
}

#[test]
fn d03_same_proto_many_times() {
    run_one("d03_same_proto_many_times", base(8, 1, -1), deploy(&["S", "K", "S", "S"], &[1, 1, 3, 5], &[1, 1, 2, 1]));
}

#[test]
fn d04_lifetimes() {
    run_one("d04_lifetimes", base(10, 1, -1), deploy(&["S", "K", "S"], &[1, 1, 4], &[1, 1, 2]).with_lifetimes(&[2, -1, 3]));
}

#[test]
fn d05_lifetime_zero_negative() {
    run_one("d05_lifetime_zero_negative", base(6, 1, -1), deploy(&["K", "S", "S"], &[1, 2, 3], &[1, 1, 1]).with_lifetimes(&[-1, 0, -2]));
}

#[test]
fn d06_proto_lifetime_override() {
    run_one(
        "d06_proto_lifetime_override",
        base(12, 1, 5),
        deploy(&["K", "S", "S", "S", "S"], &[1, 1, 2, 3, 4], &[1, 1, 1, 1, 1]).with_lifetimes(&[-1, 5, -1, 2, 2]),
    );
}

#[test]
fn d07_deployyear() {
    run_one("d07_deployyear", base(16, 3, -1), deploy(&["S", "K"], &[2, 1], &[1, 1]).with_deploy_year(2001));
}

#[test]
fn d08_build_time_zero() {
    let (_, i) = one(base(6, 1, -1), deploy(&["S", "K"], &[0, 1], &[1, 1]));
    assert_same_failure("d08_build_time_zero", i, &read("d08_build_time_zero", "error"), "Cannot schedule build for t < [current-time]");
}

#[test]
fn d09_deployyear_before_start() {
    let (_, i) = one(base(6, 1, -1), deploy(&["S"], &[2], &[1]).with_deploy_year(1999));
    assert_same_failure("d09", i, &read("d09_deployyear_before_start", "error"), "Deploy year is before simulation start. Adjust deployment time.");
}

#[test]
fn d10_beyond_sim_end() {
    let (mut s, i) = one(base(6, 1, -1), deploy(&["S", "S", "K"], &[5, 6, 9], &[1, 1, 1]));
    match i {
        Ok(i) => initial(&mut s, i, "K", 1),
        Err(e) => panic!("{e:?}"),
    }
    ok_case("d10_beyond_sim_end", s);
}

#[test]
fn d11_exit_beyond_end() {
    run_one("d11_exit_beyond_end", base(6, 1, -1), deploy(&["S", "K"], &[1, 1], &[1, 1]).with_lifetimes(&[5, 10]));
}

#[test]
fn d12_initial_facility_decommission() {
    let mut s = sim(8, 1, 2000);
    proto(&mut s, "S", -1, source("u", 10.0));
    proto(&mut s, "K", 3, sink(&["u"], Some(100.0)));
    let (mut s, i) = one(s, deploy(&["S", "K"], &[1, 4], &[1, 1]));
    match i {
        Ok(i) => {
            initial(&mut s, i, "K", 1);
            initial(&mut s, i, "S", 1);
        }
        Err(e) => panic!("{e:?}"),
    }
    ok_case("d12_initial_facility_decommission", s);
}

#[test]
fn d13_two_insts_same_lifetime_proto() {
    let (mut s, i) = one(base(6, 1, -1), deploy(&["S", "K"], &[1, 1], &[1, 1]).with_lifetimes(&[2, -1]));
    let r = match i {
        Ok(_) => kaki_bukit::agent::AgentId(0),
        Err(e) => panic!("{e:?}"),
    };
    let j = hier(&mut s, "J", Some(r), Hierarchy::DeployInst(deploy(&["S"], &[2], &[1]).with_lifetimes(&[2])));
    assert_same_failure("d13", j, &read("d13_two_insts_same_lifetime_proto", "error"), "has already been added and cannot be overwritten.");
}

#[test]
fn d14_missing_prototype() {
    let (mut s, i) = one(base(6, 1, -1), deploy(&["S", "X"], &[1, 2], &[1, 1]));
    match i {
        Ok(_) => {}
        Err(e) => panic!("{e:?}"),
    }
    let got = s.run();
    assert_eq!(s.context().time(), 2, "upstream fails in step 2 (progress 2/6)");
    assert_same_failure("d14", got, &read("d14_missing_prototype", "error"), "Invalid prototype name");
}

#[test]
fn d15_exhausted_source_stays() {
    let mut s = sim(6, 1, 2000);
    proto(&mut s, "S", -1, source_inv("u", 10.0, 25.0));
    proto(&mut s, "K", -1, sink(&["u"], Some(100.0)));
    run_one("d15_exhausted_source_stays", s, deploy(&["S", "K"], &[1, 1], &[1, 1]));
}

#[test]
fn d16_zero_n_build_at_time_zero() {
    let (mut s, i) = one(base(6, 1, -1), deploy(&["S", "K"], &[0, 1], &[0, 1]));
    match i {
        Ok(i) => initial(&mut s, i, "S", 1),
        Err(e) => panic!("{e:?}"),
    }
    ok_case("d16_zero_n_build_at_time_zero", s);
}

#[test]
fn d17_two_deployinsts() {
    let (mut s, i) = one(base(6, 1, -1), deploy(&["S"], &[1], &[2]).with_lifetimes(&[3]));
    match i {
        Ok(_) => {}
        Err(e) => panic!("{e:?}"),
    }
    let r = kaki_bukit::agent::AgentId(0);
    match hier(&mut s, "J", Some(r), Hierarchy::DeployInst(deploy(&["K", "S"], &[1, 1], &[1, 1]).with_lifetimes(&[-1, 4]))) {
        Ok(_) => {}
        Err(e) => panic!("{e:?}"),
    }
    ok_case("d17_two_deployinsts", s);
}
