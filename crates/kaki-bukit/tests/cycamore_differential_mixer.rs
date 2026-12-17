// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! CYCAMORE `Mixer` (gh:#2010) against CYCLUS + CYCAMORE built from the pinned
//! commits (cyclus `d4faab7`, cycamore `fee8c80`).
//!
//! # Methodology
//!
//! Ten decks (`verification_and_validation/cycamore_differential/
//! inputs/mixer/*.xml`): two and three streams, ratios summing to 1, to 4
//! (renormalised) and to 0 (split evenly), a stream with two commodities and
//! preferences, the same commodity on two streams, throughput, output buffer
//! size, a source-limited stream, two competing sinks, and Mixer → Storage →
//! Sink. Compositions from recipes A (U), B (U) and C (Pu) are blended, so the
//! mass fractions test `Material::Absorb` bit for bit. Each table is compared
//! on time, sender, receiver, commodity, quantity and composition, all bit
//! for bit. Predictions were committed first (`mixer.md`).
//!
//! # Results (2026-12-01)
//!
//! 438 of 438 rows bit-identical in quantity and composition over 10 cases
//! (worst difference 0); per-case table in `mixer.md`.

mod common;
#[path = "common/storage_family.rs"]
mod storage_family;

use kaki_bukit::agents::{AgentKind, Mixer};
use storage_family::{case, mix, snk, src, sto, stream};

fn csv(name: &str) -> String {
    let p = format!(
        "{}/verification_and_validation/cycamore_differential/cyclus_output/mixer/{name}.csv",
        env!("CARGO_MANIFEST_DIR")
    );
    match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) => panic!("{p}: {e}"),
    }
}

fn mx(m: Mixer) -> AgentKind {
    AgentKind::Mixer(m)
}

fn two(ra: f64, ba: f64, rb: f64, bb: f64, b_recipe: &str) -> (AgentKind, AgentKind, Vec<kaki_bukit::agents::MixerStream>) {
    (
        src("a", None, Some("A")),
        src("b", None, Some(b_recipe)),
        vec![stream(ra, ba, &[("a", 1.0)]), stream(rb, bb, &[("b", 1.0)])],
    )
}

#[test]
fn m01_two_streams() {
    let (s1, s2, st) = two(0.3, 6.0, 0.7, 14.0, "C");
    case("m01", &csv("m01_two_streams"), 12, vec![
        ("S1", s1), ("S2", s2), ("M", mx(mix(st, "mox"))), ("K", snk(&["mox"], 100.0, None)),
    ]);
}

#[test]
fn m02_renormalise() {
    let (s1, s2, st) = two(1.0, 10.0, 3.0, 10.0, "C");
    case("m02", &csv("m02_renormalise"), 12, vec![
        ("S1", s1), ("S2", s2), ("M", mx(mix(st, "mox"))), ("K", snk(&["mox"], 100.0, None)),
    ]);
}

#[test]
fn m03_three_streams_prefs() {
    let st = vec![
        stream(0.5, 8.0, &[("a1", 2.0), ("a2", 1.0)]),
        stream(0.3, 5.0, &[("c", 1.0)]),
        stream(0.2, 3.0, &[("d", 1.0)]),
    ];
    case("m03", &csv("m03_three_streams_prefs"), 15, vec![
        ("S1", src("a1", Some(2.0), Some("A"))),
        ("S2", src("a2", Some(5.0), Some("B"))),
        ("S3", src("c", None, Some("C"))),
        ("S4", src("d", Some(1.0), Some("A"))),
        ("M", mx(mix(st, "mox"))),
        ("K", snk(&["mox"], 100.0, None)),
    ]);
}

#[test]
fn m04_throughput() {
    let (s1, s2, st) = two(0.25, 10.0, 0.75, 10.0, "C");
    case("m04", &csv("m04_throughput"), 12, vec![
        ("S1", s1), ("S2", s2), ("M", mx(mix(st, "mox").with_throughput(5.0))), ("K", snk(&["mox"], 100.0, None)),
    ]);
}

#[test]
fn m05_out_buf() {
    let (s1, s2, st) = two(0.4, 10.0, 0.6, 10.0, "C");
    let m = match mix(st, "mox").with_out_buf_size(12.0) {
        Ok(m) => m,
        Err(e) => panic!("out_buf_size: {e:?}"),
    };
    case("m05", &csv("m05_out_buf"), 15, vec![
        ("S1", s1), ("S2", s2), ("M", mx(m)), ("K", snk(&["mox"], 1.5, None)),
    ]);
}

#[test]
fn m06_source_limited() {
    case("m06", &csv("m06_source_limited"), 15, vec![
        ("S1", src("a", Some(1.3), Some("A"))),
        ("S2", src("b", None, Some("C"))),
        ("M", mx(mix(vec![stream(0.1, 2.0, &[("a", 1.0)]), stream(0.9, 30.0, &[("b", 1.0)])], "mox"))),
        ("K", snk(&["mox"], 100.0, None)),
    ]);
}

#[test]
fn m07_zero_ratios() {
    let (s1, s2, st) = two(0.0, 4.0, 0.0, 6.0, "C");
    case("m07", &csv("m07_zero_ratios"), 12, vec![
        ("S1", s1), ("S2", s2), ("M", mx(mix(st, "mox"))), ("K", snk(&["mox"], 100.0, None)),
    ]);
}

#[test]
fn m08_shared_commodity() {
    case("m08", &csv("m08_shared_commodity"), 12, vec![
        ("S1", src("a", Some(3.0), Some("A"))),
        ("S2", src("b", None, Some("C"))),
        ("M", mx(mix(vec![stream(0.5, 5.0, &[("a", 1.0)]), stream(0.5, 5.0, &[("a", 1.0), ("b", 0.5)])], "mox"))),
        ("K", snk(&["mox"], 100.0, None)),
    ]);
}

#[test]
fn m09_competing_sinks() {
    let (s1, s2, st) = two(0.5, 10.0, 0.5, 10.0, "B");
    case("m09", &csv("m09_competing_sinks"), 12, vec![
        ("S1", s1), ("S2", s2), ("M", mx(mix(st, "mox").with_throughput(9.0))),
        ("K1", snk(&["mox"], 4.0, Some(&[1.0]))),
        ("K2", snk(&["mox"], 4.0, Some(&[2.0]))),
    ]);
}

#[test]
fn m10_chain_storage() {
    let t = match sto(&["mox"], "s").with_throughput(3.0).with_residence_time(2) {
        Ok(t) => t,
        Err(e) => panic!("residence: {e:?}"),
    };
    case("m10", &csv("m10_chain_storage"), 15, vec![
        ("S1", src("a", Some(4.0), Some("A"))),
        ("S2", src("b", Some(4.0), Some("C"))),
        ("M", mx(mix(vec![stream(0.5, 10.0, &[("a", 1.0)]), stream(0.5, 10.0, &[("b", 1.0)])], "mox"))),
        ("T", AgentKind::Storage(t)),
        ("K", snk(&["s"], 100.0, None)),
    ]);
}
