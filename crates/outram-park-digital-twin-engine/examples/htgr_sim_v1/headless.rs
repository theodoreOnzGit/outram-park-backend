//! Headless execution of the HTGR plant model — no GUI, no threads, no clock.
//!
//! Exists so the plant can be **run and observed without `eframe`**, which the
//! interactive binary cannot do. Two things need that:
//!
//! 1. **Recording a reference baseline** before the execution refactor
//!    (bead `op-fbou`). A baseline captured through the GUI would be a
//!    baseline of the GUI's timing, not of the physics.
//! 2. **Regression testing.** A test can call [`run`] and compare the trace
//!    against a committed fixture.
//!
//! ## Why this is already almost a kernel driver
//!
//! [`crate::physics::HtgrPlant::step`] is already deterministic, bounded and
//! free of any thread of its own — the loop that drives it lives in
//! `app_scaffold::spawn_physics_thread`, not in the physics. This module is
//! therefore a *second* driver for the same step function, and the fact that
//! writing it required no change to `physics/` is the evidence that the kernel
//! extraction (bead `op-37ke`) is an extraction rather than a rewrite.
//!
//! ## Determinism
//!
//! No wall clock, no RNG, no I/O inside the loop. Given the same
//! `HeadlessConfig` this produces byte-identical output on the same build.
//! That is the property the reference baseline depends on, and
//! `determinism_same_config_same_trace` in this module asserts it.

use crate::app::state::HtgrSnapshot;
use crate::physics::reactor_model::ReactorModelKind;
use crate::physics::{PeakFuelRecord, PLANT_TIMESTEP_S};
use crate::runtime::{PlantControls, PlantRuntime};
use outram_park_digital_twin_engine::prelude::{HeadlessModel, HeadlessRun};
use uom::si::f64::Time;
use uom::si::time::second;

/// How to run a headless simulation.
#[derive(Clone, Debug)]
pub struct HeadlessConfig {
    /// Number of plant timesteps to advance.
    pub steps: usize,
    /// Emit one trace row every `sample_every` steps. `1` records every step.
    pub sample_every: usize,
    /// Operator controls, held constant for the whole run.
    ///
    /// ~~`PlantCommands::default()` is the published operating point with the
    /// rods at their critical insertion.~~ **CORRECTED 2026-10-01**: it is the
    /// simulator's opening state -- rods at `GUI_INITIAL_ROD_INSERTION` (0.45,
    /// shallower than cold-clean critical 0.6045) and helium at 1.29 kg/s (30 %
    /// of rated). The 2026-09-06 measurement below predates both and is not
    /// re-measured; pending validation work.
    ///
    /// Its docstring in `physics` claims this starts *"near steady state
    /// rather than on a prompt excursion"*. **Measured 2026-09-06, it does
    /// not:** power rises to ~27.8 MW near 100 s — roughly 2.8x nominal —
    /// before settling near 8.1 MW by 1200 s, with bed temperature still
    /// drifting downward at that point. It is a large startup transient.
    ///
    /// That makes it a *better* baseline, not a worse one — a transient
    /// exercises far more of the model than a hold would — but it must not be
    /// described as steady state.
    pub controls: PlantControls,
}

impl Default for HeadlessConfig {
    fn default() -> Self {
        Self {
            steps: 600,
            sample_every: 60,
            controls: PlantControls::default(),
        }
    }
}

/// One sampled row of a headless run.
///
/// A deliberately narrow projection of [`HtgrSnapshot`]'s fields: enough to
/// detect a behavioural change across the whole plant, few enough that the
/// committed fixture stays readable and a diff is interpretable.
///
/// **Widened 2026-09-29 (gh:#394)** from the kinetics and bed temperatures
/// alone to the whole primary circuit and the plant's energy ledger, so a
/// global energy balance can be computed **from the CSV**: the six `e_*_j`
/// columns are cumulative since construction, and
/// `e_source_j + e_circulator_work_j - e_stored_j - e_to_steam_generator_j -
/// e_to_rccs_j - e_other_boundary_j = e_residual_j` holds row by row (the
/// last term since gh:#1721, 2026-12-03) (see
/// `crate::physics::PlantEnergyLedger` for the boundary: the steam
/// generator is outside it, and the boundary on that side is the helium
/// stream).
#[derive(Clone, Debug, PartialEq)]
pub struct TraceRow {
    pub step: usize,
    pub sim_time_s: f64,
    pub reactor_power_mw: f64,
    pub prompt_power_mw: f64,
    pub delayed_power_mw: f64,
    pub fuel_temperature_k: f64,
    pub bed_temperature_k: f64,
    /// Circulator helium mass flow \[kg/s\].
    pub helium_flow_kg_per_s: f64,
    /// Core inlet (RPV-annuli CV; the cold-return CV until 2026-10-01) helium
    /// temperature \[K\].
    pub core_inlet_k: f64,
    /// Core outlet (bed fluid node) helium temperature \[K\].
    pub core_outlet_k: f64,
    /// Hot-duct CV helium temperature \[K\] -- the steam generator's inlet.
    pub hot_duct_k: f64,
    /// Steam-generator helium outlet temperature \[K\].
    pub sg_helium_outlet_k: f64,
    /// Steam-generator duty leaving the helium \[MW\].
    pub sg_helium_duty_mw: f64,
    /// Steam-generator duty entering the water/steam \[MW\].
    pub sg_secondary_duty_mw: f64,
    /// Passive loss from the bed to the reflector \[MW\].
    pub passive_loss_mw: f64,
    /// Circulator work delivered to the helium \[MW\].
    pub circulator_work_mw: f64,
    /// Reflector -> riser helium heat \[MW\] (gh:#397; internal to the
    /// ledger: it leaves the reflector and enters the RPV-annuli CV).
    pub riser_heat_mw: f64,
    /// Lumped reflector temperature \[K\].
    pub reflector_k: f64,
    /// Lumped RPV temperature \[K\].
    pub rpv_k: f64,
    /// Cumulative fission + decay heat deposited in the fuel \[J\].
    pub e_source_j: f64,
    /// Cumulative stored-energy change in every lumped CV \[J\].
    pub e_stored_j: f64,
    /// Cumulative enthalpy handed from the helium to the steam generator \[J\].
    pub e_to_steam_generator_j: f64,
    /// Cumulative heat to the RCCS \[J\].
    pub e_to_rccs_j: f64,
    /// Cumulative circulator work delivered to the helium \[J\].
    pub e_circulator_work_j: f64,
    /// Cumulative net outflow through the ledger's other boundary terms
    /// \[J\] (gh:#1721; chemistry, R-Z gas split, break and relief, minus the
    /// SG shell gas in).
    pub e_other_boundary_j: f64,
    /// Cumulative ledger residual \[J\].
    pub e_residual_j: f64,
}

impl TraceRow {
    /// CSV header matching [`Self::to_csv`].
    pub fn csv_header() -> &'static str {
        "step,sim_time_s,reactor_power_mw,prompt_power_mw,delayed_power_mw,fuel_temperature_k,bed_temperature_k,\
helium_flow_kg_per_s,core_inlet_k,core_outlet_k,hot_duct_k,sg_helium_outlet_k,sg_helium_duty_mw,\
sg_secondary_duty_mw,passive_loss_mw,circulator_work_mw,riser_heat_mw,reflector_k,rpv_k,e_source_j,e_stored_j,\
e_to_steam_generator_j,e_to_rccs_j,e_circulator_work_j,e_other_boundary_j,e_residual_j"
    }

    /// One CSV row.
    ///
    /// `{:.9}` throughout for the state columns: enough digits that a real
    /// behavioural change is visible, and a fixed width so a committed fixture
    /// diffs cleanly. The cumulative energies are `{:.12e}` -- a fixed
    /// thirteen significant figures, since they grow to 1e10 J and more.
    pub fn to_csv(&self) -> String {
        format!(
            "{},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},\
             {:.9},{:.9},{:.9},{:.9},{:.9},{:.12e},{:.12e},{:.12e},{:.12e},{:.12e},{:.12e},{:.12e}",
            self.step,
            self.sim_time_s,
            self.reactor_power_mw,
            self.prompt_power_mw,
            self.delayed_power_mw,
            self.fuel_temperature_k,
            self.bed_temperature_k,
            self.helium_flow_kg_per_s,
            self.core_inlet_k,
            self.core_outlet_k,
            self.hot_duct_k,
            self.sg_helium_outlet_k,
            self.sg_helium_duty_mw,
            self.sg_secondary_duty_mw,
            self.passive_loss_mw,
            self.circulator_work_mw,
            self.riser_heat_mw,
            self.reflector_k,
            self.rpv_k,
            self.e_source_j,
            self.e_stored_j,
            self.e_to_steam_generator_j,
            self.e_to_rccs_j,
            self.e_circulator_work_j,
            self.e_other_boundary_j,
            self.e_residual_j,
        )
    }
}

/// The plant as a [`HeadlessModel`], so it uses the engine library's shared
/// harness rather than a bespoke loop.
///
/// Owns the snapshot buffer because [`HeadlessModel::sample`] takes `&self`
/// while `PlantRuntime::publish` writes into a caller-supplied snapshot; the
/// buffer is a rendering scratch space, not plant state.
pub struct HtgrHeadless {
    runtime: PlantRuntime,
    scratch: std::cell::RefCell<HtgrSnapshot>,
}

impl HtgrHeadless {
    /// A fresh **default** plant (the R-Z core tier since gh:#2033 stage 6)
    /// at the controls it opened at.
    pub fn new() -> Self {
        Self {
            runtime: PlantRuntime::new(),
            scratch: std::cell::RefCell::new(HtgrSnapshot::default()),
        }
    }

    /// **Ablation:** a fresh one-node plant ([`crate::physics::HtgrPlant::new_one_node`]).
    /// The committed fixtures ([`run`], [`run_with_peak`], [`dump_cvs`])
    /// were measured on this plant before the default changed (gh:#2033
    /// stage 6) and stay on it; regenerating them on the R-Z tier is
    /// validation work, held (engine `AGENTS.md`).
    pub fn new_one_node() -> Self {
        Self {
            runtime: PlantRuntime::with_plant(crate::physics::HtgrPlant::new_one_node()),
            scratch: std::cell::RefCell::new(HtgrSnapshot::default()),
        }
    }

    /// The rod insertion the plant opened at (gh:#2033 stage 6).
    pub fn opening_rod_insertion(&self) -> f64 {
        self.runtime.plant().opening_rod_insertion()
    }
}

impl HtgrHeadless {
    /// A fresh plant on core tier `tier` (gh:#2033): the default plant for
    /// the one-node tier, [`crate::physics::HtgrPlant::new_rz_porous`] for
    /// the R-Z tier. The placeholder tiers are refused (they fall back to the
    /// one-node math and would only mislabel the run).
    ///
    /// # Errors
    /// The R-Z tier's opening error; a placeholder tier.
    pub fn with_tier(tier: ReactorModelKind) -> Result<Self, String> {
        Self::with_tier_and_options(tier, PlantOptions::default())
    }

    /// [`Self::with_tier`] with the plant options `options` applied
    /// (gh:#1721).
    ///
    /// # Errors
    /// As [`Self::with_tier`].
    pub fn with_tier_and_options(tier: ReactorModelKind, options: PlantOptions) -> Result<Self, String> {
        let plant = match tier {
            ReactorModelKind::OneNodePorousMedia => crate::physics::HtgrPlant::new_one_node(),
            ReactorModelKind::RzPorous => match crate::physics::HtgrPlant::new_rz_porous() {
                Ok(p) => p,
                Err(e) => return Err(e),
            },
            ReactorModelKind::AxialSevenNode | ReactorModelKind::CoarseMeshGenFoam => {
                return Err(format!("tier {tier} is a placeholder; use one-node or rz"))
            }
        };
        let plant = options.apply(plant);
        Ok(Self {
            runtime: PlantRuntime::with_plant(plant),
            scratch: std::cell::RefCell::new(HtgrSnapshot::default()),
        })
    }
}

/// Plant options a headless run can ask for (gh:#1721).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlantOptions {
    /// `--held-pressure`: the held-pressure ablation
    /// ([`crate::physics::HtgrPlant::without_primary_pressure_state`]).
    pub held_pressure: bool,
    /// `--break-area-m2 <a>`: the area of the break a DLOFC opens \[m^2\]
    /// (default: the DN65 tube). An illustration of the parameter only: no
    /// SB-LOCA size is agreed (gh:#1716 child 3).
    pub break_area_m2: Option<f64>,
}

impl PlantOptions {
    /// Read `--held-pressure` and `--break-area-m2 <a>` from `args`.
    ///
    /// # Errors
    /// `--break-area-m2` without a positive number.
    pub fn from_args(args: &[String]) -> Result<Self, String> {
        let break_area_m2 = match args.iter().position(|a| a == "--break-area-m2") {
            None => None,
            Some(i) => match args.get(i + 1).and_then(|v| v.parse::<f64>().ok()) {
                Some(a) if a > 0.0 => Some(a),
                _ => return Err("--break-area-m2 needs a positive area in m^2".into()),
            },
        };
        Ok(Self { held_pressure: args.iter().any(|a| a == "--held-pressure"), break_area_m2 })
    }

    /// The plant with these options applied.
    pub fn apply(self, mut plant: crate::physics::HtgrPlant) -> crate::physics::HtgrPlant {
        if let Some(a) = self.break_area_m2 {
            plant.set_break_area(uom::si::f64::Area::new::<uom::si::area::square_meter>(a));
        }
        match self.held_pressure {
            true => plant.without_primary_pressure_state(),
            false => plant,
        }
    }
}

/// The core tier a headless run asks for (gh:#2033): `--tier rz` (the R-Z
/// core, ~~`--tier one-node` the default when the flag is absent~~ **the
/// default since stage 6**, 2026-12-01) or `--tier one-node` (the explicit
/// ablation).
///
/// # Errors
/// An unknown tier name, or `--tier` with no value.
pub fn tier_from_args(args: &[String]) -> Result<ReactorModelKind, String> {
    match args.iter().position(|a| a == "--tier") {
        None => Ok(ReactorModelKind::default()),
        Some(i) => match args.get(i + 1).map(String::as_str) {
            Some("rz") => Ok(ReactorModelKind::RzPorous),
            Some("one-node") => Ok(ReactorModelKind::OneNodePorousMedia),
            Some(other) => Err(format!("unknown --tier {other}; use rz or one-node")),
            None => Err("--tier needs a value: rz or one-node".into()),
        },
    }
}

impl Default for HtgrHeadless {
    fn default() -> Self {
        Self::new()
    }
}

impl HeadlessModel for HtgrHeadless {
    type Controls = PlantControls;
    type Sample = TraceRow;

    fn submit(&mut self, controls: PlantControls) {
        self.runtime.submit(controls);
    }

    fn tick(&mut self) {
        self.runtime.tick(Time::new::<second>(PLANT_TIMESTEP_S));
    }

    fn sample(&self, step: usize) -> TraceRow {
        let mut snap = self.scratch.borrow_mut();
        self.runtime.publish(&mut snap);
        TraceRow {
            step,
            sim_time_s: snap.sim_time_s,
            reactor_power_mw: snap.reactor_power_mw,
            prompt_power_mw: snap.prompt_power_mw,
            delayed_power_mw: snap.delayed_power_mw,
            fuel_temperature_k: snap.fuel_temperature_k,
            bed_temperature_k: snap.bed_temperature_k,
            helium_flow_kg_per_s: snap.helium_mass_flow_kg_per_s,
            core_inlet_k: snap.core_inlet_temp_k,
            core_outlet_k: snap.core_outlet_temp_k,
            hot_duct_k: snap.hot_duct_temp_k,
            sg_helium_outlet_k: snap.ihx_outlet_temp_k,
            sg_helium_duty_mw: snap.ihx_duty_mw,
            sg_secondary_duty_mw: snap.sg_secondary_duty_mw,
            passive_loss_mw: snap.passive_heat_loss_mw,
            circulator_work_mw: snap.circulator_power_mw,
            riser_heat_mw: snap.riser_heat_mw,
            reflector_k: snap.reflector_temp_k,
            rpv_k: snap.rpv_temp_k,
            e_source_j: snap.energy_source_j,
            e_stored_j: snap.energy_stored_j,
            e_to_steam_generator_j: snap.energy_to_steam_generator_j,
            e_to_rccs_j: snap.energy_to_rccs_j,
            e_circulator_work_j: snap.energy_circulator_work_j,
            e_other_boundary_j: snap.energy_other_boundary_j,
            e_residual_j: snap.energy_residual_j,
        }
    }

    fn csv_header() -> &'static str {
        TraceRow::csv_header()
    }

    fn sample_csv(s: &TraceRow) -> String {
        s.to_csv()
    }
}

impl HtgrHeadless {
    /// The running maximum of the peak fuel kernel (gh:#964), as the main
    /// page's indicator shows it. Headless mode's access to the same record.
    pub fn peak_fuel(&self) -> PeakFuelRecord {
        self.runtime.plant().peak_fuel_record()
    }
}

/// Advance a fresh plant for `cfg.steps` and return the sampled trace.
///
/// Single-threaded, no clock, no I/O. See the module docs on determinism.
#[cfg_attr(not(test), allow(dead_code))] // the regression tests' driver; `--headless` prints live through `run_and_print`
pub fn run(cfg: &HeadlessConfig) -> Vec<TraceRow> {
    // The one-node plant: the committed fixture's plant (`HtgrHeadless::new_one_node`).
    let mut model = HtgrHeadless::new_one_node();
    outram_park_digital_twin_engine::prelude::run(
        &mut model,
        cfg.controls.clone(),
        HeadlessRun {
            steps: cfg.steps,
            sample_every: cfg.sample_every,
        },
    )
}

/// [`run`], also returning the peak-fuel record (gh:#964) at the end of the
/// run. The trace is identical to [`run`]'s.
#[cfg_attr(not(test), allow(dead_code))] // the regression tests' driver; `--headless` prints live through `run_and_print`
pub fn run_with_peak(cfg: &HeadlessConfig) -> (Vec<TraceRow>, PeakFuelRecord) {
    // The one-node plant, as `run`.
    let mut model = HtgrHeadless::new_one_node();
    let rows = outram_park_digital_twin_engine::prelude::run(
        &mut model,
        cfg.controls.clone(),
        HeadlessRun {
            steps: cfg.steps,
            sample_every: cfg.sample_every,
        },
    );
    (rows, model.peak_fuel())
}

/// The control-volume list (gh:#1718) as CSV, after `steps` plant timesteps
/// at the default controls (`0` lists the plant as constructed).
/// Deterministic, like the trace: no wall clock, no I/O inside the loop.
/// The `--dump-cvs [steps]` entry point prints it; the structural columns of
/// the `0`-step list are pinned by
/// `physics::control_volumes::tests::the_control_volume_list_matches_the_pinned_fixture`.
pub fn dump_cvs(steps: usize) -> String {
    // The one-node plant: the pinned fixture's plant (`HtgrHeadless::new_one_node`).
    let mut runtime = PlantRuntime::with_plant(crate::physics::HtgrPlant::new_one_node());
    runtime.submit(PlantControls::default());
    for _ in 0..steps {
        runtime.tick(Time::new::<second>(PLANT_TIMESTEP_S));
    }
    crate::physics::control_volumes::control_volume_map(runtime.plant()).to_csv()
}

/// A DLOFC started partway through a headless run (2026-12-01), as the Map
/// tab's buttons start one in the GUI: `--dlofc-at <s>` (the ATWS case) or
/// `--dlofc-scram-at <s>` (the design-basis case, scram at 7.06 s).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DlofcAt {
    /// Plant time of the rupture \[s\].
    pub at_s: f64,
    /// The design-basis case (scram) rather than the ATWS one.
    pub scram: bool,
}

impl DlofcAt {
    /// Read `--dlofc-at <s>` or `--dlofc-scram-at <s>` from `args`.
    pub fn from_args(args: &[String]) -> Option<Self> {
        let value = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .and_then(|v| v.parse::<f64>().ok())
        };
        match (value("--dlofc-scram-at"), value("--dlofc-at")) {
            (Some(at_s), _) => Some(Self { at_s, scram: true }),
            (None, Some(at_s)) => Some(Self { at_s, scram: false }),
            (None, None) => None,
        }
    }

    /// The step the rupture is applied before.
    fn step(self) -> usize {
        (self.at_s / PLANT_TIMESTEP_S).round().max(0.0) as usize
    }
}

/// The accident a headless run starts partway through (2026-12-03): the
/// pressurised loss of forced cooling (`--lofc-at <s>`) or a DLOFC
/// (`--dlofc-at <s>` / `--dlofc-scram-at <s>`, [`DlofcAt`]).
///
/// **`Lofc` is the HTR-10 15 October 2003 test's event**: the circulator
/// trips, the primary stays pressurised (no break), the protection system
/// isolates the secondary [`crate::physics::SECONDARY_ISOLATION_DELAY_S`]
/// later ([`crate::physics::Scenario::Lofc`]), and the rods stay where they
/// are: the headless controls leave the protection system disarmed
/// (`rps_enabled: false`), so this is the ATWS the test ran.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TripAt {
    /// The pressurised LOFC without scram, the circulator tripping at
    /// `at_s` \[s\] of plant time.
    Lofc {
        /// Plant time of the circulator trip \[s\].
        at_s: f64,
    },
    /// A DLOFC, ATWS or design-basis.
    Dlofc(DlofcAt),
}

impl TripAt {
    /// Read `--lofc-at <s>`, `--dlofc-at <s>` or `--dlofc-scram-at <s>`.
    ///
    /// # Errors
    /// `--lofc-at` with no number after it, or `--lofc-at` together with a
    /// DLOFC flag (one accident per run).
    pub fn from_args(args: &[String]) -> Result<Option<Self>, String> {
        let dlofc = DlofcAt::from_args(args);
        match args.iter().position(|a| a == "--lofc-at") {
            None => Ok(dlofc.map(TripAt::Dlofc)),
            Some(i) => {
                let at_s = match args.get(i + 1).map(|v| v.parse::<f64>()) {
                    Some(Ok(v)) if v.is_finite() && v >= 0.0 => v,
                    Some(_) | None => return Err("--lofc-at needs a plant time in seconds, >= 0".into()),
                };
                match dlofc {
                    Some(_) => Err("--lofc-at and --dlofc-at / --dlofc-scram-at are exclusive: one accident per run".into()),
                    None => Ok(Some(TripAt::Lofc { at_s })),
                }
            }
        }
    }

    /// The step the trip is applied before.
    fn step(self) -> usize {
        match self {
            TripAt::Lofc { at_s } => (at_s / PLANT_TIMESTEP_S).round().max(0.0) as usize,
            TripAt::Dlofc(d) => d.step(),
        }
    }

    /// The controls from the trip on: `base` with the accident's switches.
    /// The rods and the protection system are `base`'s, untouched.
    fn controls(self, base: &PlantControls) -> PlantControls {
        let mut c = base.clone();
        c.circulator_tripped = true;
        match self {
            TripAt::Lofc { .. } => {}
            TripAt::Dlofc(d) => {
                c.dlofc = true;
                c.dlofc_scram = d.scram;
            }
        }
        c
    }
}

impl HtgrHeadless {
    /// The full snapshot now, for the trend log.
    fn snapshot(&self) -> HtgrSnapshot {
        let mut snap = self.scratch.borrow_mut();
        self.runtime.publish(&mut snap);
        snap.clone()
    }
}

/// Run and print the trace as CSV on stdout, **as it runs**. The
/// `--headless` entry point ([`RunMode::Headless`](outram_park_digital_twin_engine::run_mode::RunMode)).
///
/// The loop is [`run`]'s (submit, then tick and sample), so without a
/// `trip` the trace is the same rows; each row is printed when it is
/// taken, so a long run can be watched. `trip` starts a DLOFC or the
/// pressurised LOFC ([`TripAt`]) at its time. `trend`, when given, gets one row of
/// [`HtgrSnapshot::TREND_COLUMNS`] per plant second (the headless mode's
/// live log, maintainer 2026-12-01; a write error stops the log, not the
/// run). The peak-fuel record is printed on stderr at the end (not stdout,
/// so the CSV stays clean for the committed-fixture consumers).
pub fn run_and_print(
    cfg: &HeadlessConfig,
    trip: Option<TripAt>,
    mut trend: Option<outram_park_digital_twin_engine::trend_log::TrendLog>,
    tier: ReactorModelKind,
    options: PlantOptions,
) {
    let mut model = match HtgrHeadless::with_tier_and_options(tier, options) {
        Ok(m) => m,
        // CLI glue: nothing to run without a plant, and the message says why.
        Err(e) => {
            eprintln!("htgr_sim_v1 headless: cannot open tier {tier}: {e}");
            return;
        }
    };
    // The rods are the plant's opening rods (gh:#2033 stage 6; the headless
    // mode has no rod argument): the GUI's 0.45 on the one-node tier, the
    // solved insertion on the R-Z tier.
    let controls = PlantControls {
        control_rod_insertion_fraction: model.opening_rod_insertion(),
        ..cfg.controls.clone()
    };
    eprintln!("htgr_sim_v1 headless: rods at {:.6}", controls.control_rod_insertion_fraction);
    model.submit(controls.clone());
    println!("{}", TraceRow::csv_header());
    let every = cfg.sample_every.max(1);
    let log_every = (1.0 / PLANT_TIMESTEP_S).round().max(1.0) as usize;
    for step in 0..cfg.steps {
        if let Some(t) = trip.filter(|t| t.step() == step) {
            model.submit(t.controls(&controls));
        }
        model.tick();
        if step % every == 0 || step + 1 == cfg.steps {
            println!("{}", model.sample(step).to_csv());
        }
        if step % log_every == 0 {
            if let Some(log) = trend.as_mut() {
                let s = model.snapshot();
                match log.record(s.sim_time_s, &s.trend_row()) {
                    Ok(_) => {}
                    Err(e) => {
                        eprintln!("htgr_sim_v1: trend log stopped: {e}");
                        trend = None;
                    }
                }
            }
        }
    }
    eprintln!("{}", peak_line(&model.peak_fuel()));
}

/// The one-line peak-fuel report of a headless run.
pub fn peak_line(p: &PeakFuelRecord) -> String {
    if p.peak_k.is_finite() {
        format!(
            "peak fuel (one-node tier: kernel of a core-average pebble, NOT the core hot spot; \
             R-Z tier, gh:#2033: the hottest fuel-zone node): {:.2} K = {:.2} degC at t = {:.1} s",
            p.peak_k,
            p.peak_k - 273.15,
            p.time_s
        )
    } else {
        "peak fuel (kernel of a core-average pebble): not resolved by this tier".to_string()
    }
}

/// Print the Map tab's **Bounding air ingress** table (#453) as CSV: the
/// `--bounding-air-ingress` entry point. It is a bounding case, not a
/// transient (#420), so it runs no plant; the numbers are
/// `sembawang::lwr_comparison::bounding_comparison`'s, cached by
/// [`crate::physics::bounding_air_ingress::comparison`].
pub fn print_bounding_air_ingress() {
    use crate::physics::bounding_air_ingress as b;
    use sembawang::lwr_comparison::{Tier, ARM_COLUMNS};
    println!("# {}", b::CASE_LABEL);
    println!("# basis: {}", b::BASIS_LABEL);
    println!("# tier 1, {}", Tier::DesignBasis.label());
    println!("#   {}", b::DBA_LABEL);
    println!("#   {}", b::LWR_LABEL);
    println!("# tier 2, {}", Tier::BeyondDesignBasis.label());
    println!("#   HTR-10 KORA bound ({})", b::CASE_LABEL);
    println!("#   {}", b::SEVERE_LABEL);
    println!("#   assumption: {}", b::CONTAINED_LABEL);
    println!("# {}", b::WASH_LABEL);
    println!(
        "# natural deposition (both LWR LOCA arms): {}",
        b::DEPOSITION_LABEL
    );
    println!("# {}", b::f_ox_provenance());
    match b::comparison() {
        Err(e) => println!("# unavailable: {e}"),
        Ok(c) => {
            let i = c.incomplete;
            println!(
                "# FGR-incomplete share of released Bq (dose is a LOWER BOUND where > 0, #456): \
                 htr10_dba {:.4}, lwr_dba {:.4}, htr10_bound {:.4}, lwr_severe_loca {:.4}, \
                 wash1400 {:.4}",
                i.htr10_dba, i.lwr_dba, i.htr10_bound, i.lwr_severe_loca, i.wash1400
            );
            let keys: Vec<&str> = ARM_COLUMNS.iter().map(|k| k.csv_key).collect();
            println!("distance_m,class,{}", keys.join(","));
            for r in &c.rows {
                let cells: Vec<String> = r
                    .arm_doses_sv()
                    .iter()
                    .map(|v| v.map_or("pending".to_string(), |s| format!("{:.6e}", 1e3 * s)))
                    .collect();
                println!("{:.0},{:?},{}", r.distance_m, r.class, cells.join(","));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// The headless DLOFC switch and the live trend log (2026-12-01): the
    /// flags parse, a short run with a DLOFC at 1 s writes one trend row
    /// per plant second with the discharge counting up after the rupture,
    /// and the trend columns match the header. A harness check on the
    /// headless glue, not physics V&V.
    #[test]
    fn a_headless_dlofc_run_writes_the_live_trend_log() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(DlofcAt::from_args(&args(&["x", "--dlofc-at", "60"])), Some(DlofcAt { at_s: 60.0, scram: false }));
        assert_eq!(DlofcAt::from_args(&args(&["x", "--dlofc-scram-at", "5"])), Some(DlofcAt { at_s: 5.0, scram: true }));
        assert_eq!(DlofcAt::from_args(&args(&["x", "--headless"])), None);
        let path = std::env::temp_dir()
            .join("outram-park-trend-log-test")
            .join(format!("htgr_headless_{}.csv", std::process::id()));
        let log = match outram_park_digital_twin_engine::trend_log::TrendLog::create(&path, &HtgrSnapshot::TREND_COLUMNS, 1.0) {
            Ok(l) => l,
            Err(e) => panic!("the temp dir must be writable in a test: {e}"),
        };
        let cfg = HeadlessConfig { steps: 30, sample_every: 10, ..Default::default() };
        run_and_print(
            &cfg,
            Some(TripAt::Dlofc(DlofcAt { at_s: 1.0, scram: false })),
            Some(log),
            ReactorModelKind::OneNodePorousMedia,
            PlantOptions::default(),
        );
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => panic!("{e}"),
        };
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0].split(',').count(), 1 + HtgrSnapshot::TREND_COLUMNS.len());
        assert_eq!(lines.len(), 1 + 3, "rows at 0.1, 1.1 and 2.1 s: {text}");
        let discharged = HtgrSnapshot::TREND_COLUMNS.iter().position(|c| *c == "dlofc_discharged_kg").expect("column") + 1;
        let last: f64 = lines[3].split(',').nth(discharged).and_then(|v| v.parse().ok()).expect("a number");
        assert!(last > 0.0, "the blowdown has started by 2.1 s: {}", lines[3]);
        let _ = std::fs::remove_file(&path);
    }

    /// The headless `--tier` switch (gh:#2033): `--tier rz` opens the R-Z
    /// core tier, a short design-basis DLOFC run on it writes the trend log
    /// with the RCCS column finite and positive, and the placeholder tiers
    /// and unknown names are refused. A harness check on the headless glue,
    /// not physics V&V.
    #[test]
    fn a_headless_run_on_the_rz_tier_writes_the_live_trend_log() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(tier_from_args(&args(&["x", "--tier", "rz"])), Ok(ReactorModelKind::RzPorous));
        assert_eq!(tier_from_args(&args(&["x"])), Ok(ReactorModelKind::RzPorous));
        assert_eq!(tier_from_args(&args(&["x", "--tier", "one-node"])), Ok(ReactorModelKind::OneNodePorousMedia));
        assert!(tier_from_args(&args(&["x", "--tier", "seven"])).is_err());
        assert!(tier_from_args(&args(&["x", "--tier"])).is_err());
        assert!(HtgrHeadless::with_tier(ReactorModelKind::AxialSevenNode).is_err());
        let path = std::env::temp_dir()
            .join("outram-park-trend-log-test")
            .join(format!("htgr_headless_rz_{}.csv", std::process::id()));
        let log = match outram_park_digital_twin_engine::trend_log::TrendLog::create(&path, &HtgrSnapshot::TREND_COLUMNS, 1.0) {
            Ok(l) => l,
            Err(e) => panic!("the temp dir must be writable in a test: {e}"),
        };
        let cfg = HeadlessConfig { steps: 30, sample_every: 10, ..Default::default() };
        run_and_print(
            &cfg,
            Some(TripAt::Dlofc(DlofcAt { at_s: 1.0, scram: true })),
            Some(log),
            ReactorModelKind::RzPorous,
            PlantOptions::default(),
        );
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => panic!("{e}"),
        };
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1 + 3, "rows at 0.1, 1.1 and 2.1 s: {text}");
        let rccs = HtgrSnapshot::TREND_COLUMNS.iter().position(|c| *c == "rccs_mw").expect("column") + 1;
        let q: f64 = lines[3].split(',').nth(rccs).and_then(|v| v.parse().ok()).expect("a number");
        assert!(q.is_finite() && q > 0.0, "R-Z RCCS duty: {}", lines[3]);
        let _ = std::fs::remove_file(&path);
    }

    use super::*;

    /// The headless pressurised-LOFC switch (2026-12-03): `--lofc-at <s>`
    /// parses (and refuses a missing value or a second accident), and a
    /// short one-node run tripped at 1 s writes the trend log with the
    /// circulator at its trip floor, the primary still sealed (no
    /// discharge, inventory constant to 1e-9 kg), the rods where they were
    /// (no scram), and the steam generator duty gone once the secondary
    /// isolates 12 s after the trip. A harness check on the headless glue,
    /// not physics V&V.
    #[test]
    fn a_headless_lofc_run_trips_the_circulator_and_keeps_the_rods_and_the_pressure() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(TripAt::from_args(&args(&["x", "--lofc-at", "600"])), Ok(Some(TripAt::Lofc { at_s: 600.0 })));
        assert_eq!(
            TripAt::from_args(&args(&["x", "--dlofc-at", "60"])),
            Ok(Some(TripAt::Dlofc(DlofcAt { at_s: 60.0, scram: false })))
        );
        assert_eq!(TripAt::from_args(&args(&["x", "--headless"])), Ok(None));
        assert!(TripAt::from_args(&args(&["x", "--lofc-at"])).is_err());
        assert!(TripAt::from_args(&args(&["x", "--lofc-at", "soon"])).is_err());
        assert!(TripAt::from_args(&args(&["x", "--lofc-at", "5", "--dlofc-at", "6"])).is_err());
        let base = PlantControls::default();
        let c = TripAt::Lofc { at_s: 1.0 }.controls(&base);
        assert!(c.circulator_tripped && !c.dlofc && !c.dlofc_scram && !c.water_ingress);
        assert_eq!(c.control_rod_insertion_fraction, base.control_rod_insertion_fraction);
        assert_eq!(c.rps_enabled, base.rps_enabled);

        let path = std::env::temp_dir()
            .join("outram-park-trend-log-test")
            .join(format!("htgr_headless_lofc_{}.csv", std::process::id()));
        let log = match outram_park_digital_twin_engine::trend_log::TrendLog::create(&path, &HtgrSnapshot::TREND_COLUMNS, 1.0) {
            Ok(l) => l,
            Err(e) => panic!("the temp dir must be writable in a test: {e}"),
        };
        let cfg = HeadlessConfig { steps: 160, sample_every: 40, ..Default::default() };
        run_and_print(
            &cfg,
            Some(TripAt::Lofc { at_s: 1.0 }),
            Some(log),
            ReactorModelKind::OneNodePorousMedia,
            PlantOptions::default(),
        );
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => panic!("{e}"),
        };
        let _ = std::fs::remove_file(&path);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1 + 16, "rows at 0.1 ... 15.1 s: {text}");
        let col = |name: &str| HtgrSnapshot::TREND_COLUMNS.iter().position(|c| *c == name).expect("column") + 1;
        let at = |row: usize, name: &str| -> f64 {
            match lines[row].split(',').nth(col(name)).map(|v| v.parse::<f64>()) {
                Some(Ok(v)) => v,
                Some(Err(e)) => panic!("{name} in {}: {e}", lines[row]),
                None => panic!("{name} missing in {}", lines[row]),
            }
        };
        assert!(at(1, "helium_flow_kg_s") > 1.0, "rated-ish flow before the trip: {}", lines[1]);
        let last = lines.len() - 1;
        assert!(at(last, "helium_flow_kg_s") < 0.02, "trip floor after: {}", lines[last]);
        assert!(at(last, "dlofc_discharged_kg").is_nan(), "no break in a pressurised LOFC: {}", lines[last]);
        assert!(at(last, "break_flow_kg_s").is_nan(), "no break flow: {}", lines[last]);
        assert!((at(last, "primary_helium_kg") - at(1, "primary_helium_kg")).abs() < 1e-9, "sealed inventory");
        assert!(at(last, "primary_pressure_mpa") > 2.0, "still pressurised: {}", lines[last]);
        assert_eq!(at(last, "scram_insertion"), at(1, "scram_insertion"), "no scram");
        assert_eq!(at(last, "rod_insertion"), at(1, "rod_insertion"), "rods stay");
        assert_eq!(at(last, "sg_secondary_duty_mw"), 0.0, "secondary isolated 12 s after the trip: {}", lines[last]);
    }

    /// `--held-pressure` and `--break-area-m2` (gh:#1721) parse and reach
    /// the plant.
    #[test]
    fn the_plant_options_parse_and_apply() {
        let args: Vec<String> = ["x", "--headless", "--held-pressure", "--break-area-m2", "3e-4"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let o = PlantOptions::from_args(&args).expect("parses");
        assert!(o.held_pressure && o.break_area_m2 == Some(3e-4));
        let plant = o.apply(crate::physics::HtgrPlant::new_one_node());
        assert!(!plant.primary_pressure_is_modelled());
        assert!((plant.break_orifice().area_m2 - 3e-4).abs() < 1e-18);
        let bad: Vec<String> = ["--break-area-m2", "-1"].iter().map(|s| s.to_string()).collect();
        assert!(PlantOptions::from_args(&bad).is_err());
        assert_eq!(PlantOptions::from_args(&[]).expect("none"), PlantOptions::default());
    }

    /// `--dump-cvs` (gh:#1718): deterministic like the trace, headed, and
    /// its live columns move when the plant steps.
    #[test]
    fn dump_cvs_is_deterministic_and_lists_the_map() {
        let a = dump_cvs(3);
        assert_eq!(a, dump_cvs(3), "same steps, same bytes");
        assert!(a.starts_with(crate::physics::control_volumes::ControlVolumeMap::csv_header()));
        assert!(a.contains("\nprimary.cold_duct,"));
        assert_ne!(dump_cvs(0), a, "stepping moves the live columns");
    }

    /// The property the reference baseline rests on. If this fails, no
    /// committed fixture means anything.
    #[test]
    fn determinism_same_config_same_trace() {
        let cfg = HeadlessConfig {
            steps: 120,
            sample_every: 20,
            ..Default::default()
        };
        assert_eq!(run(&cfg), run(&cfg), "headless run is not deterministic");
    }

    /// **The reference baseline for the execution refactor (bead `op-fbou`).**
    ///
    /// Compares a headless run against `reference/baseline_default_commands.csv`,
    /// captured 2026-09-06 **before** any execution change.
    ///
    /// Its job is to prove that extracting kernels and changing who schedules
    /// them **changed nothing about the physics**. Serial extraction should keep
    /// this bit-exact; that is why the comparison is exact rather than
    /// tolerance-based. When parallel execution lands and reduction order
    /// legitimately changes, add a *separate* tolerance-based comparison rather
    /// than loosening this one.
    ///
    /// **This is a baseline of the current PEBBLE-BED model, and of what it does
    /// rather than what it should do.** It is not an HTR-10 reference and must
    /// never be cited as one — see `op-jyyp.11` for that. It becomes
    /// intentionally obsolete when `op-jyyp` rewrites the physics.
    ///
    /// ## Why the comparison is numeric rather than byte-exact (2026-09-10)
    ///
    /// It was byte-exact as originally written. That held only for as long as
    /// the compiler did not change. Upgrading the toolchain to satisfy
    /// `egui 0.36`'s MSRV (rustc 1.94.1 -> 1.98.1) moved **3 of the 121 rows by
    /// exactly one unit in the ninth printed decimal**:
    ///
    /// | row | field | reference | rustc 1.98.1 |
    /// |---|---|---|---|
    /// | 49 | `fuel_temperature_k` | 958.886919432 | 958.886919433 |
    /// | 57 | `reactor_power_mw` | 13.606869492 | 13.606869491 |
    /// | 119 | `fuel_temperature_k` | 952.091743384 | 952.091743385 |
    ///
    /// That is a relative difference of ~1e-12 — a handful of f64 ULP,
    /// consistent with a codegen change (instruction selection / FMA
    /// contraction) and inconsistent with any change in the physics, which
    /// would move these values in their leading digits, not their last. The
    /// two toolchains could not be A/B'd directly: rustc 1.94.1 can no longer
    /// build this crate at all, which is why it was replaced.
    ///
    /// So the comparison is now **field-by-field to 2e-9 absolute**, one unit
    /// in the last printed place. `step` still matches exactly, and so does
    /// the header. This keeps every bit of the test's original power — the
    /// refactor it guards would have to change a value by less than a
    /// part in 1e12 to slip through, which is not a thing an execution change
    /// does — while not making a compiler upgrade look like a physics
    /// regression.
    ///
    /// ## Regenerated 2026-09-29 (gh:#388, #391-#394) -- an intended physics change
    ///
    /// Regenerated with the command in the assertion message after the
    /// primary helium circuit became enthalpy-balance CVs (core-outlet lag and
    /// clamp deleted, cold-return CV with circulator work, bed fluid row on
    /// enthalpy over the 197 cm bed) and the trace gained 17 columns. The
    /// kinetics/bed columns moved (before -> after, same build otherwise):
    ///
    /// | t | power | fuel node | bed |
    /// |---|---|---|---|
    /// | 0.1 s | 134.836987 -> 134.832263 MW | 972.4238 -> 972.4267 K | 950.0836 -> 950.0941 K |
    /// | 2.6 s | 334.397946 -> 334.476671 MW | 1396.5857 -> 1396.6020 K | 1050.6255 -> 1050.5726 K |
    /// | 100.1 s | 12.515127 -> 12.465065 MW | 1329.6669 -> 1329.6947 K | 1313.6666 -> 1313.7537 K |
    /// | 297.6 s | 16.162937 -> **16.115180 MW (-0.30 %)** | 1323.4121 -> 1323.3959 K | 1303.4258 -> **1303.4671 K** |
    ///
    /// The late-time power falls by ~48 kW: the 52 kW of circulator work now
    /// reaches the helium (it was computed and discarded), so the core needs
    /// that much less fission power at the same feedback balance. At 300 s the
    /// new columns read core inlet 522.67 K, core outlet 1206.47 K, SG helium
    /// duty 15.3168 MW, passive loss 0.7345 MW, circulator work 0.0519 MW, and
    /// a cumulative ledger residual of -4.0e-4 J on 8.16e9 J of source.
    ///
    /// ## Regenerated again 2026-09-29 (gh:#395, #396) -- the passive path in the bed's solve
    ///
    /// | t | power | bed | passive loss | reflector |
    /// |---|---|---|---|---|
    /// | 0.1 s | 134.832263 -> 134.831961 MW | 950.0941 -> 950.0948 K | 0.2541 -> 0.2859 MW | 684.74 -> 736.19 K |
    /// | 100.1 s | 12.465065 -> 12.478451 MW | 1313.7537 -> 1313.7282 K | 0.7505 -> 0.8027 MW | 685.00 -> 736.58 K |
    /// | 297.6 s | 16.115180 -> **16.125588 MW (+0.06 %)** | 1303.4671 -> 1303.4583 K | 0.7345 -> **0.7848 MW (+6.8 %)** | 685.53 -> 737.38 K |
    ///
    /// The passive loss at power rises by the Achenbach flow-dispersion and
    /// wall-film legs (the bed -> reflector leg is more conductive under
    /// forced flow), and the reflector opens in equilibrium with that, 51 K
    /// hotter. Ledger residual at 300 s: +3.1e-4 J on 8.16e9 J.
    ///
    /// ## Regenerated again 2026-09-29 (gh:#397) -- the riser leg
    ///
    /// | t | power | core inlet | passive loss / to risers | reflector / RPV |
    /// |---|---|---|---|---|
    /// | 0.1 s | 134.831961 -> 134.832817 MW | 515.98 -> 516.79 K | 0.2859 -> 0.5559 / 0.4451 MW | 736.2 -> 569.0 / 500.6 -> 426.1 K |
    /// | 297.6 s | 16.125588 -> **16.114366 MW** | 522.24 -> **537.40 K** | 0.7848 -> 1.0936 / 0.3334 MW | 737.4 -> 571.0 / 500.6 -> 426.1 K |
    ///
    /// The risers hold the reflector ~166 K cooler, so more heat leaves the
    /// bed sideways; about a third of it returns to the core inlet through the
    /// cold return. Ledger residual at 300 s: -1.4e-4 J on 8.16e9 J.
    ///
    /// ## Not regenerated since the gh:#403 inventory change, the SG merge
    /// (gh:#319), the single beta (gh:#387) and the uncredited building
    /// (gh:#409)
    ///
    /// Also not re-measured since af7991ca2a (cold return split into cold-duct + RPV-annuli CVs); pending validation work.
    ///
    /// Nor since the default helium flow moved from 4.3 to 1.29 kg/s
    /// (2026-10-01, maintainer direction): the fixture was captured at the
    /// old default commands and the run now starts from a different state.
    /// Pending validation work.
    ///
    /// The fixture is stale against all four; per the maintainer's
    /// 2026-09-29 direction it is **not re-measured; pending validation
    /// work**. Expect this ignored test to fail until then.
    ///
    /// **This is not the loosening the note below warns against.** When
    /// parallel execution lands and reduction order legitimately changes,
    /// *that* still wants its own separate, deliberately-tolerant comparison;
    /// this tolerance is far too tight to absorb it.
    ///
    /// **Not re-measured since gh:#1721 (2026-12-03, branch
    /// `claude/helium-pressure-1721`); pending validation work.** That change
    /// made the primary pressure a state (it moves the normal-operation
    /// trace through the helium density) and added the `e_other_boundary_j`
    /// column, so the committed fixture's header and rows are stale.
    #[test]
    #[ignore = "over the 1-minute headless budget (maintainer direction, 2026-09-27): settles or sweeps the WHOLE plant, which runs at ~4.5x real time, so this is minutes to tens of minutes. Run explicitly with --ignored when the transient itself is the subject."]
    fn matches_the_recorded_reference_baseline() {
        let fixture = include_str!("reference/baseline_default_commands.csv");
        let cfg = HeadlessConfig {
            steps: 3000,
            sample_every: 25,
            ..Default::default()
        };

        let produced: Vec<String> = std::iter::once(TraceRow::csv_header().to_string())
            .chain(run(&cfg).iter().map(|r| r.to_csv()))
            .collect();
        let expected: Vec<&str> = fixture.lines().filter(|l| !l.is_empty()).collect();

        assert_eq!(
            produced.len(),
            expected.len(),
            "row count changed: produced {} vs reference {}",
            produced.len(),
            expected.len()
        );

        /// One unit in the last place printed by [`TraceRow::to_csv`]'s
        /// `{:.9}`. Two rows that agree to this have the same physics; see the
        /// toolchain note on the enclosing test for why exact string equality
        /// is not the right bar.
        const LAST_PRINTED_PLACE: f64 = 2e-9;

        let regenerate = "If this is an intended physics change, regenerate with:\n  \
             cargo run --release --example htgr_sim_v1 -- --headless 3000 25 \
             > examples/htgr_sim_v1/reference/baseline_default_commands.csv\n  \
             If it is NOT intended, the execution refactor changed the physics.";

        // Row 0 is the header: no numbers in it, so it must match verbatim.
        assert_eq!(
            produced[0], expected[0],
            "trace header changed\n  produced: {}\n  reference: {}\n{regenerate}",
            produced[0], expected[0]
        );

        for (i, (got, want)) in produced.iter().zip(expected.iter()).enumerate().skip(1) {
            let got_fields: Vec<&str> = got.split(',').collect();
            let want_fields: Vec<&str> = want.split(',').collect();
            assert_eq!(
                got_fields.len(),
                want_fields.len(),
                "field count changed at row {i}\n  produced: {got}\n  reference: {want}"
            );

            // `step` is an integer index, not a measurement -- exact or bust.
            assert_eq!(
                got_fields[0], want_fields[0],
                "step index diverged at row {i}\n  produced: {got}\n  reference: {want}"
            );

            for (column, (g, w)) in got_fields.iter().zip(want_fields.iter()).enumerate().skip(1) {
                let g: f64 = g.parse().expect("produced field is not a number");
                let w: f64 = w.parse().expect("reference field is not a number");
                assert!(
                    (g - w).abs() <= LAST_PRINTED_PLACE,
                    "reference baseline diverged at row {i}, column {column} \
                     ({g} vs {w}, delta {:.3e} > {LAST_PRINTED_PLACE:.0e})\n  \
                     produced: {got}\n  reference: {want}\n{regenerate}",
                    g - w
                );
            }
        }
    }

    /// **The global energy balance closes from the CSV itself** (gh:#394).
    ///
    /// Methodology: 60 s headless run from the default commands, sampled every
    /// 10 steps; re-parse each printed row and require `e_source +
    /// e_circulator_work - e_stored - e_to_steam_generator - e_to_rccs
    /// - e_other_boundary` (the last since gh:#1721: the pressure step moves
    /// shell gas across the SG boundary in normal operation too) to
    /// equal `e_residual` to the printing precision (13 significant figures
    /// of the largest term), and `|e_residual|` below 1e-9 of `e_source`. This
    /// checks that the columns are the ledger's, not merely that the plant
    /// conserves energy (that is `physics::tests::the_whole_plant_conserves_energy_from_fission_to_the_steam_generator`).
    #[test]
    fn the_trace_carries_a_closing_energy_balance() {
        let rows = run(&HeadlessConfig {
            steps: 600,
            sample_every: 10,
            ..Default::default()
        });
        for row in &rows {
            let fields: Vec<f64> = row
                .to_csv()
                .split(',')
                .map(|f| f.parse().expect("numeric field"))
                .collect();
            let n = fields.len();
            let (src, stored, sg, rccs, work, other, res) = (
                fields[n - 7],
                fields[n - 6],
                fields[n - 5],
                fields[n - 4],
                fields[n - 3],
                fields[n - 2],
                fields[n - 1],
            );
            let scale = src.abs().max(stored.abs()).max(sg.abs()).max(other.abs()).max(1.0);
            assert!(
                (src + work - stored - sg - rccs - other - res).abs() <= 1e-11 * scale,
                "row {}: the printed ledger does not close",
                row.step
            );
            assert!(
                res.abs() <= 1e-9 * src.abs().max(1.0),
                "row {}: residual {res} J",
                row.step
            );
        }
    }

    /// A plant stepped from `PlantCommands::default()` should hold near its
    /// operating point, not run away. This is a sanity check on the harness,
    /// deliberately loose -- it is NOT a physics validation.
    #[test]
    fn default_commands_hold_the_plant_bounded() {
        let trace = run(&HeadlessConfig {
            steps: 600,
            sample_every: 100,
            ..Default::default()
        });
        assert!(!trace.is_empty());
        for row in &trace {
            assert!(
                row.reactor_power_mw.is_finite() && row.fuel_temperature_k.is_finite(),
                "non-finite state at step {}: {:?}",
                row.step,
                row
            );
            assert!(
                row.fuel_temperature_k > 250.0 && row.fuel_temperature_k < 3000.0,
                "fuel temperature left any physical range at step {}: {} K",
                row.step,
                row.fuel_temperature_k
            );
        }
    }

    /// The headless path exposes the peak-fuel record (gh:#964): `run_with_peak`
    /// returns the same trace as `run`, a finite maximum at a time inside the
    /// run, no lower than the last sampled kernel-bearing state implies, and
    /// the report line says what the number is.
    #[test]
    fn headless_exposes_the_peak_fuel_record() {
        let cfg = HeadlessConfig {
            steps: 300,
            sample_every: 50,
            ..Default::default()
        };
        let (rows, peak) = run_with_peak(&cfg);
        assert_eq!(rows, run(&cfg));
        assert!(peak.peak_k.is_finite() && peak.peak_k > 400.0);
        assert!(peak.time_s > 0.0 && peak.time_s <= 300.0 * PLANT_TIMESTEP_S + 1e-9);
        let line = peak_line(&peak);
        assert!(line.contains("core-average pebble") && line.contains("NOT the core hot spot"));
        assert!(peak_line(&PeakFuelRecord::empty()).contains("not resolved by this tier"));
    }
}
