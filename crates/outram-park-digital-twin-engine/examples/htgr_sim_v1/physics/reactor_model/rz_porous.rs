//! The **R-Z porous core tier** (gh:#2033): the workspace's transient R-Z
//! HTR-10 core, carried by this plant in place of the one-node bed.
//!
//! **Reuse, not new physics.** The model is
//! `outram_foam_appbuilder_lib::htr10_rz::Htr10RzTransientCore` (transient
//! R-Z solid, quasi-steady porous helium with buoyancy, so **in-vessel
//! natural circulation**, lagged fuel-zone and dummy-pebble nodes, the
//! TECDOC-1694 side reflector, barrel, RPV, cavity and RCCS), wrapped for a
//! loop by `tampines::htr10_primary_loop::RzPorousCore` (power in; flow,
//! inlet temperature and pressure as the boundary; its own sub-cycled time
//! step). The coupling copies `nee_soon::htr10_th_transient::CoupledTransient`.
//! Its V&V record, which this tier inherits and does not repeat, is
//! `crates/nee_soon/verification_and_validation/htr10_rz_transients/README.md`
//! (the geometry drawings are its Sec 5). This module only maps the plant's
//! interface onto it.
//!
//! # What the plant hands it, and what it hands back
//!
//! - **Power in** = the kinetics' thermal power, `f_prompt P + P_decay`,
//!   deposited with the R-Z power shape. On this tier the kinetics fuel
//!   node is bypassed (maintainer decision on stage 4, 2026-12-01): the R-Z
//!   fuel zones are the one fuel model. See
//!   `kinetics::HtgrKinetics::step_on_rz_fuel_zones`.
//! - **Boundary** = the loop's flow, the core-inlet (RPV-annuli CV)
//!   temperature, and `HtgrPlant::primary_pressure`, so a DLOFC
//!   depressurises the core gas (gh:#2020's readout; still not a state of
//!   the plant's helium CVs, #1721).
//! - **Back** = the helium leaving the core, as an enthalpy:
//!   `h_out = h_in + c_p,RZ (T_out - T_in)` with the R-Z gas's own outlet
//!   and inlet temperatures and its own `c_p` (`flow::HELIUM_CP`), so the
//!   helium carries exactly the enthalpy rise the R-Z gas solve computed.
//!   The rise is held between R-Z steps, as the wrapper holds its response.
//!
//! # What this tier owns that the plant otherwise models
//!
//! The R-Z mesh contains the side, top and bottom reflectors, the riser
//! channels, the barrel, the RPV and the RPV-to-RCCS radiation and cavity
//! convection. So on this tier the plant's `decay_heat_removal::CoreToRccsPath`
//! is **bypassed** (not stepped), and no riser heat is handed to the
//! RPV-annuli CV: the R-Z inlet chain (annulus, risers, top plenum) already
//! preheats the gas, inside `T_out - T_in`.
//!
//! **Counted twice, stated:** the gas of the RPV annuli and risers is the
//! plant's RPV-annuli CV (its inventory and its `M / m_dot` delay) **and**
//! the R-Z's quasi-steady inlet chain (no inventory, no delay). The R-Z gas
//! holds no storage (`Htr10RzTransientCore`'s module docs: ~tens of kJ/K),
//! so no energy is counted twice, but the path appears twice: the helium
//! sees the annuli's transport delay, then the riser preheating
//! instantaneously.
//!
//! # Energy (stage 3)
//!
//! [`RzStepEnergy`] per call: the source handed in, the change of the
//! core's stored energy **including** the sub-cycling buffer
//! (`RzPorousCore::pending_energy`, power handed in but not yet
//! deposited), and, on a call that completed an R-Z step, the heat the
//! solid gave the gas and the RCCS over that step. The helium side then
//! carries `m_dot (h_out - h_in) dt` per plant step; the difference from
//! what the solid gave the gas is the plant ledger's named
//! `core_gas_split` term (`super::super::PlantEnergyLedger`), not a residual.
//!
//! > Research, education and V&V only. AI draft, unreviewed; not in
//! > validation (engine `AGENTS.md`).

use outram_foam_appbuilder_lib::htr10_rz::flow::HELIUM_CP;
use outram_foam_appbuilder_lib::htr10_rz::{CoreFeedbackTemperatures, TransientCoreOptions};
use tampines::htr10_primary_loop::{CoreBoundary, RzCoreTimeStep, RzPorousCore};
use uom::si::available_energy::joule_per_kilogram;
use uom::si::energy::joule;
use uom::si::f64::{
    AvailableEnergy, HeatCapacity, MassRate, Power, Pressure, ThermodynamicTemperature, Time,
};
use uom::si::heat_capacity::joule_per_kelvin;
use uom::si::mass_rate::kilogram_per_second;
use uom::si::power::watt;
use uom::si::thermodynamic_temperature::kelvin;
use uom::si::time::second;

use super::one_node::FuelStackTemperatures;

/// Reference temperature of the stored-energy ledger \[K\]. Any fixed value
/// gives the same changes; 293.15 K keeps every material inside its
/// tabulated range.
const STORED_ENERGY_REFERENCE_K: f64 = 293.15;

/// Linear-solver tolerance of the R-Z solid solve on this tier (normalised
/// CG residual): **1e-14**, tighter than the 1e-12 the R-Z model builds
/// with. A numerical control, not physics. At 1e-12 the plant ledger's
/// worst step during a DLOFC was **3.1e-9** of the step's gross energy
/// (2026-12-01, `the_whole_plant_conserves_energy_on_the_rz_tier`), all of
/// it the R-Z core's own closure (~6e-3 J per 1 s step), above the 1e-9
/// gate. A 100x tighter Picard tolerance (1e-8 K) did not move it (3.04e-9);
/// the linear residual is what sets it. The procedure was tightened, the
/// gate was not moved. The result is in `reference/rz_tier_dlofc.md`,
/// "Stage 3".
pub const PLANT_RZ_LINEAR_TOLERANCE: f64 = 1.0e-14;

/// The R-Z core's own time step on this tier: **1 s throughout**.
///
/// `RzCoreTimeStep::base` is 1 s for the first 1000 s of a transient and
/// 5 s after, because `nee_soon`'s cases start their transient at `t = 0`.
/// A plant run has no such start (an operator trips it at any time), so
/// the early step is kept throughout. Its size against 0.5 s is measured in
/// the `nee_soon` V&V README (`DT-HALF`: re-criticality -53 s in 7426 s).
pub fn plant_rz_time_step() -> RzCoreTimeStep {
    RzCoreTimeStep {
        early: Time::new::<second>(1.0),
        late: Time::new::<second>(1.0),
        switch_at: Time::new::<second>(0.0),
    }
}

/// The R-Z model options this tier runs: `nee_soon`'s `RZ-BASE`
/// (`TransientCoreOptions::htr10_lofc`: the as-run 2005 LOFC core, Tab 2.56
/// power shape, 20 cm cells, buoyancy ON, lagged fuel and dummy nodes).
/// **A stated choice:** it is the configuration with a V&V record. The
/// plant runs at other powers and flows than that test (the shape is
/// normalised, so the level scales), and the 10 MW FPIC map (Tab 2.6) is
/// the alternative a full-power plant would argue for; not compared here.
/// **Since stage 6** the plant opens at that test's power
/// (`RZ_OPENING_POWER_W`, 3315 kW), the state the Tab 2.56 map describes.
///
/// **One numerical control tightened (stage 6, 2026-12-01):** the steady
/// outer-iteration tolerance, [`PLANT_RZ_STEADY_TOLERANCE_K`].
pub fn plant_rz_options() -> TransientCoreOptions {
    TransientCoreOptions {
        steady_tolerance_k: PLANT_RZ_STEADY_TOLERANCE_K,
        ..TransientCoreOptions::htr10_lofc()
    }
}

/// Steady outer-iteration tolerance of the R-Z core on this tier \[K\]:
/// **1e-5**, tighter than `htr10_lofc`'s 1e-4. A numerical control, not
/// physics. At 1e-4 the cited-power opening (stage 6, one cold steady solve
/// at 3.315 MW) closed its heat balance `(Q_gas + Q_RCCS) / P` to
/// 1 - 1.23e-6, outside the opening gate's 1e-6 (the stage 2-5 rods-in
/// opening passed at 7.2e-7 only because its last regula-falsi solve was
/// warm-started); a warm restart at 1e-4 reached only 1 - 1.06e-6, and
/// 1e-6 K did not converge in 400 outer passes. At 1e-5 K: 1 - 1.1e-7
/// (2026-12-01). The procedure was tightened, the gate was not moved.
pub const PLANT_RZ_STEADY_TOLERANCE_K: f64 = 1.0e-5;

/// Energy terms of one [`RzPorousTier::advance`] call \[J\].
///
/// `source = storage + to_gas + to_rccs` to the R-Z solver's own closure:
/// the core's balance, `storage` including the sub-cycling buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RzStepEnergy {
    /// Power handed in, `P dt`.
    pub source: f64,
    /// Change of the core's stored energy (solid, fuel and dummy nodes) plus
    /// the change of the not-yet-deposited buffer.
    pub storage: f64,
    /// Heat the solid gave the gas over the R-Z step completed in this call
    /// (`heat_to_gas` with the end-of-step solid, times the step), else 0.
    pub to_gas: f64,
    /// Heat out through the RPV side wall and both heads over that step,
    /// else 0.
    pub to_rccs: f64,
}

/// The R-Z core with the plant-side bookkeeping. `Clone` so the plant's
/// corrector loop can restore it exactly (its whole state is owned data).
#[derive(Debug, Clone)]
pub struct RzPorousTier {
    core: RzPorousCore,
    /// `c_p,RZ (T_out - T_in)` of the last R-Z step \[J/kg\].
    gas_enthalpy_rise: f64,
    /// What the hot duct is handed \[J/kg\].
    helium_outlet_enthalpy: f64,
    /// R-Z core time at which the kinetics' Doppler node was last re-synced
    /// \[s\]; `NAN` before the first.
    fuel_synced_at_s: f64,
    last_energy: RzStepEnergy,
}

fn boundary(
    flow: MassRate,
    inlet: ThermodynamicTemperature,
    pressure: Pressure,
) -> CoreBoundary {
    CoreBoundary {
        mass_flow: flow,
        cold_nozzle_temperature: inlet,
        hot_nozzle_temperature: inlet,
        pressure,
    }
}

impl RzPorousTier {
    /// Build the R-Z core and solve its steady state at `power`, `flow`,
    /// the core inlet `inlet` and `pressure` (`RzPorousCore::steady_state`):
    /// the tier **opens at a steady state** (the stage 2 gate).
    ///
    /// # Errors
    /// The R-Z build or steady-solve error, as text; a non-finite outlet.
    pub fn open_at_steady_state(
        power: Power,
        flow: MassRate,
        inlet: ThermodynamicTemperature,
        pressure: Pressure,
    ) -> Result<Self, String> {
        let mut core = match RzPorousCore::new(plant_rz_options(), plant_rz_time_step()) {
            Ok(c) => c,
            Err(e) => return Err(format!("R-Z core build: {e}")),
        };
        core.set_solid_linear_tolerance(PLANT_RZ_LINEAR_TOLERANCE);
        let mut tier = Self {
            core,
            gas_enthalpy_rise: 0.0,
            helium_outlet_enthalpy: 0.0,
            fuel_synced_at_s: f64::NAN,
            last_energy: RzStepEnergy::default(),
        };
        match tier.resolve_steady(power, flow, inlet, pressure) {
            Ok(()) => Ok(tier),
            Err(e) => Err(e),
        }
    }

    /// Re-solve the steady state at a new `power` and boundary, warm-started
    /// from the current solid (the R-Z steady solve iterates from the state
    /// it holds). Used by the plant's critical opening, which searches the
    /// power the rods hold (`HtgrPlant::new_rz_porous`).
    ///
    /// # Errors
    /// The R-Z steady-solve error, as text; a non-finite outlet.
    pub fn resolve_steady(
        &mut self,
        power: Power,
        flow: MassRate,
        inlet: ThermodynamicTemperature,
        pressure: Pressure,
    ) -> Result<(), String> {
        let response = match self.core.steady_state(power, &boundary(flow, inlet, pressure)) {
            Ok(r) => r,
            Err(e) => return Err(format!("R-Z core steady state: {e}")),
        };
        let t_out = response.outlet_temperature.get::<kelvin>();
        if !t_out.is_finite() {
            return Err(format!("R-Z core steady state: outlet temperature {t_out} K"));
        }
        let rise = HELIUM_CP * (t_out - inlet.get::<kelvin>());
        let h_in = super::one_node::helium_enthalpy_at(inlet).get::<joule_per_kilogram>();
        self.gas_enthalpy_rise = rise;
        self.helium_outlet_enthalpy = h_in + rise;
        self.fuel_synced_at_s = f64::NAN;
        self.last_energy = RzStepEnergy::default();
        Ok(())
    }

    /// Advance by `dt` with `power` deposited and the loop state as the
    /// boundary; the R-Z core steps when its own 1 s step is reached.
    /// `inlet_enthalpy` is what the RPV-annuli CV hands the core this step
    /// (the plant's seam), `inlet` its temperature.
    ///
    /// # Errors
    /// The R-Z step error as text (negative power or flow, a solver
    /// failure); a non-finite outlet temperature.
    #[cfg_attr(not(test), allow(dead_code))] // the tier's tests; the plant hands its sink (`advance_with_graphite_sink`)
    pub fn advance(
        &mut self,
        dt: Time,
        power: Power,
        flow: MassRate,
        inlet_enthalpy: AvailableEnergy,
        inlet: ThermodynamicTemperature,
        pressure: Pressure,
    ) -> Result<(), String> {
        self.advance_with_graphite_sink(
            dt,
            power,
            Power::new::<watt>(0.0),
            flow,
            inlet_enthalpy,
            inlet,
            pressure,
        )
    }

    /// [`Self::advance`] with `graphite_sink` drawn from the bed's pebble
    /// graphite, not from the fuel zones (gh:#2033): the plant's net
    /// graphite chemistry, the water ingress's endothermic graphite-steam
    /// reaction less any air-oxidation heat, applied where the one-node
    /// tier applies it (the bed graphite's own energy balance;
    /// `HtgrPlant::step`). The fission + decay `power` stays in the fuel
    /// zones and must be non-negative; the sink may exceed it, as it may on
    /// the one-node tier. It rides the power shape (a stated
    /// approximation; `Htr10RzTransientCore::step_with_graphite_sink`).
    /// The ledger's `source` is the net `(power - graphite_sink) dt`.
    ///
    /// # Errors
    /// As [`Self::advance`]; a non-finite sink.
    #[allow(clippy::too_many_arguments)]
    pub fn advance_with_graphite_sink(
        &mut self,
        dt: Time,
        power: Power,
        graphite_sink: Power,
        flow: MassRate,
        inlet_enthalpy: AvailableEnergy,
        inlet: ThermodynamicTemperature,
        pressure: Pressure,
    ) -> Result<(), String> {
        let e0 = self.stored_energy_j();
        let t0 = self.core_time_s();
        match self
            .core
            .advance_with_graphite_sink(dt, power, graphite_sink, &boundary(flow, inlet, pressure))
        {
            Ok(_) => {}
            Err(e) => return Err(format!("R-Z core step: {e}")),
        }
        let t1 = self.core_time_s();
        let mut energy = RzStepEnergy {
            source: (power - graphite_sink).get::<watt>() * dt.get::<second>(),
            storage: self.stored_energy_j() - e0,
            to_gas: 0.0,
            to_rccs: 0.0,
        };
        if t1 > t0 {
            let h = t1 - t0;
            let (to_gas, to_rccs, t_out) = match self.core.last_report() {
                Some(r) => (
                    r.heat_to_gas.get::<watt>(),
                    r.heat_to_rccs_and_heads.get::<watt>(),
                    r.outlet_temperature.get::<kelvin>(),
                ),
                None => return Err("R-Z core stepped without a report".into()),
            };
            if !t_out.is_finite() {
                return Err(format!("R-Z core step: outlet temperature {t_out} K"));
            }
            energy.to_gas = to_gas * h;
            energy.to_rccs = to_rccs * h;
            self.gas_enthalpy_rise = HELIUM_CP * (t_out - inlet.get::<kelvin>());
        }
        self.helium_outlet_enthalpy =
            inlet_enthalpy.get::<joule_per_kilogram>() + self.gas_enthalpy_rise;
        self.last_energy = energy;
        Ok(())
    }

    /// The R-Z core's own clock \[s\].
    fn core_time_s(&self) -> f64 {
        self.core.core().time().get::<second>()
    }

    /// The R-Z core's own clock \[s\], for the rollback test.
    #[cfg(test)]
    pub fn core_time_for_tests(&self) -> f64 {
        self.core_time_s()
    }

    /// Stored energy above [`STORED_ENERGY_REFERENCE_K`] plus the
    /// sub-cycling buffer \[J\].
    pub fn stored_energy_j(&self) -> f64 {
        let reference = ThermodynamicTemperature::new::<kelvin>(STORED_ENERGY_REFERENCE_K);
        self.core.core().stored_energy(reference).get::<joule>()
            + self.core.pending_energy().get::<joule>()
    }

    /// Energy terms of the last [`Self::advance`].
    pub fn last_step_energy(&self) -> RzStepEnergy {
        self.last_energy
    }

    /// The helium enthalpy handed to the hot duct \[J/kg\].
    pub fn helium_outlet_enthalpy(&self) -> AvailableEnergy {
        AvailableEnergy::new::<joule_per_kilogram>(self.helium_outlet_enthalpy)
    }

    /// Feedback temperatures now (power-weighted fuel zones, power-weighted
    /// pebble graphite, volume-mean reflector graphite).
    pub fn feedback(&self) -> CoreFeedbackTemperatures {
        self.core.core().feedback()
    }

    /// Total fuel-zone heat capacity \[J/K\]: the capacity of the kinetics'
    /// Doppler predictor on this tier.
    pub fn fuel_zone_heat_capacity(&self) -> HeatCapacity {
        HeatCapacity::new::<joule_per_kelvin>(self.core.core().fuel_zone_heat_capacity())
    }

    /// The R-Z fuel temperature for the kinetics' Doppler node, **once per
    /// R-Z step**: `Some` (the power-weighted fuel zones) when the core has
    /// stepped since the last call, `None` otherwise. Between R-Z steps the
    /// kinetics carries the node adiabatically (its module docs).
    pub fn take_fuel_resync(&mut self) -> Option<ThermodynamicTemperature> {
        let now = self.core_time_s();
        if now == self.fuel_synced_at_s {
            return None;
        }
        self.fuel_synced_at_s = now;
        Some(self.feedback().fuel)
    }

    /// Volume mean of the pebbles of the heated bed \[K\]: **the bed
    /// average**, never a peak.
    pub fn pebble_mean_temperature(&self) -> ThermodynamicTemperature {
        self.core.core().pebble_mean_temperature()
    }

    /// The hottest fuel-zone node \[K\]: a zone mean of the hottest cell,
    /// below that cell's hottest kernel by the zone's internal profile
    /// (not resolved by the R-Z model).
    pub fn peak_fuel_temperature(&self) -> ThermodynamicTemperature {
        let core = self.core.core();
        let peak = core
            .heated_cells()
            .iter()
            .filter_map(|&c| core.fuel_temperature(c))
            .map(|t| t.get::<kelvin>())
            .fold(f64::NAN, f64::max);
        ThermodynamicTemperature::new::<kelvin>(peak)
    }

    /// The **centre** fuel-zone node \[K\]: the heated cell nearest the axis
    /// at the mid-height of the heated bed (the bed's geometric centre, the
    /// place a DLOFC's heat has farthest to go). Fixed by geometry, not by
    /// where the temperature peaks.
    pub fn centre_fuel_temperature(&self) -> ThermodynamicTemperature {
        use uom::si::length::meter;
        let core = self.core.core();
        let mesh = core.solid().field().mesh();
        let heated = core.heated_cells();
        let zs: Vec<f64> = heated.iter().map(|&c| mesh.cell_centre(c).1.get::<meter>()).collect();
        let (z_lo, z_hi) = zs
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), z| (a.min(*z), b.max(*z)));
        let z_mid = 0.5 * (z_lo + z_hi);
        let centre = heated.iter().min_by(|&&a, &&b| {
            let (ra, za) = mesh.cell_centre(a);
            let (rb, zb) = mesh.cell_centre(b);
            let da = ((za.get::<meter>() - z_mid).abs(), ra.get::<meter>());
            let db = ((zb.get::<meter>() - z_mid).abs(), rb.get::<meter>());
            da.partial_cmp(&db).unwrap_or(core::cmp::Ordering::Equal)
        });
        match centre.and_then(|&c| core.fuel_temperature(c)) {
            Some(t) => t,
            None => ThermodynamicTemperature::new::<kelvin>(f64::NAN),
        }
    }

    /// The fuel stack the release channel and the peak-fuel display read,
    /// from the R-Z fuel zones: kernel, SiC and fuelled-zone matrix are all
    /// the power-weighted fuel-zone node (the R-Z model resolves no
    /// particle inside its zone node), the peak is the hottest zone node.
    pub fn fuel_stack(&self) -> FuelStackTemperatures {
        let fuel = self.feedback().fuel;
        FuelStackTemperatures {
            kernel: fuel,
            silicon_carbide: fuel,
            fuelled_zone_matrix: fuel,
            peak_kernel: self.peak_fuel_temperature(),
        }
    }

    /// Heat out to the RCCS and through both heads at the last R-Z step.
    pub fn heat_to_rccs(&self) -> Power {
        self.core
            .last_report()
            .map_or(Power::new::<watt>(f64::NAN), |r| r.heat_to_rccs_and_heads)
    }

    /// Mixed core-outlet gas temperature of the last R-Z step.
    pub fn outlet_temperature(&self) -> ThermodynamicTemperature {
        self.core.last_report().map_or(
            ThermodynamicTemperature::new::<kelvin>(f64::NAN),
            |r| r.outlet_temperature,
        )
    }

    /// In-vessel natural circulation: upward gas flow across the bed's
    /// mid-height at the last R-Z step \[kg/s\].
    pub fn bed_upflow_kg_per_s(&self) -> f64 {
        self.core.last_report().map_or(f64::NAN, |r| {
            r.circulation.bed_upflow.get::<kilogram_per_second>()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uom::si::pressure::megapascal;

    fn design_tier() -> RzPorousTier {
        let d = super::super::one_node::design();
        match RzPorousTier::open_at_steady_state(
            d.thermal_power,
            super::super::one_node::nominal_helium_flow(),
            d.helium_inlet_phase1,
            Pressure::new::<megapascal>(3.0),
        ) {
            Ok(t) => t,
            Err(e) => panic!("the R-Z tier must open at the HTR-10 design point: {e}"),
        }
    }

    /// **Stage 2 gate (gh:#2033): the tier opens at a steady state.**
    ///
    /// Methodology: open at the published HTR-10 design point (10 MW,
    /// 4.3 kg/s, 250 degC inlet, 3.0 MPa), then hold that power and boundary
    /// for 20 s (twenty R-Z steps). At a steady state the heat leaving
    /// (gas + RCCS) equals the power deposited, and the feedback temperatures
    /// do not move. Pass: over the 20 s, `|P - Q_gas - Q_rccs| / P < 1e-3`
    /// and every feedback temperature moves by less than 0.05 K. Also
    /// checked: the core energy terms of each call close
    /// (`source = storage + to_gas + to_rccs`) to 1e-9 of the source, and
    /// the bookkeeping readouts are finite and ordered (peak fuel above the
    /// power-weighted fuel, which is above the bed mean).
    ///
    /// Results: printed (`--nocapture`); recorded in
    /// `reference/rz_tier_dlofc.md`, "Stage 2".
    #[test]
    fn the_rz_tier_opens_at_a_steady_state() {
        let mut tier = design_tier();
        let d = super::super::one_node::design();
        let fb0 = tier.feedback();
        let p = d.thermal_power;
        let inlet = d.helium_inlet_phase1;
        let h_in = super::super::one_node::helium_enthalpy_at(inlet);
        let flow = super::super::one_node::nominal_helium_flow();
        let pressure = Pressure::new::<megapascal>(3.0);
        let mut worst_closure = 0.0f64;
        let (mut src, mut out) = (0.0, 0.0);
        for _ in 0..200 {
            match tier.advance(Time::new::<second>(0.1), p, flow, h_in, inlet, pressure) {
                Ok(()) => {}
                Err(e) => panic!("hold at the design point: {e}"),
            }
            let e = tier.last_step_energy();
            worst_closure =
                worst_closure.max((e.source - e.storage - e.to_gas - e.to_rccs).abs() / e.source);
            src += e.source;
            out += e.to_gas + e.to_rccs;
        }
        let fb1 = tier.feedback();
        let k = |t: ThermodynamicTemperature| t.get::<kelvin>();
        let drift = [
            k(fb1.fuel) - k(fb0.fuel),
            k(fb1.moderator) - k(fb0.moderator),
            k(fb1.reflector) - k(fb0.reflector),
        ];
        println!(
            "R-Z tier at the design point: outlet {:.2} K, RCCS+heads {:.1} kW, fuel {:.2} K, \
             moderator {:.2} K, reflector {:.2} K, bed mean {:.2} K, peak fuel {:.2} K, \
             fuel-zone capacity {:.4e} J/K; over 20 s: out/in {:.6}, drift {:?} K, worst \
             per-call closure {:.3e}",
            k(tier.outlet_temperature()),
            tier.heat_to_rccs().get::<watt>() / 1e3,
            k(fb1.fuel),
            k(fb1.moderator),
            k(fb1.reflector),
            k(tier.pebble_mean_temperature()),
            k(tier.peak_fuel_temperature()),
            tier.fuel_zone_heat_capacity().get::<joule_per_kelvin>(),
            out / src,
            drift,
            worst_closure,
        );
        assert!((1.0 - out / src).abs() < 1e-3, "not steady: out/in {}", out / src);
        for d in drift {
            assert!(d.abs() < 0.05, "feedback drift {d} K");
        }
        assert!(worst_closure < 1e-9, "core closure {worst_closure:e}");
        assert!(k(tier.peak_fuel_temperature()) > k(fb1.fuel));
        assert!(k(fb1.fuel) > k(tier.pebble_mean_temperature()));
        assert!(tier.bed_upflow_kg_per_s().is_finite());
        let centre = k(tier.centre_fuel_temperature());
        assert!(centre.is_finite() && centre <= k(tier.peak_fuel_temperature()), "centre {centre} K");
        let st = tier.fuel_stack();
        assert_eq!(st.kernel, fb1.fuel);
        assert_eq!(st.peak_kernel, tier.peak_fuel_temperature());
        // The resync hands the fuel once per R-Z step.
        assert!(tier.take_fuel_resync().is_some());
        assert!(tier.take_fuel_resync().is_none());
        assert!(
            (tier.helium_outlet_enthalpy().get::<joule_per_kilogram>()
                - h_in.get::<joule_per_kilogram>())
                > 0.0
        );
    }

    /// **A graphite sink above the fission + decay power is carried, not
    /// refused (gh:#2033, water ingress on the R-Z tier).**
    ///
    /// Methodology: open at the design point, then 10 s (one hundred 0.1 s
    /// calls, ten R-Z steps) at 50 kW of fuel power with a 200 kW pebble
    /// graphite sink, the loop at 1 % of nominal flow. Before the change the
    /// plant handed the R-Z core `P - S` < 0, which it refused, and the
    /// plant panicked. Pass: every call succeeds; each call closes
    /// `(P - S) dt = storage + to_gas + to_rccs` to 1e-9 of the gross
    /// energy; the ledger source is the net `(P - S) dt`; a 200 kW net loss
    /// lowers the bed's stored energy. The sink sits in the pebble graphite,
    /// so the fuel zones, still fed 50 kW, stay above the pebbles.
    #[test]
    fn a_graphite_sink_above_the_power_is_carried() {
        let mut tier = design_tier();
        let d = super::super::one_node::design();
        let inlet = d.helium_inlet_phase1;
        let h_in = super::super::one_node::helium_enthalpy_at(inlet);
        let flow = 0.01 * super::super::one_node::nominal_helium_flow();
        let pressure = Pressure::new::<megapascal>(3.0);
        let (p, sink) = (Power::new::<watt>(5.0e4), Power::new::<watt>(2.0e5));
        let e_start = tier.stored_energy_j();
        let mut worst = 0.0f64;
        for _ in 0..100 {
            match tier.advance_with_graphite_sink(
                Time::new::<second>(0.1),
                p,
                sink,
                flow,
                h_in,
                inlet,
                pressure,
            ) {
                Ok(()) => {}
                Err(e) => panic!("a sink above the power must be carried: {e}"),
            }
            let e = tier.last_step_energy();
            assert!((e.source - (5.0e4 - 2.0e5) * 0.1).abs() < 1e-9 * 2.0e4);
            let gross = e.source.abs() + e.storage.abs() + e.to_gas.abs() + e.to_rccs.abs();
            worst = worst.max((e.source - e.storage - e.to_gas - e.to_rccs).abs() / gross);
        }
        let lost = e_start - tier.stored_energy_j();
        println!(
            "graphite sink 200 kW over 50 kW: stored energy fell {lost:.4e} J in 10 s, worst \
             per-call closure {worst:.3e}, fuel {:.2} K, bed mean {:.2} K",
            tier.feedback().fuel.get::<kelvin>(),
            tier.pebble_mean_temperature().get::<kelvin>()
        );
        assert!(worst < 1e-9, "closure {worst:e}");
        assert!(lost > 0.0, "a net sink must lower the stored energy: {lost}");
        assert!(tier.feedback().fuel > tier.feedback().moderator);
        // A non-finite sink is refused through the normal error path.
        let bad = tier.advance_with_graphite_sink(
            Time::new::<second>(1.0),
            p,
            Power::new::<watt>(f64::NAN),
            flow,
            h_in,
            inlet,
            pressure,
        );
        assert!(bad.is_err());
    }
}
