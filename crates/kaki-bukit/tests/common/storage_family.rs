// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Deck-building helpers shared by the Storage, Mixer and Conversion
//! differentials (`inputs/{storage,mixer,conversion}/*.xml`). Each helper
//! mirrors one XML element of those decks, with the deck's defaults.
//!
//! Included with `#[path]` from each test file rather than through
//! `common/mod.rs`, so it does not touch the file other archetype ports edit.

#![allow(dead_code)]

use std::collections::BTreeMap;

use kaki_bukit::agent::AgentRole;
use kaki_bukit::agents::{AgentKind, Conversion, Mixer, MixerStream, Simulation, Sink, Source, Storage};
use kaki_bukit::comp_math::CompMap;
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::context::Context;
use kaki_bukit::error::Result;
use kaki_bukit::limits::CY_LARGE_DOUBLE;
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::sim::SimInfo;

use crate::common::cycamore_diff::{assert_identical, compare, ok, parse, port_rows};

/// A deck recipe as CYCLUS agents see it: the binary reloads recipes from its
/// output database, i.e. `CreateFromMass` of mass fractions `v / sum(v)`.
/// (Every recipe here already sums to exactly 1.0, so this is the identity;
/// it is kept so a future recipe that does not is built the same way.)
fn recipe(pairs: &[(i32, f64)]) -> Composition {
    let mut sum = 0.0;
    for (_, f) in pairs {
        sum += *f;
    }
    let m: CompMap = pairs.iter().map(|(n, f)| (Nuc(*n), *f / sum)).collect();
    ok(Composition::from_mass(m, &AtomicMasses::MassNumber), "recipe")
}

/// Runs the deck: recipes A, B, C (mass basis, as in the XML), one region,
/// one institution, the facilities in list order.
pub fn try_run(duration: i64, facilities: Vec<(&str, AgentKind)>) -> Result<Simulation> {
    let mut ctx = ok(Context::new(SimInfo::new(duration)), "context");
    ok(ctx.add_recipe("A", recipe(&[(922350000, 0.04), (922380000, 0.96)])), "A");
    ok(ctx.add_recipe("B", recipe(&[(922350000, 0.2), (922380000, 0.8)])), "B");
    ok(ctx.add_recipe("C", recipe(&[(942390000, 0.7), (942400000, 0.3)])), "C");
    let mut sim = Simulation::new(ctx, AtomicMasses::MassNumber);
    let r = ok(
        sim.add_agent(AgentRole::Region, "R", ":agents:NullRegion", None, AgentKind::Inert),
        "region",
    );
    let i = ok(
        sim.add_agent(AgentRole::Institution, "I", ":agents:NullInst", Some(r), AgentKind::Inert),
        "institution",
    );
    for (name, kind) in facilities {
        ok(
            sim.add_agent(AgentRole::Facility, name, ":cycamore:x", Some(i), kind),
            "facility",
        );
    }
    match sim.run() {
        Ok(()) => Ok(sim),
        Err(e) => Err(e),
    }
}

/// Runs the deck and compares it, bit for bit, with the CYCLUS table.
pub fn case(name: &str, csv: &str, duration: i64, facilities: Vec<(&str, AgentKind)>) {
    let sim = ok(try_run(duration, facilities), "run");
    let o = compare(&port_rows(&sim), &parse(csv));
    assert_identical(name, &o, 0.0);
}

/// `<Source>`: throughput omitted means the deck default `CY_LARGE_DOUBLE`.
pub fn src(commod: &str, thr: Option<f64>, recipe: Option<&str>) -> AgentKind {
    let s = ok(Source::new(commod), "source");
    let t = match thr {
        Some(t) => t,
        None => CY_LARGE_DOUBLE,
    };
    let s = ok(s.with_throughput(t), "throughput");
    AgentKind::Source(match recipe {
        Some(r) => s.with_recipe(r),
        None => s,
    })
}

/// `<Sink>` with a capacity and optional preferences.
pub fn snk(commods: &[&str], cap: f64, prefs: Option<&[f64]>) -> AgentKind {
    let s = ok(ok(Sink::new(commods), "sink").with_capacity(cap), "capacity");
    AgentKind::Sink(match prefs {
        Some(p) => ok(s.with_preferences(p), "prefs"),
        None => s,
    })
}

/// `<Storage>` with every parameter at its default.
pub fn sto(ins: &[&str], out: &str) -> Storage {
    ok(Storage::new(ins, out), "storage")
}

/// One `<stream>` of a `<Mixer>`.
pub fn stream(ratio: f64, buf: f64, commods: &[(&str, f64)]) -> MixerStream {
    let mut m = BTreeMap::new();
    for (c, p) in commods {
        m.insert((*c).to_string(), *p);
    }
    MixerStream {
        mixing_ratio: ratio,
        buf_size: buf,
        commodities: m,
    }
}

/// `<Mixer>` with default output buffer and throughput.
pub fn mix(streams: Vec<MixerStream>, out: &str) -> Mixer {
    ok(Mixer::new(streams, out), "mixer")
}

/// `<Conversion>` with default throughput and input capacity.
pub fn conv(ins: &[&str], out: &str) -> Conversion {
    ok(Conversion::new(ins, out), "conversion")
}

/// The senders that delivered to `receiver` at `time`, in the order CYCLUS
/// recorded them (TransactionId order).
///
/// CYCLUS groups a step's trades by `Trader*` (`trade_executor.h`,
/// `std::map<Trader*, ...>`), i.e. by **heap address**, and a requester takes
/// delivery in that order. Where the order changes a result (a buffer that
/// blends what it receives), the address order of that particular run is read
/// from its own table and the port lists those suppliers in the same order:
/// list order is the port's stand-in for address order. The order carries no
/// meaning, and it changed between two runs of the same deck (s05, see
/// `storage.md`), so it is read back rather than assumed.
pub fn delivery_order(csv: &str, receiver: &str, time: i64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in parse(csv) {
        if r.time == time && r.receiver == receiver && !out.contains(&r.sender) {
            out.push(r.sender.clone());
        }
    }
    out
}

/// Puts the named facilities in `order` first (in that order), the rest after
/// in their original order.
pub fn ordered(order: &[String], facs: Vec<(&'static str, AgentKind)>) -> Vec<(&'static str, AgentKind)> {
    let mut slots: Vec<Option<(&'static str, AgentKind)>> = Vec::new();
    for _ in order {
        slots.push(None);
    }
    let mut rest: Vec<(&'static str, AgentKind)> = Vec::new();
    for f in facs {
        match order.iter().position(|o| o == f.0) {
            Some(i) => slots[i] = Some(f),
            None => rest.push(f),
        }
    }
    let mut head: Vec<(&'static str, AgentKind)> = slots.into_iter().flatten().collect();
    head.extend(rest);
    head
}
