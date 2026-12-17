//! The controller-level step-cost regression test for bead `op-fm5`.
//!
//! ~~This file held every recurrence test of this module tree~~ **CHANGED
//! 2026-12-14 (gh:#2082):** the blocks became wrappers over PETIR, so their
//! recurrence-vs-analytic-superposition tests (and the analytic reference
//! responses they need) moved to `petir/src/transfer_fn/recurrence_tests.rs`.
//! What stays here is the test that drives this crate's own composite types,
//! at the level a user feels: the wall-clock cost of a step must not grow
//! with the step index.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use petir::mathf::RealMath;

use std::time::Instant;

use uom::si::f64::*;
use uom::si::ratio::ratio;
use uom::si::time::second;
use uom::ConstZero;

use crate::beta_testing::transfer_fn_wrapper_and_enums::{TransferFnFirstOrder, TransferFnTraits};

/// A deterministic, always-changing drive signal, dimensionless. Chosen so
/// consecutive samples differ by far more than 1e-9 at every timestep used
/// in these tests, so the block's "input unchanged" guard never fires.
fn drive_signal(time_seconds: f64) -> Ratio {
    Ratio::new::<ratio>((0.37 * time_seconds).r_sin() * 0.5 + 0.021 * time_seconds)
}

/// **Regression test for bead `op-fm5`**, at the level a user actually feels
/// it: the wall-clock cost of one first-order transfer-function step must not
/// grow with the step index.
///
/// The `beta_testing` tier has no controllers of its own — the PID equivalent
/// of this test lives in the `alpha_nightly` tier, which is the tier TUAS
/// imports. Here the same claim is checked on the composite
/// `TransferFnFirstOrder`, which is what a controller is built out of and
/// which carries three of the response accumulators that used to be vectors.
///
/// # Methodology
///
/// Two blocks, both stepped at `dt = 0.001 s` — the timestep at which the old
/// implementation degraded worst:
///
/// - a filtered-derivative block `G(s) = K_c tau_d s / (alpha tau_d s + 1)`
///   with `K_c = 1.75` (dimensionless), `tau_d = 80.8 s` and `alpha = 1.0`,
///   so its retirement horizon of `20 tau / dt` = 1.6 M steps is never
///   reached inside the run — this is the `teh-o-prke` shape;
/// - a pure gain `G(s) = K_c`, realised as `(K_c s + K_c)/(s + 1)`, which is
///   how the crate's proportional controller is built and which the old code
///   also routed through the same growing machinery.
///
/// The cost of a 2,000-step window is measured at step 5,000 and again at
/// step 100,000, each taken as the **minimum of 5 repeated windows** —
/// wall-clock contention can only add time, never remove it, so the minimum
/// is a far more stable estimator than a single sample. Pass
/// criterion: the late window costs no more than **5x** the early window.
/// The factor is deliberately loose because this is a wall-clock measurement
/// on a shared machine; the defect it guards against was a factor of 40 and
/// unbounded.
///
/// # Results
///
/// Measured 2026-08-11 on AMD Ryzen 5 5600 (rustc 1.97.0, `--release`):
///
/// | block | step 5,000 | step 100,000 | ratio |
/// |---|---|---|---|
/// | filtered derivative, `tau_d = 80.8 s` | 0.0905 us/step | 0.0935 us/step | 1.03 |
/// | pure gain | 0.0913 us/step | 0.0943 us/step | 1.03 |
///
/// (Taken under heavy concurrent machine load, which inflates the absolute
/// figures; the ratio, which is what the test asserts, is unaffected.)
///
/// Flat, as an O(1) recurrence must be. Wall-clock figures are specific to
/// this CPU; the machine-independent claim is the ratio.
#[test]
fn first_order_step_cost_does_not_grow_with_step_index() {
    let timestep = 0.001_f64;
    let controller_gain = Ratio::new::<ratio>(1.75);

    // K_c tau_d s / (alpha tau_d s + 1), tau_d = 80.8 s, alpha = 1.0
    let derivative_time = Time::new::<second>(80.8);
    let mut filtered_derivative = TransferFnFirstOrder::new(
        derivative_time * controller_gain,
        Ratio::ZERO,
        derivative_time,
        Ratio::new::<ratio>(1.0),
    )
    .unwrap();

    // pure gain K_c, realised as (K_c s + K_c)/(s + 1)
    let mut pure_gain = TransferFnFirstOrder::new(
        Time::new::<second>(1.0) * controller_gain,
        controller_gain,
        Time::new::<second>(1.0),
        Ratio::new::<ratio>(1.0),
    )
    .unwrap();

    let window = 2_000usize;
    // Each checkpoint is measured as the MINIMUM of several repeated
    // windows. Wall-clock timing on a shared machine is noisy in one
    // direction only -- contention can add time, never remove it -- so the
    // minimum is a far more stable estimator than a single sample.
    let repeats = 5usize;
    let early_checkpoint = 5_000usize;
    let late_checkpoint = 100_000usize;

    let mut early_derivative_seconds = 0.0_f64;
    let mut late_derivative_seconds = 0.0_f64;
    let mut early_gain_seconds = 0.0_f64;
    let mut late_gain_seconds = 0.0_f64;
    let mut sink = 0.0_f64;

    let mut step = 0usize;
    while step < late_checkpoint + window {
        let at_early = step == early_checkpoint;
        let at_late = step == late_checkpoint;

        if at_early || at_late {
            let mut derivative_seconds = f64::INFINITY;
            let mut gain_seconds = f64::INFINITY;

            for _ in 0..repeats {
                let derivative_start = Instant::now();
                for offset in 0..window {
                    let time_seconds = (step + offset) as f64 * timestep;
                    sink += filtered_derivative
                        .set_user_input_and_calc(
                            drive_signal(time_seconds),
                            Time::new::<second>(time_seconds),
                        )
                        .unwrap()
                        .get::<ratio>();
                }
                derivative_seconds =
                    derivative_seconds.min(derivative_start.elapsed().as_secs_f64());

                let gain_start = Instant::now();
                for offset in 0..window {
                    let time_seconds = (step + offset) as f64 * timestep;
                    sink += pure_gain
                        .set_user_input_and_calc(
                            drive_signal(time_seconds),
                            Time::new::<second>(time_seconds),
                        )
                        .unwrap()
                        .get::<ratio>();
                }
                gain_seconds = gain_seconds.min(gain_start.elapsed().as_secs_f64());

                step += window;
            }

            if at_early {
                early_derivative_seconds = derivative_seconds;
                early_gain_seconds = gain_seconds;
            } else {
                late_derivative_seconds = derivative_seconds;
                late_gain_seconds = gain_seconds;
            }
        } else {
            let time_seconds = step as f64 * timestep;
            sink += filtered_derivative
                .set_user_input_and_calc(
                    drive_signal(time_seconds),
                    Time::new::<second>(time_seconds),
                )
                .unwrap()
                .get::<ratio>();
            sink += pure_gain
                .set_user_input_and_calc(
                    drive_signal(time_seconds),
                    Time::new::<second>(time_seconds),
                )
                .unwrap()
                .get::<ratio>();
            step += 1;
        }
    }

    let early_derivative_us = early_derivative_seconds * 1e6 / window as f64;
    let late_derivative_us = late_derivative_seconds * 1e6 / window as f64;
    let early_gain_us = early_gain_seconds * 1e6 / window as f64;
    let late_gain_us = late_gain_seconds * 1e6 / window as f64;

    println!(
        "filtered derivative us/step: {early_derivative_us:.4} @{early_checkpoint} -> \
         {late_derivative_us:.4} @{late_checkpoint} (ratio {:.2})",
        late_derivative_us / early_derivative_us
    );
    println!(
        "pure gain           us/step: {early_gain_us:.4} @{early_checkpoint} -> \
         {late_gain_us:.4} @{late_checkpoint} (ratio {:.2})",
        late_gain_us / early_gain_us
    );
    println!("(sink {sink:.3})");

    assert!(
        late_derivative_us < 5.0 * early_derivative_us,
        "filtered-derivative step cost grew from {early_derivative_us:.4} us to \
         {late_derivative_us:.4} us per step; this is the op-fm5 defect coming back"
    );
    assert!(
        late_gain_us < 5.0 * early_gain_us,
        "pure-gain step cost grew from {early_gain_us:.4} us to {late_gain_us:.4} us per step; \
         this is the op-fm5 defect coming back"
    );
}
