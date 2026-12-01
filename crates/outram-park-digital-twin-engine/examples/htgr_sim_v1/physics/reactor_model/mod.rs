//! Selectable pebble-bed core fidelity -- one enum, three tiers, matched
//! exhaustively (no trait objects, per the workspace `CLAUDE.md` "Rust design
//! rules": the set of reactor-model fidelities is closed and known at compile
//! time, so an enum is the right tool, not `Box<dyn Trait>`).
//!
//! ## The precedent this mirrors
//!
//! This is the same shape as `outram_park_digital_twin_engine::ciet_opcua::state::HeaterType`
//! in the CIET educational simulator: a small `Copy` marker enum with a
//! `Display` impl, read by both the physics thread and (eventually) a GUI
//! `ComboBox`, so a fidelity choice is one piece of shared state rather than a
//! GUI-local field the repaint loop has to keep synchronised by hand. See
//! `src/bin/ciet_educational_simulator_v2/.../online_calibration/mod.rs` for
//! the write-on-change-only `ComboBox` pattern to reuse when this gets wired
//! into `htgr_sim_v1`'s own control panel -- **not done in this change**, only
//! the enum and the module layout are. [`ReactorModelKind`] is the
//! `HeaterType`-shaped marker; [`ReactorModel`] is the data-carrying enum the
//! marker selects between.
//!
//! ## The tiers (~~three~~ four since 2026-12-01, gh:#2033)
//!
//! | Variant | Nodes | Status | Lives in |
//! |---|---|---|---|
//! | [`ReactorModelKind::OneNodePorousMedia`] | 1 (whole bed), two temperatures | **Real** -- implicit 2x2 backward-Euler LTNE solid/fluid balance, and the tier `htgr_sim_v1` opens on | [`one_node`] |
//! | [`ReactorModelKind::AxialSevenNode`] | 7, stacked along flow | Placeholder, falls back to [`one_node`]'s `OneNodePorousMedia` math | [`axial_seven_node`] |
//! | [`ReactorModelKind::CoarseMeshGenFoam`] | GeN-Foam coarse mesh | Placeholder, falls back to [`one_node`]'s `OneNodePorousMedia` math | [`coarse_mesh_genfoam`] |
//! | [`ReactorModelKind::RzPorous`] | HTR-10 R-Z mesh (bed, reflectors, RPV) | **Real** (gh:#2033): the workspace's transient R-Z core, natural circulation, the R-Z fuel zones as the one fuel model; **not the default** | [`rz_porous`] |
//!
//! **History: there used to be a fourth, simpler tier, `OneNode`.** It was an
//! effectiveness-NTU closed form that treated the helium as external (zero
//! fluid capacitance) -- migrated 2026-08-16 from the former
//! `physics::pebble_bed` module, and what the maintainer called "the NTU
//! method". It was removed on 2026-08-17 once `OneNodePorousMedia` -- a more
//! physically complete two-temperature (solid + fluid) implicit balance --
//! became the default: the maintainer asked for the old one-node code to be
//! deleted rather than kept alongside its replacement. Its derivation (why an
//! effectiveness-NTU exponential form is exact and bounded for a single
//! isothermal-wall node, and why an earlier arithmetic-mean version of it
//! produced a second-law violation above `NTU = 2`) is preserved in git
//! history, in `one_node.rs`'s own "History" note, and in ~~the workspace root
//! `CLAUDE.md`'s~~ **(CORRECTED 2026-11-03: the root file has no such
//! heading; it is in `crates/outram-park-digital-twin-engine/CLAUDE.md`)**
//! the "Human review caught what the tests did not" section --
//! nothing here still depends on it.
//!
//! **`OneNodePorousMedia` is not a placeholder.** It is one spatial control
//! volume over the whole bed, like the removed `OneNode` was, but the helium
//! gets its own thermal node and the coupled solid/fluid balance is solved
//! implicitly each step -- see [`one_node::PebbleBedPorousMediaNode`] for the
//! full derivation. It is untested against a reference beyond its own
//! energy-conservation checks, so [`ReactorModelKind::is_implemented`]
//! reports it as implemented (real, independent physics) without any claim
//! that it is validated.
//!
//! **`AxialSevenNode` and `CoarseMeshGenFoam` are placeholders that fall back
//! to `OneNodePorousMedia`'s own math.** Selecting either changes nothing
//! about the numbers this plant produces yet; only the module each would
//! eventually own, and the design each is scaffolded for, differ. See each
//! module's own doc comment for what a real implementation would need to
//! become non-trivial.
//!
//! ## Why the geometry stays in `one_node`
//!
//! The HTR-10 core geometry, the Wakao film correlation and the pebble
//! properties are properties of the *bed*, not of any one fidelity's thermal
//! solve -- `primary_loop`, `secondary_loop` and `kinetics` all read them
//! (`design()`, `bed_heat_capacity()`, `superficial_area()`, ...) regardless
//! of which [`ReactorModelKind`] is selected. Only the *thermal solve* --
//! [`one_node::PebbleBedPorousMediaNode::step`] and its eventual
//! `AxialSevenNode` / `CoarseMeshGenFoam` counterparts -- is fidelity-specific.
//! So this module re-exports `one_node`'s geometry surface under the
//! historical `pebble_bed` name at [`super`]
//! (`pub use reactor_model::one_node as pebble_bed;`) rather than duplicating
//! it per tier.
//!
//! ## Switching fidelity at runtime
//!
//! [`ReactorModel::new`] builds a fresh model for a given [`ReactorModelKind`].
//! There is no in-place fidelity conversion (e.g. seeding a 7-node profile
//! from a 1-node average) -- switching rebuilds from each variant's own
//! `new()`, the same cold-start seed every fresh plant uses. That is the
//! right default while the two placeholder tiers carry no independent state
//! to preserve; it is a design question worth revisiting once
//! `AxialSevenNode` is real and a mid-run switch needs to interpolate a
//! profile from a single bed-average temperature.

pub mod axial_seven_node;
pub mod coarse_mesh_genfoam;
pub mod htr10_rz_geometry;
pub mod one_node;
pub mod rz_porous;

use axial_seven_node::AxialSevenNodeCore;
use coarse_mesh_genfoam::CoarseMeshGenFoamCore;
use one_node::PebbleBedPorousMediaNode;
use rz_porous::RzPorousTier;
use std::fmt;
use uom::si::f64::{AvailableEnergy, MassRate, Power, ThermodynamicTemperature, Time};

/// Which pebble-bed fidelity tier is selected -- the `HeaterType`-shaped
/// marker for [`ReactorModel`].
///
/// `Copy` and carries no data of its own, exactly like
/// `ciet_opcua::state::HeaterType`: it exists to be compared, displayed, and
/// matched, and to be the thing a future `ComboBox` reads and writes. The
/// data actually lives in the [`ReactorModel`] variant it selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ReactorModelKind {
    /// One control volume over the whole bed, with the helium given its own
    /// thermal node (a two-temperature LTNE porous-media balance) rather
    /// than being treated as external. **Real** physics -- not a
    /// placeholder. See [`one_node::PebbleBedPorousMediaNode`]. **Default**:
    /// it is the more physically complete of this simulator's real tiers to
    /// date (solid AND fluid thermal inertia, rather than the fluid side
    /// treated as massless), so `htgr_sim_v1` opens on this tier.
    /// ~~**Default**~~ **The explicit ablation since 2026-12-01** (gh:#2033
    /// stage 6, maintainer decision): `HtgrPlant::new_one_node`,
    /// `--tier one-node`.
    OneNodePorousMedia,
    /// Seven control volumes stacked along the flow direction, so the
    /// inlet-to-outlet gradient becomes a computed result instead of a
    /// whole-bed lump. **Placeholder** -- falls back to `OneNodePorousMedia`'s
    /// math. See [`axial_seven_node`] for the scaffolded design.
    AxialSevenNode,
    /// A GeN-Foam coarse mesh (`outram_foam_appbuilder_lib::genfoam`) coupled
    /// multi-region neutronics + thermal-hydraulics solve, stepped with the
    /// [`teh_o_prke::nordheim_fuchs::NordheimFuchsExactTimestepper`] rather
    /// than GeN-Foam's own point-kinetics coupling. **Placeholder** -- falls
    /// back to `OneNodePorousMedia`'s math. See [`coarse_mesh_genfoam`] for
    /// the scaffolded design and why it is not wired in yet.
    CoarseMeshGenFoam,
    /// The workspace's transient **R-Z** HTR-10 core (gh:#2033):
    /// `outram_foam_appbuilder_lib::htr10_rz` through
    /// `tampines::htr10_primary_loop::RzPorousCore`, with reflectors, RPV,
    /// RCCS and in-vessel natural circulation. **Real** physics, ~~not the
    /// default (stage 6 of gh:#2033 needs the maintainer)~~ **the default
    /// since 2026-12-01** (gh:#2033 stage 6, maintainer decision): it
    /// resolves the core's power shape, reflectors and in-vessel natural
    /// circulation, which the one-node bed cannot. See [`rz_porous`].
    #[default]
    RzPorous,
}

impl fmt::Display for ReactorModelKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

impl ReactorModelKind {
    /// Human-readable label for a future `ComboBox` entry, distinct from the
    /// bare `Debug`/`Display` form so the dropdown can say what the tier
    /// costs and whether it is real.
    #[allow(dead_code)] // read by a future control-panel dropdown; see the module doc comment
    pub fn menu_label(&self) -> &'static str {
        match self {
            Self::OneNodePorousMedia => "One Node (implicit porous-media, 2 temperatures)",
            Self::AxialSevenNode => "Axial, 7 Nodes (placeholder -> one node)",
            Self::CoarseMeshGenFoam => "Coarse Mesh, GeN-Foam (placeholder -> one node)",
            Self::RzPorous => "R-Z porous core (HTR-10 mesh, reflectors, RCCS)",
        }
    }

    /// Whether this tier has a real, independent thermal solve as of this
    /// writing. The two placeholder tiers currently reproduce
    /// `OneNodePorousMedia`'s numbers exactly, so a caller that wants to
    /// know "is this a different model" rather than "which enum variant is
    /// selected" should check this rather than matching on the kind
    /// directly.
    #[allow(dead_code)] // read by a future control-panel dropdown; see the module doc comment
    pub fn is_implemented(&self) -> bool {
        matches!(self, Self::OneNodePorousMedia | Self::RzPorous)
    }
}

/// Selectable pebble-bed core, dispatched by [`ReactorModelKind`].
///
/// Enum dispatch, not a trait object, per the workspace design rules: the
/// three variants are matched exhaustively in every method below, so adding a
/// fourth fidelity tier is a compile error at every call site until it is
/// handled, not a silent runtime gap.
///
/// ~~`Clone + Copy` ... so every variant's state must stay cheap, `Copy`
/// data.~~ **CHANGED 2026-12-01 (gh:#2033): `Clone`, not `Copy`.** The R-Z
/// tier owns a mesh (`Vec`s), so `HtgrPlant::step_with_correctors` now
/// CLONES the core at the start of the step and restores the clone on each
/// later corrector. The restore is exact: every variant's state is owned
/// data, the R-Z sub-cycling buffer included.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // one long-lived core per plant; boxing is barred (workspace rule)
pub enum ReactorModel {
    /// The real, two-temperature implicit porous-media bed. See
    /// [`one_node::PebbleBedPorousMediaNode`].
    OneNodePorousMedia(PebbleBedPorousMediaNode),
    /// Placeholder -- see [`axial_seven_node`].
    AxialSevenNode(AxialSevenNodeCore),
    /// Placeholder -- see [`coarse_mesh_genfoam`].
    CoarseMeshGenFoam(CoarseMeshGenFoamCore),
    /// The R-Z porous core -- see [`rz_porous`].
    RzPorous(RzPorousTier),
}

impl ReactorModel {
    /// Construct the requested fidelity tier at its own cold-start seed. See
    /// the module doc comment for why switching kind rebuilds rather than
    /// converts in place.
    pub fn new(kind: ReactorModelKind) -> Self {
        match kind {
            ReactorModelKind::OneNodePorousMedia => {
                Self::OneNodePorousMedia(PebbleBedPorousMediaNode::new())
            }
            ReactorModelKind::AxialSevenNode => Self::AxialSevenNode(AxialSevenNodeCore::new()),
            ReactorModelKind::CoarseMeshGenFoam => {
                Self::CoarseMeshGenFoam(CoarseMeshGenFoamCore::new())
            }
            ReactorModelKind::RzPorous => {
                let d = one_node::design();
                match Self::new_rz_at(
                    d.thermal_power,
                    one_node::nominal_helium_flow(),
                    d.helium_inlet_phase1,
                    d.primary_pressure,
                ) {
                    Ok(m) => m,
                    // The published design point is a fixed input, not an
                    // operator's: if its steady state does not solve, the
                    // model is broken and there is nothing to open on.
                    Err(e) => panic!("the R-Z tier must open at the HTR-10 design point: {e}"),
                }
            }
        }
    }

    /// The R-Z tier opened at the steady state of `power`, `flow`, the core
    /// inlet `inlet` and `pressure` (gh:#2033 stage 2: the plant opens at a
    /// steady state on this tier).
    ///
    /// # Errors
    /// The R-Z build or steady-solve error, as text.
    pub fn new_rz_at(
        power: Power,
        flow: MassRate,
        inlet: ThermodynamicTemperature,
        pressure: uom::si::f64::Pressure,
    ) -> Result<Self, String> {
        match RzPorousTier::open_at_steady_state(power, flow, inlet, pressure) {
            Ok(t) => Ok(Self::RzPorous(t)),
            Err(e) => Err(e),
        }
    }

    /// The R-Z tier, when selected.
    pub fn rz(&self) -> Option<&RzPorousTier> {
        match self {
            Self::RzPorous(t) => Some(t),
            Self::OneNodePorousMedia(_) | Self::AxialSevenNode(_) | Self::CoarseMeshGenFoam(_) => None,
        }
    }

    /// The R-Z tier, mutably, when selected.
    pub fn rz_mut(&mut self) -> Option<&mut RzPorousTier> {
        match self {
            Self::RzPorous(t) => Some(t),
            Self::OneNodePorousMedia(_) | Self::AxialSevenNode(_) | Self::CoarseMeshGenFoam(_) => None,
        }
    }

    /// The bed's two-temperature control volume as the selected tier holds
    /// it (a copy): the real one-node bed, or the one-node fallback a
    /// placeholder tier delegates to. Read by the control-volume map
    /// (`crate::physics::control_volumes`, gh:#1718), which therefore lists
    /// what the model steps, not what a tier's name promises. When the
    /// seven-node tier is implemented this becomes its node stack.
    /// `None` on the R-Z tier (gh:#2033), which has no such node: its
    /// control volumes are its mesh cells.
    pub fn porous_media_node(&self) -> Option<PebbleBedPorousMediaNode> {
        match self {
            Self::OneNodePorousMedia(core) => Some(*core),
            Self::AxialSevenNode(core) => Some(core.porous_media_node()),
            Self::CoarseMeshGenFoam(core) => Some(core.porous_media_node()),
            Self::RzPorous(_) => None,
        }
    }

    /// The fidelity tier currently selected.
    pub fn kind(&self) -> ReactorModelKind {
        match self {
            Self::OneNodePorousMedia(_) => ReactorModelKind::OneNodePorousMedia,
            Self::AxialSevenNode(_) => ReactorModelKind::AxialSevenNode,
            Self::CoarseMeshGenFoam(_) => ReactorModelKind::CoarseMeshGenFoam,
            Self::RzPorous(_) => ReactorModelKind::RzPorous,
        }
    }

    /// Advance the selected model by `dt` and return the heat rate handed to
    /// the helium. Every tier -- real or placeholder -- answers the same
    /// question the primary loop asks: how much heat crossed the pebble
    /// surface this step, given the fission power and the core inlet state.
    ///
    /// ~~`fission_power` here is, for every tier, already the CALLER-SUMMED
    /// reactor thermal power (fission plus fission-product decay heat)~~
    /// **CHANGED 2026-09-28 (gh:#360)** — the bed no longer receives the
    /// reactor power: fission and decay heat are deposited in the fuel node
    /// (`physics::kinetics`), and the bed receives `net_heat_to_bed`, the
    /// fuel-to-bed conduction less the passive loss, while
    /// `pebble_conduction_power` (the gross fuel-to-bed heat) is what the
    /// resolved pebble is solved at. See
    /// [`one_node::PebbleBedPorousMediaNode::step`].
    ///
    /// # Panics
    /// On the R-Z tier, which takes a different boundary (the pressure) and
    /// a fallible step: the plant steps it through
    /// [`rz_porous::RzPorousTier::advance`] instead, and never calls this
    /// for it.
    pub fn step(
        &mut self,
        dt: Time,
        net_heat_to_bed: Power,
        pebble_conduction_power: Power,
        helium_inlet_enthalpy: AvailableEnergy,
        helium_mass_flow: MassRate,
        passive_path: &mut crate::physics::decay_heat_removal::CoreToRccsPath,
    ) -> Power {
        match self {
            Self::OneNodePorousMedia(core) => core.step(
                dt,
                net_heat_to_bed,
                pebble_conduction_power,
                helium_inlet_enthalpy,
                helium_mass_flow,
                passive_path,
            ),
            Self::AxialSevenNode(core) => core.step(
                dt,
                net_heat_to_bed,
                pebble_conduction_power,
                helium_inlet_enthalpy,
                helium_mass_flow,
                passive_path,
            ),
            Self::CoarseMeshGenFoam(core) => core.step(
                dt,
                net_heat_to_bed,
                pebble_conduction_power,
                helium_inlet_enthalpy,
                helium_mass_flow,
                passive_path,
            ),
            // Reaching this is a plant defect (see `# Panics`), not an input.
            Self::RzPorous(_) => panic!(
                "ReactorModel::step called on the R-Z tier; the plant steps it with RzPorousTier::advance"
            ),
        }
    }

    /// Lumped/bed-average pebble temperature -- a bed average, never a peak
    /// fuel temperature, in every tier implemented so far.
    pub fn temperature(&self) -> ThermodynamicTemperature {
        match self {
            Self::OneNodePorousMedia(core) => core.pebble_temperature(),
            Self::AxialSevenNode(core) => core.temperature(),
            Self::CoarseMeshGenFoam(core) => core.temperature(),
            // The volume mean of the heated bed's pebbles (gh:#2033).
            Self::RzPorous(t) => t.pebble_mean_temperature(),
        }
    }

    // ~~`helium_outlet_temperature`~~ -- deleted 2026-09-29: the primary
    // loop takes the bed outlet as an ENTHALPY (gh:#393) and reports its
    // temperature itself (`HeliumPrimaryLoop::core_outlet_temperature`), so
    // nothing read this any more.

    /// Specific enthalpy of the helium leaving the bed \[J/kg\] -- the
    /// fluid node's integrated state (gh:#393, 2026-09-29), which the primary
    /// loop's hot-duct CV receives. Every tier: the placeholders are one node
    /// underneath.
    pub fn helium_outlet_enthalpy(&self) -> AvailableEnergy {
        match self {
            Self::OneNodePorousMedia(core) => core.helium_outlet_enthalpy(),
            Self::AxialSevenNode(core) => core.helium_outlet_enthalpy(),
            Self::CoarseMeshGenFoam(core) => core.helium_outlet_enthalpy(),
            Self::RzPorous(t) => t.helium_outlet_enthalpy(),
        }
    }

    // ~~`peak_kernel_temperature`~~ -- deleted 2026-09-29: no caller since
    // gh:#360 moved the release and Doppler channels onto the fuel stack
    // (`HtgrPlant::fuel_stack_temperatures`). The one-node tier still
    // resolves it (`one_node::PebbleBedPorousMediaNode::peak_kernel_temperature`),
    // and `Self::pebble_profile` publishes the whole profile.

    /// The whole resolved pebble profile, where the tier resolves one.
    ///
    /// `None` for the two placeholder tiers, on the same terms as
    /// ~~`Self::peak_kernel_temperature`~~ (deleted 2026-09-29): neither resolves the inside of a
    /// pebble, so neither has an interior to report and neither may invent
    /// one. The Map tab draws "--" rather than a fabricated profile.
    pub fn pebble_profile(
        &self,
    ) -> Option<tampines::pebble_bed::pebble::PebbleTemperatureProfile> {
        match self {
            Self::OneNodePorousMedia(core) => core.pebble_profile(),
            Self::AxialSevenNode(_) | Self::CoarseMeshGenFoam(_) | Self::RzPorous(_) => None,
        }
    }

    /// The fuel-to-bed coupling the kinetics fuel node loses heat through
    /// (gh:#360, 2026-09-28). **Every tier** answers: the placeholders are one
    /// node underneath, and the fuel node needs a heat path whatever the bed.
    pub fn fuel_bed_coupling(&self) -> Option<one_node::FuelBedCoupling> {
        match self {
            Self::OneNodePorousMedia(core) => core.fuel_bed_coupling(),
            Self::AxialSevenNode(core) => core.fuel_bed_coupling(),
            Self::CoarseMeshGenFoam(core) => core.fuel_bed_coupling(),
            // The R-Z fuel zones are the fuel model on that tier (gh:#2033).
            Self::RzPorous(_) => None,
        }
    }

    /// Re-open the bed with both phases at `temperature` (gh:#970), for the
    /// tier that resolves a bed: the default one-node porous-media model.
    /// Returns whether it did. The placeholder tiers keep their own seed and
    /// return `false`, so the caller leaves the fuel node alone too and the
    /// two never open inconsistent.
    pub fn open_at(&mut self, temperature: ThermodynamicTemperature) -> bool {
        match self {
            Self::OneNodePorousMedia(core) => {
                *core = one_node::PebbleBedPorousMediaNode::new_at(temperature);
                true
            }
            Self::AxialSevenNode(_) | Self::CoarseMeshGenFoam(_) | Self::RzPorous(_) => false,
        }
    }

    /// Energy terms of the most recent bed step, every tier. See
    /// [`one_node::BedStepEnergy`]. On the R-Z tier (gh:#2033): `source` the
    /// power handed in, `solid_storage` the core's stored-energy change
    /// (sub-cycling buffer included), `fluid_storage` 0 (quasi-steady gas),
    /// `throughflow_out` the heat the solid gave the gas and
    /// `to_passive_path` the heat to the RCCS and heads, the last two only on
    /// a call that completed an R-Z step. `throughflow_out` is therefore NOT
    /// what the hot duct received on that tier; the difference is the plant
    /// ledger's `core_gas_split`.
    pub fn last_step_energy(&self) -> one_node::BedStepEnergy {
        match self {
            Self::OneNodePorousMedia(core) => core.last_step_energy(),
            Self::AxialSevenNode(core) => core.last_step_energy(),
            Self::CoarseMeshGenFoam(core) => core.last_step_energy(),
            Self::RzPorous(t) => {
                let e = t.last_step_energy();
                one_node::BedStepEnergy {
                    source: e.source,
                    solid_storage: e.storage,
                    fluid_storage: 0.0,
                    throughflow_out: e.to_gas,
                    to_passive_path: e.to_rccs,
                }
            }
        }
    }
}

impl Default for ReactorModel {
    fn default() -> Self {
        Self::new(ReactorModelKind::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uom::si::mass_rate::kilogram_per_second;
    use uom::si::power::watt;
    use uom::si::thermodynamic_temperature::kelvin;
    use uom::si::time::second;

    /// Every [`ReactorModelKind`] must be constructible and steppable through
    /// the enum, and the two placeholder tiers must currently reproduce
    /// `OneNodePorousMedia`'s numbers exactly (they fall back to the same
    /// [`one_node::PebbleBedPorousMediaNode`] math) -- so a fidelity switch
    /// today changes nothing about the plant's behaviour, only which module
    /// owns the eventual real implementation.
    ///
    /// Methodology: step a fresh instance of each kind once, with identical
    /// inputs, and compare the returned heat rate and both temperatures
    /// bit-for-bit (`f64` equality is fine here -- the placeholders wrap the
    /// exact same `PebbleBedPorousMediaNode` value, not a re-derivation).
    #[test]
    fn placeholder_tiers_reproduce_one_node_porous_media_exactly() {
        let dt = Time::new::<second>(0.1);
        let fission_power = Power::new::<watt>(1.0e7);
        let inlet = one_node::helium_enthalpy_at(ThermodynamicTemperature::new::<kelvin>(523.15));
        let flow = MassRate::new::<kilogram_per_second>(4.3);

        let mut one_node = ReactorModel::new(ReactorModelKind::OneNodePorousMedia);
        let mut axial = ReactorModel::new(ReactorModelKind::AxialSevenNode);
        let mut genfoam = ReactorModel::new(ReactorModelKind::CoarseMeshGenFoam);

        let path = crate::physics::decay_heat_removal::CoreToRccsPath::new_at_steady_state(
            one_node.temperature(),
            one_node.temperature(),
            ThermodynamicTemperature::new::<kelvin>(523.15),
            flow,
        );
        let (mut p1, mut p2, mut p3) = (path, path, path);
        let q_one = one_node
            .step(dt, fission_power, fission_power, inlet, flow, &mut p1)
            .get::<watt>();
        let q_axial = axial
            .step(dt, fission_power, fission_power, inlet, flow, &mut p2)
            .get::<watt>();
        let q_genfoam = genfoam
            .step(dt, fission_power, fission_power, inlet, flow, &mut p3)
            .get::<watt>();

        assert_eq!(
            q_one, q_axial,
            "AxialSevenNode placeholder diverged from OneNodePorousMedia"
        );
        assert_eq!(
            q_one, q_genfoam,
            "CoarseMeshGenFoam placeholder diverged from OneNodePorousMedia"
        );
        assert_eq!(one_node.temperature(), axial.temperature());
        assert_eq!(one_node.temperature(), genfoam.temperature());
        assert_eq!(
            one_node.helium_outlet_enthalpy(),
            axial.helium_outlet_enthalpy()
        );
        assert_eq!(
            one_node.helium_outlet_enthalpy(),
            genfoam.helium_outlet_enthalpy()
        );
        assert_eq!(p1.reflector_temperature(), p2.reflector_temperature());
        assert_eq!(p1.reflector_temperature(), p3.reflector_temperature());
    }

    #[test]
    fn kind_round_trips_through_new_and_kind() {
        for kind in [
            ReactorModelKind::OneNodePorousMedia,
            ReactorModelKind::AxialSevenNode,
            ReactorModelKind::CoarseMeshGenFoam,
            ReactorModelKind::RzPorous,
        ] {
            assert_eq!(ReactorModel::new(kind).kind(), kind);
        }
    }
}
