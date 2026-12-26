// SPDX-License-Identifier: AGPL-3.0-only

//! **What the PETIR libm shim changes in OpenMC, function by function**
//! (gh:#2234).
//!
//! OutramMC is compared bit for bit with OpenMC run with
//! `libpetir_libm_shim.so` preloaded. The shim
//! (`reference-data/ace/openmc-bit-parity/shim/src/lib.rs`) forwards 21 C
//! maths functions to PETIR and exports nothing else. That comparison is only
//! worth something if those functions are the same functions to within
//! round-off. This checks it.
//!
//! **Methodology.** Each function the shim replaces is evaluated at 200 000
//! pseudo-random arguments (fixed seed) over ranges a transport run uses,
//! through the PETIR call the shim makes and through the platform libm, and
//! the distance in units in the last place is counted. `sincos` is `sin` and
//! `cos`. Gate: each function's worst distance is at most [`MEASURED_ULP`]'s
//! entry for it. Linux x86-64 glibc only: that is the libm stock OpenMC links
//! against.
//!
//! **Results (2026-12-26, glibc, 4-core Intel Xeon @ 2.10 GHz).** `log` and
//! `cbrt` are bit-identical; `sinh`, `cosh` are within 2 ulp; `erfc`,
//! `lgamma` within 4; `tgamma` within 8; every other function within 1 ulp.
//! So the shim swaps each function for one that differs in the last bits and
//! nowhere else. [`MEASURED_ULP`] holds the measured values themselves, so a
//! gap that widens fails.
//!
//! What those last bits do to a whole calculation is measured in
//! `outram-mc-libs/tests/openmc_deplete_with_transport.rs`, against OpenMC
//! run with and without the shim.

#![cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]

use petir::mathf::RealMath;

const N: usize = 200_000;
/// Worst distance from glibc in ulp, per shimmed function, as measured
/// (module docs).
const MEASURED_ULP: [(&str, u64); 21] = [
    ("cos", 1),
    ("sin", 1),
    ("exp", 1),
    ("log", 0),
    ("acos", 1),
    ("atan", 1),
    ("tan", 1),
    ("cbrt", 0),
    ("sinh", 2),
    ("cosh", 2),
    ("expm1", 1),
    ("log1p", 1),
    ("log2", 1),
    ("erf", 1),
    ("erfc", 4),
    ("lgamma", 4),
    ("tgamma", 8),
    ("exp (decay)", 1),
    ("pow", 1),
    ("atan2", 1),
    ("hypot", 1),
];

fn ulp(a: f64, b: f64) -> u64 {
    let key = |x: f64| {
        let i = x.to_bits() as i64;
        if i < 0 {
            i64::MIN.wrapping_sub(i)
        } else {
            i
        }
    };
    if a == b || (a.is_nan() && b.is_nan()) {
        0
    } else {
        key(a).abs_diff(key(b))
    }
}

struct Stream(u64);
impl Stream {
    fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        lo + (hi - lo) * ((self.0 >> 11) as f64 / (1u64 << 53) as f64)
    }
    /// Log-uniform over `10^lo..10^hi`.
    fn decade(&mut self, lo: f64, hi: f64) -> f64 {
        f64::powf(10.0, self.uniform(lo, hi))
    }
}

#[test]
fn every_shimmed_function_agrees_with_glibc_to_round_off() {
    type Unary = (
        &'static str,
        fn(f64) -> f64,
        fn(f64) -> f64,
        fn(&mut Stream) -> f64,
    );
    let unary: [Unary; 18] = [
        ("cos", |x| x.r_cos(), f64::cos, |s| s.uniform(-10.0, 10.0)),
        ("sin", |x| x.r_sin(), f64::sin, |s| s.uniform(-10.0, 10.0)),
        ("exp", |x| x.r_exp(), f64::exp, |s| s.uniform(-700.0, 30.0)),
        ("log", |x| x.r_ln(), f64::ln, |s| s.decade(-20.0, 20.0)),
        ("acos", |x| x.r_acos(), f64::acos, |s| s.uniform(-1.0, 1.0)),
        (
            "atan",
            |x| x.r_atan(),
            f64::atan,
            |s| s.uniform(-100.0, 100.0),
        ),
        ("tan", |x| x.r_tan(), f64::tan, |s| s.uniform(-1.5, 1.5)),
        ("cbrt", |x| x.r_cbrt(), f64::cbrt, |s| s.decade(-20.0, 20.0)),
        (
            "sinh",
            |x| x.r_sinh(),
            f64::sinh,
            |s| s.uniform(-30.0, 30.0),
        ),
        (
            "cosh",
            |x| x.r_cosh(),
            f64::cosh,
            |s| s.uniform(-30.0, 30.0),
        ),
        (
            "expm1",
            |x| x.r_exp_m1(),
            f64::exp_m1,
            |s| s.uniform(-5.0, 5.0),
        ),
        (
            "log1p",
            |x| x.r_ln_1p(),
            f64::ln_1p,
            |s| s.uniform(-0.99, 10.0),
        ),
        ("log2", |x| x.r_log2(), f64::log2, |s| s.decade(-20.0, 20.0)),
        (
            "erf",
            petir::erf,
            |x| libm_platform::erf(x),
            |s| s.uniform(-6.0, 6.0),
        ),
        (
            "erfc",
            petir::erfc,
            |x| libm_platform::erfc(x),
            |s| s.uniform(-6.0, 26.0),
        ),
        (
            "lgamma",
            petir::lgamma,
            |x| libm_platform::lgamma(x),
            |s| s.uniform(0.01, 100.0),
        ),
        (
            "tgamma",
            petir::tgamma,
            |x| libm_platform::tgamma(x),
            |s| s.uniform(0.01, 100.0),
        ),
        (
            "exp (decay)",
            |x| x.r_exp(),
            f64::exp,
            |s| -s.decade(-12.0, 2.0),
        ),
    ];
    let mut report = Vec::new();
    for (name, ours, theirs, draw) in unary {
        let mut s = Stream(1);
        let (mut worst, mut differ) = (0u64, 0usize);
        for _ in 0..N {
            let x = draw(&mut s);
            let d = ulp(ours(x), theirs(x));
            differ += usize::from(d != 0);
            worst = worst.max(d);
        }
        report.push((name, differ, worst));
    }
    type Binary = (&'static str, fn(f64, f64) -> f64, fn(f64, f64) -> f64);
    let binary: [Binary; 3] = [
        ("pow", |x, y| x.r_powf(y), f64::powf),
        ("atan2", |y, x| y.r_atan2(x), f64::atan2),
        ("hypot", |x, y| x.r_hypot(y), f64::hypot),
    ];
    for (name, ours, theirs) in binary {
        let mut s = Stream(1);
        let (mut worst, mut differ) = (0u64, 0usize);
        for _ in 0..N {
            let (x, y) = if name == "pow" {
                (s.decade(-8.0, 8.0), s.uniform(-8.0, 8.0))
            } else {
                (s.uniform(-100.0, 100.0), s.uniform(-100.0, 100.0))
            };
            let d = ulp(ours(x, y), theirs(x, y));
            differ += usize::from(d != 0);
            worst = worst.max(d);
        }
        report.push((name, differ, worst));
    }
    for (name, differ, worst) in &report {
        println!("{name:12} {differ:>6} of {N} differ, worst {worst} ulp");
    }
    assert_eq!(report.len(), MEASURED_ULP.len());
    for ((name, _, worst), (expected, gate)) in report.iter().zip(MEASURED_ULP) {
        assert_eq!(*name, expected);
        assert!(
            *worst <= gate,
            "{name}: {worst} ulp from glibc, measured {gate}"
        );
    }
}

/// The platform's `erf` family, which `std` does not expose.
mod libm_platform {
    extern "C" {
        #[link_name = "erf"]
        fn c_erf(x: f64) -> f64;
        #[link_name = "erfc"]
        fn c_erfc(x: f64) -> f64;
        #[link_name = "lgamma"]
        fn c_lgamma(x: f64) -> f64;
        #[link_name = "tgamma"]
        fn c_tgamma(x: f64) -> f64;
    }
    // SAFETY: pure C99 maths functions of one `double`.
    pub fn erf(x: f64) -> f64 {
        unsafe { c_erf(x) }
    }
    pub fn erfc(x: f64) -> f64 {
        unsafe { c_erfc(x) }
    }
    pub fn lgamma(x: f64) -> f64 {
        unsafe { c_lgamma(x) }
    }
    pub fn tgamma(x: f64) -> f64 {
        unsafe { c_tgamma(x) }
    }
}
