// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! **Regression check: the agentic copy against the legacy (v0.1.1) ground
//! truth** (gh:#2082, maintainer direction 2026-12-14: "Legacy example on
//! agentic TUAS is acceptable, as long as the tests show no regression").
//!
//! # Methodology
//!
//! The same block is built twice, once from [`crate::legacy`] (v0.1.1, which
//! superposes stored step responses) and once from [`crate::agentic`] (the
//! O(1) zero-order-hold recurrences the public API serves), and both are
//! driven with the same piecewise-constant input at the same times: a unit
//! step, then a ramp of steps, then a sinusoid, over 60 s at a fixed 0.1 s
//! step, and the same signal on an irregular grid (0.05 s to 0.35 s). Each
//! case reports the normwise difference
//! `max_k |y_legacy - y_agentic| / max_k |y_agentic|`.
//!
//! Prediction, written before the first run: round-off agreement (about
//! 1e-13), except where v0.1.1 retires a stored response after twenty time
//! constants, which truncates `exp(-20)` of it, about 2e-9 of that response.
//!
//! # Pass criterion, derived before the gate was set
//!
//! Every v0.1.1 block folds a stored step response into the steady state once
//! its decay exponent passes 20 (`t / tau > 20` in
//! `first_order_transfer_fn.rs:299`, `zeta t / tau > 20` and the two
//! overdamped exponents in `second_order_transfer_fn.rs:332,357`, and the
//! same test in `decaying_sinusoid.rs` and `decaying_exponentials.rs`, all
//! under `legacy/*/stable_transfer_functions/`), dropping the `exp(-20)` of it
//! still decaying; the agentic recurrence keeps it. So the gate is `normwise <= exp(-20)`
//! (2.06e-9), the size of the one truncation v0.1.1 makes by design. It was
//! not chosen from the measured numbers.
//!
//! # Results (2026-12-14, `develop` after `5405f226a`, release build)
//!
//! | case | fixed 0.1 s | irregular |
//! |---|---|---|
//! | alpha PID filtered | 3.03e-12 | 1.45e-12 |
//! | alpha PI | 1.31e-15 | 6.58e-16 |
//! | alpha PD filtered | 1.04e-9 | 6.32e-10 |
//! | alpha first order, zero + 0.3 s dead time | 2.58e-10 | 2.33e-10 |
//! | alpha second order underdamped | ~~1.21e-15~~ 1.41e-15 | 9.05e-16 |
//! | alpha second order overdamped | 5.09e-10 | 5.09e-10 |
//! | beta first order, zero + 0.3 s dead time | 2.58e-10 | 2.33e-10 |
//! | beta second order underdamped | ~~1.21e-15~~ 1.41e-15 | 9.05e-16 |
//!
//! **CORRECTED 2026-12-14:** after the legacy copy's transcendentals were
//! routed through PETIR (maintainer: "i'd rather use the PETIR calls"),
//! the underdamped fixed-grid cases moved from 1.21e-15 to 1.41e-15
//! (round-off: PETIR's `sin`/`cos`/`exp` in place of the platform libm's);
//! every other number is unchanged.
//!
//! Interpretation: the prediction held. Where no stored response reaches the
//! retirement exponent inside the 60 s window, the copies agree to round-off
//! (1e-15 to 3e-12): the underdamped block's `zeta t / tau` reaches only 12,
//! and the PI and PID outputs are dominated by the integral, whose ramp never
//! retires. Where responses do retire (the 0.1 s filter of the derivative,
//! the 2 s first-order block, the overdamped exponents) the difference is
//! 2e-10 to 1e-9, below `exp(-20)`. **No regression**: the agentic copy reproduces
//! the legacy ground truth to within the legacy model's own truncation.

use petir::mathf::RealMath;
use uom::si::f64::{Ratio, Time};
use uom::si::ratio::ratio;
use uom::si::time::second;

/// Unwrap a constructor or step result, naming the case on failure.
fn ok<T, E: core::fmt::Debug>(r: Result<T, E>, what: &str) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("{what}: {e:?}"),
    }
}

/// The input signal at time `t` (seconds): a unit step, a staircase ramp
/// from 20 s, and a sinusoid from 40 s, held between samples.
fn input_at(t: f64) -> f64 {
    if t < 20.0 {
        1.0
    } else if t < 40.0 {
        1.0 + 0.1 * (t - 20.0).floor()
    } else {
        3.0 + (0.5 * (t - 40.0)).r_sin()
    }
}

/// Fixed 0.1 s grid, or an irregular grid cycling through four steps.
fn times(irregular: bool) -> Vec<f64> {
    let steps = [0.05, 0.2, 0.35, 0.1];
    let mut t = 0.0;
    let mut out = Vec::new();
    let mut k = 0usize;
    while t <= 60.0 {
        out.push(t);
        t += if irregular { steps[k % steps.len()] } else { 0.1 };
        k += 1;
    }
    out
}

/// Normwise difference between two output histories.
fn normwise(legacy: &[f64], agentic: &[f64]) -> f64 {
    let mut diff = 0.0_f64;
    let mut scale = 0.0_f64;
    for (a, b) in legacy.iter().zip(agentic.iter()) {
        diff = diff.max((a - b).abs());
        scale = scale.max(b.abs());
    }
    if scale == 0.0 { diff } else { diff / scale }
}

/// Drive a block through `step` at every time on the grid.
fn drive(irregular: bool, mut step: impl FnMut(Ratio, Time) -> Ratio) -> Vec<f64> {
    times(irregular)
        .into_iter()
        .map(|t| {
            let u = Ratio::new::<ratio>(input_at(t));
            step(u, Time::new::<second>(t)).get::<ratio>()
        })
        .collect()
}

/// One case: name, legacy history, agentic history.
type Case = (&'static str, Vec<f64>, Vec<f64>);

fn alpha_cases(irregular: bool) -> Vec<Case> {
    use crate::agentic::alpha_nightly::prelude as new;
    use crate::legacy::alpha_nightly::prelude as old;
    use new::TransferFnTraits as _;
    use old::TransferFnTraits as _;
    let s = Time::new::<second>;
    let r = Ratio::new::<ratio>;
    let mut cases: Vec<Case> = Vec::new();

    let mut lo = ok(old::AnalogController::new_filtered_pid_controller(r(5.0), s(1.0), s(0.5), r(0.1)), "legacy PID");
    let mut ne = ok(new::AnalogController::new_filtered_pid_controller(r(5.0), s(1.0), s(0.5), r(0.1)), "agentic PID");
    cases.push((
        "alpha PID filtered",
        drive(irregular, |u, t| ok(lo.set_user_input_and_calc(u, t), "legacy PID step")),
        drive(irregular, |u, t| ok(ne.set_user_input_and_calc(u, t), "agentic PID step")),
    ));

    let mut lo = ok(old::AnalogController::new_pi_controller(r(2.0), s(3.0)), "legacy PI");
    let mut ne = ok(new::AnalogController::new_pi_controller(r(2.0), s(3.0)), "agentic PI");
    cases.push((
        "alpha PI",
        drive(irregular, |u, t| ok(lo.set_user_input_and_calc(u, t), "legacy PI step")),
        drive(irregular, |u, t| ok(ne.set_user_input_and_calc(u, t), "agentic PI step")),
    ));

    let mut lo = ok(old::AnalogController::new_filtered_pd_controller(r(1.5), s(2.0), r(0.2)), "legacy PD");
    let mut ne = ok(new::AnalogController::new_filtered_pd_controller(r(1.5), s(2.0), r(0.2)), "agentic PD");
    cases.push((
        "alpha PD filtered",
        drive(irregular, |u, t| ok(lo.set_user_input_and_calc(u, t), "legacy PD step")),
        drive(irregular, |u, t| ok(ne.set_user_input_and_calc(u, t), "agentic PD step")),
    ));

    // (s + 1) / (2 s + 1) with 0.3 s dead time
    let mut lo = ok(old::TransferFnFirstOrder::new(s(1.0), r(1.0), s(2.0), r(1.0)), "legacy 1st");
    let mut ne = ok(new::TransferFnFirstOrder::new(s(1.0), r(1.0), s(2.0), r(1.0)), "agentic 1st");
    lo.set_dead_time(s(0.3));
    ne.set_dead_time(s(0.3));
    cases.push((
        "alpha first order with zero and dead time",
        drive(irregular, |u, t| ok(lo.set_user_input_and_calc(u, t), "legacy 1st step")),
        drive(irregular, |u, t| ok(ne.set_user_input_and_calc(u, t), "agentic 1st step")),
    ));

    let s2 = |x: f64| s(1.0) * s(x);
    for (name, b2) in [("alpha second order underdamped", 0.4), ("alpha second order overdamped", 3.0)] {
        let mut lo = ok(old::TransferFnSecondOrder::new(s2(0.0), s(0.5), r(1.0), s2(1.0), s(b2), r(1.0)), name);
        let mut ne = ok(new::TransferFnSecondOrder::new(s2(0.0), s(0.5), r(1.0), s2(1.0), s(b2), r(1.0)), name);
        cases.push((
            name,
            drive(irregular, |u, t| ok(lo.set_user_input_and_calc(u, t), name)),
            drive(irregular, |u, t| ok(ne.set_user_input_and_calc(u, t), name)),
        ));
    }
    cases
}

fn beta_cases(irregular: bool) -> Vec<Case> {
    use crate::agentic::beta_testing::transfer_fn_wrapper_and_enums as new;
    use crate::legacy::beta_testing::transfer_fn_wrapper_and_enums as old;
    use new::TransferFnTraits as _;
    use old::TransferFnTraits as _;
    let s = Time::new::<second>;
    let r = Ratio::new::<ratio>;
    let mut cases: Vec<Case> = Vec::new();

    let mut lo = ok(old::TransferFnFirstOrder::new(s(1.0), r(1.0), s(2.0), r(1.0)), "legacy beta 1st");
    let mut ne = ok(new::TransferFnFirstOrder::new(s(1.0), r(1.0), s(2.0), r(1.0)), "agentic beta 1st");
    lo.set_dead_time(s(0.3));
    ne.set_dead_time(s(0.3));
    cases.push((
        "beta first order with zero and dead time",
        drive(irregular, |u, t| ok(lo.set_user_input_and_calc(u, t), "legacy beta 1st step")),
        drive(irregular, |u, t| ok(ne.set_user_input_and_calc(u, t), "agentic beta 1st step")),
    ));

    let s2 = |x: f64| s(1.0) * s(x);
    let mut lo = ok(old::TransferFnSecondOrder::new(s2(0.0), s(0.5), r(1.0), s2(1.0), s(0.4), r(1.0)), "legacy beta 2nd");
    let mut ne = ok(new::TransferFnSecondOrder::new(s2(0.0), s(0.5), r(1.0), s2(1.0), s(0.4), r(1.0)), "agentic beta 2nd");
    cases.push((
        "beta second order underdamped",
        drive(irregular, |u, t| ok(lo.set_user_input_and_calc(u, t), "legacy beta 2nd step")),
        drive(irregular, |u, t| ok(ne.set_user_input_and_calc(u, t), "agentic beta 2nd step")),
    ));
    cases
}

/// Measure every case on both grids and return `(name, grid, normwise)`.
fn measure() -> Vec<(&'static str, &'static str, f64)> {
    let mut out = Vec::new();
    for (irregular, grid) in [(false, "fixed 0.1 s"), (true, "irregular")] {
        for (name, lo, ne) in alpha_cases(irregular).into_iter().chain(beta_cases(irregular)) {
            assert_eq!(lo.len(), ne.len());
            out.push((name, grid, normwise(&lo, &ne)));
        }
    }
    out
}

/// The gate: every case within `exp(-20)`; see the module docs for the
/// derivation and the measured table.
#[test]
fn agentic_matches_legacy_ground_truth() {
    let results = measure();
    for (name, grid, d) in &results {
        std::println!("{name:<45} {grid:<12} normwise {d:.3e}");
    }
    let gate = (-20.0_f64).r_exp();
    for (name, grid, d) in &results {
        assert!(
            d.is_finite() && *d <= gate,
            "{name} ({grid}): normwise {d:.3e} exceeds exp(-20) = {gate:.3e}, the \
             legacy retirement truncation; the agentic copy has regressed or the \
             legacy copy was modified"
        );
    }
}
