// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! CYCLUS's `RandomNumberGenerator` and its distribution wrappers (gh:#2016)
//! against libcyclus built at the pinned d4faab7.
//!
//! # Methodology
//!
//! `verification_and_validation/cyclus_random_differential/harness.cc`, linked
//! against the pinned libcyclus (Release, `-O3 -DNDEBUG`, Boost **1.85.0**
//! headers — the version the build used), re-seeds cyclus's generator through
//! `RandomNumberGenerator::Initialize(SimInfo)` and draws, per block, 400
//! values (2000 for the raw engine) from one routine with one parameter set:
//! `random`, `random_01`, `random_uniform_int`, `random_uniform_real`,
//! `random_normal_real`, `random_normal_int`, `makeNormalDist`, and the
//! `sample()` of `FixedDoubleDist`, `UniformDoubleDist`, `NormalDoubleDist`,
//! `FixedIntDist`, `UniformIntDist`, `NormalIntDist`, `BinomialIntDist`,
//! `NegativeBinomialIntDist`, `ExponentialIntDist`, `BinaryIntDist`. The
//! three double wrappers upstream cannot construct (Poisson, Exponential,
//! Binary: abstract, no `max()`) and the Poisson int wrapper (built from an
//! uninitialised field) are exercised through the Boost distributions they
//! wrap, on cyclus's own `gen_`. Seeds: the default 20160212, 42 and a
//! negative deck seed (-5, i.e. `2^64 - 5` as `uint64_t`, `2^32 - 5` to the
//! engine); the raw engine also 1, 0, `2^32 - 1` and `2^32 + 7`. Parameters
//! include the full `int` range, `min == max`, the `[-1e308, 1e308]` halving
//! branch, normal tails, Poisson means across the inversion/PTRD switch at 10,
//! binomials on both sides of BTRD's `m >= 11`, negative binomials with
//! `k > 1` (gamma with `alpha > 1`, which calls `tan`) and `p = 1`. One
//! further block interleaves 4000 draws from twelve routines on one stream in
//! an order fixed by a seeded `std::mt19937_64`. Every double is compared by
//! bit pattern, every int exactly. Predictions: `PREDICTIONS.md`, committed
//! first.
//!
//! # Results (2026-12-01)
//!
//! 234 blocks, 100 818 block draws plus 4000 interleaved draws, **all
//! bit-identical** (worst difference 0 ulp), on the first run; the 792 Boost
//! table entries are bit-identical. Per-routine table, and the measured
//! PETIR-vs-glibc libm differences (`exp` 0.07 %, `tan` 3.7 % of arguments
//! differ in the last bit) and why none reaches a draw: the README in that
//! directory. The harness also showed upstream's `PoissonIntDist` taking a
//! garbage mean (`6.1e64`,
//! every draw `INT_MIN`) — undefined behaviour, not compared.

use kaki_bukit::context::Context;
use kaki_bukit::random::{
    DoubleDist, IntDist, RandomNumberGenerator, BINOMIAL_FC, EXP_X, EXP_Y, NORMAL_X, NORMAL_Y,
    POISSON_LOG_FACTORIAL,
};
use kaki_bukit::sim::SimInfo;

const OUT: &str = include_str!("../verification_and_validation/cyclus_random_differential/out.txt");

fn hex(s: &str) -> u64 {
    match u64::from_str_radix(s, 16) {
        Ok(v) => v,
        Err(e) => panic!("hex {s}: {e}"),
    }
}

fn dec(s: &str) -> i64 {
    match s.parse::<i64>() {
        Ok(v) => v,
        Err(e) => panic!("int {s}: {e}"),
    }
}

fn f(s: &str) -> f64 {
    f64::from_bits(hex(s))
}

fn ok<T, E: std::fmt::Debug>(r: Result<T, E>, what: &str) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("{what}: {e:?}"),
    }
}

/// A draw, as the harness printed it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Draw {
    Real(f64),
    Int(i64),
}

/// Whether `kind` prints doubles.
fn is_real(kind: &str) -> bool {
    matches!(
        kind,
        "u01" | "ureal" | "nreal" | "mknorm" | "d_fixed" | "d_uniform" | "d_normal" | "d_poisson" | "d_exp"
            | "d_binary"
    )
}

/// The port's draw for one block kind.
#[allow(clippy::cast_possible_truncation)]
fn draw(rng: &mut RandomNumberGenerator, kind: &str, p: [f64; 4], n: usize) -> Vec<Draw> {
    let mut out = Vec::with_capacity(n);
    let dd = |d: Result<DoubleDist, kaki_bukit::error::CyclusError>| ok(d, kind);
    let id = |d: Result<IntDist, kaki_bukit::error::CyclusError>| ok(d, kind);
    for _ in 0..n {
        let v = match kind {
            "raw" => Draw::Int(i64::from(rng.random())),
            "u01" => Draw::Real(rng.random_01()),
            "uint" => Draw::Int(i64::from(rng.random_uniform_int(p[0] as i32, p[1] as i32))),
            "ureal" => Draw::Real(rng.random_uniform_real(p[0], p[1])),
            "nreal" => Draw::Real(rng.random_normal_real(p[0], p[1], p[2], p[3])),
            "nint" => Draw::Int(i64::from(rng.random_normal_int(p[0], p[1], p[2] as i32, p[3] as i32))),
            "mknorm" => Draw::Real(RandomNumberGenerator::make_normal_dist(p[0], p[1], 0.0, 0.0).sample(rng)),
            "d_fixed" => Draw::Real(DoubleDist::Fixed(p[0]).sample(rng)),
            "d_uniform" => Draw::Real(DoubleDist::uniform(p[0], p[1]).sample(rng)),
            "d_normal" => Draw::Real(dd(DoubleDist::normal(p[0], p[1], p[2], p[3])).sample(rng)),
            "d_poisson" => Draw::Real(dd(DoubleDist::poisson(p[0])).sample(rng)),
            "d_exp" => Draw::Real(dd(DoubleDist::exponential(p[0])).sample(rng)),
            "d_binary" => Draw::Real(dd(DoubleDist::binary(p[0], p[1], p[2])).sample(rng)),
            "i_fixed" => Draw::Int(IntDist::Fixed(p[0] as i64).sample(rng)),
            "i_uniform" => Draw::Int(IntDist::uniform(p[0] as i32, p[1] as i32).sample(rng)),
            "i_normal" => Draw::Int(id(IntDist::normal(p[0], p[1], p[2] as i32, p[3] as i32)).sample(rng)),
            "i_binomial" => Draw::Int(id(IntDist::binomial(p[0] as i32, p[1])).sample(rng)),
            "i_negbin" => Draw::Int(id(IntDist::negative_binomial(p[0] as i32, p[1])).sample(rng)),
            "i_poisson" => Draw::Int(id(IntDist::poisson(p[0])).sample(rng)),
            "i_exp" => Draw::Int(id(IntDist::exponential(p[0])).sample(rng)),
            "i_binary" => Draw::Int(id(IntDist::binary(p[0], p[1] as i32, p[2] as i32)).sample(rng)),
            other => panic!("unknown block kind {other}"),
        };
        out.push(v);
    }
    out
}

/// Per-kind tally: (blocks, draws, identical, worst ulp).
type Tally = std::collections::BTreeMap<String, (usize, usize, usize, u64)>;

fn ulps(a: f64, b: f64) -> u64 {
    let (x, y) = (a.to_bits() as i64, b.to_bits() as i64);
    x.abs_diff(y)
}

#[test]
fn boost_tables_are_bit_identical() {
    let mut n = 0;
    for line in OUT.lines().filter(|l| l.starts_with("T ")) {
        let w: Vec<&str> = line.split(' ').collect();
        let i = dec(w[2]) as usize;
        let table: &[f64] = match w[1] {
            "NORMAL_X" => &NORMAL_X,
            "NORMAL_Y" => &NORMAL_Y,
            "EXP_X" => &EXP_X,
            "EXP_Y" => &EXP_Y,
            "POISSON_LOG_FACTORIAL" => &POISSON_LOG_FACTORIAL,
            "BINOMIAL_FC" => &BINOMIAL_FC,
            other => panic!("table {other}"),
        };
        assert_eq!(table[i].to_bits(), hex(w[3]), "{} [{}]", w[1], i);
        n += 1;
    }
    assert_eq!(n, 129 * 2 + 257 * 2 + 10 * 2);
}

#[test]
fn every_block_is_bit_identical() {
    let lines: Vec<&str> = OUT.lines().collect();
    let mut tally = Tally::new();
    let mut k = 0;
    let mut blocks = 0;
    while k < lines.len() {
        let line = lines[k];
        if !line.starts_with("B ") {
            k += 1;
            continue;
        }
        let w: Vec<&str> = line.split(' ').collect();
        let kind = w[1];
        let seed: u64 = match w[2].parse() {
            Ok(v) => v,
            Err(e) => panic!("seed: {e}"),
        };
        let p = [f(w[3]), f(w[4]), f(w[5]), f(w[6])];
        let vals: Vec<&str> = lines[k + 1].split(' ').skip(1).collect();
        k += 2;
        if kind == "i_poisson_ub" {
            // Upstream's PoissonIntDist on an uninitialised mean: UB, not a
            // reference (see the module docs).
            continue;
        }
        let want: Vec<Draw> = vals
            .iter()
            .map(|v| if is_real(kind) { Draw::Real(f(v)) } else { Draw::Int(dec(v)) })
            .collect();
        let mut rng = RandomNumberGenerator::with_seed(seed);
        let got = draw(&mut rng, kind, p, want.len());
        let e = tally.entry(kind.to_string()).or_insert((0, 0, 0, 0));
        e.0 += 1;
        e.1 += want.len();
        let mut first_bad = None;
        for (i, (g, x)) in got.iter().zip(&want).enumerate() {
            let (same, u) = match (g, x) {
                (Draw::Real(a), Draw::Real(b)) => (a.to_bits() == b.to_bits(), ulps(*a, *b)),
                (Draw::Int(a), Draw::Int(b)) => (a == b, a.abs_diff(*b)),
                _ => (false, u64::MAX),
            };
            if same {
                e.2 += 1;
            } else if first_bad.is_none() {
                first_bad = Some((i, *g, *x));
            }
            e.3 = e.3.max(u);
        }
        if let Some((i, g, x)) = first_bad {
            eprintln!("{kind} seed {seed} params {p:?}: first difference at draw {i}: port {g:?}, cyclus {x:?}");
        }
        blocks += 1;
    }
    let mut all_same = true;
    for (kind, (b, n, same, worst)) in &tally {
        eprintln!("{kind:12} blocks {b:3} draws {n:5} bit-identical {same:5} worst {worst}");
        all_same &= n == same;
    }
    assert_eq!(blocks, 234);
    assert!(all_same, "a draw differs; see the table above");
}

#[test]
fn interleaved_stream_is_bit_identical() {
    let mut rng = RandomNumberGenerator::with_seed(20_160_212);
    let du = DoubleDist::uniform(0.1, 0.9);
    let dn = ok(DoubleDist::normal(0.5, 0.2, 0.0, 1.0), "dn");
    let iu = IntDist::uniform(1, 5);
    let inn = ok(IntDist::normal(3.0, 1.0, 1, i32::MAX), "in");
    let ib = ok(IntDist::binomial(100, 0.4), "ib");
    let inb = ok(IntDist::negative_binomial(1, 0.3), "inb");
    let ibi = ok(IntDist::binary(0.4, 1, 4), "ibi");
    let ie = ok(IntDist::exponential(0.2), "ie");
    let dp = ok(IntDist::poisson(25.5), "dp");
    let mut n = 0;
    for line in OUT.lines().filter(|l| l.starts_with("O ")) {
        let w: Vec<&str> = line.split(' ').collect();
        let op = dec(w[1]);
        let ok_ = match op {
            0 => i64::from(rng.random()) == dec(w[2]),
            1 => rng.random_01().to_bits() == hex(w[2]),
            2 => i64::from(rng.random_uniform_int(-3, 9)) == dec(w[2]),
            3 => rng.random_normal_real(1.0, 2.0, -1.0, 4.0).to_bits() == hex(w[2]),
            4 => du.sample(&mut rng).to_bits() == hex(w[2]),
            5 => dn.sample(&mut rng).to_bits() == hex(w[2]),
            6 => iu.sample(&mut rng) == dec(w[2]),
            7 => inn.sample(&mut rng) == dec(w[2]),
            8 => ib.sample(&mut rng) == dec(w[2]),
            9 => inb.sample(&mut rng) == dec(w[2]),
            10 => ibi.sample(&mut rng) == dec(w[2]),
            _ => {
                // The harness draws these in two statements (exponential,
                // then Poisson): inside one printf call GCC evaluated the
                // arguments right to left, which swapped them.
                let a = ie.sample(&mut rng);
                let b = dp.sample(&mut rng);
                a == dec(w[2]) && b == dec(w[3])
            }
        };
        assert!(ok_, "interleaved op {n} ({line}) differs");
        n += 1;
    }
    assert_eq!(n, 4000);
}

/// The Context owns the one stream: seeded from `SimInfo::seed` (low 32
/// bits), reached through upstream's forwarding methods, and plain owned
/// state, so a clone is a fork (the driver never clones it).
#[test]
fn context_owns_the_stream() {
    let mut info = SimInfo::new(1);
    info.seed = (-5_i64) as u64;
    let mut ctx = ok(Context::new(info), "context");
    let mut reference = RandomNumberGenerator::with_seed(4_294_967_291);
    assert_eq!(ctx.random_01().to_bits(), reference.random_01().to_bits());
    assert_eq!(ctx.random(), reference.random() as i32);
    // A clone continues from the same state, independently.
    let mut fork = ctx.clone();
    let mut fork_ref = reference.clone();
    assert_eq!(fork.random_uniform_int(1, 6), fork_ref.random_uniform_int(1, 6));
    assert_eq!(ctx.random_uniform_int(1, 6), reference.random_uniform_int(1, 6));
    assert_eq!(
        ctx.random_uniform_real(0.0, 2.0).to_bits(),
        reference.random_uniform_real(0.0, 2.0).to_bits()
    );
    assert_eq!(
        ctx.random_normal_real(0.0, 1.0, -1.0, 1.0).to_bits(),
        reference.random_normal_real(0.0, 1.0, -1.0, 1.0).to_bits()
    );
    assert_eq!(ctx.random_normal_int(5.0, 2.0, 0, 10), reference.random_normal_int(5.0, 2.0, 0, 10));
    assert_eq!(ctx.rng_mut().random(), reference.random());
    assert_eq!(ctx.rng(), &reference);
    assert_eq!(ctx.seed(), (-5_i64) as u64);
    assert_eq!(ctx.stride(), fork.stride());
    // The first u01 of the default seed equals the harness's.
    let first = OUT
        .lines()
        .skip_while(|l| !l.starts_with("B u01 20160212 "))
        .nth(1)
        .map(|l| l.split(' ').nth(1).map(hex));
    let mut ctx2 = ok(Context::new(SimInfo::new(1)), "context");
    assert_eq!(first, Some(Some(ctx2.random_01().to_bits())));
}
