// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! CYCAMORE `Storage` (gh:#2005) and the toolkit `MatlBuyPolicy` /
//! `MatlSellPolicy` (gh:#2004) against CYCLUS + CYCAMORE built from the pinned
//! commits (cyclus `d4faab7`, cycamore `fee8c80`).
//!
//! # Methodology
//!
//! Eighteen decks (`verification_and_validation/cycamore_differential/
//! inputs/storage/*.xml`), each a Source → Storage → Sink chain (s15 two
//! Storages, s16 two Storages in series, s17 a second Sink on the Storage's
//! input), cover every Storage input: residence time, throughput, maximum
//! inventory, discrete and continuous handling, input preferences, input
//! recipe, sell quantity, (s,S), (R,Q), cumulative cap with a Fixed dormant
//! length and with the default (−1), Fixed active/dormant cycling, a Fixed
//! buying-size fraction, zero throughput. Recipes are mass basis, so mass
//! fractions do not depend on atomic masses. `run_cyclus.sh` produces the
//! transaction tables; each is compared on time, sender, receiver, commodity,
//! quantity (bit for bit) and composition (bit for bit). Predictions were
//! committed before any deck was run (`storage.md`).
//!
//! # Results (2026-12-01)
//!
//! 543 of 543 rows bit-identical in quantity and composition over 18 cases
//! (worst difference 0), tables written with `%!.17g`. Three port defects
//! were found and fixed on the way (`storage.md`, Findings): the Sink
//! requested several commodities under a capacity constraint instead of as
//! mutual requests (s15: 9 kg against a capacity of 8); compositions were
//! compared by value where upstream compares pointers (s06: 1 ulp); and
//! `ResBuf::push_all` summed per item where upstream adds the total once.
//! s05/s06 blend in CYCLUS's supplier heap-address order, which changed
//! between two runs of the same deck; the order is read back from each table
//! (`delivery_order`), not assumed.

mod common;
#[path = "common/storage_family.rs"]
mod storage_family;

use kaki_bukit::agents::AgentKind;
use kaki_bukit::toolkit::matl_buy_policy::BuyPolicyParams;
use storage_family::{case, delivery_order, ordered, snk, src, sto};

fn csv(name: &str) -> String {
    let p = format!(
        "{}/verification_and_validation/cycamore_differential/cyclus_output/storage/{name}.csv",
        env!("CARGO_MANIFEST_DIR")
    );
    match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) => panic!("{p}: {e}"),
    }
}

fn st(s: kaki_bukit::agents::Storage) -> AgentKind {
    AgentKind::Storage(s)
}

fn rt(s: kaki_bukit::agents::Storage, steps: i64) -> kaki_bukit::agents::Storage {
    match s.with_residence_time(steps) {
        Ok(s) => s,
        Err(e) => panic!("residence time: {e:?}"),
    }
}

#[test]
fn s01_default() {
    case("s01", &csv("s01_default"), 12, vec![
        ("S", src("u", Some(10.0), Some("A"))),
        ("T", st(sto(&["u"], "s"))),
        ("K", snk(&["s"], 100.0, None)),
    ]);
}

#[test]
fn s02_residence() {
    case("s02", &csv("s02_residence"), 15, vec![
        ("S", src("u", Some(10.0), Some("A"))),
        ("T", st(rt(sto(&["u"], "s"), 3))),
        ("K", snk(&["s"], 100.0, None)),
    ]);
}

#[test]
fn s03_throughput() {
    case("s03", &csv("s03_throughput"), 12, vec![
        ("S", src("u", Some(10.0), Some("A"))),
        ("T", st(sto(&["u"], "s").with_throughput(4.0))),
        ("K", snk(&["s"], 3.0, None)),
    ]);
}

#[test]
fn s04_max_inv() {
    case("s04", &csv("s04_max_inv"), 15, vec![
        ("S", src("u", Some(10.0), Some("A"))),
        ("T", st(rt(sto(&["u"], "s").with_max_inv_size(25.0), 1))),
        ("K", snk(&["s"], 3.5, None)),
    ]);
}

#[test]
fn s05_discrete() {
    let table = csv("s05_discrete");
    let order = delivery_order(&table, "T", 0);
    case("s05", &table, 15, ordered(&order, vec![
        ("S1", src("u1", Some(4.0), Some("A"))),
        ("S2", src("u2", Some(4.0), Some("B"))),
        ("T", st(rt(sto(&["u1", "u2"], "s").with_throughput(7.0).with_discrete_handling(true), 1))),
        ("K", snk(&["s"], 5.0, None)),
    ]));
}

#[test]
fn s06_continuous_mix() {
    let table = csv("s06_continuous_mix");
    let order = delivery_order(&table, "T", 0);
    case("s06", &table, 15, ordered(&order, vec![
        ("S1", src("u1", Some(4.0), Some("A"))),
        ("S2", src("u2", Some(4.0), Some("B"))),
        ("T", st(rt(sto(&["u1", "u2"], "s").with_throughput(7.0), 1))),
        ("K", snk(&["s"], 5.0, None)),
    ]));
}

#[test]
fn s07_prefs() {
    case("s07", &csv("s07_prefs"), 12, vec![
        ("S1", src("u1", Some(5.0), Some("A"))),
        ("S2", src("u2", Some(5.0), Some("B"))),
        ("T", st(sto(&["u1", "u2"], "s").with_prefs(&[1.0, 2.0]).with_throughput(8.0))),
        ("K", snk(&["s"], 100.0, None)),
    ]);
}

#[test]
fn s08_in_recipe() {
    case("s08", &csv("s08_in_recipe"), 12, vec![
        ("S", src("u", Some(6.0), None)),
        ("T", st(rt(sto(&["u"], "s").with_in_recipe("C"), 2))),
        ("K", snk(&["s"], 100.0, None)),
    ]);
}

#[test]
fn s09_sell_quantity() {
    case("s09", &csv("s09_sell_quantity"), 15, vec![
        ("S", src("u", Some(5.0), Some("A"))),
        ("T", st(sto(&["u"], "s").with_sell_quantity(3.0))),
        ("K", snk(&["s"], 7.0, None)),
    ]);
}

#[test]
fn s10_ss() {
    case("s10", &csv("s10_sS"), 20, vec![
        ("S", src("u", Some(6.0), Some("A"))),
        ("T", st(sto(&["u"], "s").with_reorder(5.0, -1.0).with_max_inv_size(20.0))),
        ("K", snk(&["s"], 2.5, None)),
    ]);
}

#[test]
fn s11_rq() {
    case("s11", &csv("s11_RQ"), 20, vec![
        ("S", src("u", Some(100.0), Some("A"))),
        ("T", st(sto(&["u"], "s").with_reorder(5.0, 4.0).with_max_inv_size(20.0))),
        ("K", snk(&["s"], 2.5, None)),
    ]);
}

#[test]
fn s12_cumulative_cap() {
    let mut p = BuyPolicyParams::default();
    p.dormant_val = 2;
    case("s12", &csv("s12_cumulative_cap"), 20, vec![
        ("S", src("u", Some(4.0), Some("A"))),
        ("T", st(sto(&["u"], "s").with_cumulative_cap(10.0).with_buy_params(p))),
        ("K", snk(&["s"], 100.0, None)),
    ]);
}

#[test]
fn s13_active_dormant() {
    let mut p = BuyPolicyParams::default();
    p.active_val = 3;
    p.dormant_val = 2;
    case("s13", &csv("s13_active_dormant"), 20, vec![
        ("S", src("u", Some(4.0), Some("A"))),
        ("T", st(sto(&["u"], "s").with_buy_params(p))),
        ("K", snk(&["s"], 100.0, None)),
    ]);
}

#[test]
fn s14_buying_size() {
    let mut p = BuyPolicyParams::default();
    p.size_val = 0.5;
    case("s14", &csv("s14_buying_size"), 15, vec![
        ("S", src("u", Some(100.0), Some("A"))),
        ("T", st(sto(&["u"], "s").with_buy_params(p).with_max_inv_size(30.0))),
        ("K", snk(&["s"], 4.0, None)),
    ]);
}

#[test]
fn s15_competing() {
    case("s15", &csv("s15_competing"), 12, vec![
        ("S", src("u", Some(9.0), Some("A"))),
        ("T1", st(sto(&["u"], "s1").with_prefs(&[1.0]).with_throughput(6.0))),
        ("T2", st(sto(&["u"], "s2").with_prefs(&[3.0]).with_throughput(5.0))),
        ("K", snk(&["s1", "s2"], 8.0, None)),
    ]);
}

#[test]
fn s16_chain() {
    case("s16", &csv("s16_chain"), 15, vec![
        ("S", src("u", Some(7.0), Some("B"))),
        ("T1", st(rt(sto(&["u"], "v").with_throughput(5.0), 1))),
        ("T2", st(rt(sto(&["v"], "w").with_discrete_handling(true), 2))),
        ("K", snk(&["w"], 100.0, None)),
    ]);
}

#[test]
fn s17_zero_throughput() {
    case("s17", &csv("s17_zero_throughput"), 12, vec![
        ("S", src("u", Some(5.0), Some("A"))),
        ("T", st(sto(&["u"], "s").with_throughput(0.0))),
        ("K", snk(&["s"], 100.0, None)),
        ("K2", snk(&["u"], 2.0, None)),
    ]);
}

#[test]
fn s18_cumulative_nodormant() {
    case("s18", &csv("s18_cumulative_nodormant"), 15, vec![
        ("S", src("u", Some(3.0), Some("A"))),
        ("T", st(sto(&["u"], "s").with_cumulative_cap(7.5))),
        ("K", snk(&["s"], 1.0, None)),
    ]);
}
