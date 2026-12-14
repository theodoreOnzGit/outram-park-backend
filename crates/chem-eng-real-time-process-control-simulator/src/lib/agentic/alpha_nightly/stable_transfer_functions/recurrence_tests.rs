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

use crate::alpha_nightly::controllers::{AnalogController, ProportionalController};
use crate::alpha_nightly::transfer_fn_wrapper_and_enums::TransferFnTraits;

/// A deterministic, always-changing drive signal, dimensionless. Chosen so
/// consecutive samples differ by far more than 1e-9 at every timestep used
/// in these tests, so the block's "input unchanged" guard never fires.
fn drive_signal(time_seconds: f64) -> Ratio {
    Ratio::new::<ratio>((0.37 * time_seconds).r_sin() * 0.5 + 0.021 * time_seconds)
}

/// **Regression test for bead `op-fm5`**, at the level a user actually feels
/// it: the wall-clock cost of one filtered-PID step must not grow with the
/// step index.
///
/// # Methodology
///
/// `AnalogController::new_filtered_pid_controller(1.75, 1.75 s, 80.8 s, 1.0)`
/// — the shipped TUAS gains, but with a derivative filter time constant of
/// 80.8 s, matching the `teh-o-prke` case whose retirement horizon
/// (`20 * 80.8 / 0.001` = 1.6 M steps) is never reached. Stepped at
/// `dt = 0.001 s`, the timestep at which the old implementation degraded
/// worst. A 5,000-step warm-up is discarded, then the mean cost of a
/// 2,000-step window is measured at step 5,000 and again at step 100,000.
/// A bare `ProportionalController` — a pure gain, which the old code also
/// routed through the same machinery — is checked the same way.
/// Pass criterion: the late window costs no more than **5x** the early
/// window. The factor is deliberately loose because this is a wall-clock
/// measurement on a shared machine; the defect it guards against was a
/// factor of 20 to 40, and unbounded.
///
/// # Results
///
/// Measured 2026-08-11 on AMD Ryzen 5 5600 (rustc 1.97.0, `--release`):
///
/// | block | step 5,000 | step 100,000 | ratio |
/// |---|---|---|---|
/// | filtered PID, `tau_d = 80.8 s` | 0.279 us/step | 0.279 us/step | 1.00 |
/// | bare P controller | 0.105 us/step | 0.104 us/step | 1.00 |
///
/// (Taken while the machine was under heavy concurrent load, which is why the
/// absolute figures are above the 0.17 us/step measured on an idle machine.
/// The ratio, which is what the test asserts, is unaffected.)
///
/// Flat, as an O(1) recurrence must be. For comparison, the pre-0.2.0 code
/// measured on the same machine took 58.2 us/step at step 1,000 and
/// 2329.5 us/step at step 79,000 for the same PID configuration — a ratio of
/// 40 and still climbing. Wall-clock figures are specific to this CPU; the
/// machine-independent claim is the ratio.
#[test]
fn pid_step_cost_does_not_grow_with_step_index() {
    let timestep = 0.001_f64;

    let mut controller = AnalogController::new_filtered_pid_controller(
        Ratio::new::<ratio>(1.75),
        Time::new::<second>(1.75),
        Time::new::<second>(80.8),
        Ratio::new::<ratio>(1.0),
    )
    .unwrap();
    let mut proportional =
        AnalogController::P(ProportionalController::new(Ratio::new::<ratio>(1.75)).unwrap());

    let window = 2_000usize;
    // Each checkpoint is measured as the MINIMUM of several repeated
    // windows. Wall-clock timing on a shared machine is noisy in one
    // direction only -- contention can add time, never remove it -- so the
    // minimum is a far more stable estimator than a single sample.
    let repeats = 5usize;
    let early_checkpoint = 5_000usize;
    let late_checkpoint = 100_000usize;

    let mut early_pid_seconds = 0.0_f64;
    let mut late_pid_seconds = 0.0_f64;
    let mut early_p_seconds = 0.0_f64;
    let mut late_p_seconds = 0.0_f64;
    let mut sink = 0.0_f64;

    let mut step = 0usize;
    while step < late_checkpoint + window {
        let at_early = step == early_checkpoint;
        let at_late = step == late_checkpoint;

        if at_early || at_late {
            let mut pid_seconds = f64::INFINITY;
            let mut p_seconds = f64::INFINITY;

            for _ in 0..repeats {
                let pid_start = Instant::now();
                for offset in 0..window {
                    let time_seconds = (step + offset) as f64 * timestep;
                    sink += controller
                        .set_user_input_and_calc(
                            drive_signal(time_seconds),
                            Time::new::<second>(time_seconds),
                        )
                        .unwrap()
                        .get::<ratio>();
                }
                pid_seconds = pid_seconds.min(pid_start.elapsed().as_secs_f64());

                let p_start = Instant::now();
                for offset in 0..window {
                    let time_seconds = (step + offset) as f64 * timestep;
                    sink += proportional
                        .set_user_input_and_calc(
                            drive_signal(time_seconds),
                            Time::new::<second>(time_seconds),
                        )
                        .unwrap()
                        .get::<ratio>();
                }
                p_seconds = p_seconds.min(p_start.elapsed().as_secs_f64());

                step += window;
            }

            if at_early {
                early_pid_seconds = pid_seconds;
                early_p_seconds = p_seconds;
            } else {
                late_pid_seconds = pid_seconds;
                late_p_seconds = p_seconds;
            }
        } else {
            let time_seconds = step as f64 * timestep;
            sink += controller
                .set_user_input_and_calc(
                    drive_signal(time_seconds),
                    Time::new::<second>(time_seconds),
                )
                .unwrap()
                .get::<ratio>();
            sink += proportional
                .set_user_input_and_calc(
                    drive_signal(time_seconds),
                    Time::new::<second>(time_seconds),
                )
                .unwrap()
                .get::<ratio>();
            step += 1;
        }
    }

    let early_pid_us = early_pid_seconds * 1e6 / window as f64;
    let late_pid_us = late_pid_seconds * 1e6 / window as f64;
    let early_p_us = early_p_seconds * 1e6 / window as f64;
    let late_p_us = late_p_seconds * 1e6 / window as f64;

    println!(
        "PID us/step: {early_pid_us:.4} @{early_checkpoint} -> {late_pid_us:.4} @{late_checkpoint} \
         (ratio {:.2})",
        late_pid_us / early_pid_us
    );
    println!(
        "P   us/step: {early_p_us:.4} @{early_checkpoint} -> {late_p_us:.4} @{late_checkpoint} \
         (ratio {:.2})",
        late_p_us / early_p_us
    );
    println!("(sink {sink:.3})");

    assert!(
        late_pid_us < 5.0 * early_pid_us,
        "filtered PID step cost grew from {early_pid_us:.4} us to {late_pid_us:.4} us per step; \
         this is the op-fm5 defect coming back"
    );
    assert!(
        late_p_us < 5.0 * early_p_us,
        "proportional controller step cost grew from {early_p_us:.4} us to {late_p_us:.4} us \
         per step; this is the op-fm5 defect coming back"
    );
}
