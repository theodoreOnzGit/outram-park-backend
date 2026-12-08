// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! CYCAMORE `Storage` with the **random** buy-policy modes (gh:#2016) against
//! CYCLUS d4faab7 + CYCAMORE fee8c80 built from source.
//!
//! # Methodology
//!
//! Eighteen decks (`verification_and_validation/cycamore_differential/
//! inputs/storage_random/*.xml`, from `make_storage_random_inputs.sh`): Source
//! → Storage → Sink, the Storage's buy policy using each random mode —
//! buying size Uniform and Normal (default and explicit bounds); active and
//! dormant lengths Uniform, Normal, Binomial (negative binomial) and
//! FixedWithDisruption (binary); all three random at once; cumulative cap
//! with a Uniform and a Binomial dormant length; an end probability of 1
//! (active length always 0); two random Storages on one Source — under
//! different `<control><seed>` values (default, 3, 5–13, 42, 77, 99, 123,
//! 2024, 31337, 2147483647, and 20160212 written out). `run_cyclus.sh`
//! writes each transaction table; `run_storage_random_extra.sh` writes
//! upstream's `BuyPolActiveDormant` table (every sampled active/dormant
//! length, in record order) and the recorded seed. The port runs the same
//! deck with `SimInfo::seed` set to the deck's seed; transactions are
//! compared bit for bit in quantity and composition (`assert_identical(..,
//! 0.0)`), and the port's
//! [`active_dormant_log`](kaki_bukit::toolkit::matl_buy_policy::MatlBuyPolicy::active_dormant_log)
//! row for row with the table. Predictions: `storage_random.md`, committed
//! before the first run.
//!
//! # Results (2026-12-01)
//!
//! All 18 cases bit-identical: 839 of 839 transaction rows (worst
//! difference 0) and 182 of 182 `BuyPolActiveDormant` rows. r17 (two random
//! Storages, whose draws upstream interleaves in heap-address trader order)
//! also matched; that is this run's address order, not a guarantee. A
//! negative `<seed>` is rejected by the schema (`nonNegativeInteger`) and
//! one above `INT_MAX` by `lexical_cast<int>`, so upstream can only be
//! seeded from 1 to 2147483647 through a deck (0 means "from the clock").

mod common;

use kaki_bukit::agent::AgentRole;
use kaki_bukit::agents::{AgentKind, Simulation, Sink, Source, Storage};
use kaki_bukit::comp_math::CompMap;
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::context::Context;
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::sim::{SimInfo, DEFAULT_SEED};
use kaki_bukit::toolkit::matl_buy_policy::{BuyPolicyParams, FrequencyType, SizeType};

use common::cycamore_diff::{assert_identical, compare, ok, parse, port_rows};

fn read(name: &str) -> String {
    let p = format!(
        "{}/verification_and_validation/cycamore_differential/cyclus_output/storage_random/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    match std::fs::read_to_string(&p) {
        Ok(s) => s,
        Err(e) => panic!("{p}: {e}"),
    }
}

/// Runs the deck: recipe A (mass basis), one region, one institution, the
/// facilities in list order, `seed` as `<control><seed>`.
fn run(duration: i64, seed: u64, facilities: Vec<(&str, AgentKind)>) -> Simulation {
    let mut info = SimInfo::new(duration);
    info.seed = seed;
    let mut ctx = ok(Context::new(info), "context");
    let m: CompMap = [(Nuc(922_350_000), 0.04), (Nuc(922_380_000), 0.96)].into_iter().collect();
    ok(ctx.add_recipe("A", ok(Composition::from_mass(m, &AtomicMasses::MassNumber), "A")), "A");
    let mut sim = Simulation::new(ctx, AtomicMasses::MassNumber);
    let r = ok(sim.add_agent(AgentRole::Region, "R", ":agents:NullRegion", None, AgentKind::Inert), "region");
    let i = ok(
        sim.add_agent(AgentRole::Institution, "I", ":agents:NullInst", Some(r), AgentKind::Inert),
        "institution",
    );
    for (name, kind) in facilities {
        ok(sim.add_agent(AgentRole::Facility, name, ":cycamore:x", Some(i), kind), "facility");
    }
    match sim.run() {
        Ok(()) => sim,
        Err(e) => panic!("run: {e:?}"),
    }
}

fn src(thr: f64) -> AgentKind {
    AgentKind::Source(ok(ok(Source::new("u"), "source").with_throughput(thr), "thr").with_recipe("A"))
}

fn snk(cap: f64) -> AgentKind {
    AgentKind::Sink(ok(ok(Sink::new(&["s"]), "sink").with_capacity(cap), "cap"))
}

fn sto(p: BuyPolicyParams, max_inv: Option<f64>, cum_cap: Option<f64>) -> AgentKind {
    let mut s = ok(Storage::new(&["u"], "s"), "storage").with_buy_params(p);
    if let Some(m) = max_inv {
        s = s.with_max_inv_size(m);
    }
    if let Some(c) = cum_cap {
        s = s.with_cumulative_cap(c);
    }
    AgentKind::Storage(s)
}

/// The port's `BuyPolActiveDormant` rows, as `prototype,time,type,length`.
fn bpad(sim: &Simulation) -> Vec<String> {
    let mut out = Vec::new();
    let mut k = 0;
    loop {
        let id = kaki_bukit::agent::AgentId(k);
        let kind = match sim.agent(id) {
            Ok(a) => a,
            Err(_) => break,
        };
        if let AgentKind::Storage(s) = kind {
            let name = common::cycamore_diff::prototype(sim, id);
            for r in s.buy_policy().active_dormant_log() {
                out.push(format!("{name},{},{},{}", r.time, r.kind, r.length));
            }
        }
        k += 1;
    }
    out
}

/// Compares transactions and active/dormant rows with the CYCLUS tables.
fn case(name: &str, file: &str, duration: i64, seed: u64, facs: Vec<(&str, AgentKind)>) {
    let sim = run(duration, seed, facs);
    let o = compare(&port_rows(&sim), &parse(&read(&format!("{file}.csv"))));
    assert_identical(name, &o, 0.0);
    let want: Vec<String> = read(&format!("{file}.bpad.csv")).lines().map(str::to_string).collect();
    let got = bpad(&sim);
    // Upstream records rows per policy in time order; with two Storages the
    // rows of different agents interleave by time, so compare per agent.
    for proto in ["T", "T1", "T2"] {
        let w: Vec<&String> = want.iter().filter(|r| r.starts_with(&format!("{proto},"))).collect();
        let g: Vec<&String> = got.iter().filter(|r| r.starts_with(&format!("{proto},"))).collect();
        assert_eq!(g, w, "{name}: BuyPolActiveDormant rows of {proto}");
    }
    assert_eq!(got.len(), want.len(), "{name}: BuyPolActiveDormant row count");
    let recorded = read(&format!("{file}.seed.csv"));
    assert_eq!(recorded.trim(), seed.to_string(), "{name}: recorded seed");
    eprintln!("{name}: {} rows, {} active/dormant rows identical", o.port_rows, got.len());
}

fn size_uniform() -> BuyPolicyParams {
    let mut p = BuyPolicyParams::default();
    p.size_type = SizeType::Uniform;
    p.size_min = 0.2;
    p.size_max = 0.9;
    p
}

fn three(name: &str, file: &str, dur: i64, seed: u64, src_thr: f64, p: BuyPolicyParams, max_inv: Option<f64>, cum: Option<f64>, sink: f64) {
    case(name, file, dur, seed, vec![("S", src(src_thr)), ("T", sto(p, max_inv, cum)), ("K", snk(sink))]);
}

#[test]
fn r01_size_uniform() {
    three("r01", "r01_size_uniform", 30, DEFAULT_SEED, 100.0, size_uniform(), Some(30.0), None, 4.0);
}

#[test]
fn r02_size_uniform_seed42() {
    three("r02", "r02_size_uniform_seed42", 30, 42, 100.0, size_uniform(), Some(30.0), None, 4.0);
}

#[test]
fn r03_size_normal() {
    let mut p = BuyPolicyParams::default();
    p.size_type = SizeType::Normal;
    p.size_mean = 0.5;
    p.size_stddev = 0.2;
    three("r03", "r03_size_normal", 30, 7, 100.0, p, Some(30.0), None, 4.0);
}

#[test]
fn r04_size_normal_bounds() {
    let mut p = BuyPolicyParams::default();
    p.size_type = SizeType::Normal;
    p.size_mean = 0.6;
    p.size_stddev = 0.3;
    p.size_min = 0.3;
    p.size_max = 0.8;
    three("r04", "r04_size_normal_bounds", 30, 3, 100.0, p, Some(30.0), None, 4.0);
}

fn fixed_dormant(mut p: BuyPolicyParams, v: i64) -> BuyPolicyParams {
    p.dormant_type = FrequencyType::Fixed;
    p.dormant_val = v;
    p
}

fn fixed_active(mut p: BuyPolicyParams, v: i64) -> BuyPolicyParams {
    p.active_type = FrequencyType::Fixed;
    p.active_val = v;
    p
}

#[test]
fn r05_active_uniform() {
    let mut p = fixed_dormant(BuyPolicyParams::default(), 2);
    p.active_type = FrequencyType::Uniform;
    p.active_min = 1;
    p.active_max = 4;
    three("r05", "r05_active_uniform", 30, 123, 4.0, p, None, None, 100.0);
}

#[test]
fn r06_dormant_uniform() {
    let mut p = fixed_active(BuyPolicyParams::default(), 3);
    p.dormant_type = FrequencyType::Uniform;
    p.dormant_min = 0;
    p.dormant_max = 3;
    three("r06", "r06_dormant_uniform", 30, 99, 4.0, p, None, None, 100.0);
}

#[test]
fn r07_active_normal() {
    let mut p = fixed_dormant(BuyPolicyParams::default(), 1);
    p.active_type = FrequencyType::Normal;
    p.active_mean = 3.0;
    p.active_stddev = 1.0;
    three("r07", "r07_active_normal", 30, 2024, 4.0, p, None, None, 100.0);
}

#[test]
fn r08_dormant_normal() {
    let mut p = fixed_active(BuyPolicyParams::default(), 2);
    p.dormant_type = FrequencyType::Normal;
    p.dormant_mean = 2.0;
    p.dormant_stddev = 1.5;
    three("r08", "r08_dormant_normal", 30, 31337, 4.0, p, None, None, 100.0);
}

#[test]
fn r09_active_binomial() {
    let mut p = fixed_dormant(BuyPolicyParams::default(), 2);
    p.active_type = FrequencyType::Binomial;
    p.active_end_probability = 0.3;
    three("r09", "r09_active_binomial", 30, 5, 4.0, p, None, None, 100.0);
}

#[test]
fn r10_dormant_binomial() {
    let mut p = fixed_active(BuyPolicyParams::default(), 2);
    p.dormant_type = FrequencyType::Binomial;
    p.dormant_end_probability = 0.5;
    three("r10", "r10_dormant_binomial", 30, 6, 4.0, p, None, None, 100.0);
}

#[test]
fn r11_active_disruption() {
    let mut p = fixed_dormant(BuyPolicyParams::default(), 2);
    p.active_type = FrequencyType::FixedWithDisruption;
    p.active_val = 4;
    p.active_disruption = 1;
    p.active_disruption_probability = 0.4;
    three("r11", "r11_active_disruption", 30, 8, 4.0, p, None, None, 100.0);
}

#[test]
fn r12_dormant_disruption() {
    let mut p = fixed_active(BuyPolicyParams::default(), 3);
    p.dormant_type = FrequencyType::FixedWithDisruption;
    p.dormant_val = 1;
    p.dormant_disruption = 5;
    p.dormant_disruption_probability = 0.3;
    three("r12", "r12_dormant_disruption", 30, 9, 4.0, p, None, None, 100.0);
}

#[test]
fn r13_all_random() {
    let mut p = BuyPolicyParams::default();
    p.active_type = FrequencyType::Uniform;
    p.active_min = 1;
    p.active_max = 5;
    p.dormant_type = FrequencyType::Normal;
    p.dormant_mean = 2.0;
    p.dormant_stddev = 1.0;
    p.size_type = SizeType::Uniform;
    p.size_min = 0.1;
    p.size_max = 1.0;
    three("r13", "r13_all_random", 40, 2_147_483_647, 100.0, p, Some(30.0), None, 4.0);
}

#[test]
fn r14_cumulative_dormant_uniform() {
    let mut p = BuyPolicyParams::default();
    p.active_type = FrequencyType::Uniform;
    p.active_min = 1;
    p.active_max = 5;
    p.dormant_type = FrequencyType::Uniform;
    p.dormant_min = 1;
    p.dormant_max = 3;
    three("r14", "r14_cumulative_dormant_uniform", 30, 11, 4.0, p, None, Some(10.0), 100.0);
}

#[test]
fn r15_cumulative_dormant_binomial() {
    let mut p = BuyPolicyParams::default();
    p.dormant_type = FrequencyType::Binomial;
    p.dormant_end_probability = 0.4;
    three("r15", "r15_cumulative_dormant_binomial", 30, 12, 4.0, p, None, Some(10.0), 100.0);
}

#[test]
fn r16_active_binomial_p1() {
    let mut p = fixed_dormant(BuyPolicyParams::default(), 2);
    p.active_type = FrequencyType::Binomial;
    p.active_end_probability = 1.0;
    three("r16", "r16_active_binomial_p1", 20, 13, 4.0, p, None, None, 100.0);
}

#[test]
fn r17_two_random_storages() {
    case("r17", "r17_two_random_storages", 30, 77, vec![
        ("S", src(10.0)),
        ("T1", sto(size_uniform(), Some(30.0), None)),
        ("T2", sto(size_uniform(), Some(30.0), None)),
        ("K", snk(6.0)),
    ]);
}

#[test]
fn r18_size_uniform_default_seed_explicit() {
    three("r18", "r18_size_uniform_default_seed_explicit", 30, 20_160_212, 100.0, size_uniform(), Some(30.0), None, 4.0);
    // The default seed written out gives the default seed's table.
    let mut a = parse(&read("r01_size_uniform.csv"));
    let mut b = parse(&read("r18_size_uniform_default_seed_explicit.csv"));
    let key = |r: &common::cycamore_diff::Row| (r.time, r.sender.clone(), r.receiver.clone(), r.qty.to_bits());
    a.sort_by_key(key);
    b.sort_by_key(key);
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(key(x), key(y));
    }
}
