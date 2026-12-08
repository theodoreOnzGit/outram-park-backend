// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>
//   Upstream file:    src/cyc_limits.h.in
//   Upstream commit:  d4faab7ce0566ccb8febfcf50915cdeedee59db0
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, GPL-3.0-only. Relicensing is ONE-WAY.

//! Floating-point tolerances, translated from `cyc_limits.h.in`.
//!
//! # Why these are constants here and mutable globals upstream
//!
//! Upstream declares `extern double cy_eps` and `extern double cy_eps_rsrc` —
//! process-global mutable state, settable from the Python bindings at run
//! time. That does not survive the translation for two reasons, and the
//! difference is worth stating because it is a genuine behavioural change:
//!
//!  1. A mutable global would need a `static mut` or a lock, and in `no_std`
//!     there is no `OnceLock` to reach for.
//!  2. A tolerance that can change underneath a running simulation makes two
//!     runs of the same input irreproducible, which defeats the point of
//!     building this on PETIR's bit-identical arithmetic in the first place.
//!
//! The values are upstream's compiled-in defaults, taken from
//! `CMakeLists.txt`'s `CY_NEAR_ZERO`/`cy_eps` initialisation. A caller who
//! needs a different tolerance passes it explicitly — every function in this
//! crate that compares against a tolerance takes it as an argument, and these
//! constants are what the convenience wrappers supply.

use crate::error::{CyclusError, Result};

/// Generic epsilon. Upstream `cyclus::eps()`, default `1e-6`.
///
/// Used for comparing dimensionless quantities — preferences, capacities,
/// exchange-graph flows.
pub const EPS: f64 = 1e-6;

/// Resource epsilon. Upstream `cyclus::eps_rsrc()`, default `1e-6` kg.
///
/// Used for comparing resource quantities in kilograms. It is a separate
/// constant from [`EPS`] upstream — and stays separate here — because the two
/// are dimensionally different things that merely happen to share a value, and
/// collapsing them would hide that from anyone who later wants to tighten one.
pub const EPS_RSRC: f64 = 1e-6;

/// Distance in ULPs within which two floats count as equal.
///
/// Upstream `float_ulp_eq = 2`. This governs the exclusive-order arithmetic in
/// the exchange solver, where upstream's comment is emphatic that the careful
/// float comparison "is vital for preventing false positive constraint
/// violations w.r.t. exclusivity-related capacity". See
/// [`float_distance`](crate::limits::float_distance).
pub const FLOAT_ULP_EQ: f64 = 2.0;

/// Maximum value for a function modifier (upstream `kModifierLimit`, `1e10`).
pub const MODIFIER_LIMIT: f64 = 1e10;

/// Upstream `CY_LARGE_INT`. A stand-in for "unbounded" in integer-valued
/// capacities; upstream sets it from CMake to the largest `int` it can use
/// without overflow in downstream arithmetic.
pub const CY_LARGE_INT: i32 = i32::MAX;

/// Upstream `CY_LARGE_DOUBLE`. A stand-in for "unbounded" in real-valued
/// capacities.
///
/// Note that upstream's greedy solver *also* compares group capacities against
/// `std::numeric_limits<double>::max()` directly, as its special case for an
/// unlimited capacity. [`UNLIMITED`] is that value; the two are deliberately
/// distinct and must not be merged.
pub const CY_LARGE_DOUBLE: f64 = 1e299;

/// Upstream `CY_NEAR_ZERO`.
pub const CY_NEAR_ZERO: f64 = 1e-8;

/// The sentinel an exchange capacity carries to mean "unbounded".
///
/// This is `std::numeric_limits<double>::max()`, which the greedy solver tests
/// for by exact equality in both [`capacity`](crate::exchange::greedy) and its
/// capacity-update step. Exact-equality comparison of a float is normally a
/// defect; here it is upstream's deliberate sentinel protocol and is preserved
/// as such.
pub const UNLIMITED: f64 = f64::MAX;

/// Absolute value, `no_std`-safe.
///
/// `f64::abs` is a `std`-only inherent method. Rather than depend on `libm`
/// directly for one sign flip, this does it arithmetically.
#[inline]
#[must_use]
pub fn abs(x: f64) -> f64 {
    if x < 0.0 {
        -x
    } else {
        x
    }
}

/// Returns `true` if `d` is less than `-EPS`. Upstream `cyclus::IsNegative`.
///
/// Note this is *not* `d < 0.0`: a value in `(-EPS, 0)` is treated as zero,
/// which is what lets the resource layer tolerate the rounding that
/// accumulates over a long simulation without reporting a negative inventory.
#[inline]
#[must_use]
pub fn is_negative(d: f64) -> bool {
    d < -EPS
}

/// Returns `true` if `d1` and `d2` are within [`EPS`]. Upstream
/// `cyclus::AlmostEq`.
#[inline]
#[must_use]
pub fn almost_eq(d1: f64, d2: f64) -> bool {
    abs(d1 - d2) < EPS
}

/// The number of representable `f64` values between `a` and `b`, signed.
///
/// This is the translation of `boost::math::float_distance`, which upstream
/// uses in exactly two places — [`Arc`](crate::exchange::graph::Arc)
/// construction and the greedy solver's exclusive-order adjustment — and
/// nowhere else. Boost is not available here and pulling in a floating-point
/// utility crate for one function would be a heavier dependency than the
/// function.
///
/// # How it works
///
/// ~~IEEE-754 binary64 is ordered such that, for two finite values of the same
/// sign, reinterpreting the bit patterns as `i64` and subtracting gives
/// exactly the count of representable values between them. Values of opposite
/// sign are handled by mapping each to a monotone key first. Boost documents
/// the same construction.~~
/// **CORRECTED 2026-12-01** (exchange differential against libcyclus d4faab7
/// with Boost 1.85): Boost does *not* subtract bit patterns. It splits the
/// distance at zero (`2 + d(dmin, b) + d(dmin, a)` across a sign change) and
/// at binade boundaries (`d(2^k, b) + n * 2^52 + d(a, 2^m)`), and adds the
/// exact partial counts in `double`, so a distance above 2^53 is rounded once
/// per addition. The bit-pattern version disagreed with it in the last bit on
/// such distances and overflowed `i64` (a panic under release overflow
/// checks) from `(-1.0, 4.0)` on. Finite arguments now follow Boost's
/// algorithm step for step (`boost_distance`); 8304 finite pairs agree bit
/// for bit. Bit-pattern subtraction survives, in `i128`, only for an infinite
/// argument, where Boost has no value.
///
/// # Returns
///
/// `b - a` measured in ULPs, positive when `b > a`. Returns `0.0` when either
/// argument is NaN~~, which matches how the two call sites behave: a NaN
/// quantity there is already a bug upstream of this comparison, and returning
/// `0` makes it surface as a rejected match rather than a panic~~.
/// **CORRECTED 2026-12-01** (exchange differential): Boost does not return
/// for a NaN or an infinite argument, it throws `std::domain_error`; this
/// port returns a number there instead (`0.0` for NaN). A `0.0` distance is
/// read by both call sites as *equal*, so it would *accept* an exclusive
/// match, not reject it. Neither call site can be handed a NaN by the greedy
/// solver: `std::min(remain, NaN)` (here `min2`) yields `remain`.
///
/// # Examples
///
/// ```
/// use kaki_bukit::limits::float_distance;
///
/// assert_eq!(float_distance(1.0, 1.0), 0.0);
/// assert_eq!(float_distance(1.0, f64::from_bits(1.0f64.to_bits() + 1)), 1.0);
/// assert_eq!(float_distance(f64::from_bits(1.0f64.to_bits() + 1), 1.0), -1.0);
/// ```
#[must_use]
pub fn float_distance(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return 0.0;
    }
    if !a.is_finite() || !b.is_finite() {
        // Boost throws `domain_error` here; there is no upstream value to
        // reproduce, so the monotone-key count is returned (see Returns).
        return key_distance(a, b);
    }
    boost_distance(a, b)
}

/// [`float_distance`] with Boost's error handling: a NaN or infinite
/// argument is an error, as `boost::math::float_distance` raises
/// `std::domain_error` for it (default policy) and the exception propagates
/// out of upstream's caller. Used where upstream calls `float_distance` on a
/// value that can be non-finite (the greedy solver's exclusivity
/// adjustment).
///
/// # Errors
///
/// [`CyclusError::Value`] if `a` or `b` is not finite.
pub fn float_distance_checked(a: f64, b: f64) -> Result<f64> {
    if a.is_finite() && b.is_finite() {
        Ok(boost_distance(a, b))
    } else {
        Err(CyclusError::Value(
            "float_distance: argument must be finite (Boost raises domain_error)",
        ))
    }
}

/// Monotone-key distance, used only for an infinite argument, where Boost
/// has no value. The keys are i64 but their difference can reach ~2^64, so
/// it is taken in i128 (in i64 it overflowed already at `(-1.0, 4.0)` and
/// panicked under the release profile's overflow checks; found by the
/// exchange differential, 2026-12-01).
fn key_distance(a: f64, b: f64) -> f64 {
    fn key(x: f64) -> i128 {
        let bits = x.to_bits() as i64;
        if bits < 0 {
            i128::from(i64::MIN) - i128::from(bits)
        } else {
            i128::from(bits)
        }
    }
    (key(b) - key(a)) as f64
}

/// `boost::math::detail::float_distance_imp` (Boost 1.85, `next.hpp`, the
/// radix-2 overload), for finite `a`, `b`, translated step for step so that
/// the result is bit-identical to Boost's, rounding included.
///
/// Boost's partial distances are exact integers, but it adds them in
/// `double`, so a distance beyond 2^53 is rounded once per addition, in
/// Boost's order. An earlier version of this port subtracted bit patterns
/// in one go, which is the exact count rounded once, and differed from
/// Boost in the last bit on such distances (and overflowed `i64`); the
/// greedy solver only ever compares the result with ±2, where both agree.
fn boost_distance(a: f64, b: f64) -> f64 {
    let dmin = f64::from_bits(1); // denorm_min: this target has denormals
    if a > b {
        return -boost_distance(b, a);
    }
    if a == b {
        return 0.0;
    }
    if a == 0.0 {
        let s = if b < 0.0 { -dmin } else { dmin };
        return 1.0 + abs(boost_distance(s, b));
    }
    if b == 0.0 {
        let s = if a < 0.0 { -dmin } else { dmin };
        return 1.0 + abs(boost_distance(s, a));
    }
    if (a < 0.0) != (b < 0.0) {
        let sb = if b < 0.0 { -dmin } else { dmin };
        let sa = if a < 0.0 { -dmin } else { dmin };
        return 2.0 + abs(boost_distance(sb, b)) + abs(boost_distance(sa, a));
    }
    if a < 0.0 {
        return boost_distance(-b, -a);
    }
    // 0 < a < b. `upper` is 2^expon with expon from frexp(a), or from
    // frexp(DBL_MIN) when a is subnormal; as a biased exponent that is
    // E(a) + 1, or 2 for a subnormal. In the top binade it is 2^1024 = inf,
    // whose bit pattern still compares above every finite `b`.
    let ab = a.to_bits();
    let bb = b.to_bits();
    let ea = ab >> 52;
    let up_e = if ea == 0 { 2 } else { ea + 1 };
    let upper_bits = up_e << 52;
    let mut result = 0.0;
    if bb > upper_bits {
        // float_distance(upper2, b): within b's binade, exact.
        let eb = bb >> 52;
        result = (bb - (eb << 52)) as f64;
        // (expon2 - expon - 1) * 2^52: whole binades in between.
        result += ((eb - up_e) as f64) * 4_503_599_627_370_496.0;
    }
    // ldexp(x, expon) + ldexp(y, expon): the exact count from a to
    // min(upper, b), below 2^53 and so exact as a double.
    let low_end = if upper_bits < bb { upper_bits } else { bb };
    result += (low_end - ab) as f64;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_negative_tolerates_epsilon_sized_rounding() {
        assert!(!is_negative(-EPS / 2.0));
        assert!(is_negative(-EPS * 2.0));
        assert!(!is_negative(0.0));
        assert!(!is_negative(1.0));
    }

    #[test]
    fn float_distance_counts_representable_values() {
        assert_eq!(float_distance(1.0, 1.0), 0.0);
        let next = f64::from_bits(1.0f64.to_bits() + 1);
        assert_eq!(float_distance(1.0, next), 1.0);
        assert_eq!(float_distance(next, 1.0), -1.0);
    }

    #[test]
    fn float_distance_crosses_zero_symmetrically() {
        // +0.0 and -0.0 are distinct bit patterns but adjacent in the ordering.
        assert_eq!(float_distance(-0.0, 0.0), 0.0);
        let tiny = f64::from_bits(1); // smallest positive subnormal
        assert_eq!(float_distance(-tiny, tiny), 2.0);
    }

    #[test]
    fn float_distance_is_zero_for_nan() {
        assert_eq!(float_distance(f64::NAN, 1.0), 0.0);
        assert_eq!(float_distance(1.0, f64::NAN), 0.0);
    }

    /// Opposite signs at magnitude >= 1 used to overflow `i64` (a panic under
    /// release overflow checks). `(-1.0, 4.0)` is exactly 2^63 apart; the
    /// second value is Boost 1.85's own result (exchange differential,
    /// `out.txt`), one ULP of 2^63 away from the exact count because Boost
    /// rounds after each partial sum.
    #[test]
    fn float_distance_follows_boost_across_zero_without_overflow() {
        assert_eq!(float_distance(-1.0, 4.0), 9_223_372_036_854_775_808.0);
        assert_eq!(float_distance(4.0, -1.0), -9_223_372_036_854_775_808.0);
        assert_eq!(float_distance(1.0, -1e-6), -9.124511611908125e18);
    }

    #[test]
    fn float_distance_checked_rejects_what_boost_throws_on() {
        for (a, b) in [(f64::INFINITY, 1.0), (1.0, f64::NEG_INFINITY), (f64::NAN, 1.0)] {
            match float_distance_checked(a, b) {
                Err(CyclusError::Value(_)) => {}
                other => panic!("({a}, {b}) must be a Value error, got {other:?}"),
            }
        }
        match float_distance_checked(1.0, 1.0) {
            Ok(d) => assert_eq!(d, 0.0),
            Err(e) => panic!("finite arguments must not error: {e:?}"),
        }
    }

    #[test]
    fn almost_eq_matches_upstream_tolerance() {
        assert!(almost_eq(1.0, 1.0 + EPS / 2.0));
        assert!(!almost_eq(1.0, 1.0 + EPS * 2.0));
    }
}
