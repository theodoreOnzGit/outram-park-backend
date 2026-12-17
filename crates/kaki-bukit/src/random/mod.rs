// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>
//   Upstream files:   src/random_number_generator.h,
//                     src/random_number_generator.cc
//   Upstream commit:  d4faab7ce0566ccb8febfcf50915cdeedee59db0
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   and the Boost.Random algorithms those files instantiate, from the
//   headers the pinned build compiled against, Boost 1.85.0
//   (BOOST_VERSION 108500): boost/random/mersenne_twister.hpp,
//   uniform_01.hpp, uniform_real_distribution.hpp,
//   uniform_int_distribution.hpp, normal_distribution.hpp,
//   exponential_distribution.hpp, poisson_distribution.hpp,
//   binomial_distribution.hpp, negative_binomial_distribution.hpp,
//   gamma_distribution.hpp, detail/int_float_pair.hpp,
//   detail/signed_unsigned_tools.hpp.
//   Boost Software License 1.0; Copyright Jens Maurer 2000-2001,
//   Steven Watanabe 2010-2011, Jason Rhinelander 2016.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! CYCLUS's random number generator: one `boost::random::mt19937` stream and
//! the distribution wrappers archetypes draw from.
//!
//! Upstream keeps **one process-wide** `static Generator gen_`, seeded once
//! by `Context::InitSim` from `SimInfo::seed`; every distribution samples
//! from it, so the order of draws across agents is part of a simulation's
//! result. Here the generator is [`RandomNumberGenerator`], owned by the
//! [`Context`](crate::context::Context) as plain owned state (no interior
//! mutability; the phases that draw receive `&mut Context`, and the driver
//! never copies the context, so there is one stream, as upstream's static)
//! and passed `&mut` to every sampling call.
//!
//! Every Boost algorithm is translated from the 1.85.0 header, keeping its
//! order of floating-point operations, so that a draw is bit-identical to the
//! pinned libcyclus (`tests/cyclus_random_differential.rs`). The libm calls
//! (`exp`, `log`, `pow`, `sqrt`, `tan`, `floor`) come from PETIR.
//!
//! # Upstream defects, and what the port does
//!
//! - `PoissonDoubleDist(mean) : dist(mean_)` and `PoissonIntDist` the same:
//!   the boost distribution is built from the **uninitialised member**
//!   `mean_`, not the argument (undefined behaviour; the harness saw
//!   `mean() = 6.1e64` and every sample `INT_MIN`). The port uses the
//!   argument.
//! - `PoissonDoubleDist`, `ExponentialDoubleDist` and `BinaryDoubleDist`
//!   never override the pure virtual `DoubleDistribution::max()`, so upstream
//!   cannot construct them at all. The port offers them;
//!   [`DoubleDist::max`] is an error for them.
//! - `BinaryDoubleDist::p()` returns an uninitialised field; the port does
//!   not offer `p()` on it. `BinomialIntDist::p()` and
//!   `NegativeBinomialIntDist::p()` return `int` (the probability truncated);
//!   preserved in [`IntDist::p_truncated`].
//! - `NormalDoubleDist` / `NormalIntDist` warn when the window lies more than
//!   three standard deviations out; there is no logger here, the warning is
//!   dropped.

mod boost_tables;

use core::fmt;

use petir::real::{exp, ln, powf, Real};

use crate::error::{CyclusError, Result};

pub use boost_tables::{BINOMIAL_FC, EXP_X, EXP_Y, NORMAL_X, NORMAL_Y, POISSON_LOG_FACTORIAL};

// ------------------------------------------------------------------ mt19937

const MT_N: usize = 624;
const MT_M: usize = 397;
const MT_A: u32 = 0x9908_b0df;
const MT_UPPER: u32 = 0x8000_0000; // (~0) << r, r = 31
const MT_LOWER: u32 = 0x7fff_ffff;

/// Boost's `mt19937` (`mersenne_twister_engine<uint32_t,32,624,397,31,
/// 0x9908b0df,11,0xffffffff,7,0x9d2c5680,15,0xefc60000,18,1812433253>`),
/// including Boost's own `seed` and `normalize_state`.
#[derive(Clone, PartialEq, Eq)]
pub struct Mt19937 {
    x: [u32; MT_N],
    i: usize,
}

impl fmt::Debug for Mt19937 {
    /// The 624-word state is not printed; the position and first word are.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mt19937")
            .field("i", &self.i)
            .field("x0", &self.x[0])
            .finish()
    }
}

impl Default for Mt19937 {
    fn default() -> Self {
        Self::new(Self::DEFAULT_SEED)
    }
}

impl Mt19937 {
    /// Boost's `default_seed`, the state of a default-constructed engine.
    pub const DEFAULT_SEED: u32 = 5489;

    /// An engine seeded with `value`.
    #[must_use]
    pub fn new(value: u32) -> Self {
        let mut g = Self { x: [0; MT_N], i: MT_N };
        g.seed(value);
        g
    }

    /// Boost `seed(const UIntType& value)`.
    pub fn seed(&mut self, value: u32) {
        self.x[0] = value;
        for i in 1..MT_N {
            let p = self.x[i - 1];
            #[allow(clippy::cast_possible_truncation)]
            let iu = i as u32;
            self.x[i] = 1_812_433_253_u32.wrapping_mul(p ^ (p >> 30)).wrapping_add(iu);
        }
        self.i = MT_N;
        self.normalize_state();
    }

    /// Boost `normalize_state`: rewrites the low bits of `x[0]` from the
    /// rest of the state (they are never output), and guards the all-zero
    /// state.
    fn normalize_state(&mut self) {
        let mut y0 = self.x[MT_M - 1] ^ self.x[MT_N - 1];
        if y0 & MT_UPPER != 0 {
            y0 = ((y0 ^ MT_A) << 1) | 1;
        } else {
            y0 <<= 1;
        }
        self.x[0] = (self.x[0] & MT_UPPER) | (y0 & MT_LOWER);
        for j in 0..MT_N {
            if self.x[j] != 0 {
                return;
            }
        }
        self.x[0] = MT_UPPER;
    }

    /// Boost `twist` (its loop unrolling does not change the result).
    fn twist(&mut self) {
        for j in 0..MT_N - MT_M {
            let y = (self.x[j] & MT_UPPER) | (self.x[j + 1] & MT_LOWER);
            self.x[j] = self.x[j + MT_M] ^ (y >> 1) ^ ((self.x[j + 1] & 1) * MT_A);
        }
        for j in MT_N - MT_M..MT_N - 1 {
            let y = (self.x[j] & MT_UPPER) | (self.x[j + 1] & MT_LOWER);
            self.x[j] = self.x[j - (MT_N - MT_M)] ^ (y >> 1) ^ ((self.x[j + 1] & 1) * MT_A);
        }
        let y = (self.x[MT_N - 1] & MT_UPPER) | (self.x[0] & MT_LOWER);
        self.x[MT_N - 1] = self.x[MT_M - 1] ^ (y >> 1) ^ ((self.x[0] & 1) * MT_A);
        self.i = 0;
    }

    /// Boost `operator()`: the next tempered 32-bit output.
    pub fn next_u32(&mut self) -> u32 {
        if self.i == MT_N {
            self.twist();
        }
        let mut z = self.x[self.i];
        self.i += 1;
        z ^= (z >> 11) & 0xffff_ffff;
        z ^= (z << 7) & 0x9d2c_5680;
        z ^= (z << 15) & 0xefc6_0000;
        z ^= z >> 18;
        z
    }
}

// ------------------------------------------------------- boost primitives

/// `2^-32`, Boost `uniform_01`'s factor `1 / (double(max - min) + 1)`.
const TWO_M32: f64 = 1.0 / 4_294_967_296.0;

/// Boost `detail::new_uniform_01<double>`: `[0, 1)`.
pub fn uniform_01(g: &mut Mt19937) -> f64 {
    loop {
        let result = f64::from(g.next_u32()) * TWO_M32;
        if result < 1.0 {
            return result;
        }
    }
}

/// Boost `detail::generate_uniform_real` for an integer engine: `[min, max)`.
/// Loops forever when `min == max`, as upstream does.
pub fn generate_uniform_real(g: &mut Mt19937, min: f64, max: f64) -> f64 {
    if max / 2.0 - min / 2.0 > f64::MAX / 2.0 {
        return 2.0 * generate_uniform_real(g, min / 2.0, max / 2.0);
    }
    let divisor = f64::from(u32::MAX) + 1.0;
    loop {
        let numerator = f64::from(g.next_u32());
        let result = numerator / divisor * (max - min) + min;
        if result < max {
            return result;
        }
    }
}

/// Boost `detail::generate_uniform_int<mt19937, int>`: `[min, max]`.
pub fn generate_uniform_int(g: &mut Mt19937, min: i32, max: i32) -> i32 {
    // subtract<int>: the unsigned difference.
    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    let range = (i64::from(max) - i64::from(min)) as u32;
    let brange = u32::MAX;
    #[allow(clippy::cast_possible_truncation)]
    let add = |v: u32| -> i32 { (i64::from(min) + i64::from(v)) as i32 };
    if range == 0 {
        return min;
    }
    if brange == range {
        return add(g.next_u32());
    }
    // brange > range (brange < range is impossible for 32-bit int).
    let mut bucket_size = brange / (range + 1);
    if brange % (range + 1) == range {
        bucket_size += 1;
    }
    loop {
        let result = g.next_u32() / bucket_size;
        if result <= range {
            return add(result);
        }
    }
}

/// Boost `detail::generate_int_float_pair<double, 8>` on a 32-bit engine:
/// a 53-bit fraction from two draws and an 8-bit bucket from the first.
fn int_float_pair(g: &mut Mt19937) -> (f64, usize) {
    let u = g.next_u32();
    let bucket = (u & 0xff) as usize;
    let mut r = f64::from(u >> 8) * (1.0 / 16_777_216.0); // 1 / 2^24
    let u2 = g.next_u32();
    r += f64::from(u2 & 0x1fff_ffff); // remaining = 29 bits
    r *= 0.5 / 268_435_456.0; // 0.5 / 2^28
    (r, bucket)
}

/// Boost `detail::unit_normal_distribution<double>`: the 128-layer
/// ziggurat with Boost's tables and tail.
pub fn unit_normal(g: &mut Mt19937) -> f64 {
    let tx = &NORMAL_X;
    let ty = &NORMAL_Y;
    loop {
        let (r, bucket) = int_float_pair(g);
        #[allow(clippy::cast_precision_loss)]
        let sign = (((bucket & 1) * 2) as f64) - 1.0;
        let i = bucket >> 1;
        let x = r * tx[i];
        if x < tx[i + 1] {
            return x * sign;
        }
        if i == 0 {
            return generate_tail(g) * sign;
        }
        let y01 = uniform_01(g);
        let y = ty[i] + y01 * (ty[i + 1] - ty[i]);
        let (y_above_ubound, y_above_lbound) = if tx[i] >= 1.0 {
            (
                (tx[i] - tx[i + 1]) * y01 - (tx[i] - x),
                y - (ty[i] + (tx[i] - x) * ty[i] * tx[i]),
            )
        } else {
            (
                y - (ty[i] + (tx[i] - x) * ty[i] * tx[i]),
                (tx[i] - tx[i + 1]) * y01 - (tx[i] - x),
            )
        };
        if y_above_ubound < 0.0 && (y_above_lbound < 0.0 || y < exp(-(x * x / 2.0))) {
            return x * sign;
        }
    }
}

/// Boost `unit_normal_distribution::generate_tail`.
fn generate_tail(g: &mut Mt19937) -> f64 {
    let tail_start = NORMAL_X[1];
    loop {
        let x = exponential(g, tail_start);
        let y = exponential(g, 1.0);
        if 2.0 * y > x * x {
            return x + tail_start;
        }
    }
}

/// Boost `normal_distribution<double>(mean, sigma)(eng)`.
pub fn normal(g: &mut Mt19937, mean: f64, sigma: f64) -> f64 {
    unit_normal(g) * sigma + mean
}

/// Boost `detail::unit_exponential_distribution<double>`: 256-layer
/// ziggurat.
pub fn unit_exponential(g: &mut Mt19937) -> f64 {
    let tx = &EXP_X;
    let ty = &EXP_Y;
    let mut shift = 0.0;
    loop {
        let (r, i) = int_float_pair(g);
        let x = r * tx[i];
        if x < tx[i + 1] {
            return shift + x;
        }
        if i == 0 {
            shift += tx[1];
        } else {
            let y01 = uniform_01(g);
            let y = ty[i] + y01 * (ty[i + 1] - ty[i]);
            let y_above_ubound = (tx[i] - tx[i + 1]) * y01 - (tx[i] - x);
            let y_above_lbound = y - (ty[i + 1] + (tx[i + 1] - x) * ty[i + 1]);
            if y_above_ubound < 0.0 && (y_above_lbound < 0.0 || y < exp(-x)) {
                return x + shift;
            }
        }
    }
}

/// Boost `exponential_distribution<double>(lambda)(eng)`.
pub fn exponential(g: &mut Mt19937, lambda: f64) -> f64 {
    unit_exponential(g) / lambda
}

/// `std::abs` on a double.
fn fabs(x: f64) -> f64 {
    crate::limits::abs(x)
}

/// Boost `poisson_distribution<int, double>`: inversion below a mean of 10,
/// PTRD (Hörmann 1993) above.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoissonDistribution {
    mean: f64,
    exp_mean: f64,
    v_r: f64,
    a: f64,
    b: f64,
    smu: f64,
    inv_alpha: f64,
}

impl PoissonDistribution {
    /// Boost's constructor and `init()`. (Boost asserts `mean > 0`; the
    /// Release build does not check.)
    #[must_use]
    pub fn new(mean: f64) -> Self {
        let mut d = Self { mean, exp_mean: 0.0, v_r: 0.0, a: 0.0, b: 0.0, smu: 0.0, inv_alpha: 0.0 };
        if d.use_inversion() {
            d.exp_mean = exp(-mean);
        } else {
            d.smu = Real::sqrt(mean);
            d.b = 0.931 + 2.53 * d.smu;
            d.a = -0.059 + 0.02483 * d.b;
            d.inv_alpha = 1.1239 + 1.1328 / (d.b - 3.4);
            d.v_r = 0.9277 - 3.6224 / (d.b - 2.0);
        }
        d
    }

    /// The mean.
    #[must_use]
    pub fn mean(&self) -> f64 {
        self.mean
    }

    fn use_inversion(&self) -> bool {
        self.mean < 10.0
    }

    /// Boost `operator()(urng)`.
    pub fn sample(&self, g: &mut Mt19937) -> i32 {
        if self.use_inversion() {
            self.invert(g)
        } else {
            self.generate(g)
        }
    }

    fn invert(&self, g: &mut Mt19937) -> i32 {
        let mut p = self.exp_mean;
        let mut x: i32 = 0;
        let mut u = uniform_01(g);
        while u > p {
            u -= p;
            x += 1;
            p = self.mean * p / f64::from(x);
        }
        x
    }

    #[allow(clippy::cast_possible_truncation)]
    fn generate(&self, g: &mut Mt19937) -> i32 {
        loop {
            let mut u;
            let mut v = uniform_01(g);
            if v <= 0.86 * self.v_r {
                u = v / self.v_r - 0.43;
                return Real::floor((2.0 * self.a / (0.5 - fabs(u)) + self.b) * u + self.mean + 0.445) as i32;
            }
            if v >= self.v_r {
                u = uniform_01(g) - 0.5;
            } else {
                u = v / self.v_r - 0.93;
                u = (if u < 0.0 { -0.5 } else { 0.5 }) - u;
                v = uniform_01(g) * self.v_r;
            }
            let us = 0.5 - fabs(u);
            if us < 0.013 && v > us {
                continue;
            }
            let k = Real::floor((2.0 * self.a / us + self.b) * u + self.mean + 0.445);
            v = v * self.inv_alpha / (self.a / (us * us) + self.b);
            let log_sqrt_2pi = 0.918_938_533_204_672_67;
            if k >= 10.0 {
                if ln(v * self.smu)
                    <= (k + 0.5) * ln(self.mean / k) - self.mean - log_sqrt_2pi + k
                        - (1.0 / 12.0 - (1.0 / 360.0 - 1.0 / (1260.0 * k * k)) / (k * k)) / k
                {
                    return k as i32;
                }
            } else if k >= 0.0 && ln(v) <= k * ln(self.mean) - self.mean - POISSON_LOG_FACTORIAL[k as usize] {
                return k as i32;
            }
        }
    }
}

/// Boost `binomial_distribution<int, double>`: inversion when
/// `m = int((t+1) p') < 11`, BTRD (Hörmann 1993) otherwise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BinomialDistribution {
    t: i32,
    p: f64,
    m: i32,
    q_n: f64,
    r: f64,
    nr: f64,
    npq: f64,
    b: f64,
    a: f64,
    c: f64,
    alpha: f64,
    v_r: f64,
    u_rv_r: f64,
}

impl BinomialDistribution {
    /// Boost's constructor and `init()`.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn new(t: i32, p: f64) -> Self {
        let pp = if 0.5 < p { 1.0 - p } else { p };
        let m = (f64::from(t + 1) * pp) as i32;
        let mut d = Self {
            t,
            p,
            m,
            q_n: 0.0,
            r: 0.0,
            nr: 0.0,
            npq: 0.0,
            b: 0.0,
            a: 0.0,
            c: 0.0,
            alpha: 0.0,
            v_r: 0.0,
            u_rv_r: 0.0,
        };
        if d.use_inversion() {
            d.q_n = powf(1.0 - pp, f64::from(t));
        } else {
            d.r = pp / (1.0 - pp);
            d.nr = f64::from(t + 1) * d.r;
            d.npq = f64::from(t) * pp * (1.0 - pp);
            let sqrt_npq = Real::sqrt(d.npq);
            d.b = 1.15 + 2.53 * sqrt_npq;
            d.a = -0.0873 + 0.0248 * d.b + 0.01 * pp;
            d.c = f64::from(t) * pp + 0.5;
            d.alpha = (2.83 + 5.1 / d.b) * sqrt_npq;
            d.v_r = 0.92 - 4.2 / d.b;
            d.u_rv_r = 0.86 * d.v_r;
        }
        d
    }

    fn use_inversion(&self) -> bool {
        self.m < 11
    }

    /// Boost `operator()(urng)`.
    pub fn sample(&self, g: &mut Mt19937) -> i32 {
        if self.use_inversion() {
            if 0.5 < self.p {
                self.t - self.invert(self.t, 1.0 - self.p, g)
            } else {
                self.invert(self.t, self.p, g)
            }
        } else if 0.5 < self.p {
            self.t - self.generate(g)
        } else {
            self.generate(g)
        }
    }

    /// Boost `fc`: the Stirling correction to `log(k!)`.
    fn fc(k: i32) -> f64 {
        if k < 10 {
            #[allow(clippy::cast_sign_loss)]
            return BINOMIAL_FC[k as usize];
        }
        let ikp1 = 1.0 / f64::from(k + 1);
        (1.0 / 12.0 - (1.0 / 360.0 - (1.0 / 1260.0) * (ikp1 * ikp1)) * (ikp1 * ikp1)) * ikp1
    }

    fn invert(&self, t: i32, p: f64, g: &mut Mt19937) -> i32 {
        let q = 1.0 - p;
        let s = p / q;
        let a = f64::from(t + 1) * s;
        let mut r = self.q_n;
        let mut u = uniform_01(g);
        let mut x: i32 = 0;
        while u > r {
            u -= r;
            x += 1;
            let r1 = ((a / f64::from(x)) - s) * r;
            if r1 < f64::EPSILON && r1 < r {
                break;
            }
            r = r1;
        }
        x
    }

    #[allow(clippy::cast_possible_truncation)]
    fn generate(&self, g: &mut Mt19937) -> i32 {
        loop {
            let mut u;
            let mut v = uniform_01(g);
            if v <= self.u_rv_r {
                u = v / self.v_r - 0.43;
                return Real::floor((2.0 * self.a / (0.5 - fabs(u)) + self.b) * u + self.c) as i32;
            }
            if v >= self.v_r {
                u = uniform_01(g) - 0.5;
            } else {
                u = v / self.v_r - 0.93;
                u = (if u < 0.0 { -0.5 } else { 0.5 }) - u;
                v = uniform_01(g) * self.v_r;
            }
            let us = 0.5 - fabs(u);
            let k = Real::floor((2.0 * self.a / us + self.b) * u + self.c) as i32;
            if k < 0 || k > self.t {
                continue;
            }
            v = v * self.alpha / (self.a / (us * us) + self.b);
            let km = f64::from((k - self.m).abs());
            if km <= 15.0 {
                let mut f = 1.0;
                if self.m < k {
                    let mut i = self.m;
                    loop {
                        i += 1;
                        f *= self.nr / f64::from(i) - self.r;
                        if i == k {
                            break;
                        }
                    }
                } else if self.m > k {
                    let mut i = k;
                    loop {
                        i += 1;
                        v *= self.nr / f64::from(i) - self.r;
                        if i == self.m {
                            break;
                        }
                    }
                }
                if v <= f {
                    return k;
                }
                continue;
            }
            v = ln(v);
            let rho = (km / self.npq) * (((km / 3.0 + 0.625) * km + 1.0 / 6.0) / self.npq + 0.5);
            let t = -km * km / (2.0 * self.npq);
            if v < t - rho {
                return k;
            }
            if v > t + rho {
                continue;
            }
            let m = self.m;
            let nm = self.t - m + 1;
            let h = (f64::from(m) + 0.5) * ln(f64::from(m + 1) / (self.r * f64::from(nm)))
                + Self::fc(m)
                + Self::fc(self.t - m);
            let nk = self.t - k + 1;
            if v <= h + f64::from(self.t + 1) * ln(f64::from(nm) / f64::from(nk))
                + (f64::from(k) + 0.5) * ln(f64::from(nk) * self.r / f64::from(k + 1))
                - Self::fc(k)
                - Self::fc(self.t - k)
            {
                return k;
            }
        }
    }
}

/// Boost `gamma_distribution<double>(alpha, beta)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GammaDistribution {
    alpha: f64,
    beta: f64,
    p: f64,
}

impl GammaDistribution {
    /// Boost's constructor and `init()`: `p = e / (alpha + e)`.
    #[must_use]
    pub fn new(alpha: f64, beta: f64) -> Self {
        Self { alpha, beta, p: exp(1.0) / (alpha + exp(1.0)) }
    }

    /// Boost `operator()(eng)`.
    pub fn sample(&self, g: &mut Mt19937) -> f64 {
        let alpha = self.alpha;
        if alpha == 1.0 {
            return exponential(g, 1.0) * self.beta;
        }
        if alpha > 1.0 {
            let pi = 3.141_592_653_589_793_238_46_f64;
            loop {
                let y = Real::tan(pi * uniform_01(g));
                let x = Real::sqrt(2.0 * alpha - 1.0) * y + alpha - 1.0;
                if x <= 0.0 {
                    continue;
                }
                if uniform_01(g)
                    > (1.0 + y * y) * exp((alpha - 1.0) * ln(x / (alpha - 1.0)) - Real::sqrt(2.0 * alpha - 1.0) * y)
                {
                    continue;
                }
                return x * self.beta;
            }
        }
        loop {
            let u = uniform_01(g);
            let y = exponential(g, 1.0);
            let (x, q) = if u < self.p {
                let x = exp(-y / alpha);
                (x, self.p * exp(-x))
            } else {
                let x = 1.0 + y;
                (x, self.p + (1.0 - self.p) * powf(x, alpha - 1.0))
            };
            if u >= q {
                continue;
            }
            return x * self.beta;
        }
    }
}

/// Boost `negative_binomial_distribution<int, double>(k, p)`: a gamma–Poisson
/// mixture; the number of failures before the `k`-th success.
pub fn negative_binomial(g: &mut Mt19937, k: i32, p: f64) -> i32 {
    let gamma = GammaDistribution::new(f64::from(k), (1.0 - p) / p);
    let mean = gamma.sample(g);
    PoissonDistribution::new(mean).sample(g)
}

/// C `lrint` in the default rounding mode (ties to even), then the
/// `long -> int` conversion upstream's `return std::lrint(val)` performs.
#[allow(clippy::cast_possible_truncation)]
fn lrint_int(v: f64) -> i32 {
    const TWO52: f64 = 4_503_599_627_370_496.0;
    let a = fabs(v);
    let r = if a < TWO52 { (a + TWO52) - TWO52 } else { a };
    let r = if v < 0.0 { -r } else { r };
    (r as i64) as i32
}

// --------------------------------------------------- RandomNumberGenerator

/// Upstream `RandomNumberGenerator`: the simulation's one `mt19937` and its
/// convenience draws.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RandomNumberGenerator {
    gen: Mt19937,
}

impl RandomNumberGenerator {
    /// A generator in upstream's pre-`Initialize` state: Boost's default
    /// seed 5489.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A generator seeded as `Initialize(si)` with `si.seed == seed`.
    #[must_use]
    pub fn with_seed(seed: u64) -> Self {
        let mut r = Self::new();
        r.initialize(seed);
        r
    }

    /// Upstream `Initialize(SimInfo si)`: `gen_.seed(si.seed)`. `SimInfo::seed`
    /// is `uint64_t` and the engine's `seed` takes `const uint32_t&`, so only
    /// the low 32 bits count. A deck's `<seed>` is an `int`, stored
    /// sign-extended: `-5` seeds with `2^32 - 5`.
    #[allow(clippy::cast_possible_truncation)]
    pub fn initialize(&mut self, seed: u64) {
        self.gen.seed(seed as u32);
    }

    /// The engine.
    pub fn generator(&mut self) -> &mut Mt19937 {
        &mut self.gen
    }

    /// Upstream `random()`: the next raw 32-bit output.
    pub fn random(&mut self) -> u32 {
        self.gen.next_u32()
    }

    /// Upstream `random_01()`: `uniform_01<>`, `[0, 1)`.
    pub fn random_01(&mut self) -> f64 {
        uniform_01(&mut self.gen)
    }

    /// Upstream `random_uniform_int(low, high)`: `uniform_int_distribution`,
    /// **both ends included** (upstream's comment says `[low, high)`; the
    /// code is Boost's closed interval).
    pub fn random_uniform_int(&mut self, low: i32, high: i32) -> i32 {
        generate_uniform_int(&mut self.gen, low, high)
    }

    /// Upstream `random_uniform_real(low, high)`: `[low, high)`.
    pub fn random_uniform_real(&mut self, low: f64, high: f64) -> f64 {
        generate_uniform_real(&mut self.gen, low, high)
    }

    /// Upstream `random_normal_real(mean, std_dev, low, high)`: normal draws,
    /// rejected until inside `[low, high]` (upstream defaults 0 and
    /// `DBL_MAX`).
    pub fn random_normal_real(&mut self, mean: f64, std_dev: f64, low: f64, high: f64) -> f64 {
        let mut val = normal(&mut self.gen, mean, std_dev);
        while val < low || val > high {
            val = normal(&mut self.gen, mean, std_dev);
        }
        val
    }

    /// Upstream `random_normal_int(mean, std_dev, low, high)`: as
    /// [`random_normal_real`](Self::random_normal_real) on `[low, high]`,
    /// then `std::lrint` (ties to even).
    pub fn random_normal_int(&mut self, mean: f64, std_dev: f64, low: i32, high: i32) -> i32 {
        let mut val = normal(&mut self.gen, mean, std_dev);
        while val < f64::from(low) || val > f64::from(high) {
            val = normal(&mut self.gen, mean, std_dev);
        }
        lrint_int(val)
    }

    /// Upstream `makeNormalDist(mean, std_dev, min, max)`: an untruncated
    /// normal on this stream (`min` and `max` are ignored upstream too).
    #[must_use]
    pub fn make_normal_dist(mean: f64, std_dev: f64, _min: f64, _max: f64) -> NormalDist {
        NormalDist { mean, std_dev }
    }
}

/// Upstream `NormalDist`, a `variate_generator` over the shared engine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalDist {
    mean: f64,
    std_dev: f64,
}

impl NormalDist {
    /// One draw (`operator()`).
    pub fn sample(&self, rng: &mut RandomNumberGenerator) -> f64 {
        normal(&mut rng.gen, self.mean, self.std_dev)
    }
}

// ----------------------------------------------------------- the wrappers

/// Upstream's `IntDistribution` hierarchy, as an enum.
///
/// `Fixed` holds an `i64` (upstream `int`) because the buy policy's lengths
/// are carried as `i64` here; every other variant samples upstream's `int`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum IntDist {
    /// `FixedIntDist`: always the same value.
    Fixed(i64),
    /// `UniformIntDist(min, max)`: `[min, max]`.
    Uniform {
        /// Lower bound, included.
        min: i32,
        /// Upper bound, included.
        max: i32,
    },
    /// `NormalIntDist(mean, std_dev, min, max)`: rejection to
    /// `[min, max]`, then `lrint`.
    Normal {
        /// Mean.
        mean: f64,
        /// Standard deviation.
        std_dev: f64,
        /// Lower bound.
        min: i32,
        /// Upper bound.
        max: i32,
    },
    /// `BinomialIntDist(trials, p)`: number of successes.
    Binomial(BinomialDistribution),
    /// `NegativeBinomialIntDist(successes, p)`: Boost's negative binomial,
    /// i.e. the number of **failures** before `successes` successes.
    NegativeBinomial {
        /// Successes wanted.
        successes: i32,
        /// Probability of success.
        p: f64,
    },
    /// `PoissonIntDist(mean)` (with the argument; see the module docs).
    Poisson(PoissonDistribution),
    /// `ExponentialIntDist(lambda)`: the exponential draw converted to `int`
    /// (truncation toward zero).
    Exponential {
        /// Rate.
        lambda: f64,
    },
    /// `BinaryIntDist(p, a, b)`: `a` if a binomial(1, p) draw is nonzero,
    /// else `b`.
    Binary {
        /// The binomial(1, p) it draws.
        dist: BinomialDistribution,
        /// Value on success.
        choice_a: i32,
        /// Value on failure.
        choice_b: i32,
    },
}

impl IntDist {
    /// `UniformIntDist(min, max)` (no checks upstream).
    #[must_use]
    pub fn uniform(min: i32, max: i32) -> Self {
        Self::Uniform { min, max }
    }

    /// `NormalIntDist(mean, std_dev, min, max)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] when `min == max`, as upstream.
    pub fn normal(mean: f64, std_dev: f64, min: i32, max: i32) -> Result<Self> {
        if min == max {
            return Err(CyclusError::Value(
                "Min and max cannot be equal for a normal distribution. Either use FixedIntDist or change the min/max.",
            ));
        }
        Ok(Self::Normal { mean, std_dev, min, max })
    }

    /// `BinomialIntDist(trials, p)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for `trials < 1` or `p` outside `[0, 1]`.
    pub fn binomial(trials: i32, p: f64) -> Result<Self> {
        if trials < 1 {
            return Err(CyclusError::Value("Max must be positive and greater than zero"));
        }
        if p > 1.0 || p < 0.0 {
            return Err(CyclusError::Value("Probability must be between zero and one"));
        }
        Ok(Self::Binomial(BinomialDistribution::new(trials, p)))
    }

    /// `NegativeBinomialIntDist(successes, p)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for `successes < 1` or `p` outside `[0, 1]`.
    pub fn negative_binomial(successes: i32, p: f64) -> Result<Self> {
        if successes < 1 {
            return Err(CyclusError::Value("Successes must be positive and greater than zero"));
        }
        if p > 1.0 || p < 0.0 {
            return Err(CyclusError::Value("Probability must be between zero and one"));
        }
        Ok(Self::NegativeBinomial { successes, p })
    }

    /// `PoissonIntDist(mean)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a negative mean (upstream's check, which
    /// upstream applies to its uninitialised field).
    pub fn poisson(mean: f64) -> Result<Self> {
        if mean < 0.0 {
            return Err(CyclusError::Value("Mean must be positive"));
        }
        Ok(Self::Poisson(PoissonDistribution::new(mean)))
    }

    /// `ExponentialIntDist(lambda)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a negative `lambda`.
    pub fn exponential(lambda: f64) -> Result<Self> {
        if lambda < 0.0 {
            return Err(CyclusError::Value("Lambda must be positive"));
        }
        Ok(Self::Exponential { lambda })
    }

    /// `BinaryIntDist(p, choice_a, choice_b)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a negative `p` (upstream checks only that).
    pub fn binary(p: f64, choice_a: i32, choice_b: i32) -> Result<Self> {
        if p < 0.0 {
            return Err(CyclusError::Value("Probability of choice A must be positive"));
        }
        Ok(Self::Binary { dist: BinomialDistribution::new(1, p), choice_a, choice_b })
    }

    /// Upstream `sample()`, drawing from `rng` where the distribution is
    /// random.
    #[allow(clippy::cast_possible_truncation)]
    pub fn sample(&self, rng: &mut RandomNumberGenerator) -> i64 {
        let g = &mut rng.gen;
        match self {
            Self::Fixed(v) => *v,
            Self::Uniform { min, max } => i64::from(generate_uniform_int(g, *min, *max)),
            Self::Normal { mean, std_dev, min, max } => {
                let mut val = normal(g, *mean, *std_dev);
                while val < f64::from(*min) || val > f64::from(*max) {
                    val = normal(g, *mean, *std_dev);
                }
                i64::from(lrint_int(val))
            }
            Self::Binomial(d) => i64::from(d.sample(g)),
            Self::NegativeBinomial { successes, p } => i64::from(negative_binomial(g, *successes, *p)),
            Self::Poisson(d) => i64::from(d.sample(g)),
            Self::Exponential { lambda } => i64::from(exponential(g, *lambda) as i32),
            Self::Binary { dist, choice_a, choice_b } => {
                if dist.sample(g) != 0 {
                    i64::from(*choice_a)
                } else {
                    i64::from(*choice_b)
                }
            }
        }
    }

    /// Upstream `max()` where the class has one (`UniformIntDist`,
    /// `NormalIntDist`); `None` otherwise.
    #[must_use]
    pub fn max(&self) -> Option<i64> {
        match self {
            Self::Uniform { max, .. } | Self::Normal { max, .. } => Some(i64::from(*max)),
            Self::Fixed(_)
            | Self::Binomial(_)
            | Self::NegativeBinomial { .. }
            | Self::Poisson(_)
            | Self::Exponential { .. }
            | Self::Binary { .. } => None,
        }
    }

    /// Upstream `BinomialIntDist::p()` / `NegativeBinomialIntDist::p()`,
    /// which return `int`: the probability truncated (0 unless `p == 1`).
    /// A preserved upstream quirk. `None` for the other variants.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn p_truncated(&self) -> Option<i32> {
        match self {
            Self::Binomial(d) => Some(d.p as i32),
            Self::NegativeBinomial { p, .. } => Some(*p as i32),
            Self::Fixed(_)
            | Self::Uniform { .. }
            | Self::Normal { .. }
            | Self::Poisson(_)
            | Self::Exponential { .. }
            | Self::Binary { .. } => None,
        }
    }
}

/// Upstream's `DoubleDistribution` hierarchy, as an enum.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DoubleDist {
    /// `FixedDoubleDist`: always the same value.
    Fixed(f64),
    /// `UniformDoubleDist(min, max)`: `[min, max)`.
    Uniform {
        /// Lower bound.
        min: f64,
        /// Upper bound (excluded).
        max: f64,
    },
    /// `NormalDoubleDist(mean, std_dev, min, max)`: rejection to
    /// `[min, max]`.
    Normal {
        /// Mean.
        mean: f64,
        /// Standard deviation.
        std_dev: f64,
        /// Lower bound.
        min: f64,
        /// Upper bound.
        max: f64,
    },
    /// `PoissonDoubleDist(mean)` — abstract upstream (see module docs).
    Poisson(PoissonDistribution),
    /// `ExponentialDoubleDist(lambda)` — abstract upstream.
    Exponential {
        /// Rate.
        lambda: f64,
    },
    /// `BinaryDoubleDist(p, a, b)` — abstract upstream.
    Binary {
        /// The binomial(1, p) it draws.
        dist: BinomialDistribution,
        /// Value on success.
        choice_a: f64,
        /// Value on failure.
        choice_b: f64,
    },
}

impl DoubleDist {
    /// `UniformDoubleDist(min, max)` (upstream defaults 0 and 1).
    #[must_use]
    pub fn uniform(min: f64, max: f64) -> Self {
        Self::Uniform { min, max }
    }

    /// `NormalDoubleDist(mean, std_dev, min, max)` (upstream defaults 0, 1).
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] when `min == max`, as upstream.
    pub fn normal(mean: f64, std_dev: f64, min: f64, max: f64) -> Result<Self> {
        if min == max {
            return Err(CyclusError::Value(
                "Min and max cannot be equal for a normal distribution. Either use FixedDoubleDist or change the min/max.",
            ));
        }
        Ok(Self::Normal { mean, std_dev, min, max })
    }

    /// `PoissonDoubleDist(mean)`, with the argument.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a negative mean.
    pub fn poisson(mean: f64) -> Result<Self> {
        if mean < 0.0 {
            return Err(CyclusError::Value("Mean must be positive"));
        }
        Ok(Self::Poisson(PoissonDistribution::new(mean)))
    }

    /// `ExponentialDoubleDist(lambda)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a negative `lambda`.
    pub fn exponential(lambda: f64) -> Result<Self> {
        if lambda < 0.0 {
            return Err(CyclusError::Value("Lambda must be positive"));
        }
        Ok(Self::Exponential { lambda })
    }

    /// `BinaryDoubleDist(p, choice_a, choice_b)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for a negative `p`.
    pub fn binary(p: f64, choice_a: f64, choice_b: f64) -> Result<Self> {
        if p < 0.0 {
            return Err(CyclusError::Value("Probability of choice A must be positive"));
        }
        Ok(Self::Binary { dist: BinomialDistribution::new(1, p), choice_a, choice_b })
    }

    /// Upstream `sample()`.
    pub fn sample(&self, rng: &mut RandomNumberGenerator) -> f64 {
        let g = &mut rng.gen;
        match self {
            Self::Fixed(v) => *v,
            Self::Uniform { min, max } => generate_uniform_real(g, *min, *max),
            Self::Normal { mean, std_dev, min, max } => {
                let mut val = normal(g, *mean, *std_dev);
                while val < *min || val > *max {
                    val = normal(g, *mean, *std_dev);
                }
                val
            }
            Self::Poisson(d) => f64::from(d.sample(g)),
            Self::Exponential { lambda } => exponential(g, *lambda),
            Self::Binary { dist, choice_a, choice_b } => {
                if dist.sample(g) != 0 {
                    *choice_a
                } else {
                    *choice_b
                }
            }
        }
    }

    /// Upstream `max()`: the value, the uniform's upper bound, the normal's
    /// truncation maximum.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for `Poisson`, `Exponential` and `Binary`, whose
    /// upstream classes declare no `max()` and so cannot exist.
    pub fn max(&self) -> Result<f64> {
        match self {
            Self::Fixed(v) => Ok(*v),
            Self::Uniform { max, .. } | Self::Normal { max, .. } => Ok(*max),
            Self::Poisson(_) | Self::Exponential { .. } | Self::Binary { .. } => Err(CyclusError::Value(
                "upstream's Poisson/Exponential/Binary double distributions declare no max() (abstract classes)",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference mt19937 check value (C++11 [rand.predef]: the 10000th
    /// output of a default-constructed `mt19937` is 4123659995).
    #[test]
    fn mt19937_ten_thousandth_output() {
        let mut g = Mt19937::default();
        let mut v = 0;
        for _ in 0..10_000 {
            v = g.next_u32();
        }
        assert_eq!(v, 4_123_659_995);
    }

    #[test]
    fn the_wrapper_forwards_to_its_engine() {
        let mut a = RandomNumberGenerator::with_seed(7);
        let mut b = Mt19937::new(7);
        assert_eq!(a.generator().next_u32(), b.next_u32());
        assert_eq!(a.random(), b.next_u32());
        assert_eq!(PoissonDistribution::new(2.5).mean(), 2.5);
        // Seeding takes the low 32 bits of SimInfo's u64 seed.
        assert_eq!(RandomNumberGenerator::with_seed((1_u64 << 32) + 7), RandomNumberGenerator::with_seed(7));
    }

    #[test]
    fn lrint_ties_to_even() {
        assert_eq!(lrint_int(2.5), 2);
        assert_eq!(lrint_int(3.5), 4);
        assert_eq!(lrint_int(-2.5), -2);
        assert_eq!(lrint_int(-0.4), 0);
        assert_eq!(lrint_int(1e10), 1_410_065_408); // long 1e10 -> int wraps
    }

    #[test]
    fn constructors_check_as_upstream() {
        assert!(IntDist::normal(1.0, 1.0, 2, 2).is_err());
        assert!(IntDist::binomial(0, 0.5).is_err());
        assert!(IntDist::binomial(3, 1.5).is_err());
        assert!(IntDist::negative_binomial(1, -0.1).is_err());
        assert!(IntDist::exponential(-1.0).is_err());
        assert!(IntDist::poisson(-1.0).is_err());
        assert!(IntDist::binary(-0.1, 1, 2).is_err());
        assert!(DoubleDist::normal(0.0, 1.0, 1.0, 1.0).is_err());
        assert!(DoubleDist::poisson(-1.0).is_err());
        assert!(DoubleDist::exponential(-1.0).is_err());
        assert!(DoubleDist::binary(-1.0, 0.0, 1.0).is_err());
        assert!(DoubleDist::exponential(1.0).is_ok_and(|d| d.max().is_err()));
        assert_eq!(IntDist::uniform(1, 4).max(), Some(4));
        assert!(IntDist::binomial(3, 1.0).is_ok_and(|d| d.p_truncated() == Some(1)));
        assert_eq!(RandomNumberGenerator::make_normal_dist(1.0, 0.0, 0.0, 0.0).sample(&mut RandomNumberGenerator::new()), 1.0);
    }
}
