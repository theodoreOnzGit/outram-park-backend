// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Differential of the exchange's two small-quantity thresholds against
//! CYCLUS d4faab7 + CYCAMORE fee8c80 (`tiny_trades` decks).
//!
//! # Methodology
//!
//! Decks `verification_and_validation/cycamore_differential/inputs/tiny_trades/`
//! (run through `run_cyclus.sh`, outputs in `cyclus_output/tiny_trades/`):
//! source A (commodity `a`, throughput 1e-7, 5e-4, 1e-6 or 2e-6 kg/step),
//! source B (commodity `b`, 1 kg/step), one sink taking `a` at preference 2
//! and `b` at preference 1, capacity 1 kg/step, maximum inventory 3.5 kg, 6
//! steps; the `<control>` block sets `tolerance_generic` (upstream `eps()`)
//! or `tolerance_resource` (`eps_rsrc()`). Upstream matches an arc only if
//! `tomatch > eps()` (`greedy_solver.cc`) and writes a `Transactions` row
//! only if the sent quantity is `> eps_rsrc()` (`trade_executor.h`
//! `RecordTrades`), but sends every trade's resource regardless
//! (`SendTradeResources`). A's unrecorded trades are therefore visible only
//! through B's rows: they take the sink's space. Each case compares every
//! transaction row (time, sender, receiver, commodity, quantity bit for bit,
//! composition) with `assert_identical(.., 0.0)`. Predictions:
//! `cycamore_differential/tiny_trades.md`, committed before any run.
//!
//! # Results (2026-12-01)
//!
//! All five cases bit-identical (4, 4, 4, 4 and 8 rows). Before this change
//! the port read the constant `limits::EPS` in the solver, Source and Sink,
//! so t1 and t4 (A below 1e-6 kg, tolerance_generic 1e-9) differed (A never
//! bid, B's rows were 1.0) and t3 (tolerance_resource 1e-3) differed (A's
//! 5e-4 rows were recorded against the constant 1e-6). Fixed by reading
//! `SimInfo::eps` / `eps_rsrc`. The recording rule itself was already in
//! `Simulation::do_exchange` (gh:#2017); this deck is its differential, and
//! confirms execution is not skipped (t1, t3, t4: B's rows shrink by A's
//! unrecorded quantity).

mod common;

use common::cycamore_diff::{assert_identical, compare, ok, parse, port_rows};
use kaki_bukit::agent::AgentRole;
use kaki_bukit::agents::{AgentKind, Simulation, Sink, Source};
use kaki_bukit::composition::AtomicMasses;
use kaki_bukit::context::Context;
use kaki_bukit::sim::SimInfo;

fn run(a_throughput: f64, eps: Option<f64>, eps_rsrc: Option<f64>) -> Simulation {
    let mut si = SimInfo::new(6);
    if let Some(e) = eps {
        si.eps = e;
    }
    if let Some(e) = eps_rsrc {
        si.eps_rsrc = e;
    }
    let ctx = ok(Context::new(si), "context");
    let mut sim = Simulation::new(ctx, AtomicMasses::MassNumber);
    let r = ok(
        sim.add_agent(AgentRole::Region, "R", ":agents:NullRegion", None, AgentKind::Inert),
        "region",
    );
    let i = ok(
        sim.add_agent(AgentRole::Institution, "I", ":agents:NullInst", Some(r), AgentKind::Inert),
        "institution",
    );
    let a = ok(ok(Source::new("a"), "source a").with_throughput(a_throughput), "throughput a");
    let b = ok(ok(Source::new("b"), "source b").with_throughput(1.0), "throughput b");
    let k = ok(
        ok(
            ok(ok(Sink::new(&["a", "b"]), "sink").with_preferences(&[2.0, 1.0]), "prefs")
                .with_capacity(1.0),
            "capacity",
        )
        .with_max_inventory(3.5),
        "max inventory",
    );
    for (name, kind) in [
        ("A", AgentKind::Source(a)),
        ("B", AgentKind::Source(b)),
        ("K", AgentKind::Sink(k)),
    ] {
        ok(sim.add_agent(AgentRole::Facility, name, ":cycamore:x", Some(i), kind), "facility");
    }
    ok(sim.run(), "run");
    sim
}

fn case(name: &str, csv: &str, a: f64, eps: Option<f64>, eps_rsrc: Option<f64>) {
    let o = compare(&port_rows(&run(a, eps, eps_rsrc)), &parse(csv));
    assert_identical(name, &o, 0.0);
}

/// t1: tolerance_generic 1e-9, A 1e-7 kg/step: executed, not recorded.
#[test]
fn t1() {
    case("t1", include_str!("../verification_and_validation/cycamore_differential/cyclus_output/tiny_trades/t1.csv"),
        1e-7, Some(1e-9), None);
}

/// t2: default tolerances, A 1e-7 kg/step: below eps(), never matched.
#[test]
fn t2() {
    case("t2", include_str!("../verification_and_validation/cycamore_differential/cyclus_output/tiny_trades/t2.csv"),
        1e-7, None, None);
}

/// t3: tolerance_resource 1e-3, A 2^-11 kg/step: matched, not recorded.
#[test]
fn t3() {
    case("t3", include_str!("../verification_and_validation/cycamore_differential/cyclus_output/tiny_trades/t3.csv"),
        0.00048828125, None, Some(1e-3));
}

/// t4: tolerance_generic 1e-9, A exactly 1e-6 kg/step: not `> eps_rsrc`.
#[test]
fn t4() {
    case("t4", include_str!("../verification_and_validation/cycamore_differential/cyclus_output/tiny_trades/t4.csv"),
        1e-6, Some(1e-9), None);
}

/// t5: tolerance_generic 1e-9, A 2e-6 kg/step: recorded.
#[test]
fn t5() {
    case("t5", include_str!("../verification_and_validation/cycamore_differential/cyclus_output/tiny_trades/t5.csv"),
        2e-6, Some(1e-9), None);
}
