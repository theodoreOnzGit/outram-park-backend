//! **The primary helium as a mass-and-energy state: the pressure is modelled**
//! (gh:#1721, maintainer direction 2026-12-02: "make sure we have full
//! control volume representation of the entire helium loop so pressure is
//! modelled").
//!
//! Research, education and V&V only (`RESPONSIBLE_USE.md`). Not a licensing
//! tool, not a PSA, not validated.
//!
//! Until 2026-12-03 the helium CVs carried 3.0 MPa properties whatever
//! happened, and the pressure was a readout (`HtgrPlant::primary_pressure`,
//! gh:#2020) over a prescribed exponential blowdown
//! (`depressurisation::Depressurisation::discharged_by`). This module makes
//! the helium inventory, and so the pressure, a state:
//!
//! - **every primary helium CV carries a mass** `M_i` (kg), integrated, and an
//!   **energy** `E_i = M_i h_i - p V_i`;
//! - **the pressure comes from the EOS**: it is the `p` at which every CV's
//!   mass fills its volume, `M_i = V_i rho(p, h_i)` (CoolProp-fork helium,
//!   Ortiz-Vega et al., the EOS the rest of the plant uses);
//! - the **break** is a choked/subsonic orifice driven by that pressure
//!   ([`helium_break_flow`]), into the reactor cavity.
//!
//! # The control volumes
//!
//! | CV | Volume | Source | Energy in this step |
//! |---|---|---|---|
//! | bed void | 1.955 m^3 = 0.39 x 5.013 m^3 | TECDOC-1694 Tab 2.3/2.5 core volume and void (`one_node::bed_void_volume`); the R-Z map's core + cone gives 1.966 m^3 (+0.6 %, the stepped cone), and the bed CV keeps 1.955 because it is the volume the bed's own thermal node holds (the discharge tube's gas is in the RPV annuli, below) | **held** by the pebbles (LTNE node): the gas keeps its temperature, the pebbles supply the expansion work |
//! | hot duct | ~~1.033~~ 1.269 m^3 | **TECDOC-1694** hot plenum + small plenum + bottom-reflector borings 0.986 m^3 (R-Z map; ~~0.75 m^3 INVENTED~~ until 2026-12-03) + 0.0707 m^3 published in-reflector duct + 3.0 m **ASSUMED** cross-vessel run (no open source gives the length) of the published 300 mm bore (`primary_loop::hot_duct_volume`) | adiabatic |
//! | SG shell side | 1.25 m^3 | **ASSUMED** (`SteamGeneratorGeometry::htr10_illustrative`): no open source gives the SG pressure vessel's helium volume ([S2] s.3: 2.6 m diameter, "more than 11 m", an envelope, not a free volume) | **held** by the tube metal |
//! | cold duct | 1.697 m^3 | published 300/900 mm coaxial bores x the **ASSUMED** 3.0 m run | adiabatic |
//! | RPV annuli (the **hub**: the break is here) | ~~72.14~~ 62.67 m^3 | **TECDOC-1694** in-RPV cold side 62.47 m^3 + discharge tube 0.204 m^3 (assumed cold), from the R-Z map (`primary_loop::rpv_annuli_volume`); ~~the remainder that makes 210 kg (gh:#403)~~ until 2026-12-03 (gh:#1721) | adiabatic |
//!
//! "Adiabatic" means the CV's own balance has no wall heat transfer: that is
//! what the existing CVs have (their only exchange is the throughflow and, on
//! the one-node tier, the riser heat into the RPV annuli). "Held" CVs are
//! bound to a solid by an exchange far stiffer than the blowdown (the bed's
//! LTNE coupling; the SG's tube metal), so their gas keeps the temperature
//! its own solver gives it and the solid pays the expansion work.
//!
//! ~~**The opening inventory is not an independent comparison** with the
//! ~210 kg of Yao et al. (2002): the RPV-annuli volume was sized from it
//! (gh:#403).~~ **Since 2026-12-03 (gh:#1721, maintainer decision) it is
//! one**: every in-RPV volume is TECDOC-1694's own gas regions
//! ([`tecdoc_1694_in_rpv_helium`], Tab 2.4/2.5 on the Fig 2.5 extents), and
//! nothing is sized from 210 kg. **Not carried:** the ex-vessel cold volumes
//! no open source dimensions (the SG vessel/sleeve annulus beyond the
//! assumed shell side, the circulator casing, the six connection tubes), so
//! the opening inventory is low on that side. See
//! `tests::the_tecdoc_1694_in_rpv_volume_is_compared_with_the_cv_map` and
//! `reference/helium_pressure_1721.md` s.1.
//!
//! # One pressure: the quasi-steady momentum limit, justified
//!
//! The CVs share **one** pressure `p`. The flows that redistribute mass
//! between them as they heat, cool or depressurise are whatever keeps them
//! at that pressure: the infinite-conductance limit of a momentum balance.
//! Justified by numbers, not assumed:
//!
//! - **The CV-to-CV `RC` time is ~1 ms against the 0.1 s step.** The
//!   capacitance of a CV is `C = V/c^2` (hot duct: `1.03 / 1836^2` =
//!   3.1e-7 kg/Pa at 973 K); the resistance of its leg is `dp/dm = 2 dp/m`
//!   from the published budget (hot duct 4.1 kPa at 4.32 kg/s: 1.9e3 Pa s/kg);
//!   `RC` = 5.8e-4 s.
//! - **The pressure differences this neglects are small against `p`.** The
//!   whole loop loss is 27.2 kPa (Gao & Shi 2002 Table 1), 0.9 % of 3 MPa. In
//!   a blowdown the break flow crosses the RPV annuli: `dp ~ m^2/rho` and
//!   `m ~ p`, so `dp/p` stays near its rated value (about 2 kPa at 6.6 kg/s
//!   through the 0.7 kPa riser pass, 0.07 %).
//!
//! The circulating flow is still the circulator's (prescribed: the plant has
//! no loop momentum equation, `primary_loop`'s "What is still illustrative").
//! The loop pressure drop is still the reported KTA + published-budget value,
//! and is **not** applied as offsets between the CVs' densities (< 1 %).
//!
//! **Redistribution topology, stated.** A CV that loses mass sends it to the
//! hub (RPV annuli) at its own enthalpy; one that gains takes it from the hub
//! at the hub's. The real paths run CV to neighbouring CV; through the hub
//! instead, the masses and energies are exact and only where in the loop the
//! mixing happens differs (the hub holds 93 % of the inventory).
//!
//! # The discrete step (once per plant step, before the correctors)
//!
//! For a trial end pressure `p'`:
//!
//! - an **adiabatic** CV losing mass keeps `E' = E - (M - M') h`, i.e.
//!   `h' = h + (p' - p) V / M'` (first-order isentropic, `dh = v dp`); one
//!   gaining mass takes `(M' - M) h_hub`. `M' = V rho(p', h')`, solved;
//! - a **held** CV ends at `M' = V rho(p', T)`, `h' = h(p', T)`; the heat
//!   its solid supplies is `Q = E' - E + (M - M') h_donor`;
//! - the **break** takes `m_b = A C_d G(p', h_hub) dt` (implicit in the
//!   pressure: it falls to zero as `p'` reaches the cavity); ~~so the pressure
//!   cannot undershoot it~~ **CORRECTED 2026-12-03**: once the break flow has
//!   stopped, a sealed hub that cools afterwards did fall below the cavity
//!   (0.1000 MPa at +2913 s of an ATWS DLOFC, where the R-Z core refused its
//!   helium below 1 bar; `reference/lofc_atws_vs_hu2006_chen2009.md` s.4).
//!   So the break is now **two-way**: below the cavity pressure, cavity gas
//!   flows **in** through the same orifice, `m_in = A C_d G(p_cav, h_cav; p') dt`
//!   at [`CAVITY_GAS_TEMPERATURE_K`], again implicit in `p'`, so the
//!   pressure settles on the cavity's from either side; no guard;
//! - the **hub** takes what the others give, loses the break and any relief,
//!   and `p'` is the root of `V_hub rho(p', h_hub') = M_hub'` (Brent, PETIR).
//!
//! Every transfer adds to one CV what it takes from another or from the
//! boundary, so the mass and the energy close to round-off by construction:
//!
//! ```text
//! sum_i (M_i' - M_i) = -(m_break + m_relief)
//! sum_(in plant) (E_i' - E_i) = Q_bed + (SG gas into the plant) - (m_break + m_relief) h_hub
//! ```
//!
//! The SG shell is outside the plant energy ledger (as its exchanger is), so
//! the gas it gives the plant crosses the ledger boundary as a term of its
//! own. **Stated omission:** the heat the SG's tube metal supplies to its own
//! gas's expansion is reported ([`PressureStepReport::sg_heat_from_metal_j`])
//! but not taken from the exchanger's metal (at most `V dp` = 3.7 MJ over a
//! full blowdown; the exchanger is isolated 28 s into a DLOFC).
//!
//! # Not carried, stated
//!
//! - **No wall heat transfer on the adiabatic CVs** (hot duct, cold duct,
//!   RPV annuli). In a blowdown their gas therefore expands isentropically,
//!   ~523 K to ~135 K at the cavity pressure. Real structures warm it: the
//!   expansion work of the RPV annuli is ~200 MJ in about a minute (3 MW),
//!   against a natural-convection supply of order 0.1-1 MW, so the early
//!   blowdown is near-adiabatic and the later warm-up (which pushes more gas
//!   out) is missing. The result is a bound on that side, not a prediction.
//! - **One thermodynamic pressure inside the bed node and the steam
//!   generator.** The one-node bed's fluid node and the exchanger's helium
//!   array keep their 3.0 MPa flashes for their own thermal balances
//!   (`h(T)` moves by `B p / M_He` = 8.6 kJ/kg, ~1.7 K, between 3.0 and
//!   0.1 MPa). Their masses here are at the modelled pressure.
//! - ~~**No backflow through the break** (no air into the CVs)~~ **CHANGED
//!   2026-12-03:** backflow through the break is carried (above), but the
//!   gas that comes in is **helium** at the cavity temperature, not air:
//!   these CVs hold one species. What it sets is the pressure, which settles
//!   on the cavity's in seconds (the DN65 orifice against a cooling time of
//!   hours), whatever the inflowing gas's molar mass; its composition (and
//!   so the oxygen) is the air-ingress channel's (`depressurisation`). The
//!   cavity is a fixed 1 atm boundary (`depressurisation::POST_BLOWDOWN_PRESSURE_PA`).
//! - **Helium only.** Water ingress keeps its own ideal-gas mixture
//!   (`water_ingress`), whose relief removes helium from here; steam, H2 and
//!   CO are not in these CVs.
//! - **No helium inventory control** (the real plant's helium purification
//!   and supply system): in normal operation the pressure follows the loop's
//!   temperatures at a fixed inventory.

use outram_foam_appbuilder_lib::htr10_rz::flow::flow_region;
use outram_foam_appbuilder_lib::htr10_rz::geometry::{
    idx, radial_lines_cm, region_at_cm, region_rects, regions, CoreVesselPlacement,
    AXIAL_LINES_CM,
};
use outram_foam_appbuilder_lib::htr10_rz::RegionMaterial;
use outram_park_fork_coolprop::{state_pt, Fluid, FluidState};
use petir::mathf::RealMath;
use petir::roots::{BracketingMethod, BracketingSolver};
use uom::si::area::square_meter;
use uom::si::available_energy::joule_per_kilogram;
use uom::si::f64::{AvailableEnergy, Area};
use uom::si::volume::cubic_meter;

use super::{pebble_bed, primary_loop};

/// Number of primary helium CVs.
pub const N_CV: usize = 5;

/// The primary helium control volumes, in loop order from the bed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeliumCv {
    /// The pebble bed's void (the LTNE fluid node, or the R-Z quasi-steady gas).
    BedVoid,
    /// Hot-gas plenum + hot gas duct centre tube.
    HotDuct,
    /// The steam generator's shell side.
    SteamGeneratorShell,
    /// The coaxial duct's cold annulus.
    ColdDuct,
    /// RPV annuli, risers, top plenum and the rest of the cold free volume:
    /// the hub, and the CV the DN65 break opens.
    RpvAnnuli,
}

/// How a CV's gas energy behaves in the pressure step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CvEnergy {
    /// Its own balance, no wall exchange: expands isentropically.
    Adiabatic,
    /// Held at its solver's temperature; the solid supplies the work.
    SolidHeld,
}

/// The hub CV (where the break is, and where redistribution meets).
pub const HUB: HeliumCv = HeliumCv::RpvAnnuli;

impl HeliumCv {
    /// Every CV, in index order.
    pub const ALL: [HeliumCv; N_CV] = [
        HeliumCv::BedVoid,
        HeliumCv::HotDuct,
        HeliumCv::SteamGeneratorShell,
        HeliumCv::ColdDuct,
        HeliumCv::RpvAnnuli,
    ];

    /// Index into the per-CV arrays.
    pub fn index(self) -> usize {
        match self {
            HeliumCv::BedVoid => 0,
            HeliumCv::HotDuct => 1,
            HeliumCv::SteamGeneratorShell => 2,
            HeliumCv::ColdDuct => 3,
            HeliumCv::RpvAnnuli => 4,
        }
    }

    /// Helium volume \[m^3\]: the volume the plant's thermal CV of the same
    /// name uses (module table for sources).
    pub fn volume_m3(self) -> f64 {
        match self {
            HeliumCv::BedVoid => pebble_bed::bed_void_volume(),
            HeliumCv::HotDuct => primary_loop::hot_duct_volume(),
            HeliumCv::SteamGeneratorShell => primary_loop::steam_generator_shell_volume(),
            HeliumCv::ColdDuct => primary_loop::cold_duct_volume(),
            HeliumCv::RpvAnnuli => primary_loop::rpv_annuli_volume(),
        }
        .get::<cubic_meter>()
    }

    /// How its energy behaves (module table).
    pub fn energy(self) -> CvEnergy {
        match self {
            HeliumCv::BedVoid | HeliumCv::SteamGeneratorShell => CvEnergy::SolidHeld,
            HeliumCv::HotDuct | HeliumCv::ColdDuct | HeliumCv::RpvAnnuli => CvEnergy::Adiabatic,
        }
    }

    /// Whether the CV is inside the plant energy ledger (`PlantEnergyLedger`):
    /// all but the SG shell, whose exchanger is outside it.
    pub fn in_plant_ledger(self) -> bool {
        self != HeliumCv::SteamGeneratorShell
    }

}

/// The break: an orifice of `area_m2` and discharge coefficient
/// `discharge_coefficient`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BreakOrifice {
    /// Flow area \[m^2\].
    pub area_m2: f64,
    /// Discharge coefficient on the area.
    pub discharge_coefficient: f64,
}

/// The DLOFC break's diameter \[m\]: the 65 mm fuel-loading tube at the top
/// of the core (Gao & Shi 2002 s.5.3.1 "DN65"; [S5] s.2 "a diameter of
/// 6.5 cm"; the 62 mm internal diameter of [S2] s.2 is recorded as an open
/// disagreement in `docs/reactor-scoping/htr10-plant-data.md` s.8.1).
pub const DN65_DIAMETER_M: f64 = 0.065;

/// Temperature of the cavity gas that flows back in through the break when
/// the primary falls below the cavity pressure \[K\] (2026-12-03).
///
/// **ASSUMED**: no source gives the reactor-cavity gas temperature at the
/// fuel-loading tube. The cavity is bounded by the RCCS panels, held at the
/// plant's 50 degC boundary ([`super::decay_heat_removal::RCCS_BOUNDARY_TEMPERATURE_C`],
/// TECDOC-1694's RCCS condition), and the hotter RPV; the RCCS temperature is
/// taken. The backflow is small (it only makes up the cooling of the gas
/// left inside), so the hub barely notices its temperature.
pub const CAVITY_GAS_TEMPERATURE_K: f64 = 273.15 + super::decay_heat_removal::RCCS_BOUNDARY_TEMPERATURE_C;

impl BreakOrifice {
    /// The DLOFC break: a DN65 opening, area `pi/4 0.065^2` = 3.318e-3 m^2,
    /// with **`C_d = 1`, the ideal isentropic nozzle**: no source gives the
    /// break's discharge coefficient, and 1 is the loss-free value, not a
    /// fitted one (a real tube entrance would discharge less). It is not
    /// tuned to Gao & Shi's 6.58 kg/s, which is a comparison
    /// (`tests::the_dn65_break_opens_at_about_the_published_rate`).
    pub fn dn65_fuel_loading_tube() -> Self {
        let a = 0.25 * core::f64::consts::PI * DN65_DIAMETER_M * DN65_DIAMETER_M;
        Self { area_m2: a, discharge_coefficient: 1.0 }
    }

    /// An orifice of `area` with the same ideal `C_d = 1`: the break-area
    /// parameter (gh:#1721 item 3). The SB-LOCA size definition belongs to
    /// gh:#1716 child 3 and is **not agreed**; nothing here defines one.
    pub fn with_area(area: Area) -> Self {
        Self { area_m2: area.get::<square_meter>(), discharge_coefficient: 1.0 }
    }
}

/// Mass flux \[kg/(m^2 s)\] of a gas through an isentropic orifice from the
/// stagnation state `(p0, rho0)` with ratio of specific heats `gamma` to the
/// back pressure `p_back`, and whether it is choked. The standard relations
/// (Shapiro 1953, *The Dynamics and Thermodynamics of Compressible Fluid
/// Flow*, ch. 4):
///
/// ```text
/// r* = (2/(g+1))^(g/(g-1))
/// choked (p_back/p0 <= r*):  G = sqrt(g p0 rho0 (2/(g+1))^((g+1)/(g-1)))
/// subsonic:                  G = sqrt(2 g/(g-1) p0 rho0 (r^(2/g) - r^((g+1)/g)))
/// ```
///
/// Zero, not negative, when `p_back >= p0`: no backflow is modelled.
pub fn orifice_mass_flux(p0: f64, rho0: f64, gamma: f64, p_back: f64) -> (f64, bool) {
    if !(p0 > p_back) || !(rho0 > 0.0) {
        return (0.0, false);
    }
    let g = gamma;
    let r = p_back / p0;
    let r_star = (2.0 / (g + 1.0)).r_powf(g / (g - 1.0));
    match r <= r_star {
        true => (
            (g * p0 * rho0 * (2.0 / (g + 1.0)).r_powf((g + 1.0) / (g - 1.0))).sqrt(),
            true,
        ),
        false => {
            let s = r.r_powf(2.0 / g) - r.r_powf((g + 1.0) / g);
            ((2.0 * g / (g - 1.0) * p0 * rho0 * s.max(0.0)).sqrt(), false)
        }
    }
}

/// Helium break flow \[kg/s\] through `orifice` from the stagnation state
/// `(p0_pa, h0)` (CoolProp-fork helium: `rho0` and `gamma = c_p/c_v` there)
/// to `p_back_pa`, and whether it is choked. The ideal-gas orifice relations
/// on the real stagnation state: helium at these conditions is ideal to
/// better than 1 % (checked against a real-gas isentropic nozzle in
/// `tests::the_ideal_gas_orifice_matches_a_real_gas_isentropic_nozzle`).
pub fn helium_break_flow(orifice: &BreakOrifice, p0_pa: f64, h0: f64, p_back_pa: f64) -> (f64, bool) {
    if !(p0_pa > p_back_pa) {
        return (0.0, false);
    }
    let st = pebble_bed::helium_state_at_pressure_seeded(
        AvailableEnergy::new::<joule_per_kilogram>(h0),
        p0_pa,
        None,
    );
    let (g, choked) = orifice_mass_flux(p0_pa, st.density, st.cp / st.cv, p_back_pa);
    (g * orifice.area_m2 * orifice.discharge_coefficient, choked)
}

/// What the plant hands the pressure step: each adiabatic CV's specific
/// enthalpy \[J/kg\] and each held CV's temperature \[K\] (the other entry of
/// each pair is ignored).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CvStates {
    /// Specific enthalpy of each adiabatic CV.
    pub enthalpy: [f64; N_CV],
    /// Temperature of each held CV.
    pub temperature_k: [f64; N_CV],
}

/// What one pressure step did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PressureStepReport {
    /// Pressure at the end of the step \[Pa\].
    pub pressure_pa: f64,
    /// Each CV's specific enthalpy at the end \[J/kg\] (written back to the
    /// adiabatic CVs; for a held CV, `h(p', T)`).
    pub enthalpy: [f64; N_CV],
    /// Each CV's mass at the end \[kg\].
    pub mass_kg: [f64; N_CV],
    /// Break flow over the step \[kg/s\] (implicit: at the end pressure).
    pub break_flow_kg_s: f64,
    /// Whether the break flow was choked.
    pub choked: bool,
    /// Helium through the break this step \[kg\].
    pub break_kg: f64,
    /// Helium through the water-ingress relief this step \[kg\].
    pub relief_kg: f64,
    /// Cavity gas **into** the hub through the break this step \[kg\]
    /// (2026-12-03; the pressure below the cavity's), as helium at
    /// [`CAVITY_GAS_TEMPERATURE_K`]. Zero while the break discharges.
    pub backflow_kg: f64,
    /// `sum (E_i' - E_i)` over the CVs inside the plant ledger \[J\].
    pub storage_in_plant_j: f64,
    /// Energy the SG shell's gas carried into the plant CVs \[J\].
    pub from_sg_gas_j: f64,
    /// Net enthalpy out through the break and the relief \[J\]: what they
    /// discharge minus what the backflow brings in.
    pub to_break_j: f64,
    /// Heat the bed pebbles supply to their gas \[J\] (applied to the bed).
    pub bed_heat_from_solid_j: f64,
    /// Heat the SG metal would supply to its gas \[J\] (reported, not applied).
    pub sg_heat_from_metal_j: f64,
}

/// The primary helium inventory: per-CV masses and the pressure (module doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrimaryHelium {
    pressure_pa: f64,
    mass_kg: [f64; N_CV],
    initial_inventory_kg: f64,
    discharged_kg: f64,
    relieved_kg: f64,
    backflow_kg: f64,
    last: PressureStepReport,
}

/// One trial end pressure's outcome (see [`PrimaryHelium::step`]).
struct Trial {
    residual: f64,
    report: PressureStepReport,
}

fn flash_ph(p: f64, h: f64, seed_k: f64) -> FluidState {
    pebble_bed::helium_state_at_pressure_seeded(AvailableEnergy::new::<joule_per_kilogram>(h), p, Some(seed_k))
}

fn flash_pt(p: f64, t: f64) -> Result<FluidState, String> {
    match state_pt(Fluid::Helium, t, p) {
        Ok(s) => Ok(s),
        Err(e) => Err(format!("helium (p, T) flash at {p} Pa, {t} K: {e:?}")),
    }
}

impl PrimaryHelium {
    /// The inventory that fills every CV at `pressure_pa` in the states
    /// `states`: `M_i = V_i rho(p, h_i)` (adiabatic) or `V_i rho(p, T_i)`
    /// (held). The plant opens at the published 3.0 MPa this way, so the
    /// inventory follows from the volumes and the opening temperatures.
    ///
    /// # Errors
    /// A failed helium flash.
    pub fn open(pressure_pa: f64, states: &CvStates) -> Result<Self, String> {
        let mut mass = [0.0; N_CV];
        for cv in HeliumCv::ALL {
            let i = cv.index();
            let rho = match cv.energy() {
                CvEnergy::Adiabatic => flash_ph(pressure_pa, states.enthalpy[i], 500.0).density,
                CvEnergy::SolidHeld => match flash_pt(pressure_pa, states.temperature_k[i]) {
                    Ok(s) => s.density,
                    Err(e) => return Err(e),
                },
            };
            mass[i] = cv.volume_m3() * rho;
        }
        let total = mass.iter().sum();
        Ok(Self {
            pressure_pa,
            mass_kg: mass,
            initial_inventory_kg: total,
            discharged_kg: 0.0,
            relieved_kg: 0.0,
            backflow_kg: 0.0,
            last: PressureStepReport { pressure_pa, mass_kg: mass, ..PressureStepReport::default() },
        })
    }

    /// The pressure \[Pa\].
    pub fn pressure_pa(&self) -> f64 {
        self.pressure_pa
    }

    /// The helium inventory \[kg\], `sum M_i`.
    pub fn inventory_kg(&self) -> f64 {
        self.mass_kg.iter().sum()
    }

    /// The mass in `cv` \[kg\].
    #[allow(dead_code)] // read by the tests and the V&V record
    pub fn mass_kg(&self, cv: HeliumCv) -> f64 {
        self.mass_kg[cv.index()]
    }

    /// The inventory at opening \[kg\].
    #[allow(dead_code)] // read by the tests and the V&V record
    pub fn initial_inventory_kg(&self) -> f64 {
        self.initial_inventory_kg
    }

    /// Helium out through the break so far \[kg\].
    #[allow(dead_code)] // read by the tests and the V&V record
    pub fn discharged_kg(&self) -> f64 {
        self.discharged_kg
    }

    /// Helium out through the water-ingress relief so far \[kg\].
    #[allow(dead_code)] // read by the tests and the V&V record
    pub fn relieved_kg(&self) -> f64 {
        self.relieved_kg
    }

    /// Cavity gas in through the break so far \[kg\] (2026-12-03).
    #[allow(dead_code)] // read by the tests and the V&V record
    pub fn backflow_kg(&self) -> f64 {
        self.backflow_kg
    }

    /// The helium mass balance's residual \[kg\]:
    /// `inventory - (initial - discharged - relieved + backflow)`.
    #[allow(dead_code)] // read by the tests and the V&V record
    pub fn mass_ledger_residual_kg(&self) -> f64 {
        self.inventory_kg() - (self.initial_inventory_kg - self.discharged_kg - self.relieved_kg + self.backflow_kg)
    }

    /// The last step's report.
    #[allow(dead_code)] // read by the tests and the V&V record
    pub fn last_step(&self) -> PressureStepReport {
        self.last
    }

    /// The outcome of the end pressure `p_new` (module doc, "The discrete step").
    fn trial(
        &self,
        p_new: f64,
        dt: f64,
        states: &CvStates,
        held_h_old: &[f64; N_CV],
        orifice: Option<BreakOrifice>,
        p_back: f64,
        relief_kg: f64,
    ) -> Trial {
        let p = self.pressure_pa;
        let hub = HUB.index();
        let h_hub = states.enthalpy[hub];
        let mut r = PressureStepReport { pressure_pa: p_new, relief_kg, ..PressureStepReport::default() };
        let mut given_kg = 0.0; // sum of (M - M') of the non-hub CVs
        let mut given_j = 0.0; // the enthalpy that carries
        for cv in HeliumCv::ALL {
            if cv == HUB {
                continue;
            }
            let i = cv.index();
            let v = cv.volume_m3();
            let m = self.mass_kg[i];
            match cv.energy() {
                CvEnergy::SolidHeld => {
                    let st = match flash_pt(p_new, states.temperature_k[i]) {
                        Ok(s) => s,
                        Err(_) => return Trial { residual: f64::NAN, report: r },
                    };
                    let m_new = v * st.density;
                    let d = m_new - m;
                    let donor = if d < 0.0 { held_h_old[i] } else { h_hub };
                    let e_old = m * held_h_old[i] - p * v;
                    let e_new = m_new * st.enthalpy - p_new * v;
                    let q = e_new - e_old - d * donor;
                    match cv {
                        HeliumCv::BedVoid => r.bed_heat_from_solid_j = q,
                        _ => r.sg_heat_from_metal_j = q,
                    }
                    match cv.in_plant_ledger() {
                        true => r.storage_in_plant_j += e_new - e_old,
                        false => r.from_sg_gas_j = -d * donor,
                    }
                    r.mass_kg[i] = m_new;
                    r.enthalpy[i] = st.enthalpy;
                    given_kg -= d;
                    given_j -= d * donor;
                }
                CvEnergy::Adiabatic => {
                    let h = states.enthalpy[i];
                    let e_old = m * h - p * v;
                    let mut m_new = m;
                    let mut t_seed = flash_ph(p, h, 500.0).temperature;
                    for _ in 0..40 {
                        let d = m_new - m;
                        let donor = if d < 0.0 { h } else { h_hub };
                        let h_try = (e_old + d * donor + p_new * v) / m_new;
                        let st = flash_ph(p_new, h_try, t_seed);
                        t_seed = st.temperature;
                        let next = v * st.density;
                        let done = (next - m_new).abs() <= 1e-14 * m;
                        m_new = next;
                        if done {
                            break;
                        }
                    }
                    let d = m_new - m;
                    let donor = if d < 0.0 { h } else { h_hub };
                    let h_new = (e_old + d * donor + p_new * v) / m_new;
                    r.storage_in_plant_j += (m_new * h_new - p_new * v) - e_old;
                    r.mass_kg[i] = m_new;
                    r.enthalpy[i] = h_new;
                    given_kg -= d;
                    given_j -= d * donor;
                }
            }
        }
        // The break, implicit in the pressure: out from the hub's stagnation
        // enthalpy above the cavity pressure, in from the cavity's below it.
        let (flow, choked) = match orifice {
            Some(o) => helium_break_flow(&o, p_new, h_hub, p_back),
            None => (0.0, false),
        };
        let (inflow, h_cav) = match orifice {
            Some(o) if p_new < p_back => {
                let st = match flash_pt(p_back, CAVITY_GAS_TEMPERATURE_K) {
                    Ok(st) => st,
                    Err(_) => return Trial { residual: f64::NAN, report: r },
                };
                (helium_break_flow(&o, p_back, st.enthalpy, p_new).0, st.enthalpy)
            }
            Some(_) | None => (0.0, 0.0),
        };
        r.break_flow_kg_s = flow - inflow;
        r.choked = choked;
        r.break_kg = flow * dt;
        r.backflow_kg = inflow * dt;
        let out_kg = r.break_kg + relief_kg - r.backflow_kg;
        r.to_break_j = (r.break_kg + relief_kg) * h_hub - r.backflow_kg * h_cav;
        // The hub.
        let v = HUB.volume_m3();
        let m = self.mass_kg[hub];
        let m_new = m + given_kg - out_kg;
        if !(m_new > 1e-9 * self.initial_inventory_kg) {
            // The trial pressure asks more of the hub than it holds: too high.
            return Trial { residual: 1.0 + m_new.abs(), report: r };
        }
        let e_old = m * h_hub - p * v;
        let e_new = e_old + given_j - r.to_break_j;
        let h_new = (e_new + p_new * v) / m_new;
        r.storage_in_plant_j += e_new - e_old;
        let seed = flash_ph(p, h_hub, 500.0).temperature;
        let rho = flash_ph(p_new, h_new, seed).density;
        r.mass_kg[hub] = m_new;
        r.enthalpy[hub] = h_new;
        Trial { residual: v * rho - m_new, report: r }
    }

    /// Advance the inventory by `dt` \[s\] from the CV states `states` (the
    /// end of the previous plant step), with the break `orifice` (if open)
    /// discharging to `p_back_pa`, and `relief_kg` of helium leaving through
    /// the water-ingress relief. Returns the step's report; the caller writes
    /// the adiabatic CVs' end enthalpies back and applies the bed's heat.
    ///
    /// # Errors
    /// A failed flash, or no pressure root.
    pub fn step(
        &mut self,
        dt: f64,
        states: &CvStates,
        orifice: Option<BreakOrifice>,
        p_back_pa: f64,
        relief_kg: f64,
    ) -> Result<PressureStepReport, String> {
        let p = self.pressure_pa;
        let mut held_h_old = [0.0; N_CV];
        for cv in HeliumCv::ALL {
            if cv.energy() == CvEnergy::SolidHeld {
                held_h_old[cv.index()] = match flash_pt(p, states.temperature_k[cv.index()]) {
                    Ok(s) => s.enthalpy,
                    Err(e) => return Err(e),
                };
            }
        }
        let f = |x: f64| self.trial(x, dt, states, &held_h_old, orifice, p_back_pa, relief_kg).residual;
        // A bracket about the old pressure, widened until it holds a sign change.
        let (mut lo, mut hi) = (0.98 * p, 1.02 * p);
        let mut found = false;
        for _ in 0..60 {
            let (a, b) = (f(lo), f(hi));
            if a.is_nan() || b.is_nan() {
                return Err(format!("helium pressure step: a flash failed in [{lo}, {hi}] Pa"));
            }
            if a < 0.0 && b > 0.0 {
                found = true;
                break;
            }
            if a >= 0.0 {
                lo *= 0.7;
            }
            if b <= 0.0 {
                hi *= 1.5;
            }
        }
        if !found {
            return Err(format!("helium pressure step: no root bracketed from {p} Pa"));
        }
        let mut solver = match BracketingSolver::new(BracketingMethod::Brent, f, lo, hi) {
            Ok(s) => s,
            Err(e) => return Err(format!("helium pressure step: {e:?}")),
        };
        let root = match solver.solve(0.0, 1e-13, 200) {
            Ok(x) => x,
            Err(e) => return Err(format!("helium pressure step: {e:?}")),
        };
        let t = self.trial(root, dt, states, &held_h_old, orifice, p_back_pa, relief_kg);
        if !t.residual.is_finite() {
            return Err(format!("helium pressure step: non-finite residual at {root} Pa"));
        }
        self.pressure_pa = root;
        self.mass_kg = t.report.mass_kg;
        self.discharged_kg += t.report.break_kg;
        self.relieved_kg += relief_kg;
        self.backflow_kg += t.report.backflow_kg;
        self.last = t.report;
        Ok(t.report)
    }
}

/// TECDOC-1694's helium inside the RPV, grouped as the CV map uses it
/// \[m^3\] (see [`tecdoc_1694_in_rpv_helium`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tecdoc1694InRpvHelium {
    /// The pebble bed's core and stepped cone (Tab 2.4 region 1 above the
    /// discharge tube): the Tab 2.3 ~5 m^3 core at the Tab 2.5 void 0.39.
    pub bed_core_m3: f64,
    /// The fuel discharge tube (Tab 2.4 region 1 below the cone), void 0.39.
    pub discharge_tube_m3: f64,
    /// The hot plenum (Tab 2.4 region 25), the small plenum (28) and the
    /// upper and lower bottom-reflector borings (8, 9): the hot gas below the
    /// bed.
    pub hot_plenum_m3: f64,
    /// Every other in-RPV gas region: the RPV-barrel gaps and entry path
    /// (23, 38, 40, 41), the top and bottom helium cavities (18, 21) and the
    /// other bottom cavities (12, 20), the risers (4), the control-rod ring
    /// (3), the top plenum and flow zone (43, 44), the core entry plenum (19),
    /// the throttles and the leak path (29, 30, 13).
    pub cold_side_m3: f64,
    /// The riser ring alone (Tab 2.4 region 4, Tab 2.5 void 0.138): a
    /// cross-check against the published 20 boreholes,
    /// `primary_loop::RISER_BOREHOLE_VOLUME_M3` ([S3] Table VI).
    pub risers_m3: f64,
}

/// TECDOC-1694's helium volumes inside the RPV \[m^3\], from the R-Z region
/// map `outram_foam_appbuilder_lib::htr10_rz` already carries (Tab 2.4
/// regions on the Fig 2.5 mesh lines, extents **Uncertain** as read by the
/// input sheet, `docs/reactor-scoping/htr10-th-benchmark.md` s.3.2): each
/// mesh cell's volume times its gas fraction, the Tab 2.5 void fraction for
/// a flow region and 1 for a helium cavity (Tab 2.4 regions 12, 18, 20, 21,
/// 23, 38, 40, 41, ...). The default barrel placement
/// (`CoreVesselPlacement::Fig25`). Computed once and cached: since gh:#1721
/// (maintainer decision 2026-12-03) the primary loop's hot-plenum and
/// RPV-annuli volumes are read from it.
///
/// **Not counted:** the open porosity of the graphite and carbon bricks
/// (Tab 2.4 gives solid mass fractions of 1.0 for them), and everything the
/// axisymmetric map cannot hold: the horizontal hot gas duct through the side
/// reflector (carried separately, [S3] Table VI) and everything outside the
/// RPV.
pub fn tecdoc_1694_in_rpv_helium() -> Tecdoc1694InRpvHelium {
    static V: std::sync::OnceLock<Tecdoc1694InRpvHelium> = std::sync::OnceLock::new();
    *V.get_or_init(tecdoc_1694_in_rpv_helium_uncached)
}

fn tecdoc_1694_in_rpv_helium_uncached() -> Tecdoc1694InRpvHelium {
    use idx::*;
    let vessel = CoreVesselPlacement::Fig25;
    let r_lines = radial_lines_cm(vessel);
    let (default_region, rects) = region_rects(vessel);
    let specs = regions(vessel);
    let mut out = Tecdoc1694InRpvHelium {
        bed_core_m3: 0.0,
        discharge_tube_m3: 0.0,
        hot_plenum_m3: 0.0,
        cold_side_m3: 0.0,
        risers_m3: 0.0,
    };
    for zi in 0..AXIAL_LINES_CM.len() - 1 {
        let (z0, z1) = (AXIAL_LINES_CM[zi], AXIAL_LINES_CM[zi + 1]);
        let zc = 0.5 * (z0 + z1);
        for ri in 0..r_lines.len() - 1 {
            let (r0, r1) = (r_lines[ri], r_lines[ri + 1]);
            if r1 > 210.0 + 1e-9 {
                continue; // the RPV wall and outside it
            }
            let rc = 0.5 * (r0 + r1);
            let region = region_at_cm(&rects, default_region, rc, zc);
            let fraction = match flow_region(region, zc) {
                Some(f) => f.void_fraction,
                None => match specs[region].material {
                    RegionMaterial::HeliumCavity { .. } => 1.0,
                    _ => 0.0,
                },
            };
            let v = core::f64::consts::PI * (r1 * r1 - r0 * r0) * (z1 - z0) * 1e-6 * fraction;
            match region {
                BED => out.bed_core_m3 += v,
                DISCHARGE_TUBE => out.discharge_tube_m3 += v,
                HOT_PLENUM | LOWER_BOTTOM_REFL | UPPER_BOTTOM_REFL | SMALL_PLENUM => out.hot_plenum_m3 += v,
                RISERS => {
                    out.risers_m3 += v;
                    out.cold_side_m3 += v;
                }
                _ => out.cold_side_m3 += v,
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h_at(t: f64, p: f64) -> f64 {
        state_pt(Fluid::Helium, t, p).expect("helium").enthalpy
    }

    /// The design-point states: 250 degC cold side, 700 degC hot duct, the
    /// bulk mean in the bed void and SG shell (the gh:#403 sizing).
    fn design_states() -> CvStates {
        let p = primary_loop::loop_pressure_pa();
        let (tc, th) = (523.15, 973.15);
        let mut s = CvStates { enthalpy: [0.0; N_CV], temperature_k: [0.0; N_CV] };
        s.enthalpy[HeliumCv::HotDuct.index()] = h_at(th, p);
        s.enthalpy[HeliumCv::ColdDuct.index()] = h_at(tc, p);
        s.enthalpy[HeliumCv::RpvAnnuli.index()] = h_at(tc, p);
        s.temperature_k[HeliumCv::BedVoid.index()] = 0.5 * (tc + th);
        s.temperature_k[HeliumCv::SteamGeneratorShell.index()] = 0.5 * (tc + th);
        s
    }

    fn write_back(s: &mut CvStates, r: &PressureStepReport) {
        for cv in HeliumCv::ALL {
            if cv.energy() == CvEnergy::Adiabatic {
                s.enthalpy[cv.index()] = r.enthalpy[cv.index()];
            }
        }
    }

    /// **A drained primary that cools afterwards draws cavity gas back in
    /// and holds the cavity pressure** (2026-12-03, the stop recorded in
    /// `reference/lofc_atws_vs_hu2006_chen2009.md` s.4). Methodology: the
    /// CVs open at the cavity pressure in the design states; the hub
    /// (RPV annuli) gas is then cooled by 100 K at fixed mass, first with
    /// the break closed (a sealed loop: the pressure falls, the reference),
    /// then with the DN65 break open, stepped 0.1 s for 300 s. Pass: sealed,
    /// the pressure below the cavity's; open, the pressure rising
    /// monotonically back to the cavity's and within 1e-6 of it at the end,
    /// never above it by more than the flash tolerance, backflow in, the
    /// helium mass ledger (now with the backflow) to 1e-12 of the
    /// inventory and the energy (storage = bed + SG gas - net break
    /// enthalpy) to 1e-9 of the energy moved.
    ///
    /// Results (2026-12-03): printed (the sealed pressure, the backflow, the
    /// offset after the first step and at the end, and when it came within
    /// 1e-3). A 100 K step cooling is far faster than the plant's (~1 K/min
    /// after a blowdown), so the relaxation time here bounds the plant's
    /// offset from above.
    #[test]
    fn a_cooling_drained_primary_draws_cavity_gas_in_and_holds_the_cavity_pressure() {
        let p_cav = super::super::depressurisation::POST_BLOWDOWN_PRESSURE_PA;
        let p = primary_loop::loop_pressure_pa();
        let mut s = design_states();
        for cv in [HeliumCv::HotDuct, HeliumCv::ColdDuct, HeliumCv::RpvAnnuli] {
            let t = flash_ph(p, s.enthalpy[cv.index()], 500.0).temperature;
            s.enthalpy[cv.index()] = h_at(t, p_cav);
        }
        let opened = PrimaryHelium::open(p_cav, &s).expect("open");
        let hub = HUB.index();
        let t_hub = flash_ph(p_cav, s.enthalpy[hub], 500.0).temperature;
        s.enthalpy[hub] = h_at(t_hub - 100.0, p_cav);

        let mut sealed = opened;
        let r = sealed.step(0.1, &s, None, p_cav, 0.0).expect("step");
        assert!(r.pressure_pa < 0.9 * p_cav, "sealed and cooled: {}", r.pressure_pa);
        assert_eq!(r.backflow_kg, 0.0);

        let mut he = opened;
        let m0 = he.inventory_kg();
        let mut first = f64::NAN;
        let mut last_p: f64 = 0.0;
        let mut within_1e3 = f64::NAN;
        for n in 0..3000 {
            let before = he.inventory_kg();
            let r = he
                .step(0.1, &s, Some(BreakOrifice::dn65_fuel_loading_tube()), p_cav, 0.0)
                .expect("step");
            write_back(&mut s, &r);
            assert!((he.inventory_kg() - (before - r.break_kg + r.backflow_kg)).abs() < 1e-12 * m0);
            // Once settled almost nothing moves, so the round-off floor is
            // the CVs' own energy (`sum M h`, ~1e7 J) at 1e-15, not the 1 J
            // floor of the blowdown test.
            let held: f64 = (0..N_CV).map(|i| r.mass_kg[i] * r.enthalpy[i]).sum();
            let moved = r.to_break_j.abs() + r.bed_heat_from_solid_j.abs() + r.from_sg_gas_j.abs() + 1.0;
            let gap = r.storage_in_plant_j - (r.bed_heat_from_solid_j + r.from_sg_gas_j - r.to_break_j);
            assert!(gap.abs() < 1e-9 * moved + 1e-15 * held.abs(), "step {n}: {gap} J of {moved}, held {held}");
            assert!(r.pressure_pa >= last_p * (1.0 - 1e-12), "monotonic: step {n} {} < {last_p}", r.pressure_pa);
            assert!(r.pressure_pa <= p_cav * (1.0 + 1e-8), "step {n}: {}", r.pressure_pa);
            last_p = r.pressure_pa;
            let off = (r.pressure_pa / p_cav - 1.0).abs();
            if n == 0 {
                first = off;
            }
            if within_1e3.is_nan() && off < 1e-3 {
                within_1e3 = 0.1 * (n + 1) as f64;
            }
        }
        let end = (he.pressure_pa() / p_cav - 1.0).abs();
        assert!(end < 1e-6, "{end}");
        assert!(he.backflow_kg() > 0.0 && he.discharged_kg() >= 0.0);
        assert!(he.mass_ledger_residual_kg().abs() < 1e-12 * m0);
        println!(
            "sealed: {:.6} MPa; open: backflow {:.6} kg on {:.4} kg, |p/p_cav - 1| {:.2e} after 0.1 s, \
             within 1e-3 at {:.1} s, {:.2e} at 300 s",
            sealed.pressure_pa() / 1e6,
            he.backflow_kg(),
            m0,
            first,
            within_1e3,
            end
        );
    }

    /// **The orifice relations.** Methodology: helium `gamma = 5/3`. The
    /// critical ratio `r* = 0.75^2.5 = 0.48714`; the choked flux equals
    /// `rho0 c0 0.75^2` (`c0 = sqrt(g p0/rho0)`) by hand; the subsonic branch
    /// meets the choked one at `r*` (continuity) and is zero at `r = 1`.
    /// Results (2026-12-03): pass to 1e-12.
    #[test]
    fn the_orifice_relations_are_continuous_and_choke_at_the_critical_ratio() {
        let g = 5.0 / 3.0;
        let (p0, rho0) = (3.0e6, 2.76);
        let r_star = 0.75f64.r_powf(2.5);
        let (gc, choked) = orifice_mass_flux(p0, rho0, g, 0.1 * p0);
        assert!(choked);
        let by_hand = rho0 * (g * p0 / rho0).sqrt() * 0.5625;
        assert!((gc - by_hand).abs() < 1e-12 * by_hand, "{gc} {by_hand}");
        let (gs, choked_s) = orifice_mass_flux(p0, rho0, g, p0 * r_star * (1.0 + 1e-12));
        assert!(!choked_s && (gs - gc).abs() < 1e-6 * gc, "{gs} {gc}");
        assert_eq!(orifice_mass_flux(p0, rho0, g, p0).0, 0.0);
        assert_eq!(orifice_mass_flux(p0, rho0, g, 1.1 * p0).0, 0.0);
    }

    /// **The ideal-gas orifice on the real stagnation state against a
    /// real-gas isentropic nozzle.** Methodology: at 3.0 MPa and 523.15 K,
    /// the real-gas choked flux is the maximum over the throat pressure of
    /// `rho(p_t, s0) sqrt(2 (h0 - h(p_t, s0)))` on the CoolProp-fork helium
    /// isentrope (`state_ps`), scanned at 2000 throat pressures. Pass: within
    /// 1 %. Results (2026-12-03): printed; the two agree to ~0.1 % (helium is
    /// near-ideal here).
    #[test]
    fn the_ideal_gas_orifice_matches_a_real_gas_isentropic_nozzle() {
        let (p0, t0) = (3.0e6, 523.15);
        let s0 = state_pt(Fluid::Helium, t0, p0).expect("helium");
        let mut best: f64 = 0.0;
        for k in 1..2000 {
            let pt = p0 * (0.3 + 0.5 * k as f64 / 2000.0);
            let st = outram_park_fork_coolprop::state_ps(Fluid::Helium, pt, s0.entropy).expect("isentrope");
            let g = st.density * (2.0 * (s0.enthalpy - st.enthalpy)).max(0.0).sqrt();
            best = best.max(g);
        }
        let o = BreakOrifice { area_m2: 1.0, discharge_coefficient: 1.0 };
        let (ideal, choked) = helium_break_flow(&o, p0, s0.enthalpy, 1.0e5);
        assert!(choked);
        let rel = ideal / best - 1.0;
        println!("choked flux: ideal-gas orifice {ideal:.3} kg/m2s, real-gas nozzle {best:.3} ({:+.3} %)", 100.0 * rel);
        assert!(rel.abs() < 0.01, "{rel}");
    }

    /// **The DN65 break's initial rate, against Gao & Shi's 6.58 kg/s, a
    /// comparison and not an input.** Methodology: [`BreakOrifice::dn65_fuel_loading_tube`]
    /// (`C_d = 1`, 65 mm) from the RPV-annuli gas at the published 3.0 MPa
    /// and 250 degC into the cavity at 1 atm. Results (2026-12-03): 6.905 kg/s
    /// choked, **+4.9 %** on 6.58 kg/s (Gao & Shi s.5.3.1); their break
    /// diameter, `C_d` and gas temperature are not stated, and the 62 mm
    /// reading ([S2]) would give 6.31 kg/s (-4 %). Nothing is tuned.
    #[test]
    fn the_dn65_break_opens_at_about_the_published_rate() {
        let p = primary_loop::loop_pressure_pa();
        let (m, choked) = helium_break_flow(
            &BreakOrifice::dn65_fuel_loading_tube(),
            p,
            h_at(523.15, p),
            super::super::depressurisation::POST_BLOWDOWN_PRESSURE_PA,
        );
        println!("DN65 initial break flow {m:.3} kg/s (Gao & Shi 6.58 kg/s, {:+.1} %)", 100.0 * (m / 6.58 - 1.0));
        assert!(choked && m > 6.0 && m < 8.0, "{m}");
    }

    /// **The inventory holds still with nothing open, and heating raises the
    /// pressure.** Methodology: open at the design states; one step with the
    /// same states (the pressure must not move, masses unchanged to 1e-12);
    /// then the hot duct 50 K hotter at its held mass (a sealed loop heats):
    /// the pressure must rise, the inventory stay. Results (2026-12-03): pass.
    #[test]
    fn a_sealed_inventory_holds_its_pressure_and_heating_raises_it() {
        let mut s = design_states();
        let mut he = PrimaryHelium::open(primary_loop::loop_pressure_pa(), &s).expect("open");
        let m0 = he.inventory_kg();
        let r = he.step(0.1, &s, None, 1.0e5, 0.0).expect("step");
        assert!((r.pressure_pa / 3.0e6 - 1.0).abs() < 1e-11, "{}", r.pressure_pa);
        assert!((he.inventory_kg() - m0).abs() < 1e-12 * m0);
        let i = HeliumCv::HotDuct.index();
        s.enthalpy[i] = h_at(1023.15, 3.0e6);
        let r = he.step(0.1, &s, None, 1.0e5, 0.0).expect("step");
        assert!(r.pressure_pa > 3.0e6, "{}", r.pressure_pa);
        assert!((he.inventory_kg() - m0).abs() < 1e-12 * m0);
        assert!(r.mass_kg[i] < m0, "the hot duct pushes gas out");
        println!("sealed: {m0:.4} kg; hot duct +50 K -> {:.6} MPa", r.pressure_pa / 1e6);
    }

    /// **A DN65 blowdown from the design states conserves mass and energy
    /// step by step, never undershoots the cavity, and expands the adiabatic
    /// gas isentropically.** Methodology: 0.1 s steps for 300 s, held CVs at
    /// their design temperatures, the adiabatic CVs' end states written back
    /// (no thermal step: the pressure step alone). Per step:
    /// `sum M' - sum M = -m_break` to 1e-12 of the inventory, and
    /// `storage = Q_bed + from_SG - to_break` to 1e-9 of the energy moved;
    /// `p >= p_cav` throughout (to 1e-8, the flash tolerance at the tail's
    /// root). At the end, the cold duct (which only loses mass) against the
    /// ideal isentrope `T0 (p/p0)^0.4` to 1 %; the hub must end warmer (it
    /// takes in the held CVs' 748 K gas).
    ///
    /// Results (2026-12-03): 210.00 kg; 0.2 MPa at 67.4 s; 0.1013 MPa at
    /// 120 s; 185.41 kg out by 300 s; hub 149.2 K against the 134.9 K
    /// isentrope (+10.6 %, the mixing); the cold duct printed.
    #[test]
    fn a_dn65_blowdown_conserves_mass_and_energy_and_expands_isentropically() {
        let mut s = design_states();
        let p_cav = super::super::depressurisation::POST_BLOWDOWN_PRESSURE_PA;
        let mut he = PrimaryHelium::open(primary_loop::loop_pressure_pa(), &s).expect("open");
        let m0 = he.inventory_kg();
        let mut t_02 = f64::NAN;
        let mut p_120 = f64::NAN;
        for n in 0..3000 {
            let before = he.inventory_kg();
            let r = he
                .step(0.1, &s, Some(BreakOrifice::dn65_fuel_loading_tube()), p_cav, 0.0)
                .expect("step");
            write_back(&mut s, &r);
            // `+ backflow`: since 2026-12-03 the root may sit a flash
            // tolerance below the cavity at the tail, where cavity gas flows in.
            assert!((he.inventory_kg() - (before - r.break_kg + r.backflow_kg)).abs() < 1e-12 * m0);
            // CHANGED 2026-12-03 (backflow): at the tail the root now sits on
            // the cavity from either side and nearly nothing moves, so the
            // floor is the CVs' own energy at 1e-15 (round-off on ~1e7 J;
            // failed at step 907 with 1.2e-9 J against the 1 J floor alone).
            let held: f64 = (0..N_CV).map(|i| r.mass_kg[i] * r.enthalpy[i]).sum();
            let moved = r.to_break_j.abs() + r.bed_heat_from_solid_j.abs() + r.from_sg_gas_j.abs() + 1.0;
            let gap = r.storage_in_plant_j - (r.bed_heat_from_solid_j + r.from_sg_gas_j - r.to_break_j);
            assert!(gap.abs() < 1e-9 * moved + 1e-15 * held.abs(), "step {n}: {gap} J of {moved}");
            // To the flash tolerance: at the end of the tail the root sits on
            // the cavity pressure, where the subsonic flux has a sqrt
            // singularity (measured undershoot 1.4e-9 relative, 1.4e-4 Pa).
            assert!(r.pressure_pa >= p_cav * (1.0 - 1e-8), "{}", r.pressure_pa);
            let t = 0.1 * (n + 1) as f64;
            if t_02.is_nan() && r.pressure_pa < 0.2e6 {
                t_02 = t;
            }
            if (t - 120.0).abs() < 0.05 {
                p_120 = r.pressure_pa;
            }
        }
        assert!(he.mass_ledger_residual_kg().abs() < 1e-9 * m0);
        let hub = he.last_step().enthalpy[HUB.index()];
        let t_hub = flash_ph(he.pressure_pa(), hub, 200.0).temperature;
        let cold = he.last_step().enthalpy[HeliumCv::ColdDuct.index()];
        let t_cold = flash_ph(he.pressure_pa(), cold, 200.0).temperature;
        let isentrope = 523.15 * (he.pressure_pa() / 3.0e6).r_powf(0.4);
        println!(
            "DN65 blowdown from {m0:.2} kg: 0.2 MPa at {t_02:.1} s, {:.4} MPa at 120 s, {:.2} kg out by 300 s; cold duct {t_cold:.2} K, hub {t_hub:.1} K (ideal isentrope from 523.15 K: {isentrope:.2} K)",
            p_120 / 1e6,
            he.discharged_kg()
        );
        // The cold duct only loses mass, so its gas follows the isentrope
        // (first order in dp per step); the hub also takes in the held CVs'
        // 748 K gas and the hot duct's, so it ends warmer.
        assert!((t_cold / isentrope - 1.0).abs() < 0.01, "{t_cold} {isentrope}");
        assert!(t_hub > isentrope, "{t_hub} {isentrope}");
    }

    /// **TECDOC-1694's in-RPV helium against the CV map: the CVs are built
    /// from it** (since 2026-12-03, gh:#1721; ~~the RPV-annuli volume was
    /// sized from 210 kg, gh:#403, and this was the independent comparison~~).
    ///
    /// Methodology: [`tecdoc_1694_in_rpv_helium`] on the R-Z region map. The
    /// bed core + cone against `one_node::bed_void_volume` (the Tab 2.3 core
    /// volume x 0.39: the two describe one bed, so within 2 %); the hub (RPV
    /// annuli) and the hot plenum are the map's own regions, identities to
    /// 1e-12; the in-RPV total is printed. The opening inventory itself is
    /// [`PrimaryHelium::open`] at the design states, printed against Yao's
    /// ~210 kg (a comparison, not a gate).
    ///
    /// Results (2026-12-03): printed; recorded in
    /// `reference/helium_pressure_1721.md` s.1.
    #[test]
    fn the_tecdoc_1694_in_rpv_volume_is_compared_with_the_cv_map() {
        let t = tecdoc_1694_in_rpv_helium();
        let bed = HeliumCv::BedVoid.volume_m3();
        assert!((t.bed_core_m3 / bed - 1.0).abs() < 0.02, "{} {bed}", t.bed_core_m3);
        let hub = HeliumCv::RpvAnnuli.volume_m3();
        assert!((hub - (t.cold_side_m3 + t.discharge_tube_m3)).abs() < 1e-12 * hub);
        assert!((primary_loop::hot_gas_plenum_volume() - t.hot_plenum_m3).abs() < 1e-15);
        let he = match PrimaryHelium::open(primary_loop::loop_pressure_pa(), &design_states()) {
            Ok(h) => h,
            Err(e) => panic!("the design states must flash: {e}"),
        };
        let m = he.inventory_kg();
        println!(
            "TECDOC-1694 in-RPV helium: bed core+cone {:.3} m3 (bed CV {bed:.3}), discharge tube {:.3} m3, hot plenum + borings {:.3} m3, cold side {:.2} m3; in-RPV total {:.2} m3; CVs {:?} m3; opening inventory {m:.2} kg against 210 kg ({:+.1} %), hub share {:.1} %",
            t.bed_core_m3,
            t.discharge_tube_m3,
            t.hot_plenum_m3,
            t.cold_side_m3,
            t.bed_core_m3 + t.discharge_tube_m3 + t.hot_plenum_m3 + t.cold_side_m3,
            HeliumCv::ALL.map(|c| (c.volume_m3() * 1e4).round() / 1e4),
            100.0 * (m / 210.0 - 1.0),
            100.0 * he.mass_kg(HUB) / m
        );
        assert!(m > 0.0);
    }
}
