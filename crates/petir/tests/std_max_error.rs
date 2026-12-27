// SPDX-License-Identifier: AGPL-3.0-only

//! **V&V: maximum error of PETIR's maths against the standard library**, on
//! every platform CI runs.
//!
//! # Methodology
//!
//! - **What is compared.** Every PETIR function that has a counterpart in
//!   Rust's `std` (the platform maths library), and `erf`, `erfc`, `tgamma`
//!   and `lgamma`, which `std` does not have, against the platform C maths
//!   library. The reference is the platform's own result, so a row measures
//!   the *difference* between the two, which includes the platform's error.
//! - **Inputs** (deterministic, the same on every platform):
//!   1. [`N`] bit patterns spread uniformly over the ordered floats of the
//!      function's domain, so every exponent is reached;
//!   2. [`N`] values uniform in the part of the domain within `[-100, 100]`;
//!   3. the special points in [`SPECIALS`] that lie in the domain (zeros,
//!      subnormals, ones, multiples of pi/2, overflow limits, infinities,
//!      NaN), each with 64 neighbours on both sides.
//! - **Error measures.** [`Measure::Ulp`]: the number of floats between the
//!   two results. [`Measure::Eps`]: `|a - b| / max(|b|, 1) / EPSILON`, for
//!   functions that cross zero away from `x = 0` (`lgamma`, GSL's `sin`/`cos`),
//!   where ulp counts at a zero say nothing about the size of the error.
//!   A result that is NaN, infinite or of the other sign on one side only is
//!   not hidden: it is counted as a **class mismatch** and bounded on its own.
//! - **Pass criterion.** Per function, the largest error and the number of
//!   class mismatches do not exceed the bounds in the tables, which are the
//!   largest measured on any CI platform. Nothing is skipped or ignored.
//!
//! # Results
//!
//! `verification_and_validation/std_max_error.md`. Each run prints one
//! `ERR;` line per function with the platform's numbers (`--nocapture`).

use std::hint::black_box;

use petir::mathf::RealMath;
use petir::real::{self, Real};
use petir::specfunc;
use petir::wgsl::{mirror_erf, mirror_gamma};

/// Samples per input family per function.
const N: u64 = 1_000_000;

unsafe extern "C" {
    fn erf(x: f64) -> f64;
    fn erfc(x: f64) -> f64;
    fn tgamma(x: f64) -> f64;
    fn lgamma(x: f64) -> f64;
    fn erff(x: f32) -> f32;
    fn erfcf(x: f32) -> f32;
    fn tgammaf(x: f32) -> f32;
    fn lgammaf(x: f32) -> f32;
}

fn c_erf(x: f64) -> f64 {
    // SAFETY: a pure function of its argument in the C maths library.
    unsafe { erf(x) }
}
fn c_erfc(x: f64) -> f64 {
    // SAFETY: as above.
    unsafe { erfc(x) }
}
fn c_tgamma(x: f64) -> f64 {
    // SAFETY: as above.
    unsafe { tgamma(x) }
}
fn c_lgamma(x: f64) -> f64 {
    // SAFETY: as above; `lgamma`'s global `signgam` is never read here.
    unsafe { lgamma(x) }
}
fn c_erff(x: f32) -> f32 {
    // SAFETY: as above.
    unsafe { erff(x) }
}
fn c_erfcf(x: f32) -> f32 {
    // SAFETY: as above.
    unsafe { erfcf(x) }
}
fn c_tgammaf(x: f32) -> f32 {
    // SAFETY: as above.
    unsafe { tgammaf(x) }
}
fn c_lgammaf(x: f32) -> f32 {
    // SAFETY: as above.
    unsafe { lgammaf(x) }
}

/// Points every domain is checked around.
const SPECIALS: [f64; 40] = [
    0.0,
    f64::from_bits(1),
    f64::MIN_POSITIVE,
    1e-300,
    1e-17,
    1e-8,
    0.25,
    0.5,
    core::f64::consts::LN_2,
    0.999_999,
    1.0,
    1.5,
    core::f64::consts::FRAC_PI_4,
    core::f64::consts::FRAC_PI_2,
    2.0,
    core::f64::consts::E,
    3.0,
    core::f64::consts::PI,
    4.712_388_980_384_69,
    core::f64::consts::TAU,
    10.0,
    26.543,
    27.0,
    100.0,
    170.6,
    171.624,
    700.0,
    709.782_712_893_384,
    710.475_860_073_944,
    745.133_219_101_941_2,
    1024.0,
    1075.0,
    1e6,
    4_503_599_627_370_496.0,
    9_007_199_254_740_992.0,
    1e22,
    1e300,
    f64::MAX,
    f64::INFINITY,
    f64::NAN,
];

/// `(row, largest error, class mismatches)`: the largest measured over every
/// CI platform. Ulp or eps according to the row's [`Measure`].
const BOUNDS: &[(&str, f64, u64)] = &[
    ("Real<f32>::acos", 1.0, 0),
    ("Real<f32>::acosh", 2.0, 0),
    ("Real<f32>::asin", 1.0, 0),
    ("Real<f32>::asinh", 2.0, 0),
    ("Real<f32>::atan", 1.0, 0),
    ("Real<f32>::atan2", 2.0, 0),
    ("Real<f32>::atanh", 77708.0, 0),
    ("Real<f32>::cbrt", 2.0, 0),
    ("Real<f32>::ceil", 0.0, 0),
    ("Real<f32>::cos", 1.0, 0),
    ("Real<f32>::cosh", 2.0, 0),
    ("Real<f32>::exp", 1.0, 0),
    ("Real<f32>::exp2", 1.0, 0),
    ("Real<f32>::exp_m1", 3.0, 0),
    ("Real<f32>::floor", 0.0, 0),
    ("Real<f32>::fract", 0.0, 0),
    ("Real<f32>::hypot", 1.0, 1),
    ("Real<f32>::ln", 1.0, 0),
    ("Real<f32>::ln_1p", 2.0, 0),
    ("Real<f32>::log", 4.0, 0),
    ("Real<f32>::log10", 2.0, 0),
    ("Real<f32>::log2", 1.0, 0),
    ("Real<f32>::mul_add(c=-xy)", 0.0, 0),
    ("Real<f32>::powf", 1.0, 0),
    ("Real<f32>::powi |n|<=16", 2096932.0, 1017),
    ("Real<f32>::rem_euclid", 0.0, 0),
    ("Real<f32>::round", 0.0, 0),
    ("Real<f32>::sin", 1.0, 0),
    ("Real<f32>::sin_cos.0", 1.0, 0),
    ("Real<f32>::sin_cos.1", 1.0, 0),
    ("Real<f32>::sinh", 2.0, 0),
    ("Real<f32>::sqrt", 0.0, 0),
    ("Real<f32>::tan", 1.0, 0),
    ("Real<f32>::tanh", 3.0, 0),
    ("Real<f32>::trunc", 0.0, 0),
    ("Real<f64>::acos", 1.0, 0),
    ("Real<f64>::acosh", 2.0, 0),
    ("Real<f64>::asin", 1.0, 0),
    ("Real<f64>::asinh", 2.0, 0),
    ("Real<f64>::atan", 1.0, 0),
    ("Real<f64>::atan2", 1.0, 0),
    ("Real<f64>::atanh", 97551793252584.0, 0),
    ("Real<f64>::atanh |x|<=0.5", 4.0, 0),
    ("Real<f64>::cbrt", 2.0, 0),
    ("Real<f64>::ceil", 0.0, 0),
    ("Real<f64>::cos", 3.0, 0),
    ("Real<f64>::cosh", 2.0, 0),
    ("Real<f64>::exp", 1.0, 0),
    ("Real<f64>::exp2", 1.0, 0),
    ("Real<f64>::exp_m1", 2.0, 0),
    ("Real<f64>::floor", 0.0, 0),
    ("Real<f64>::fract", 0.0, 0),
    ("Real<f64>::hypot", 1.0, 0),
    ("Real<f64>::ln", 1.0, 0),
    ("Real<f64>::ln_1p", 1.0, 0),
    ("Real<f64>::log", 4.0, 0),
    ("Real<f64>::log10", 2.0, 0),
    ("Real<f64>::log2", 1.0, 0),
    ("Real<f64>::mul_add(c=-xy)", 0.0, 0),
    ("Real<f64>::mul_add(c=0.1)", 0.0, 0),
    ("Real<f64>::powf", 1.0, 0),
    ("Real<f64>::powi |n|<=1000", 1123612866412032.0, 0),
    ("Real<f64>::powi |n|<=16", 13.0, 0),
    ("Real<f64>::rem_euclid", 0.0, 0),
    ("Real<f64>::round", 0.0, 0),
    ("Real<f64>::sin", 3.0, 0),
    ("Real<f64>::sin_cos.0", 3.0, 0),
    ("Real<f64>::sin_cos.1", 3.0, 0),
    ("Real<f64>::sinh", 2.0, 0),
    ("Real<f64>::sqrt", 0.0, 0),
    ("Real<f64>::tan", 4.0, 0),
    ("Real<f64>::tanh", 2.0, 0),
    ("Real<f64>::trunc", 0.0, 0),
    ("RealMath<f32>::r_acos", 1.0, 0),
    ("RealMath<f32>::r_asin", 1.0, 0),
    ("RealMath<f32>::r_atan", 1.0, 0),
    ("RealMath<f32>::r_atan2", 2.0, 0),
    ("RealMath<f32>::r_cbrt", 2.0, 0),
    ("RealMath<f32>::r_cos", 1.0, 0),
    ("RealMath<f32>::r_cosh", 2.0, 0),
    ("RealMath<f32>::r_exp", 1.0, 0),
    ("RealMath<f32>::r_exp2", 1.0, 0),
    ("RealMath<f32>::r_exp_m1", 3.0, 0),
    ("RealMath<f32>::r_hypot", 1.0, 1),
    ("RealMath<f32>::r_ln", 1.0, 0),
    ("RealMath<f32>::r_ln_1p", 2.0, 0),
    ("RealMath<f32>::r_log10", 2.0, 0),
    ("RealMath<f32>::r_log2", 1.0, 0),
    ("RealMath<f32>::r_powf", 1.0, 0),
    ("RealMath<f32>::r_powi |n|<=16", 2096932.0, 1017),
    ("RealMath<f32>::r_sin", 1.0, 0),
    ("RealMath<f32>::r_sin_cos.0", 1.0, 0),
    ("RealMath<f32>::r_sin_cos.1", 1.0, 0),
    ("RealMath<f32>::r_sinh", 2.0, 0),
    ("RealMath<f32>::r_tan", 1.0, 0),
    ("RealMath<f32>::r_tanh", 3.0, 0),
    ("RealMath<f64>::r_acos", 1.0, 0),
    ("RealMath<f64>::r_asin", 1.0, 0),
    ("RealMath<f64>::r_atan", 1.0, 0),
    ("RealMath<f64>::r_atan2", 1.0, 0),
    ("RealMath<f64>::r_cbrt", 2.0, 0),
    ("RealMath<f64>::r_cos", 3.0, 0),
    ("RealMath<f64>::r_cosh", 2.0, 0),
    ("RealMath<f64>::r_exp", 1.0, 0),
    ("RealMath<f64>::r_exp2", 1.0, 0),
    ("RealMath<f64>::r_exp_m1", 2.0, 0),
    ("RealMath<f64>::r_hypot", 1.0, 0),
    ("RealMath<f64>::r_ln", 1.0, 0),
    ("RealMath<f64>::r_ln_1p", 1.0, 0),
    ("RealMath<f64>::r_log10", 2.0, 0),
    ("RealMath<f64>::r_log2", 1.0, 0),
    ("RealMath<f64>::r_powf", 1.0, 0),
    ("RealMath<f64>::r_powi |n|<=1000", 1123612866412032.0, 0),
    ("RealMath<f64>::r_sin", 3.0, 0),
    ("RealMath<f64>::r_sin_cos.0", 3.0, 0),
    ("RealMath<f64>::r_sin_cos.1", 3.0, 0),
    ("RealMath<f64>::r_sinh", 2.0, 0),
    ("RealMath<f64>::r_tan", 4.0, 0),
    ("RealMath<f64>::r_tanh", 2.0, 0),
    ("mirror_erf::erf", 4.0, 402779),
    ("mirror_erf::erf |x|<=1e7", 5.0, 0),
    ("mirror_erf::erfc", 65.0, 402779),
    ("mirror_erf::erfc -10..9", 67.0, 0),
    ("mirror_gamma::gamma 0.5..34", 244.0, 0),
    ("mirror_gamma::gamma x>=0", 229.0, 518),
    ("mirror_gamma::lngamma x>=0.5", 16.397600173950195, 0),
    ("real::atan2", 1.0, 0),
    ("real::cbrt", 2.0, 0),
    ("real::cos", 3.0, 0),
    ("real::erf", 4.0, 0),
    ("real::erfc", 7.0, 0),
    ("real::exp", 1.0, 0),
    ("real::hypot", 1.0, 0),
    ("real::hypotf", 1.0, 1),
    ("real::lgamma", 60266065358301.125, 2),
    ("real::ln", 1.0, 0),
    ("real::log10", 2.0, 0),
    ("real::powf", 1.0, 0),
    ("real::powi |n|<=1000", 1123612866412032.0, 0),
    ("real::powi |n|<=16", 13.0, 0),
    ("real::sin", 3.0, 0),
    ("real::tanh", 2.0, 0),
    ("real::tgamma", 38979707393610.0, 0),
    ("specfunc::cos_gsl |x|<=100", 0.5, 0),
    ("specfunc::cos_gsl |x|<=1e15", 272632472907390.38, 17),
    ("specfunc::cos_gsl |x|<=1e6", 1.0, 0),
    ("specfunc::erf", 4.0, 0),
    ("specfunc::erfc", 7.0, 0),
    ("specfunc::gamma", 4215838226556627.0, 134),
    ("specfunc::gamma x>=0", 34.0, 135),
    ("specfunc::ln_gamma", 17.5, 0),
    ("specfunc::sin_gsl |x|<=100", 0.5, 0),
    ("specfunc::sin_gsl |x|<=1e15", 276519800544978.94, 16),
    ("specfunc::sin_gsl |x|<=1e6", 1.0, 0),
];

/// The error measure of a row; see the module documentation.
#[derive(Clone, Copy)]
enum Measure {
    Ulp,
    Eps,
}

/// Deterministic generator (SplitMix64).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / 9_007_199_254_740_992.0
    }

    fn below(&mut self, n: u64) -> u64 {
        ((u128::from(self.next()) * u128::from(n)) >> 64) as u64
    }
}

/// Floats in order as integers: adjacent floats differ by one, `-0 == +0 == 0`.
fn ord(x: f64) -> i64 {
    let magnitude = (x.to_bits() & (u64::MAX >> 1)) as i64;
    if x.is_sign_negative() {
        -magnitude
    } else {
        magnitude
    }
}

fn from_ord(i: i64) -> f64 {
    if i < 0 {
        -f64::from_bits(i.unsigned_abs())
    } else {
        f64::from_bits(i as u64)
    }
}

fn ord32(x: f32) -> i64 {
    let magnitude = i64::from(x.to_bits() & (u32::MAX >> 1));
    if x.is_sign_negative() {
        -magnitude
    } else {
        magnitude
    }
}

fn from_ord32(i: i64) -> f32 {
    let magnitude = f32::from_bits(i.unsigned_abs() as u32);
    if i < 0 {
        -magnitude
    } else {
        magnitude
    }
}

/// A value uniform over the ordered floats of `[lo, hi]`.
fn by_bits(rng: &mut Rng, lo: f64, hi: f64) -> f64 {
    let (a, b) = (ord(lo), ord(hi));
    let span = (i128::from(b) - i128::from(a) + 1) as u64;
    from_ord((i128::from(a) + i128::from(rng.below(span))) as i64)
}

fn by_bits32(rng: &mut Rng, lo: f32, hi: f32) -> f32 {
    let (a, b) = (ord32(lo), ord32(hi));
    from_ord32(a + rng.below((b - a + 1) as u64) as i64)
}

/// A value uniform on the line in `[lo, hi]` cut to `[-100, 100]`.
fn by_value(rng: &mut Rng, lo: f64, hi: f64) -> f64 {
    let a = lo.clamp(-100.0, 100.0);
    let b = hi.clamp(-100.0, 100.0);
    a + (b - a) * rng.unit()
}

/// The special points of `[lo, hi]` (both signs) with their neighbours.
fn specials(lo: f64, hi: f64) -> Vec<f64> {
    let mut out = Vec::new();
    for s in SPECIALS {
        for x in [s, -s] {
            if x.is_nan() {
                out.push(x);
                continue;
            }
            for k in -64_i64..=64 {
                let i = ord(x).saturating_add(k);
                let v = from_ord(i);
                if !v.is_nan() && v >= lo && v <= hi {
                    out.push(v);
                }
            }
        }
    }
    out
}

/// What one function measured.
struct Tally {
    worst: f64,
    at: [f64; 3],
    mismatches: u64,
    mismatch_at: [f64; 3],
    differ: u64,
    total: u64,
}

impl Tally {
    fn new() -> Self {
        Tally {
            worst: 0.0,
            at: [0.0; 3],
            mismatches: 0,
            mismatch_at: [0.0; 3],
            differ: 0,
            total: 0,
        }
    }

    fn add64(&mut self, measure: Measure, args: [f64; 3], ours: f64, theirs: f64) {
        self.total += 1;
        if ours.is_nan() && theirs.is_nan() {
            return;
        }
        if ord(ours) != ord(theirs) || ours.is_nan() || theirs.is_nan() {
            self.differ += 1;
        } else {
            return;
        }
        let class = ours.is_nan()
            || theirs.is_nan()
            || ours.is_infinite() != theirs.is_infinite()
            || (ours.is_sign_negative() != theirs.is_sign_negative()
                && ours != 0.0
                && theirs != 0.0);
        if class {
            if self.mismatches == 0 {
                self.mismatch_at = args;
            }
            self.mismatches += 1;
            return;
        }
        let error = match measure {
            Measure::Ulp => ord(ours).abs_diff(ord(theirs)) as f64,
            Measure::Eps => (ours - theirs).abs() / theirs.abs().max(1.0) / f64::EPSILON,
        };
        if error > self.worst {
            self.worst = error;
            self.at = args;
        }
    }

    fn add32(&mut self, measure: Measure, args: [f32; 3], ours: f32, theirs: f32) {
        self.total += 1;
        if ours.is_nan() && theirs.is_nan() {
            return;
        }
        if ord32(ours) != ord32(theirs) || ours.is_nan() || theirs.is_nan() {
            self.differ += 1;
        } else {
            return;
        }
        let wide = args.map(f64::from);
        let class = ours.is_nan()
            || theirs.is_nan()
            || ours.is_infinite() != theirs.is_infinite()
            || (ours.is_sign_negative() != theirs.is_sign_negative()
                && ours != 0.0
                && theirs != 0.0);
        if class {
            if self.mismatches == 0 {
                self.mismatch_at = wide;
            }
            self.mismatches += 1;
            return;
        }
        let error = match measure {
            Measure::Ulp => ord32(ours).abs_diff(ord32(theirs)) as f64,
            Measure::Eps => f64::from((ours - theirs).abs() / theirs.abs().max(1.0) / f32::EPSILON),
        };
        if error > self.worst {
            self.worst = error;
            self.at = wide;
        }
    }
}

/// Collects a group's rows, prints them all, then asserts, so that one run
/// reports every function even when an early one is over its bound.
#[derive(Default)]
struct Report {
    over: Vec<String>,
}

impl Report {
    fn row(&mut self, name: &str, measure: Measure, t: &Tally) {
        let unit = match measure {
            Measure::Ulp => "ulp",
            Measure::Eps => "eps",
        };
        let line = format!(
            "ERR;{}-{};{name};{:e};{unit};{:?};{};{:?};{}/{}",
            std::env::consts::ARCH,
            std::env::consts::OS,
            t.worst,
            t.at,
            t.mismatches,
            t.mismatch_at,
            t.differ,
            t.total,
        );
        println!("{line}");
        assert!(t.total > 0, "{name}: nothing was compared");
        match BOUNDS.iter().find(|b| b.0 == name) {
            Some(&(_, error, mismatches)) => {
                if t.worst > error || t.mismatches > mismatches {
                    self.over
                        .push(format!("{line} exceeds ({error:e}, {mismatches})"));
                }
            }
            None => self.over.push(format!("{line} has no bound")),
        }
    }

    fn finish(self) {
        assert!(
            self.over.is_empty(),
            "over bounds:\n{}",
            self.over.join("\n")
        );
    }
}

fn unary(
    lo: f64,
    hi: f64,
    measure: Measure,
    ours: fn(f64) -> f64,
    theirs: fn(f64) -> f64,
) -> Tally {
    let mut t = Tally::new();
    let mut rng = Rng(1);
    let mut check = |x: f64| {
        let x = black_box(x);
        t.add64(measure, [x, 0.0, 0.0], ours(x), theirs(x));
    };
    for _ in 0..N {
        check(by_bits(&mut rng, lo, hi));
        check(by_value(&mut rng, lo, hi));
    }
    for x in specials(lo, hi) {
        check(x);
    }
    t
}

/// Pairs: any two bit patterns, two moderate values, and every pair of
/// special points.
fn binary(ours: fn(f64, f64) -> f64, theirs: fn(f64, f64) -> f64) -> Tally {
    let mut t = Tally::new();
    let mut rng = Rng(2);
    let mut check = |x: f64, y: f64| {
        let (x, y) = (black_box(x), black_box(y));
        t.add64(Measure::Ulp, [x, y, 0.0], ours(x, y), theirs(x, y));
    };
    for _ in 0..N {
        check(f64::from_bits(rng.next()), f64::from_bits(rng.next()));
        check(
            by_value(&mut rng, -100.0, 100.0),
            by_value(&mut rng, -100.0, 100.0),
        );
    }
    for a in SPECIALS {
        for b in SPECIALS {
            for (x, y) in [(a, b), (-a, b), (a, -b), (-a, -b)] {
                check(x, y);
            }
        }
    }
    t
}

/// `x^y` over the whole result range: `y` is chosen from a target binary
/// exponent, so results are not almost all `0` or `inf`.
fn pow_cases(ours: fn(f64, f64) -> f64, theirs: fn(f64, f64) -> f64) -> Tally {
    let mut t = binary(ours, theirs);
    let mut rng = Rng(3);
    let mut check = |x: f64, y: f64| {
        let (x, y) = (black_box(x), black_box(y));
        t.add64(Measure::Ulp, [x, y, 0.0], ours(x, y), theirs(x, y));
    };
    for _ in 0..N {
        // Any positive base, result anywhere from underflow to overflow.
        let x = by_bits(&mut rng, f64::from_bits(1), f64::MAX);
        let target = -1080.0 + 2110.0 * rng.unit();
        check(x, target / std::primitive::f64::log2(x));
        // A base near 1 with a huge exponent, the hard case for `pow`.
        let near = 1.0 + (rng.unit() - 0.5) * 1e-6;
        check(near, (rng.unit() - 0.5) * 1e9);
        // A negative base with an integer exponent.
        let n = rng.below(2001) as i64 - 1000;
        check(-by_value(&mut rng, 0.0, 100.0), n as f64);
    }
    t
}

/// `x^n` for `|n| <= limit`, `x` of any size whose result is in range.
fn powi_cases(limit: i32, ours: fn(f64, i32) -> f64) -> Tally {
    let mut t = Tally::new();
    let mut rng = Rng(4);
    let mut check = |x: f64, n: i32| {
        let (x, n) = (black_box(x), black_box(n));
        let theirs = std::primitive::f64::powi(x, n);
        t.add64(Measure::Ulp, [x, f64::from(n), 0.0], ours(x, n), theirs);
    };
    let span = u64::from(limit.unsigned_abs()) * 2 + 1;
    for _ in 0..N {
        let n = rng.below(span) as i32 - limit;
        let reach = 1000.0 / f64::from(n.unsigned_abs().max(1));
        let exponent = -reach + 2.0 * reach * rng.unit();
        let sign = if rng.next() & 1 == 0 { 1.0 } else { -1.0 };
        check(sign * std::primitive::f64::exp2(exponent), n);
        check(by_value(&mut rng, -100.0, 100.0), n);
    }
    for x in specials(f64::NEG_INFINITY, f64::INFINITY) {
        for n in [-limit, -3, -2, -1, 0, 1, 2, 3, limit] {
            check(x, n);
        }
    }
    t
}

/// `(name, domain low, domain high, ours, std's)`.
type Unary = (&'static str, f64, f64, fn(f64) -> f64, fn(f64) -> f64);

const INF: f64 = f64::INFINITY;

fn run_unary(report: &mut Report, prefix: &str, rows: &[Unary]) {
    for &(name, lo, hi, ours, theirs) in rows {
        let t = unary(lo, hi, Measure::Ulp, ours, theirs);
        report.row(&format!("{prefix}{name}"), Measure::Ulp, &t);
    }
}

#[test]
fn real_free_functions_against_std() {
    let mut r = Report::default();
    run_unary(
        &mut r,
        "real::",
        &[
            ("exp", -746.0, 710.0, real::exp, f64::exp),
            ("ln", 0.0, INF, real::ln, f64::ln),
            ("log10", 0.0, INF, real::log10, f64::log10),
            ("cbrt", -INF, INF, real::cbrt, f64::cbrt),
            ("sin", -INF, INF, real::sin, f64::sin),
            ("cos", -INF, INF, real::cos, f64::cos),
            ("tanh", -INF, INF, real::tanh, f64::tanh),
        ],
    );
    let t = pow_cases(real::powf, f64::powf);
    r.row("real::powf", Measure::Ulp, &t);
    let t = binary(real::atan2, f64::atan2);
    r.row("real::atan2", Measure::Ulp, &t);
    let t = binary(real::hypot, f64::hypot);
    r.row("real::hypot", Measure::Ulp, &t);
    let t = powi_cases(16, real::powi);
    r.row("real::powi |n|<=16", Measure::Ulp, &t);
    let t = powi_cases(1000, real::powi);
    r.row("real::powi |n|<=1000", Measure::Ulp, &t);
    r.finish();
}

#[test]
fn real_trait_f64_against_std() {
    let mut r = Report::default();
    run_unary(
        &mut r,
        "Real<f64>::",
        &[
            ("sqrt", -INF, INF, |x| Real::sqrt(x), f64::sqrt),
            ("cbrt", -INF, INF, |x| Real::cbrt(x), f64::cbrt),
            ("exp", -746.0, 710.0, |x| Real::exp(x), f64::exp),
            ("exp2", -1076.0, 1024.0, |x| Real::exp2(x), f64::exp2),
            ("exp_m1", -INF, 710.0, |x| Real::exp_m1(x), f64::exp_m1),
            ("ln", 0.0, INF, |x| Real::ln(x), f64::ln),
            ("ln_1p", -1.0, INF, |x| Real::ln_1p(x), f64::ln_1p),
            ("log10", 0.0, INF, |x| Real::log10(x), f64::log10),
            ("log2", 0.0, INF, |x| Real::log2(x), f64::log2),
            ("sin", -INF, INF, |x| Real::sin(x), f64::sin),
            ("cos", -INF, INF, |x| Real::cos(x), f64::cos),
            ("tan", -INF, INF, |x| Real::tan(x), f64::tan),
            (
                "sin_cos.0",
                -INF,
                INF,
                |x| Real::sin_cos(x).0,
                |x| f64::sin_cos(x).0,
            ),
            (
                "sin_cos.1",
                -INF,
                INF,
                |x| Real::sin_cos(x).1,
                |x| f64::sin_cos(x).1,
            ),
            ("asin", -1.0, 1.0, |x| Real::asin(x), f64::asin),
            ("acos", -1.0, 1.0, |x| Real::acos(x), f64::acos),
            ("atan", -INF, INF, |x| Real::atan(x), f64::atan),
            ("sinh", -711.0, 711.0, |x| Real::sinh(x), f64::sinh),
            ("cosh", -711.0, 711.0, |x| Real::cosh(x), f64::cosh),
            ("tanh", -INF, INF, |x| Real::tanh(x), f64::tanh),
            ("asinh", -INF, INF, |x| Real::asinh(x), f64::asinh),
            ("acosh", 1.0, INF, |x| Real::acosh(x), f64::acosh),
            ("atanh", -1.0, 1.0, |x| Real::atanh(x), f64::atanh),
            ("floor", -INF, INF, |x| Real::floor(x), f64::floor),
            ("ceil", -INF, INF, |x| Real::ceil(x), f64::ceil),
            ("round", -INF, INF, |x| Real::round(x), f64::round),
            ("trunc", -INF, INF, |x| Real::trunc(x), f64::trunc),
            ("fract", -INF, INF, |x| Real::fract(x), f64::fract),
        ],
    );
    let t = binary(|b, x| Real::log(x, b), |b, x| f64::log(x, b));
    r.row("Real<f64>::log", Measure::Ulp, &t);
    let t = pow_cases(|x, y| Real::powf(x, y), f64::powf);
    r.row("Real<f64>::powf", Measure::Ulp, &t);
    let t = binary(|y, x| Real::atan2(y, x), f64::atan2);
    r.row("Real<f64>::atan2", Measure::Ulp, &t);
    let t = binary(|x, y| Real::hypot(x, y), f64::hypot);
    r.row("Real<f64>::hypot", Measure::Ulp, &t);
    let t = binary(|x, y| Real::rem_euclid(x, y), f64::rem_euclid);
    r.row("Real<f64>::rem_euclid", Measure::Ulp, &t);
    let t = binary(
        |x, y| Real::mul_add(x, y, 0.1),
        |x, y| f64::mul_add(x, y, 0.1),
    );
    r.row("Real<f64>::mul_add(c=0.1)", Measure::Ulp, &t);
    // The fused case that matters: `c` cancels the rounded product.
    let t = binary(
        |x, y| Real::mul_add(x, y, -(x * y)),
        |x, y| f64::mul_add(x, y, -(x * y)),
    );
    r.row("Real<f64>::mul_add(c=-xy)", Measure::Ulp, &t);
    let t = powi_cases(16, |x, n| Real::powi(x, n));
    r.row("Real<f64>::powi |n|<=16", Measure::Ulp, &t);
    let t = powi_cases(1000, |x, n| Real::powi(x, n));
    r.row("Real<f64>::powi |n|<=1000", Measure::Ulp, &t);
    r.finish();
}

#[test]
fn real_math_f64_against_std() {
    let mut r = Report::default();
    run_unary(
        &mut r,
        "RealMath<f64>::",
        &[
            ("r_exp", -746.0, 710.0, |x| x.r_exp(), f64::exp),
            ("r_exp2", -1076.0, 1024.0, |x| x.r_exp2(), f64::exp2),
            ("r_exp_m1", -INF, 710.0, |x| x.r_exp_m1(), f64::exp_m1),
            ("r_ln", 0.0, INF, |x| x.r_ln(), f64::ln),
            ("r_ln_1p", -1.0, INF, |x| x.r_ln_1p(), f64::ln_1p),
            ("r_log10", 0.0, INF, |x| x.r_log10(), f64::log10),
            ("r_log2", 0.0, INF, |x| x.r_log2(), f64::log2),
            ("r_cbrt", -INF, INF, |x| x.r_cbrt(), f64::cbrt),
            ("r_sin", -INF, INF, |x| x.r_sin(), f64::sin),
            ("r_cos", -INF, INF, |x| x.r_cos(), f64::cos),
            ("r_tan", -INF, INF, |x| x.r_tan(), f64::tan),
            (
                "r_sin_cos.0",
                -INF,
                INF,
                |x| x.r_sin_cos().0,
                |x| f64::sin_cos(x).0,
            ),
            (
                "r_sin_cos.1",
                -INF,
                INF,
                |x| x.r_sin_cos().1,
                |x| f64::sin_cos(x).1,
            ),
            ("r_asin", -1.0, 1.0, |x| x.r_asin(), f64::asin),
            ("r_acos", -1.0, 1.0, |x| x.r_acos(), f64::acos),
            ("r_atan", -INF, INF, |x| x.r_atan(), f64::atan),
            ("r_sinh", -711.0, 711.0, |x| x.r_sinh(), f64::sinh),
            ("r_cosh", -711.0, 711.0, |x| x.r_cosh(), f64::cosh),
            ("r_tanh", -INF, INF, |x| x.r_tanh(), f64::tanh),
        ],
    );
    let t = pow_cases(|x, y| x.r_powf(y), f64::powf);
    r.row("RealMath<f64>::r_powf", Measure::Ulp, &t);
    let t = binary(|y, x| y.r_atan2(x), f64::atan2);
    r.row("RealMath<f64>::r_atan2", Measure::Ulp, &t);
    let t = binary(|x, y| x.r_hypot(y), f64::hypot);
    r.row("RealMath<f64>::r_hypot", Measure::Ulp, &t);
    let t = powi_cases(1000, |x, n| x.r_powi(n));
    r.row("RealMath<f64>::r_powi |n|<=1000", Measure::Ulp, &t);
    r.finish();
}

#[test]
fn special_functions_against_the_c_library() {
    let mut r = Report::default();
    run_unary(
        &mut r,
        "",
        &[
            ("real::erf", -INF, INF, real::erf, c_erf),
            ("real::erfc", -INF, INF, real::erfc, c_erfc),
            ("real::tgamma", -INF, INF, real::tgamma, c_tgamma),
            ("specfunc::erf", -INF, INF, specfunc::erf::erf, c_erf),
            ("specfunc::erfc", -INF, INF, specfunc::erf::erfc, c_erfc),
            // Positive arguments only: GSL's `gamma` is compared where it is
            // used; the reflection side is `real::tgamma`'s row.
            (
                "specfunc::gamma x>=0",
                0.0,
                INF,
                specfunc::gamma::gamma,
                c_tgamma,
            ),
            (
                "specfunc::gamma",
                -INF,
                INF,
                specfunc::gamma::gamma,
                c_tgamma,
            ),
            // `std`'s atanh is itself inaccurate near -1, so the small range
            // is bounded separately from the whole domain.
            (
                "Real<f64>::atanh |x|<=0.5",
                -0.5,
                0.5,
                |x| Real::atanh(x),
                f64::atanh,
            ),
        ],
    );
    let t = unary(-INF, INF, Measure::Eps, real::lgamma, c_lgamma);
    r.row("real::lgamma", Measure::Eps, &t);
    let t = unary(0.0, INF, Measure::Eps, specfunc::gamma::ln_gamma, c_lgamma);
    r.row("specfunc::ln_gamma", Measure::Eps, &t);
    r.finish();
}

#[test]
fn gsl_sine_and_cosine_against_std() {
    let mut r = Report::default();
    // GSL's kernel loses accuracy as the argument grows, so it is bounded by
    // range. Beyond about 1e16 the values are meaningless (they leave
    // [-1, 1]), so there is no bound to assert there; see the V&V record.
    for (range, limit) in [("|x|<=100", 100.0), ("|x|<=1e6", 1e6), ("|x|<=1e15", 1e15)] {
        let t = unary(
            -limit,
            limit,
            Measure::Eps,
            specfunc::trig::sin_gsl,
            f64::sin,
        );
        r.row(&format!("specfunc::sin_gsl {range}"), Measure::Eps, &t);
        let t = unary(
            -limit,
            limit,
            Measure::Eps,
            specfunc::trig::cos_gsl,
            f64::cos,
        );
        r.row(&format!("specfunc::cos_gsl {range}"), Measure::Eps, &t);
    }
    r.finish();
}

/// `(name, low, high, ours, std's)` in single precision.
type Unary32 = (&'static str, f32, f32, fn(f32) -> f32, fn(f32) -> f32);

fn unary32(
    lo: f32,
    hi: f32,
    measure: Measure,
    ours: fn(f32) -> f32,
    theirs: fn(f32) -> f32,
) -> Tally {
    let mut t = Tally::new();
    let mut rng = Rng(5);
    let mut check = |x: f32| {
        let x = black_box(x);
        t.add32(measure, [x, 0.0, 0.0], ours(x), theirs(x));
    };
    for _ in 0..N {
        check(by_bits32(&mut rng, lo, hi));
        check(by_value(&mut rng, f64::from(lo), f64::from(hi)) as f32);
    }
    for x in specials(f64::from(lo), f64::from(hi)) {
        let x = x as f32;
        check(x);
    }
    t
}

fn binary32(ours: fn(f32, f32) -> f32, theirs: fn(f32, f32) -> f32) -> Tally {
    let mut t = Tally::new();
    let mut rng = Rng(6);
    let mut check = |x: f32, y: f32| {
        let (x, y) = (black_box(x), black_box(y));
        t.add32(Measure::Ulp, [x, y, 0.0], ours(x, y), theirs(x, y));
    };
    for _ in 0..N {
        let bits = rng.next();
        check(
            f32::from_bits(bits as u32),
            f32::from_bits((bits >> 32) as u32),
        );
        check(
            by_value(&mut rng, -100.0, 100.0) as f32,
            by_value(&mut rng, -100.0, 100.0) as f32,
        );
    }
    for a in SPECIALS {
        for b in SPECIALS {
            let (a, b) = (a as f32, b as f32);
            for (x, y) in [(a, b), (-a, b), (a, -b), (-a, -b)] {
                check(x, y);
            }
        }
    }
    t
}

const INF32: f32 = f32::INFINITY;

fn run_unary32(report: &mut Report, prefix: &str, rows: &[Unary32]) {
    for &(name, lo, hi, ours, theirs) in rows {
        let t = unary32(lo, hi, Measure::Ulp, ours, theirs);
        report.row(&format!("{prefix}{name}"), Measure::Ulp, &t);
    }
}

#[test]
fn real_trait_and_real_math_f32_against_std() {
    let mut r = Report::default();
    run_unary32(
        &mut r,
        "Real<f32>::",
        &[
            ("sqrt", -INF32, INF32, |x| Real::sqrt(x), f32::sqrt),
            ("cbrt", -INF32, INF32, |x| Real::cbrt(x), f32::cbrt),
            ("exp", -104.0, 89.0, |x| Real::exp(x), f32::exp),
            ("exp2", -150.0, 128.0, |x| Real::exp2(x), f32::exp2),
            ("exp_m1", -INF32, 89.0, |x| Real::exp_m1(x), f32::exp_m1),
            ("ln", 0.0, INF32, |x| Real::ln(x), f32::ln),
            ("ln_1p", -1.0, INF32, |x| Real::ln_1p(x), f32::ln_1p),
            ("log10", 0.0, INF32, |x| Real::log10(x), f32::log10),
            ("log2", 0.0, INF32, |x| Real::log2(x), f32::log2),
            ("sin", -INF32, INF32, |x| Real::sin(x), f32::sin),
            ("cos", -INF32, INF32, |x| Real::cos(x), f32::cos),
            ("tan", -INF32, INF32, |x| Real::tan(x), f32::tan),
            (
                "sin_cos.0",
                -INF32,
                INF32,
                |x| Real::sin_cos(x).0,
                |x| f32::sin_cos(x).0,
            ),
            (
                "sin_cos.1",
                -INF32,
                INF32,
                |x| Real::sin_cos(x).1,
                |x| f32::sin_cos(x).1,
            ),
            ("asin", -1.0, 1.0, |x| Real::asin(x), f32::asin),
            ("acos", -1.0, 1.0, |x| Real::acos(x), f32::acos),
            ("atan", -INF32, INF32, |x| Real::atan(x), f32::atan),
            ("sinh", -90.0, 90.0, |x| Real::sinh(x), f32::sinh),
            ("cosh", -90.0, 90.0, |x| Real::cosh(x), f32::cosh),
            ("tanh", -INF32, INF32, |x| Real::tanh(x), f32::tanh),
            ("asinh", -INF32, INF32, |x| Real::asinh(x), f32::asinh),
            ("acosh", 1.0, INF32, |x| Real::acosh(x), f32::acosh),
            ("atanh", -1.0, 1.0, |x| Real::atanh(x), f32::atanh),
            ("floor", -INF32, INF32, |x| Real::floor(x), f32::floor),
            ("ceil", -INF32, INF32, |x| Real::ceil(x), f32::ceil),
            ("round", -INF32, INF32, |x| Real::round(x), f32::round),
            ("trunc", -INF32, INF32, |x| Real::trunc(x), f32::trunc),
            ("fract", -INF32, INF32, |x| Real::fract(x), f32::fract),
        ],
    );
    run_unary32(
        &mut r,
        "RealMath<f32>::",
        &[
            ("r_exp", -104.0, 89.0, |x| x.r_exp(), f32::exp),
            ("r_exp2", -150.0, 128.0, |x| x.r_exp2(), f32::exp2),
            ("r_exp_m1", -INF32, 89.0, |x| x.r_exp_m1(), f32::exp_m1),
            ("r_ln", 0.0, INF32, |x| x.r_ln(), f32::ln),
            ("r_ln_1p", -1.0, INF32, |x| x.r_ln_1p(), f32::ln_1p),
            ("r_log10", 0.0, INF32, |x| x.r_log10(), f32::log10),
            ("r_log2", 0.0, INF32, |x| x.r_log2(), f32::log2),
            ("r_cbrt", -INF32, INF32, |x| x.r_cbrt(), f32::cbrt),
            ("r_sin", -INF32, INF32, |x| x.r_sin(), f32::sin),
            ("r_cos", -INF32, INF32, |x| x.r_cos(), f32::cos),
            ("r_tan", -INF32, INF32, |x| x.r_tan(), f32::tan),
            (
                "r_sin_cos.0",
                -INF32,
                INF32,
                |x| x.r_sin_cos().0,
                |x| f32::sin_cos(x).0,
            ),
            (
                "r_sin_cos.1",
                -INF32,
                INF32,
                |x| x.r_sin_cos().1,
                |x| f32::sin_cos(x).1,
            ),
            ("r_asin", -1.0, 1.0, |x| x.r_asin(), f32::asin),
            ("r_acos", -1.0, 1.0, |x| x.r_acos(), f32::acos),
            ("r_atan", -INF32, INF32, |x| x.r_atan(), f32::atan),
            ("r_sinh", -90.0, 90.0, |x| x.r_sinh(), f32::sinh),
            ("r_cosh", -90.0, 90.0, |x| x.r_cosh(), f32::cosh),
            ("r_tanh", -INF32, INF32, |x| x.r_tanh(), f32::tanh),
        ],
    );
    let t = binary32(|b, x| Real::log(x, b), |b, x| f32::log(x, b));
    r.row("Real<f32>::log", Measure::Ulp, &t);
    let t = binary32(|x, y| Real::powf(x, y), f32::powf);
    r.row("Real<f32>::powf", Measure::Ulp, &t);
    let t = binary32(|x, y| x.r_powf(y), f32::powf);
    r.row("RealMath<f32>::r_powf", Measure::Ulp, &t);
    let t = binary32(|y, x| Real::atan2(y, x), f32::atan2);
    r.row("Real<f32>::atan2", Measure::Ulp, &t);
    let t = binary32(|y, x| y.r_atan2(x), f32::atan2);
    r.row("RealMath<f32>::r_atan2", Measure::Ulp, &t);
    let t = binary32(|x, y| Real::hypot(x, y), f32::hypot);
    r.row("Real<f32>::hypot", Measure::Ulp, &t);
    let t = binary32(|x, y| x.r_hypot(y), f32::hypot);
    r.row("RealMath<f32>::r_hypot", Measure::Ulp, &t);
    let t = binary32(real::hypotf, f32::hypot);
    r.row("real::hypotf", Measure::Ulp, &t);
    let t = binary32(|x, y| Real::rem_euclid(x, y), f32::rem_euclid);
    r.row("Real<f32>::rem_euclid", Measure::Ulp, &t);
    let t = binary32(
        |x, y| Real::mul_add(x, y, -(x * y)),
        |x, y| f32::mul_add(x, y, -(x * y)),
    );
    r.row("Real<f32>::mul_add(c=-xy)", Measure::Ulp, &t);
    let t = binary32(
        |x, n| Real::powi(x, n as i32 % 17),
        |x, n| std::primitive::f32::powi(x, black_box(n as i32 % 17)),
    );
    r.row("Real<f32>::powi |n|<=16", Measure::Ulp, &t);
    let t = binary32(
        |x, n| x.r_powi(n as i32 % 17),
        |x, n| std::primitive::f32::powi(x, black_box(n as i32 % 17)),
    );
    r.row("RealMath<f32>::r_powi |n|<=16", Measure::Ulp, &t);
    r.finish();
}

/// The `f32` mirrors of the WGSL special functions, against the C library's
/// single-precision functions. These are series and asymptotic translations of
/// GSL in `f32` arithmetic, so their error is far above the libm kernels'.
#[test]
fn wgsl_mirror_special_functions_against_the_c_library() {
    let mut r = Report::default();
    run_unary32(
        &mut r,
        "",
        &[
            (
                "mirror_erf::erf |x|<=1e7",
                -1e7,
                1e7,
                mirror_erf::erf,
                c_erff,
            ),
            ("mirror_erf::erf", -INF32, INF32, mirror_erf::erf, c_erff),
            (
                "mirror_erf::erfc -10..9",
                -10.0,
                9.0,
                mirror_erf::erfc,
                c_erfcf,
            ),
            ("mirror_erf::erfc", -INF32, INF32, mirror_erf::erfc, c_erfcf),
            (
                "mirror_gamma::gamma 0.5..34",
                0.5,
                34.0,
                mirror_gamma::gamma,
                c_tgammaf,
            ),
            (
                "mirror_gamma::gamma x>=0",
                0.0,
                INF32,
                mirror_gamma::gamma,
                c_tgammaf,
            ),
        ],
    );
    let t = unary32(0.5, INF32, Measure::Eps, mirror_gamma::lngamma, c_lgammaf);
    r.row("mirror_gamma::lngamma x>=0.5", Measure::Eps, &t);
    r.finish();
}
