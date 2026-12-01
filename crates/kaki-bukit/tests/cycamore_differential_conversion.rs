// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! CYCAMORE `Conversion` (gh:#2011) against CYCLUS + CYCAMORE built from the
//! pinned commits (cyclus `d4faab7`, cycamore `fee8c80`).
//!
//! # Methodology
//!
//! Nine decks (`verification_and_validation/cycamore_differential/
//! inputs/conversion/*.xml`): throughput, input capacity, two input
//! commodities blending in the bulk buffers, competing sinks, defaults, two
//! Conversions in series, zero throughput, two competing sources on one
//! commodity, and a Source → Mixer → Conversion → Storage → Sink chain. Each
//! table is compared on time, sender, receiver, commodity, quantity and
//! composition, all bit for bit. c07 (throughput 0) aborts CYCLUS ("cannot
//! squash zero resources together"; no table is written) and is checked as
//! the port failing at the same step. Predictions were committed first
//! (`conversion.md`).
//!
//! # Results (2026-12-01)
//!
//! 292 of 292 rows bit-identical in quantity and composition over the 8
//! cases with tables (worst difference 0); c07 fails in both codes with the
//! same message. Per-case table in `conversion.md`.

mod common;
#[path = "common/storage_family.rs"]
mod storage_family;

use kaki_bukit::agents::{AgentKind, Conversion};
use kaki_bukit::error::CyclusError;
use storage_family::{case, conv, delivery_order, mix, ordered, snk, src, sto, stream, try_run};

fn csv(name: &str) -> String {
    let p = format!(
        "{}/verification_and_validation/cycamore_differential/cyclus_output/conversion/{name}.csv",
        env!("CARGO_MANIFEST_DIR")
    );
    match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) => panic!("{p}: {e}"),
    }
}

fn cv(c: Conversion) -> AgentKind {
    AgentKind::Conversion(c)
}

fn cap(c: Conversion, kg: f64) -> Conversion {
    match c.with_input_capacity(kg) {
        Ok(c) => c,
        Err(e) => panic!("input capacity: {e:?}"),
    }
}

#[test]
fn c01_basic() {
    case("c01", &csv("c01_basic"), 12, vec![
        ("S", src("u", Some(10.0), Some("A"))),
        ("C", cv(conv(&["u"], "uf6").with_throughput(4.0))),
        ("K", snk(&["uf6"], 100.0, None)),
    ]);
}

#[test]
fn c02_input_capacity() {
    case("c02", &csv("c02_input_capacity"), 12, vec![
        ("S", src("u", Some(10.0), Some("A"))),
        ("C", cv(cap(conv(&["u"], "uf6").with_throughput(4.0), 15.0))),
        ("K", snk(&["uf6"], 100.0, None)),
    ]);
}

#[test]
fn c03_two_incommods() {
    // The bulk input blends deliveries in arrival order, i.e. CYCLUS's
    // supplier heap-address order; read it from the table (see
    // `storage_family::delivery_order`).
    let table = csv("c03_two_incommods");
    let order = delivery_order(&table, "C", 0);
    case("c03", &table, 12, ordered(&order, vec![
        ("S1", src("u1", Some(3.0), Some("A"))),
        ("S2", src("u2", Some(2.0), Some("B"))),
        ("C", cv(conv(&["u1", "u2"], "uf6").with_throughput(4.0))),
        ("K", snk(&["uf6"], 100.0, None)),
    ]));
}

#[test]
fn c04_competing_sinks() {
    case("c04", &csv("c04_competing_sinks"), 12, vec![
        ("S", src("u", Some(10.0), Some("A"))),
        ("C", cv(conv(&["u"], "uf6").with_throughput(7.0))),
        ("K1", snk(&["uf6"], 3.0, Some(&[1.0]))),
        ("K2", snk(&["uf6"], 5.0, Some(&[2.0]))),
    ]);
}

#[test]
fn c05_defaults() {
    case("c05", &csv("c05_defaults"), 12, vec![
        ("S", src("u", Some(10.0), Some("A"))),
        ("C", cv(conv(&["u"], "uf6"))),
        ("K", snk(&["uf6"], 6.0, None)),
    ]);
}

#[test]
fn c06_chain() {
    case("c06", &csv("c06_chain"), 15, vec![
        ("S", src("u", Some(10.0), Some("B"))),
        ("C1", cv(cap(conv(&["u"], "v").with_throughput(6.0), 8.0))),
        ("C2", cv(conv(&["v"], "w").with_throughput(5.0))),
        ("K", snk(&["w"], 100.0, None)),
    ]);
}

/// CYCLUS aborts at t 1 ("cannot squash zero resources together"), so there
/// is no table; the port must fail too, with the same message.
#[test]
fn c07_zero_throughput() {
    let p = format!(
        "{}/verification_and_validation/cycamore_differential/cyclus_output/conversion/c07_zero_throughput.csv",
        env!("CARGO_MANIFEST_DIR")
    );
    assert!(!std::path::Path::new(&p).exists(), "CYCLUS is expected to abort on c07");
    let r = try_run(12, vec![
        ("S", src("u", Some(10.0), Some("A"))),
        ("C", cv(cap(conv(&["u"], "uf6").with_throughput(0.0), 12.0))),
        ("K", snk(&["uf6"], 100.0, None)),
    ]);
    match r {
        Ok(_) => panic!("c07: the port ran on where CYCLUS aborts"),
        Err(e) => assert_eq!(e, CyclusError::Generic("cannot squash zero resources together")),
    }
}

#[test]
fn c08_full_chain() {
    let t = match sto(&["fuel"], "store").with_residence_time(1) {
        Ok(t) => t,
        Err(e) => panic!("residence: {e:?}"),
    };
    case("c08", &csv("c08_full_chain"), 15, vec![
        ("S1", src("a", Some(5.0), Some("A"))),
        ("S2", src("b", None, Some("C"))),
        ("M", AgentKind::Mixer(mix(vec![stream(0.8, 10.0, &[("a", 1.0)]), stream(0.2, 10.0, &[("b", 1.0)])], "mox").with_throughput(6.0))),
        ("C", cv(conv(&["mox"], "fuel").with_throughput(4.0))),
        ("T", AgentKind::Storage(t)),
        ("K", snk(&["store"], 100.0, None)),
    ]);
}

#[test]
fn c09_competing_sources() {
    let table = csv("c09_competing_sources");
    let order = delivery_order(&table, "C", 0);
    case("c09", &table, 15, ordered(&order, vec![
        ("S1", src("u", Some(3.0), Some("A"))),
        ("S2", src("u", Some(3.0), Some("C"))),
        ("C", cv(cap(conv(&["u"], "uf6").with_throughput(5.0), 9.0))),
        ("K", snk(&["uf6"], 2.0, None)),
    ]));
}
