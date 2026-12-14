// SPDX-License-Identifier: AGPL-3.0-only
//! Headless mode of `fhr_sim_v3` (gh:#2087, maintainer 2026-12-14: "agentic
//! fhr_sim_v2 should be a v3 now, it shld have headless mode"), under this
//! crate's "Every egui simulator ships a headless mode" rule.
//!
//! ```text
//! cargo run --release -p outram-park-digital-twin-engine --example fhr_sim_v3 -- --headless [steps] [sample_every]
//! ```
//!
//! # What one step is
//!
//! The GUI runs two physics threads paced to wall clock: kinetics at 1 ms
//! ([`FhrKinetics::step`]) and thermal hydraulics at 0.1 s
//! ([`FhrThermalHydraulics::step`]), meeting through the shared `FHRState`.
//! A headless step runs the same two steps in the order the clocks imply:
//! 100 kinetics steps (0.1 s of fission heat accumulated into the store), then
//! one thermal-hydraulics step that takes that heat. The GUI's interleaving
//! depends on thread scheduling; this one is fixed, so the trace is
//! deterministic.
//!
//! # Salt freeze
//!
//! The GUI parks the thermal-hydraulics thread when a salt node goes below
//! its melting point and waits for the operator's melt button. Headless has
//! no operator: it parks the same way (kinetics keeps running, as it does in
//! the GUI), reports `salt_frozen = 1` in the trace and never melts.
//!
//! # Not validation
//!
//! The bounds the tests assert are a harness check that catches divergence,
//! not physics V&V.

use std::fmt::Write as _;

use outram_park_digital_twin_engine::headless::{HeadlessModel, HeadlessRun};
use outram_park_digital_twin_engine::run_mode::RunMode;
use outram_park_digital_twin_engine::trend_log::TrendLog;

use crate::app::prke_backend::FhrKinetics;
use crate::app::thermal_hydraulics_backend::salt_freeze_guard::SaltFreezeEvent;
use crate::app::thermal_hydraulics_backend::{FhrThermalHydraulics, ThermalHydraulicsInputs};
use crate::FHRState;

/// Operator settings for a headless run. The defaults are the GUI's
/// start-up settings (`FHRState::default()`).
#[derive(Clone, Debug, PartialEq)]
pub struct FhrControls {
    /// Left control rod insertion fraction.
    pub left_cr_insertion_frac: f32,
    /// Right control rod insertion fraction.
    pub right_cr_insertion_frac: f32,
    /// Primary-loop pump pressure \[kPa\].
    pub pri_loop_pump_pressure_kilopascals: f64,
    /// Intermediate-loop pump pressure \[kPa\].
    pub intermediate_loop_pump_pressure_kilopascals: f64,
    /// Secondary-loop mass flowrate \[kg/s\].
    pub secondary_loop_mass_flowrate_kg_per_s: f64,
    /// Secondary-loop pump outlet pressure \[bar\].
    pub secondary_loop_pump_outlet_pressure_bar: f64,
    /// Steam-generator overall UA \[W/K\].
    pub secondary_loop_ua_watt_per_kelvin: f64,
}

impl Default for FhrControls {
    fn default() -> Self {
        let gui_start = FHRState::default();
        return Self {
            left_cr_insertion_frac: gui_start.left_cr_insertion_frac,
            right_cr_insertion_frac: gui_start.right_cr_insertion_frac,
            pri_loop_pump_pressure_kilopascals: gui_start.fhr_pri_loop_pump_pressure_kilopascals,
            intermediate_loop_pump_pressure_kilopascals: gui_start
                .fhr_intermediate_loop_pump_pressure_kilopascals,
            secondary_loop_mass_flowrate_kg_per_s: gui_start
                .user_specified_secondary_loop_mass_flowrate_kg_per_s,
            secondary_loop_pump_outlet_pressure_bar: gui_start
                .user_specified_secondary_loop_pump_outlet_pressure_bar,
            secondary_loop_ua_watt_per_kelvin: gui_start
                .user_specified_secondary_loop_ua_watt_per_kelvin,
        };
    }
}

/// One row of the headless trace.
#[derive(Clone, Debug, PartialEq)]
pub struct FhrSample {
    /// Step index (0-based).
    pub step: usize,
    /// Thermal-hydraulics simulation time \[s\] (stays put while frozen).
    pub time_s: f64,
    /// Kinetics simulation time \[s\].
    pub kinetics_time_s: f64,
    /// Reactor thermal power including decay heat \[MW\].
    pub reactor_power_mw: f64,
    /// Decay heat \[MW\].
    pub decay_heat_mw: f64,
    /// k_eff.
    pub keff: f64,
    /// Reactivity \[$\].
    pub reactivity_dollars: f64,
    /// Pebble (fuel) temperature \[degC\].
    pub pebble_core_temp_degc: f64,
    /// Core inlet coolant temperature \[degC\].
    pub core_inlet_temp_degc: f64,
    /// Core outlet coolant temperature \[degC\].
    pub core_outlet_temp_degc: f64,
    /// Reactor branch flow \[kg/s\].
    pub reactor_branch_flow_kg_per_s: f64,
    /// IHX branch flow \[kg/s\].
    pub ihx_branch_flow_kg_per_s: f64,
    /// Intermediate loop clockwise flow \[kg/s\].
    pub intermediate_loop_flow_kg_per_s: f64,
    /// Steam-generator tube outlet temperature \[degC\].
    pub sg_tube_outlet_temp_degc: f64,
    /// Turbine power \[MW\].
    pub turbine_power_mw: f64,
    /// Whether the thermal hydraulics is parked on a salt freeze.
    pub salt_frozen: bool,
}

/// Columns of [`FhrSample`] after `step`, for the CSV header and the live
/// trend log.
const TREND_COLUMNS: [&str; 15] = [
    "time_s",
    "kinetics_time_s",
    "reactor_power_mw",
    "decay_heat_mw",
    "keff",
    "reactivity_dollars",
    "pebble_core_temp_degc",
    "core_inlet_temp_degc",
    "core_outlet_temp_degc",
    "reactor_branch_flow_kg_per_s",
    "ihx_branch_flow_kg_per_s",
    "intermediate_loop_flow_kg_per_s",
    "sg_tube_outlet_temp_degc",
    "turbine_power_mw",
    "salt_frozen",
];

impl FhrSample {
    /// The values in [`TREND_COLUMNS`] order.
    fn values(&self) -> [f64; 15] {
        let frozen = match self.salt_frozen {
            true => 1.0,
            false => 0.0,
        };
        return [
            self.time_s,
            self.kinetics_time_s,
            self.reactor_power_mw,
            self.decay_heat_mw,
            self.keff,
            self.reactivity_dollars,
            self.pebble_core_temp_degc,
            self.core_inlet_temp_degc,
            self.core_outlet_temp_degc,
            self.reactor_branch_flow_kg_per_s,
            self.ihx_branch_flow_kg_per_s,
            self.intermediate_loop_flow_kg_per_s,
            self.sg_tube_outlet_temp_degc,
            self.turbine_power_mw,
            frozen,
        ];
    }
}

/// The FHR plant with no GUI: the GUI's state, its kinetics and its thermal
/// hydraulics, stepped together. See the module docs for what one step is.
pub struct FhrHeadless {
    state: FHRState,
    kinetics: FhrKinetics,
    thermal_hydraulics: FhrThermalHydraulics,
    /// Kinetics steps per thermal-hydraulics step (100).
    kinetics_steps_per_step: usize,
    /// The freeze the thermal hydraulics is parked on, if any.
    frozen: Option<SaltFreezeEvent>,
}

impl FhrHeadless {
    /// The plant as the GUI starts it.
    pub fn new() -> Self {
        let state = FHRState::default();
        let kinetics = FhrKinetics::new();
        let thermal_hydraulics = FhrThermalHydraulics::new(state.core_outlet_temp_degc);
        let ratio = thermal_hydraulics.timestep() / kinetics.timestep();
        let kinetics_steps_per_step =
            ratio.get::<uom::si::ratio::ratio>().round() as usize;
        return Self {
            state,
            kinetics,
            thermal_hydraulics,
            kinetics_steps_per_step,
            frozen: None,
        };
    }
}

impl HeadlessModel for FhrHeadless {
    type Controls = FhrControls;
    type Sample = FhrSample;

    fn submit(&mut self, controls: FhrControls) {
        self.state.left_cr_insertion_frac = controls.left_cr_insertion_frac;
        self.state.right_cr_insertion_frac = controls.right_cr_insertion_frac;
        self.state.fhr_pri_loop_pump_pressure_kilopascals =
            controls.pri_loop_pump_pressure_kilopascals;
        self.state.fhr_intermediate_loop_pump_pressure_kilopascals =
            controls.intermediate_loop_pump_pressure_kilopascals;
        self.state.user_specified_secondary_loop_mass_flowrate_kg_per_s =
            controls.secondary_loop_mass_flowrate_kg_per_s;
        self.state.user_specified_secondary_loop_pump_outlet_pressure_bar =
            controls.secondary_loop_pump_outlet_pressure_bar;
        self.state.user_specified_secondary_loop_ua_watt_per_kelvin =
            controls.secondary_loop_ua_watt_per_kelvin;
    }

    fn tick(&mut self) {
        for _ in 0..self.kinetics_steps_per_step {
            self.kinetics.step(&mut self.state);
        }
        // Checked before stepping, on the last step's profiles, as the GUI
        // thread does. Once parked, stays parked: no operator to melt.
        if self.frozen.is_none() {
            self.frozen = self.thermal_hydraulics.salt_freeze();
        }
        if self.frozen.is_some() {
            return;
        }
        let inputs = ThermalHydraulicsInputs::take_from(&mut self.state);
        self.thermal_hydraulics.step(&inputs);
        self.thermal_hydraulics.publish(&mut self.state);
    }

    fn sample(&self, step: usize) -> FhrSample {
        return FhrSample {
            step,
            time_s: self
                .thermal_hydraulics
                .simulation_time()
                .get::<uom::si::time::second>(),
            kinetics_time_s: self.kinetics.simulation_time().get::<uom::si::time::second>(),
            reactor_power_mw: self.state.reactor_power_megawatts,
            decay_heat_mw: self.state.reactor_decay_heat_megawatts,
            keff: self.state.keff,
            reactivity_dollars: self.state.reactivity_dollars,
            pebble_core_temp_degc: self.state.pebble_core_temp_degc,
            core_inlet_temp_degc: self.state.core_inlet_temp_degc,
            core_outlet_temp_degc: self.state.core_outlet_temp_degc,
            reactor_branch_flow_kg_per_s: self.state.reactor_branch_flowrate_kg_per_s,
            ihx_branch_flow_kg_per_s: self.state.ihx_branch_flowrate_kg_per_s,
            intermediate_loop_flow_kg_per_s: self.state.intermediate_loop_clockwise_flow_kg_per_s,
            sg_tube_outlet_temp_degc: self.state.steam_generator_tube_outlet_temperature_degc,
            turbine_power_mw: self.state.turbine_power_megawatts,
            salt_frozen: self.frozen.is_some(),
        };
    }

    fn csv_header() -> &'static str {
        return "step,time_s,kinetics_time_s,reactor_power_mw,decay_heat_mw,keff,\
                reactivity_dollars,pebble_core_temp_degc,core_inlet_temp_degc,\
                core_outlet_temp_degc,reactor_branch_flow_kg_per_s,\
                ihx_branch_flow_kg_per_s,intermediate_loop_flow_kg_per_s,\
                sg_tube_outlet_temp_degc,turbine_power_mw,salt_frozen";
    }

    fn sample_csv(sample: &FhrSample) -> String {
        let mut row = format!("{}", sample.step);
        for value in sample.values() {
            let _ = write!(row, ",{value:.6e}");
        }
        return row;
    }
}

/// The headless run's step count and sampling from the command line:
/// the first two plain numbers after `--headless`, defaulting to 600 steps
/// (60 s) sampled every 10 (1 s).
fn run_from(args: &[String]) -> HeadlessRun {
    let nums: Vec<usize> = args
        .iter()
        .skip(1)
        .filter(|a| !a.starts_with("--"))
        .filter_map(|a| match a.parse::<usize>() {
            Ok(n) => Some(n),
            Err(_) => None,
        })
        .collect();
    return HeadlessRun {
        steps: nums.first().copied().unwrap_or(600),
        sample_every: nums.get(1).copied().unwrap_or(10),
    };
}

/// Runs the plant headless, printing the CSV trace to stdout row by row and
/// writing the live trend log (`trend_log`) every step, so a run can be
/// watched as it goes and stopped when the physics looks wrong.
///
/// The CLI glue around [`run_rows`], which the tests reach.
pub fn run_from_args(args: &[String], mode: RunMode) {
    let cfg = run_from(args);
    eprintln!(
        "fhr_sim_v3 headless: {} steps of 0.1 s, sampling every {}",
        cfg.steps, cfg.sample_every
    );
    let mut trend = TrendLog::for_mode(mode, "fhr_sim_v3", &TREND_COLUMNS, 1.0);
    match &trend {
        Some(log) => eprintln!("fhr_sim_v3 headless: trend log {}", log.path().display()),
        None => {}
    }
    println!("{}", FhrHeadless::csv_header());
    run_rows(cfg, |sample, is_row| {
        match trend.as_mut() {
            Some(log) => match log.record(sample.time_s, &sample.values()) {
                Ok(_) => {}
                Err(error) => eprintln!("fhr_sim_v3 headless: trend log: {error}"),
            },
            None => {}
        }
        if is_row {
            println!("{}", FhrHeadless::sample_csv(sample));
        }
    });
}

/// Steps a fresh plant at the default controls, calling `each` after every
/// step with the sample and whether it is a trace row (every
/// `sample_every`-th step and the last), like
/// `outram_park_digital_twin_engine::headless::run` but streaming.
fn run_rows<F: FnMut(&FhrSample, bool)>(cfg: HeadlessRun, mut each: F) {
    let mut plant = FhrHeadless::new();
    plant.submit(FhrControls::default());
    let every = cfg.sample_every.max(1);
    for step in 0..cfg.steps {
        plant.tick();
        let is_row = step % every == 0 || step + 1 == cfg.steps;
        each(&plant.sample(step), is_row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use outram_park_digital_twin_engine::headless::{assert_deterministic, run};

    /// Same controls in, identical trace out: the property any committed
    /// fixture of this simulator rests on. 20 steps (2 s of plant time).
    #[test]
    fn headless_run_is_deterministic() {
        assert_deterministic(
            FhrHeadless::new,
            FhrControls::default(),
            HeadlessRun {
                steps: 20,
                sample_every: 5,
            },
        );
    }

    /// The streaming CLI path prints the same rows `headless::run` samples.
    #[test]
    fn streaming_rows_match_the_engine_runner() {
        let cfg = HeadlessRun {
            steps: 7,
            sample_every: 3,
        };
        let mut streamed = Vec::new();
        run_rows(cfg, |sample, is_row| {
            if is_row {
                streamed.push(sample.clone());
            }
        });
        let reference = run(&mut FhrHeadless::new(), FhrControls::default(), cfg);
        assert_eq!(streamed, reference);
        assert_eq!(
            FhrHeadless::csv_header().split(',').count(),
            FhrHeadless::sample_csv(&reference[0]).split(',').count()
        );
    }

    /// `--headless [steps] [sample_every]` parsing, and the defaults.
    #[test]
    fn command_line_steps_and_sampling() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let cfg = run_from(&args(&["fhr_sim_v3", "--headless", "40", "4"]));
        assert_eq!((cfg.steps, cfg.sample_every), (40, 4));
        let cfg = run_from(&args(&["fhr_sim_v3", "--headless"]));
        assert_eq!((cfg.steps, cfg.sample_every), (600, 10));
    }

    /// The operator's melt, which the GUI thread calls on the melt button:
    /// after melting either loop of a plant that has stepped, no freeze is
    /// reported and the plant steps on with finite temperatures.
    #[test]
    fn a_melt_leaves_a_plant_that_steps_on() {
        use crate::app::thermal_hydraulics_backend::salt_freeze_guard::FrozenLoop;
        for frozen_loop in [FrozenLoop::PrimaryFlibe, FrozenLoop::IntermediateHitec] {
            let mut state = FHRState::default();
            let mut plant = FhrThermalHydraulics::new(state.core_outlet_temp_degc);
            let inputs = ThermalHydraulicsInputs::take_from(&mut state);
            plant.step(&inputs);
            plant.melt(frozen_loop);
            assert!(plant.salt_freeze().is_none(), "{frozen_loop:?}");
            let inputs = ThermalHydraulicsInputs::take_from(&mut state);
            plant.step(&inputs);
            plant.publish(&mut state);
            assert!(state.core_outlet_temp_degc.is_finite(), "{frozen_loop:?}");
            assert!((plant.simulation_time().get::<uom::si::time::second>() - 0.2).abs() < 1e-12);
        }
    }

    /// Harness bounds over the first 60 s from the GUI's start-up state:
    /// every number finite, the clocks in step, power non-negative, salt
    /// temperatures inside a loose band. Catches divergence; NOT validation.
    #[test]
    fn headless_start_up_stays_in_bounds() {
        let trace = run(
            &mut FhrHeadless::new(),
            FhrControls::default(),
            HeadlessRun {
                steps: 600,
                sample_every: 10,
            },
        );
        for s in &trace {
            for v in s.values() {
                assert!(v.is_finite(), "non-finite value at step {}: {s:?}", s.step);
            }
            assert!(s.reactor_power_mw >= 0.0, "{s:?}");
            assert!(s.decay_heat_mw >= 0.0, "{s:?}");
            if !s.salt_frozen {
                let expected_time = (s.step + 1) as f64 * 0.1;
                assert!((s.time_s - expected_time).abs() < 1e-9, "{s:?}");
            }
            assert!((s.kinetics_time_s - (s.step + 1) as f64 * 0.1).abs() < 1e-6, "{s:?}");
            for t in [s.core_inlet_temp_degc, s.core_outlet_temp_degc, s.pebble_core_temp_degc] {
                assert!(t > 300.0 && t < 1500.0, "temperature {t} out of band: {s:?}");
            }
        }
    }
}
