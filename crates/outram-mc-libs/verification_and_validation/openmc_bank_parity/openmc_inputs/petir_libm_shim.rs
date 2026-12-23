// SPDX-License-Identifier: AGPL-3.0-only
//! Test-only `LD_PRELOAD` library: OpenMC's `cos`, `sin`, `exp`, `log`, `pow` (and
//! the rest it imports) answered by PETIR, so a comparison with this workspace
//! holds the maths library fixed (gh:#2150). Build it as a `cdylib` depending
//! only on `petir` (its own `[workspace]`), then run the `dump_*.py` scripts
//! with `LD_PRELOAD=<the .so>`. It is not part of this workspace's build.

use petir::mathf::RealMath;
#[no_mangle] pub extern "C" fn cos(x: f64) -> f64 { x.r_cos() }
#[no_mangle] pub extern "C" fn sin(x: f64) -> f64 { x.r_sin() }
#[no_mangle] pub unsafe extern "C" fn sincos(x: f64, s: *mut f64, c: *mut f64) { *s = x.r_sin(); *c = x.r_cos(); }
#[no_mangle] pub extern "C" fn exp(x: f64) -> f64 { x.r_exp() }
#[no_mangle] pub extern "C" fn log(x: f64) -> f64 { x.r_ln() }
#[no_mangle] pub extern "C" fn pow(x: f64, y: f64) -> f64 { x.r_powf(y) }
#[no_mangle] pub extern "C" fn acos(x: f64) -> f64 { x.r_acos() }
#[no_mangle] pub extern "C" fn atan(x: f64) -> f64 { x.r_atan() }
#[no_mangle] pub extern "C" fn tan(x: f64) -> f64 { x.r_tan() }
#[no_mangle] pub extern "C" fn cbrt(x: f64) -> f64 { x.r_cbrt() }
#[no_mangle] pub extern "C" fn hypot(x: f64, y: f64) -> f64 { x.r_hypot(y) }
// Added 2026-12-23 (gh:#2197): the rest of libopenmc's inexact maths imports.
#[no_mangle] pub extern "C" fn atan2(y: f64, x: f64) -> f64 { y.r_atan2(x) }
#[no_mangle] pub extern "C" fn sinh(x: f64) -> f64 { x.r_sinh() }
#[no_mangle] pub extern "C" fn cosh(x: f64) -> f64 { x.r_cosh() }
#[no_mangle] pub extern "C" fn expm1(x: f64) -> f64 { x.r_exp_m1() }
#[no_mangle] pub extern "C" fn log1p(x: f64) -> f64 { x.r_ln_1p() }
#[no_mangle] pub extern "C" fn log2(x: f64) -> f64 { x.r_log2() }
#[no_mangle] pub extern "C" fn erf(x: f64) -> f64 { petir::specfunc::erf::erf(x) }
#[no_mangle] pub extern "C" fn erfc(x: f64) -> f64 { petir::specfunc::erf::erfc(x) }
#[no_mangle] pub extern "C" fn lgamma(x: f64) -> f64 { petir::specfunc::gamma::ln_gamma(x) }
#[no_mangle] pub extern "C" fn tgamma(x: f64) -> f64 { petir::specfunc::gamma::gamma(x) }
