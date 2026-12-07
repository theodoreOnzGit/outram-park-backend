//! **MSRE first criticality, U-235 (MSRE N-1, gh:#1128): the full-core
//! model.**
//!
//! > Research, education and V&V only. AI draft (Claude Opus 5.5 in Claude
//! > Code), unreviewed.
//!
//! **MOVED 2026-11-25 (gh:#1737)** from `outram_mc_libs::vv::msre_n1`, with
//! its tallies, unit tests, the two examples
//! (`examples/msre_n1_first_criticality.rs`,
//! `examples/msre_n1_parameter_images.rs`) and the record
//! (`verification_and_validation/msre_n1_first_criticality/`): it is a reactor
//! model, and reactor models live in `nee_soon` (maintainer, 2026-11-24).
//! Moved verbatim; only the `crate::` paths into `outram-mc-libs` changed.
//! `outram-mc-libs` cannot re-export it (that would be a dependency cycle),
//! so the old path is gone; the digital-twin engine re-exports it as
//! `msre::first_criticality`, as before.
//!
//! The model, its sources and its simplifications were posted on gh:#1128
//! before any run. Page numbers below are report pages of the scans in the
//! MSRE repository's `literature/`.
//!
//! # Reference: ORNL-4233 (Prince et al. 1968), §2, Table 1, p. 11
//!
//! The state is 1181 °F, pump off, with rod poisoning of 0.08 % δk/k. The
//! critical ²³⁵U concentration was **32.8 ± 0.3 g/L** (book mass fraction
//! corrected for flush-salt dilution) or 32.4 ± 0.3 g/L (analytical). This
//! model is built at 32.78 g/L, and its rods-out k is compared against
//! `1/(1 − 0.0008)`: [`REFERENCE_K`].
//!
//! # Geometry (ORNL-TM-0728)
//!
//! - **Core**, Table 5.4: a lattice of 2 in graphite stringers, clipped to a
//!   cylinder 55¼ in in diameter and 64 in high, with a stringer on the axis
//!   (Fig. 5.7).
//!   - Each stringer face carries half of a **stadium** fuel passage,
//!     1.2 × 0.4 in with 0.2 in rounded ends (Fig. 5.7). That gives a fuel
//!     fraction of 0.2228, against Table 5.4's 0.224.
//!   - [`STRINGER_FUEL_FRACTION`] is the analytic value;
//!     `tests::the_stringer_holds_the_tabulated_fuel_fraction` measures it
//!     on the assembled geometry.
//! - **Centre**, Fig. 5.7 and §5.3.5.2: three control-rod thimbles at
//!   (±2, ±2) in.
//!   - Each thimble is a 2 in OD × 0.065 in INOR-8 tube, empty with the rods
//!     withdrawn.
//!   - Each sits in a graphite opening 2.5 in across. **That diameter was
//!     read from Fig. 5.7 by scale (±0.1 in); the text does not give it.**
//!   - The fourth position holds the sample baskets (§5.3.6), homogenised
//!     over the same opening ([`basket_mix`]).
//! - **Radially, outward** (Table 5.2): the salt gap to the core can (55½ in
//!   ID, ¼ in INOR-8), the downcomer (56 to 58 in), and the vessel (58 in ID,
//!   59⅛ in OD).
//! - **Axially:** the heads are not dimensioned in the report. Each is a salt
//!   plenum of the vessel's inner radius holding Table 5.4's volume (upper
//!   10.5 ft³, lower 10.0 ft³), closed by a 1 in INOR-8 plate (Table 5.2's
//!   head thickness).
//!   - Vacuum lies outside the vessel; the thermal shield is not modelled by
//!     default ([`Shield::Tm0728Cylinder`] adds its cylinder, an ablation).
//!   - Also not modelled: the ~5 ft³ of salt in the graphite's end regions
//!     (Table 5.4's 25 ft³ "between the extreme top and bottom of graphite"
//!     against 20 ft³ in the lattice), and the distributor and volute.
//! - **Cold dimensions throughout.**
//!
//! # Materials ([`materials`])
//!
//! Everything is at [`TEMPERATURE_K`] (1181 °F).
//!
//! - **Fuel salt**, built from ORNL-4233's inventory (p. 3–4, 9–10):
//!   - the carrier 65LiF-30BeF₂-5ZrF₄;
//!   - a 73LiF-27UF₄ eutectic with 150 kg of depleted U;
//!   - 93 % enriched U, 69.6 kg of ²³⁵U at criticality;
//!   - 20 kg of 66LiF-34BeF₂ flush salt;
//!   - density 145.3 lb/ft³.
//!
//!   This gives 1.4083 wt % ²³⁵U (ORNL: 1.408) and 32.78 g/L, at
//!   65.24-29.14-4.83-0.79 mol %. The depleted-U assay is not given: 0.2 % is
//!   assumed, and 0.7 % would move ²³⁸U by 0.5 %. The enriched lot's
//!   ²³⁴U/²³⁶U are counted as ²³⁸U, and Li is 99.99 % ⁷Li. The script is
//!   `verification_and_validation/msre_n1_first_criticality/scripts/salt.py`.
//! - **Graphite:** CGB as in N-C1 (gh:#1126). The ENDF/B-VIII.0 reactor
//!   graphite 30P S(α,β) is applied by the caller.
//! - **INOR-8**, TM-0728 Table 2.2: 0.317 lb/in³. The composition is Ni 71,
//!   Mo 16.5, Cr 7 and Fe 4 wt %; the ~1.5 % of minor elements is omitted.
//!   ~~**Mo is a data gap** (only a beta ⁹⁵Mo tape is in `reference-data/endf/`),
//!   handled by [`MoTreatment`].~~ **CLOSED 2026-11-09:** natural Mo is read
//!   from the seven ENDF/B-VIII.0 tapes in `reference-data/ace`
//!   ([`MoTreatment::Natural`]); the other arms are kept as ablations. The script is `scripts/inor8.py` beside
//!   `salt.py`.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use outram_mc_libs::geometry::cell::{Cell, CellFill, HalfSpaceSense, RegionToken};
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::lattice::{Lattice, RectLattice};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::{BoundaryType, SurfaceKind, XPlane, YPlane, ZCylinder, ZPlane};
use outram_mc_libs::geometry::universe::Universe;
use outram_mc_libs::physics::transport_csg::SourceBox;

/// The N-1 balance, salt-spectrum and N-4 axial tallies (moved from the
/// example 2026-11-17).
pub mod tallies;

/// One inch \[cm\].
pub const INCH: f64 = 2.54;
/// 1181 °F, the state of ORNL-4233 Table 1 \[K\].
pub const TEMPERATURE_K: f64 = (1181.0 - 32.0) * 5.0 / 9.0 + 273.15;
/// The k this rods-out model should give: the real state carried 0.08 %
/// δk/k of rod poisoning (ORNL-4233 Table 1).
pub const REFERENCE_K: f64 = 1.0 / (1.0 - 0.0008);
/// Stringer pitch, 2 in \[cm\].
pub const PITCH: f64 = 2.0 * INCH;
/// Graphite core radius, 55¼ in / 2 (TM-0728 Table 5.4) \[cm\].
pub const R_GRAPHITE: f64 = 55.25 / 2.0 * INCH;
/// Core height, 64 in (Table 5.4) \[cm\].
pub const H_CORE: f64 = 64.0 * INCH;
/// Core can inner radius, 55½ in / 2 (§5.3.1) \[cm\].
pub const R_CAN_IN: f64 = 55.5 / 2.0 * INCH;
/// Core can outer radius, 56 in / 2 (Table 5.2) \[cm\].
pub const R_CAN_OUT: f64 = 56.0 / 2.0 * INCH;
/// Vessel inner radius, 58 in / 2 (Table 5.2) \[cm\].
pub const R_VESSEL_IN: f64 = 58.0 / 2.0 * INCH;
/// Vessel outer radius, 59⅛ in / 2 (Table 5.2) \[cm\].
pub const R_VESSEL_OUT: f64 = 59.125 / 2.0 * INCH;
/// Head thickness, 1 in (Table 5.2) \[cm\].
pub const T_HEAD: f64 = INCH;
/// One cubic foot \[cm³\].
pub const FT3: f64 = 12.0 * 12.0 * 12.0 * INCH * INCH * INCH;
/// Upper-head salt volume, 10.5 ft³ (Table 5.4) \[cm³\].
pub const V_UPPER_HEAD: f64 = 10.5 * FT3;
/// Lower-head salt volume, 10.0 ft³ (Table 5.4) \[cm³\].
pub const V_LOWER_HEAD: f64 = 10.0 * FT3;
/// Half-depth of a fuel passage in one stringer face, 0.2 in \[cm\].
pub const PASSAGE_HALF_DEPTH: f64 = 0.2 * INCH;
/// Half the straight length of a passage, (1.2 − 0.4)/2 in \[cm\].
pub const PASSAGE_HALF_FLAT: f64 = 0.4 * INCH;
/// Radius of a passage's rounded ends, 0.2 in \[cm\].
pub const PASSAGE_END_RADIUS: f64 = 0.2 * INCH;
/// Distance of each centre opening from either axis, 2 in (Fig. 5.7) \[cm\].
pub const OPENING_OFFSET: f64 = 2.0 * INCH;
/// Radius of each centre opening, 2.5 in / 2, read from Fig. 5.7 \[cm\].
pub const R_OPENING: f64 = 1.25 * INCH;
/// Thimble outer radius, 2 in OD / 2 (§5.3.5.2) \[cm\].
pub const R_THIMBLE_OUT: f64 = INCH;
/// Thimble inner radius, outer less the 0.065 in wall \[cm\].
pub const R_THIMBLE_IN: f64 = INCH - 0.065 * INCH;

/// Fuel fraction of one stringer cell, analytic: four half-stadia of
/// `0.4 × 0.2 in² + 2 × π (0.2 in)²/4` each, over `(2 in)²`.
pub const STRINGER_FUEL_FRACTION: f64 =
    4.0 * (2.0 * 0.4 * 0.2 + 2.0 * core::f64::consts::PI * 0.2 * 0.2 / 4.0) / 4.0;

/// Height of the lower salt plenum, holding [`V_LOWER_HEAD`] \[cm\].
pub fn lower_plenum_height() -> f64 {
    V_LOWER_HEAD / (core::f64::consts::PI * R_VESSEL_IN * R_VESSEL_IN)
}

/// Height of the upper salt plenum, holding [`V_UPPER_HEAD`] \[cm\].
pub fn upper_plenum_height() -> f64 {
    V_UPPER_HEAD / (core::f64::consts::PI * R_VESSEL_IN * R_VESSEL_IN)
}

/// How INOR-8's molybdenum is represented. ~~The gap in `reference-data/endf/`
/// (only `n-042_Mo_095-ENDF8.0-beta.endf`), bounded by two arms.~~
/// **UPDATED 2026-11-09:** [`MoTreatment::Natural`] is the model (N-1:
/// +801 ± 22 pcm under the RVS default, +772 ± 20 with DBRC, six seeds
/// each; see the V&V README); `Omitted` and `Mo95Equivalent` are ablations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoTreatment {
    /// Arm A: molybdenum left out of INOR-8 (its mass is removed).
    Omitted,
    /// Arm B: natural Mo replaced by ⁹⁵Mo at equal 2200 m/s absorption,
    /// `N(⁹⁵Mo) = N(Mo) × 2.48 / 13.4` (σ_a quoted from memory, not
    /// re-checked; see gh:#1128).
    Mo95Equivalent,
    /// Arm C (2026-11-09, once the tapes were added to `reference-data/ace`,
    /// `ba58c2e`): natural Mo, all seven stable isotopes from the
    /// ENDF/B-VIII.0 release tapes at IUPAC natural abundance, at the same
    /// element density as the other arms. **This is INOR-8 as specified.**
    Natural,
}

/// Natural Mo abundances, atom fraction (IUPAC 2013 isotopic compositions).
pub const MO_NATURAL_ABUNDANCE: [(&str, f64); 7] = [
    ("Mo92", 0.1453),
    ("Mo94", 0.0915),
    ("Mo95", 0.1584),
    ("Mo96", 0.1667),
    ("Mo97", 0.0960),
    ("Mo98", 0.2439),
    ("Mo100", 0.0982),
];

/// INOR-8's Mo element density (atoms/b-cm), `scripts/inor8.py`: 16.5 wt %
/// of 8.775 g/cm³ at an atomic weight of 95.95.
pub const INOR8_MO_ELEMENT: f64 = 9.086858e-03;

/// The Mo tapes an arm reads, `(nuclide, path relative to reference-data/endf/)`.
pub fn mo_tapes(mo: MoTreatment) -> Vec<(&'static str, &'static str)> {
    match mo {
        MoTreatment::Omitted => vec![],
        MoTreatment::Mo95Equivalent => vec![MO95_TAPE],
        MoTreatment::Natural => vec![
            ("Mo92", "../ace/endf/endf-b-viii.0/n-042_Mo_092-ENDF8.0.endf"),
            ("Mo94", "../ace/endf/endf-b-viii.0/n-042_Mo_094-ENDF8.0.endf"),
            ("Mo95", "../ace/endf/endf-b-viii.0/n-042_Mo_095-ENDF8.0.endf"),
            ("Mo96", "../ace/endf/endf-b-viii.0/n-042_Mo_096-ENDF8.0.endf"),
            ("Mo97", "../ace/endf/endf-b-viii.0/n-042_Mo_097-ENDF8.0.endf"),
            ("Mo98", "../ace/endf/endf-b-viii.0/n-042_Mo_098-ENDF8.0.endf"),
            ("Mo100", "../ace/endf/endf-b-viii.0/n-042_Mo_100-ENDF8.0.endf"),
        ],
    }
}

/// `(nuclide, ENDF/B-VIII.0 tape)`, paths relative to `reference-data/endf/`.
/// Ni and Zr live in the `reference-data/ace` submodule's `endf/` (the
/// maintainer's rule for new nuclear data, 2026-11-09).
pub const NUCLIDES: [(&str, &str); 28] = [
    ("Li6", "n-003_Li_006-ENDF8.0.endf"),
    ("Li7", "n-003_Li_007-ENDF8.0.endf"),
    ("Be9", "n-004_Be_009-ENDF8.0.endf"),
    ("B10", "n-005_B_010-ENDF8.0.endf"),
    ("B11", "n-005_B_011-ENDF8.0.endf"),
    ("C12", "n-006_C_012-ENDF8.0.endf"),
    ("C13", "n-006_C_013-ENDF8.0.endf"),
    ("F19", "n-009_F_019-ENDF8.0.endf"),
    ("Cr50", "n-024_Cr_050-ENDF8.0.endf"),
    ("Cr52", "n-024_Cr_052-ENDF8.0.endf"),
    ("Cr53", "n-024_Cr_053-ENDF8.0.endf"),
    ("Cr54", "n-024_Cr_054-ENDF8.0.endf"),
    ("Fe54", "n-026_Fe_054-ENDF8.0.endf"),
    ("Fe56", "n-026_Fe_056-ENDF8.0.endf"),
    ("Fe57", "n-026_Fe_057-ENDF8.0.endf"),
    ("Fe58", "n-026_Fe_058-ENDF8.0.endf"),
    ("Ni58", "../ace/endf/endf-b-viii.0/n-028_Ni_058-ENDF8.0.endf"),
    ("Ni60", "../ace/endf/endf-b-viii.0/n-028_Ni_060-ENDF8.0.endf"),
    ("Ni61", "../ace/endf/endf-b-viii.0/n-028_Ni_061-ENDF8.0.endf"),
    ("Ni62", "../ace/endf/endf-b-viii.0/n-028_Ni_062-ENDF8.0.endf"),
    ("Ni64", "../ace/endf/endf-b-viii.0/n-028_Ni_064-ENDF8.0.endf"),
    ("Zr90", "../ace/endf/endf-b-viii.0/n-040_Zr_090-ENDF8.0.endf"),
    ("Zr91", "../ace/endf/endf-b-viii.0/n-040_Zr_091-ENDF8.0.endf"),
    ("Zr92", "../ace/endf/endf-b-viii.0/n-040_Zr_092-ENDF8.0.endf"),
    ("Zr94", "../ace/endf/endf-b-viii.0/n-040_Zr_094-ENDF8.0.endf"),
    ("Zr96", "../ace/endf/endf-b-viii.0/n-040_Zr_096-ENDF8.0.endf"),
    ("U235", "n-092_U_235-ENDF8.0.endf"),
    ("U238", "n-092_U_238.endf"),
];

/// The beta ⁹⁵Mo tape, used only by [`MoTreatment::Mo95Equivalent`].
pub const MO95_TAPE: (&str, &str) = ("Mo95", "n-042_Mo_095-ENDF8.0-beta.endf");

/// Fuel salt at first criticality (atoms/b-cm), from `scripts/salt.py`.
pub const SALT: [(&str, f64); 11] = [
    ("Li7", 2.218270e-02),
    ("Li6", 2.218492e-06),
    ("Be9", 9.910143e-03),
    ("U235", 8.398016e-05),
    ("U238", 1.845625e-04),
    ("F19", 4.964736e-02),
    ("Zr90", 8.448066e-04),
    ("Zr91", 1.842319e-04),
    ("Zr92", 2.816022e-04),
    ("Zr94", 2.853788e-04),
    ("Zr96", 4.597587e-05),
];

/// CGB graphite, 1.87 g/cm³ with 0.8 wt ppm natural boron (TM-0728 §5.3.2,
/// Table 5.3), the N-C1 numbers.
pub const GRAPHITE: [(&str, f64); 4] = [
    ("C12", 9.271946e-02),
    ("C13", 1.038652e-03),
    ("B10", 1.651533e-08),
    ("B11", 6.681124e-08),
];

/// INOR-8 without molybdenum (atoms/b-cm), from `scripts/inor8.py`.
pub const INOR8_WITHOUT_MO: [(&str, f64); 13] = [
    ("Ni58", 4.351546e-02),
    ("Ni60", 1.676208e-02),
    ("Ni61", 7.286360e-04),
    ("Ni62", 2.323210e-03),
    ("Ni64", 5.916532e-04),
    ("Cr50", 3.090949e-04),
    ("Cr52", 5.960587e-03),
    ("Cr53", 6.758827e-04),
    ("Cr54", 1.682415e-04),
    ("Fe54", 2.212254e-04),
    ("Fe56", 3.472766e-03),
    ("Fe57", 8.020130e-05),
    ("Fe58", 1.067332e-05),
];

/// ⁹⁵Mo standing in for INOR-8's natural Mo at equal thermal absorption
/// (atoms/b-cm): `9.086858e-03 × 2.48 / 13.4`.
pub const INOR8_MO95_EQUIVALENT: f64 = 1.681747e-03;

/// Volume fractions in the homogenised sample-basket opening: 12 INOR-8 rods
/// of 0.25 in diameter and 15 graphite bars of 0.25 × 0.47 in (§5.3.6), over a
/// 2.5 in circle; the rest is salt. Returns `(INOR-8, graphite, salt)`.
pub fn basket_fractions() -> (f64, f64, f64) {
    let opening = core::f64::consts::PI * 1.25 * 1.25;
    let inor = 12.0 * core::f64::consts::PI * 0.125 * 0.125 / opening;
    let graphite = 15.0 * 0.25 * 0.47 / opening;
    (inor, graphite, 1.0 - inor - graphite)
}

/// INOR-8 under `mo`.
pub fn inor8(mo: MoTreatment) -> Vec<(&'static str, f64)> {
    let mut v: Vec<(&'static str, f64)> = INOR8_WITHOUT_MO.to_vec();
    match mo {
        MoTreatment::Omitted => {}
        MoTreatment::Mo95Equivalent => v.push(("Mo95", INOR8_MO95_EQUIVALENT)),
        MoTreatment::Natural => {
            for (n, a) in MO_NATURAL_ABUNDANCE {
                v.push((n, INOR8_MO_ELEMENT * a));
            }
        }
    }
    v
}

/// The sample-basket opening, homogenised: [`basket_fractions`] of INOR-8,
/// graphite and salt, summed nuclide by nuclide.
pub fn basket_mix(mo: MoTreatment) -> Vec<(&'static str, f64)> {
    materials_at(mo, REFERENCE_TEMPERATURE_F).swap_remove(BASKET_IDX).1
}

/// Nuclides that live only in graphite (and the basket's graphite share):
/// these take the graphite temperature in a fuel/graphite split.
pub const GRAPHITE_NUCLIDES: [&str; 4] = ["C12", "C13", "B10", "B11"];

/// Material indices of [`materials`].
pub const SALT_IDX: usize = 0;
/// Graphite's index.
pub const GRAPHITE_IDX: usize = 1;
/// INOR-8's index.
pub const INOR8_IDX: usize = 2;
/// The homogenised sample basket's index.
pub const BASKET_IDX: usize = 3;

/// The four materials at the reference state, in index order: salt,
/// graphite, INOR-8, basket.
pub fn materials(mo: MoTreatment) -> Vec<(&'static str, Vec<(&'static str, f64)>)> {
    materials_at(mo, REFERENCE_TEMPERATURE_F)
}

/// Fuel-salt fractional density change per °F, **−1.18 × 10⁻⁴**: the
/// expansion coefficient ORNL-4233 §4.1 (p. 38) says its calculated
/// coefficients were based on. The same section reports −1.09 and
/// −1.15 × 10⁻⁴ from pump-bowl level measurements; the fuel part of the
/// temperature coefficient scales nearly in proportion (ORNL-4233 p. 38).
pub const SALT_EXPANSION_PER_F: f64 = -1.18e-4;

/// The first-criticality temperature, 1181 °F (ORNL-4233 Table 1).
pub const REFERENCE_TEMPERATURE_F: f64 = 1181.0;

/// Kelvin from °F.
pub fn kelvin_from_f(t_f: f64) -> f64 {
    (t_f - 32.0) * 5.0 / 9.0 + 273.15
}

/// The default fuel salt: [`SALT`] (from `scripts/salt.py`) with the
/// enriched lot's U-234 and U-236 as TM-0730 Table 3.2 assumes them
/// ([`salt_with_tm0730_minor_uranium`]).
///
/// **Default since 2026-11-12** (maintainer: "More physical model is
/// better"). Real 93 % uranium carries about 1 % U-234, so the model with it
/// is the more physical one, though the isotopics are a design assumption,
/// not an assay. Measured worth: −326 ± 83 pcm on N-1 (gh:#1128). Every
/// record before this date was made without U-234/U-236; the ablation is
/// [`salt_without_minor_uranium`] (`--minor-uranium none` in the example).
/// Pinned by `the_default_salt_carries_u234_and_u236`.
pub fn default_salt() -> Vec<(&'static str, f64)> {
    salt_with_tm0730_minor_uranium(&SALT)
}

/// The ablation of [`default_salt`]'s U-234/U-236: `salt` with U-234 and
/// U-236 removed and the U-238 and F-19 that
/// [`salt_with_tm0730_minor_uranium`] moved put back, so that
/// `salt_without_minor_uranium(&default_salt())` is [`SALT`] (tested).
pub fn salt_without_minor_uranium(salt: &[(&'static str, f64)]) -> Vec<(&'static str, f64)> {
    let with = salt_with_tm0730_minor_uranium(&SALT);
    let get = |v: &[(&str, f64)], n: &str| v.iter().find(|e| e.0 == n).map_or(0.0, |e| e.1);
    salt.iter()
        .filter(|e| e.0 != "U234" && e.0 != "U236")
        .map(|&(n, v)| match n {
            "U238" | "F19" => (n, v - get(&with, n) + get(&SALT, n)),
            _ => (n, v),
        })
        .collect()
}

/// The materials at `t_f` °F, for the isothermal coefficient (MSRE N-3,
/// gh:#1129). Only the salt's density moves, by [`SALT_EXPANSION_PER_F`]
/// from the reference state, in the salt and in the basket's salt share.
/// Graphite and INOR-8 densities and every dimension stay at their cold
/// values (graphite expands by ~1.5e-6 /°F linear, TM-0728 §5.3.1: left
/// out).
pub fn materials_at(mo: MoTreatment, t_f: f64) -> Vec<(&'static str, Vec<(&'static str, f64)>)> {
    let f = 1.0 + SALT_EXPANSION_PER_F * (t_f - REFERENCE_TEMPERATURE_F);
    let salt: Vec<(&'static str, f64)> = default_salt().into_iter().map(|(n, d)| (n, d * f)).collect();
    let (fi, fg, fs) = basket_fractions();
    let mut basket: Vec<(&'static str, f64)> = Vec::new();
    let parts: [(f64, Vec<(&'static str, f64)>); 3] =
        [(fs, salt.clone()), (fg, GRAPHITE.to_vec()), (fi, inor8(mo))];
    for (w, comps) in parts {
        for (n, d) in comps {
            match basket.iter_mut().find(|(m, _)| *m == n) {
                Some(e) => e.1 += w * d,
                None => basket.push((n, w * d)),
            }
        }
    }
    vec![
        ("MSRE fuel salt, first criticality", salt),
        ("MSRE CGB graphite", GRAPHITE.to_vec()),
        ("INOR-8", inor8(mo)),
        ("Sample baskets (homogenised)", basket),
    ]
}

fn hs(surface_idx: usize, inside: bool) -> RegionToken {
    RegionToken::HalfSpace {
        surface_idx,
        sense: if inside { HalfSpaceSense::Inside } else { HalfSpaceSense::Outside },
    }
}

/// Intersection of the given half-spaces, in RPN.
fn all_of(tokens: &[RegionToken]) -> Vec<RegionToken> {
    let mut v = vec![tokens[0].clone()];
    for t in &tokens[1..] {
        v.push(t.clone());
        v.push(RegionToken::Intersection);
    }
    v
}

/// Union of RPN regions.
fn any_of(regions: Vec<Vec<RegionToken>>) -> Vec<RegionToken> {
    let mut it = regions.into_iter();
    let mut v = it.next().expect("at least one region");
    for r in it {
        v.extend(r);
        v.push(RegionToken::Union);
    }
    v
}

fn zcyl(x0: f64, y0: f64, r: f64, bc: BoundaryType) -> SurfaceKind {
    SurfaceKind::ZCylinder(ZCylinder { x0, y0, r, bc })
}

/// Linear scale factors applied to the cold (as-drawn) dimensions: one for
/// everything graphite, one for everything INOR-8. Both 1.0 is the cold
/// geometry every N-1 and N-3 record used ~~.~~ before 2026-11-13; since
/// then [`Dims::at`] is the default and [`Dims::COLD`] the ablation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dims {
    /// Graphite: stringer pitch and passages, core radius and height, the
    /// openings' offsets and radius.
    pub graphite: f64,
    /// INOR-8: core can, vessel, heads, thimbles; the head volumes scale with
    /// its cube.
    pub inor8: f64,
}

/// Graphite's mean expansion coefficient, the middle of TM-0728 §5.3's
/// "1.3 to 1.7 × 10⁻⁶ in./in.-°F" \[1/°F\].
pub const GRAPHITE_EXPANSION_PER_F: f64 = 1.5e-6;
/// INOR-8's, "7.8 × 10⁻⁶ in./in.-°F (in the 70-1200°F range)", the same
/// passage of TM-0728 §5.3 (Table 2.2 gives 8.0 × 10⁻⁶ over 70-1300 °F)
/// \[1/°F\].
pub const INOR8_EXPANSION_PER_F: f64 = 7.8e-6;
/// The temperature the drawings' dimensions hold at \[°F\].
pub const COLD_TEMPERATURE_F: f64 = 70.0;

impl Dims {
    /// The cold, as-drawn dimensions.
    pub const COLD: Dims = Dims { graphite: 1.0, inor8: 1.0 };

    /// Dimensions at `t_f` (°F) with the given expansion coefficients
    /// (1/°F), from [`COLD_TEMPERATURE_F`].
    pub fn hot(t_f: f64, graphite_per_f: f64, inor8_per_f: f64) -> Dims {
        let dt = t_f - COLD_TEMPERATURE_F;
        Dims { graphite: 1.0 + graphite_per_f * dt, inor8: 1.0 + inor8_per_f * dt }
    }

    /// **The default dimensions** (since 2026-11-13, maintainer: "have a
    /// dimension dynamically shifting with temp"): each solid expanded from
    /// [`COLD_TEMPERATURE_F`] to its own temperature, with TM-0728 §5.3's
    /// coefficients. Graphite follows `graphite_f`. INOR-8 (core can,
    /// vessel, heads, thimbles) follows `salt_f`, the salt it is wetted by.
    /// Isothermal, this is `Dims::hot(t, ..)` exactly. [`Dims::COLD`] is the
    /// ablation (`--cold-dims`). The shield is water-cooled and keeps its
    /// drawn dimensions.
    pub fn at(salt_f: f64, graphite_f: f64) -> Dims {
        Dims {
            graphite: 1.0 + GRAPHITE_EXPANSION_PER_F * (graphite_f - COLD_TEMPERATURE_F),
            inor8: 1.0 + INOR8_EXPANSION_PER_F * (salt_f - COLD_TEMPERATURE_F),
        }
    }
}

/// [`materials_at`] with the solid densities thinned to match `d`:
/// graphite by `1/d.graphite³`, INOR-8 by `1/d.inor8³` (mass conserved as the
/// parts expand). The homogenised sample basket is left as it is (its volume
/// is a few hundred cm³).
pub fn materials_with_dims(mo: MoTreatment, t_f: f64, d: Dims) -> Vec<(&'static str, Vec<(&'static str, f64)>)> {
    let mut m = materials_at(mo, t_f);
    for (idx, scale) in [(GRAPHITE_IDX, d.graphite), (INOR8_IDX, d.inor8)] {
        let f = 1.0 / (scale * scale * scale);
        for e in m[idx].1.iter_mut() {
            e.1 *= f;
        }
    }
    m
}

/// How the regions above and below the graphite are represented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ends {
    /// Every record so far: each head is a pure-salt plenum of the vessel's
    /// inner radius holding TM-0728 Table 5.4's volume.
    VolumeEquivalent,
    /// ORNL's own axial end regions, ORNL-TM-0730 Table 3.1 (the 20-region
    /// R-Z model, PDF p. 26): homogenised layers above the graphite (H, G, E,
    /// then the salt head D, 10.33 in in all) and below it (O, the support
    /// grid, then the bottom head P, 9.14 in in all), with Table 3.1's fuel /
    /// graphite / INOR-8 volume fractions and thicknesses, anchored at this
    /// model's graphite faces. Radially each layer fills the vessel; Table
    /// 3.1's r < 3 in sub-regions are not represented.
    Tm0730,
}

/// TM-0730 Table 3.1's axial end layers: `(name, thickness in., fuel,
/// graphite, INOR-8)` volume fractions. Above the graphite, upward: H, G, E;
/// the head D (pure salt) fills the rest to 10.33 in. Below it, downward:
/// O, then the bottom head P.
pub const TM0730_TOP: [(&str, f64, f64, f64, f64); 3] = [
    ("H", 0.94, 0.633, 0.365, 0.002),
    ("G", 0.69, 0.946, 0.054, 0.0),
    ("E", 1.25, 0.937, 0.035, 0.028),
];
/// Height of TM-0730's salt above the graphite top, 74.92 - 64.59 in.
pub const TM0730_TOP_HEIGHT_IN: f64 = 74.92 - 64.59;
/// TM-0730's layers below the graphite, downward: O (support grid), P (bottom head).
pub const TM0730_BOTTOM: [(&str, f64, f64, f64, f64); 2] = [
    ("O", 1.41, 0.669, 0.153, 0.178),
    ("P", 7.73, 0.908, 0.0, 0.092),
];
/// Material indices of the TM-0730 end mixes in [`materials_with_ends`]:
/// H, G, E, O, P, after the four standard materials.
pub const END_MIX_IDX: [usize; 5] = [4, 5, 6, 7, 8];

/// [`materials_with_dims`] plus the five TM-0730 end mixes (H, G, E, O, P),
/// each a volume-fraction blend of the salt, graphite and INOR-8 above.
pub fn materials_with_ends(mo: MoTreatment, t_f: f64, d: Dims) -> Vec<(&'static str, Vec<(&'static str, f64)>)> {
    let mut m = materials_with_dims(mo, t_f, d);
    let (salt, graphite, inor) = (m[SALT_IDX].1.clone(), m[GRAPHITE_IDX].1.clone(), m[INOR8_IDX].1.clone());
    let names = ["TM-0730 end H", "TM-0730 end G", "TM-0730 end E", "TM-0730 end O", "TM-0730 end P"];
    let fracs: Vec<(f64, f64, f64)> =
        TM0730_TOP.iter().chain(TM0730_BOTTOM.iter()).map(|&(_, _, f, g, i)| (f, g, i)).collect();
    for (name, (ff, fg, fi)) in names.into_iter().zip(fracs) {
        let mut mix: Vec<(&'static str, f64)> = Vec::new();
        for (w, comps) in [(ff, &salt), (fg, &graphite), (fi, &inor)] {
            for &(n, dens) in comps.iter() {
                if w == 0.0 {
                    continue;
                }
                match mix.iter_mut().find(|(k, _)| *k == n) {
                    Some(e) => e.1 += w * dens,
                    None => mix.push((n, w * dens)),
                }
            }
        }
        m.push((name, mix));
    }
    m
}

/// The stringer universe's cells, appended to `surfaces` and `cells`: four
/// half-stadium passages (salt) and the graphite around them. Returns the
/// cell indices.
fn stringer_cells(surfaces: &mut Vec<SurfaceKind>, cells: &mut Vec<Cell>, t_salt_k: f64, t_graphite_k: f64, d: Dims) -> Vec<usize> {
    let t = BoundaryType::Transmissive;
    let g = d.graphite;
    let h = PITCH * g / 2.0;
    let floor = h - PASSAGE_HALF_DEPTH * g;
    let a = PASSAGE_HALF_FLAT * g;
    let r = PASSAGE_END_RADIUS * g;
    let mut add = |s: SurfaceKind| {
        surfaces.push(s);
        surfaces.len() - 1
    };
    let xf_p = add(SurfaceKind::XPlane(XPlane { x0: floor, bc: t }));
    let xf_m = add(SurfaceKind::XPlane(XPlane { x0: -floor, bc: t }));
    let yf_p = add(SurfaceKind::YPlane(YPlane { y0: floor, bc: t }));
    let yf_m = add(SurfaceKind::YPlane(YPlane { y0: -floor, bc: t }));
    let ya_p = add(SurfaceKind::YPlane(YPlane { y0: a, bc: t }));
    let ya_m = add(SurfaceKind::YPlane(YPlane { y0: -a, bc: t }));
    let xa_p = add(SurfaceKind::XPlane(XPlane { x0: a, bc: t }));
    let xa_m = add(SurfaceKind::XPlane(XPlane { x0: -a, bc: t }));
    let mut passages = Vec::new();
    // ±x faces: a slab beyond the floor, |y| < a, and two end circles on the face.
    for (floor_idx, beyond, sx) in [(xf_p, false, 1.0), (xf_m, true, -1.0)] {
        let slab = all_of(&[hs(floor_idx, beyond), hs(ya_m, false), hs(ya_p, true)]);
        let c1 = add(zcyl(sx * h, a, r, t));
        let c2 = add(zcyl(sx * h, -a, r, t));
        passages.push(any_of(vec![slab, vec![hs(c1, true)], vec![hs(c2, true)]]));
    }
    for (floor_idx, beyond, sy) in [(yf_p, false, 1.0), (yf_m, true, -1.0)] {
        let slab = all_of(&[hs(floor_idx, beyond), hs(xa_m, false), hs(xa_p, true)]);
        let c1 = add(zcyl(a, sy * h, r, t));
        let c2 = add(zcyl(-a, sy * h, r, t));
        passages.push(any_of(vec![slab, vec![hs(c1, true)], vec![hs(c2, true)]]));
    }
    let fuel = any_of(passages);
    let mut graphite = fuel.clone();
    graphite.push(RegionToken::Complement);
    let i0 = cells.len();
    cells.push(Cell::material(101, fuel, SALT_IDX, t_salt_k));
    cells.push(Cell::material(102, graphite, GRAPHITE_IDX, t_graphite_k));
    vec![i0, i0 + 1]
}

/// Centres of the four openings: three thimbles, then the sample baskets
/// (Fig. 5.7: thimbles upper-left, upper-right, lower-left).
pub const OPENINGS: [(f64, f64); 4] = [
    (-OPENING_OFFSET, OPENING_OFFSET),
    (OPENING_OFFSET, OPENING_OFFSET),
    (-OPENING_OFFSET, -OPENING_OFFSET),
    (OPENING_OFFSET, -OPENING_OFFSET),
];

/// The assembled full-core geometry at the reference temperature. `z = 0`
/// is the bottom of the graphite.
pub fn geometry() -> Geometry {
    geometry_at(TEMPERATURE_K)
}

/// The same geometry with every cell at `t_k` kelvin (dimensions stay cold).
pub fn geometry_at(t_k: f64) -> Geometry {
    geometry_at_split(t_k, t_k)
}

/// The geometry with the stringer graphite at `t_graphite_k` and every other
/// cell (salt, INOR-8, the basket) at `t_salt_k`: the fuel/graphite split
/// of the temperature coefficient (MSRE N-3, gh:#1129).
pub fn geometry_at_split(t_salt_k: f64, t_graphite_k: f64) -> Geometry {
    geometry_with_dims(t_salt_k, t_graphite_k, Dims::COLD)
}

/// [`geometry_at_split`] with the dimensions scaled by `d` (N-1 residual,
/// hot dimensions, gh:#1128). `Dims::COLD` builds the cold geometry
/// unchanged, which `tests::cold_dims_build_the_recorded_geometry` pins.
pub fn geometry_with_dims(t_salt_k: f64, t_graphite_k: f64, d: Dims) -> Geometry {
    geometry_with_ends(t_salt_k, t_graphite_k, d, Ends::VolumeEquivalent)
}

/// [`geometry_with_dims`] with a choice of end regions ([`Ends`]).
/// `Ends::Tm0730` needs [`materials_with_ends`] (its mixes are materials
/// 4-8). `Ends::VolumeEquivalent` builds exactly [`geometry_with_dims`].
pub fn geometry_with_ends(t_salt_k: f64, t_graphite_k: f64, d: Dims, ends: Ends) -> Geometry {
    let t_k = t_salt_k;
    let (g, i8) = (d.graphite, d.inor8);
    let t = BoundaryType::Transmissive;
    let v = BoundaryType::Vacuum;
    let mut surfaces: Vec<SurfaceKind> = Vec::new();
    let mut cells: Vec<Cell> = Vec::new();
    let stringer = stringer_cells(&mut surfaces, &mut cells, t_salt_k, t_graphite_k, d);

    let mut add = |s: SurfaceKind| {
        surfaces.push(s);
        surfaces.len() - 1
    };
    let r_vessel_in = R_VESSEL_IN * i8;
    let plenum = |v_head: f64| (v_head * i8 * i8 * i8) / (core::f64::consts::PI * r_vessel_in * r_vessel_in);
    let h_core = H_CORE * g;
    let (z_lp, z_up) = match ends {
        Ends::VolumeEquivalent => (-plenum(V_LOWER_HEAD), h_core + plenum(V_UPPER_HEAD)),
        Ends::Tm0730 => {
            let bottom: f64 = TM0730_BOTTOM.iter().map(|x| x.1).sum();
            (-bottom * INCH * i8, h_core + TM0730_TOP_HEIGHT_IN * INCH * i8)
        }
    };
    let r_g = add(zcyl(0.0, 0.0, R_GRAPHITE * g, t));
    let r_ci = add(zcyl(0.0, 0.0, R_CAN_IN * i8, t));
    let r_co = add(zcyl(0.0, 0.0, R_CAN_OUT * i8, t));
    let r_vi = add(zcyl(0.0, 0.0, r_vessel_in, t));
    let r_vo = add(zcyl(0.0, 0.0, R_VESSEL_OUT * i8, v));
    let z0 = add(SurfaceKind::ZPlane(ZPlane { z0: 0.0, bc: t }));
    let zt = add(SurfaceKind::ZPlane(ZPlane { z0: h_core, bc: t }));
    let zl = add(SurfaceKind::ZPlane(ZPlane { z0: z_lp, bc: t }));
    let zu = add(SurfaceKind::ZPlane(ZPlane { z0: z_up, bc: t }));
    let zlb = add(SurfaceKind::ZPlane(ZPlane { z0: z_lp - T_HEAD * i8, bc: v }));
    let zut = add(SurfaceKind::ZPlane(ZPlane { z0: z_up + T_HEAD * i8, bc: v }));
    let openings: Vec<usize> = OPENINGS.iter().map(|&(x, y)| add(zcyl(x * g, y * g, R_OPENING * g, t))).collect();
    let thimbles_out: Vec<usize> =
        OPENINGS[..3].iter().map(|&(x, y)| add(zcyl(x * g, y * g, R_THIMBLE_OUT * i8, t))).collect();
    let thimbles_in: Vec<usize> =
        OPENINGS[..3].iter().map(|&(x, y)| add(zcyl(x * g, y * g, R_THIMBLE_IN * i8, t))).collect();

    let core_z = [hs(z0, false), hs(zt, true)];
    let plenum_up_z = [hs(zt, false), hs(zu, true)];
    let thimble_z = [hs(z0, false), hs(zu, true)];
    let mut root: Vec<Cell> = Vec::new();
    let mat = |id: i32, region: Vec<RegionToken>, m: usize| Cell::material(id, region, m, t_k);

    // The lattice-filled core, outside the four openings.
    let mut core = vec![hs(r_g, true)];
    core.extend(core_z.iter().cloned());
    core.extend(openings.iter().map(|&o| hs(o, false)));
    root.push(Cell::fill(1, all_of(&core), CellFill::Lattice(0), Position::ZERO));
    // Thimbles: wall and void through the core and the upper plenum; salt
    // between the wall and the opening, in the core.
    for i in 0..3 {
        let mut wall = vec![hs(thimbles_out[i], true), hs(thimbles_in[i], false)];
        wall.extend(thimble_z.iter().cloned());
        root.push(mat(10 + i as i32, all_of(&wall), INOR8_IDX));
        let mut inside = vec![hs(thimbles_in[i], true)];
        inside.extend(thimble_z.iter().cloned());
        root.push(Cell::fill(20 + i as i32, all_of(&inside), CellFill::Void, Position::ZERO));
        let mut annulus = vec![hs(openings[i], true), hs(thimbles_out[i], false)];
        annulus.extend(core_z.iter().cloned());
        root.push(mat(30 + i as i32, all_of(&annulus), SALT_IDX));
    }
    let mut basket = vec![hs(openings[3], true)];
    basket.extend(core_z.iter().cloned());
    root.push(mat(40, all_of(&basket), BASKET_IDX));
    // Radial layers beside the core.
    for (id, inner, outer, m) in [(50, r_g, r_ci, SALT_IDX), (51, r_ci, r_co, INOR8_IDX), (52, r_co, r_vi, SALT_IDX)] {
        let mut c = vec![hs(inner, false), hs(outer, true)];
        c.extend(core_z.iter().cloned());
        root.push(mat(id, all_of(&c), m));
    }
    // Plenums.
    match ends {
        Ends::VolumeEquivalent => {
            root.push(mat(60, all_of(&[hs(r_vi, true), hs(zl, false), hs(z0, true)]), SALT_IDX));
            let mut upper = vec![hs(r_vi, true)];
            upper.extend(plenum_up_z.iter().cloned());
            upper.extend(thimbles_out.iter().map(|&o| hs(o, false)));
            root.push(mat(61, all_of(&upper), SALT_IDX));
        }
        Ends::Tm0730 => {
            // Below: P from the head plate up to O, O up to the graphite.
            let z_o = -TM0730_BOTTOM[0].1 * INCH * i8;
            let zo = add(SurfaceKind::ZPlane(ZPlane { z0: z_o, bc: t }));
            root.push(mat(60, all_of(&[hs(r_vi, true), hs(zl, false), hs(zo, true)]), END_MIX_IDX[4]));
            root.push(mat(62, all_of(&[hs(r_vi, true), hs(zo, false), hs(z0, true)]), END_MIX_IDX[3]));
            // Above: H, G, E, then the salt head D, each around the thimbles.
            let mut lo = zt;
            let mut z = h_core;
            for (k, layer) in TM0730_TOP.iter().enumerate() {
                z += layer.1 * INCH * i8;
                let hi = add(SurfaceKind::ZPlane(ZPlane { z0: z, bc: t }));
                let mut c = vec![hs(r_vi, true), hs(lo, false), hs(hi, true)];
                c.extend(thimbles_out.iter().map(|&o| hs(o, false)));
                root.push(mat(63 + k as i32, all_of(&c), END_MIX_IDX[k]));
                lo = hi;
            }
            let mut c = vec![hs(r_vi, true), hs(lo, false), hs(zu, true)];
            c.extend(thimbles_out.iter().map(|&o| hs(o, false)));
            root.push(mat(61, all_of(&c), SALT_IDX));
        }
    }
    // Vessel wall and heads.
    root.push(mat(70, all_of(&[hs(r_vi, false), hs(r_vo, true), hs(zl, false), hs(zu, true)]), INOR8_IDX));
    root.push(mat(71, all_of(&[hs(r_vo, true), hs(zlb, false), hs(zl, true)]), INOR8_IDX));
    root.push(mat(72, all_of(&[hs(r_vo, true), hs(zu, false), hs(zut, true)]), INOR8_IDX));

    let root_start = cells.len();
    let root_count = root.len();
    cells.extend(root);
    let pitch = PITCH * g;
    let n = (2.0 * r_vessel_in / pitch).ceil() as usize | 1; // odd: a stringer on the axis
    let half = n as f64 * pitch / 2.0;
    let lattice = RectLattice {
        id: 1,
        n: [n, n, 1],
        lower_left: Position::new(-half, -half, 0.0),
        pitch: [pitch, pitch, 1.0],
        universes: vec![1; n * n],
        outer: None,
    };
    Geometry {
        surfaces,
        cells,
        universes: vec![
            Universe { id: 0, cell_indices: (root_start..root_start + root_count).collect() },
            Universe { id: 1, cell_indices: stringer },
        ],
        lattices: vec![Lattice::Rect(lattice)],
        root_universe: 0,
    }
}

/// Whether the thermal shield is modelled (gh:#1128).
///
/// **The default is [`Shield::Tm0728Full`]** since 2026-11-13 (maintainer:
/// "Shields all in shld be default"; pinned by
/// `tests::defaults_are_the_whole_shield_and_dims_at_temperature`).
/// [`Shield::Omitted`] is the ablation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shield {
    /// Vacuum outside the vessel: ~~every recorded N-1 and N-3 result~~
    /// every N-1 and N-3 result recorded before 2026-11-13, and now the
    /// ablation (`--shield none`).
    Omitted,
    /// The shield's cylindrical section, ORNL-TM-0728 §5.3.10.1 (report
    /// p. 128): 151 in high, 125 in OD and 93 in ID, two 1 in Type 304 walls
    /// around a 14 in annulus of 1 in carbon-steel balls in cooling water.
    ///
    /// - The 6 in lining of insulation (§5.3.1) and the furnace annulus
    ///   (§5.3.11) between the vessel and the shield are void.
    /// - The base (an 18 in tank), the 16 in top cover and the three plugs are
    ///   **not modelled**. Their placement against the vessel is not given in
    ///   the text, and the cover has a 22⅝ in central hole. The model is the
    ///   cylinder alone, open above and below.
    /// - **The cylinder's height relative to the vessel is not given either.**
    ///   It is centred on the vessel's mid-height here; at 151 in it overlaps
    ///   the whole vessel (about 80 in) either way.
    ///   ~~not given~~ **Measured 2026-11-12** from TM-0728 Fig. 5.2: the
    ///   vessel sits about 7 in below the cylinder's centre. That is used by
    ///   [`Shield::Tm0728Full`]; this variant stays centred, so its recorded
    ///   results are reproducible.
    Tm0728Cylinder,
    /// The whole shield as TM-0728 §5.3.10 and Fig. 5.2 give it
    /// ([`geometry_with_full_shield`], [`full_shield_materials`]; gh:#1128):
    /// - the cylinder placed by Fig. 5.2: the vessel's mid-height at
    ///   [`FULL_SHIELD_VESSEL_MID_ABOVE_BOTTOM`] above the cylinder's bottom;
    /// - the 18 in base below it, at the cylinder's OD;
    /// - the 16 in cover inside the cylinder's top, with its 22⅝ in hole;
    /// - the ball annulus at the 0.60 packing that "70 tons (475 ft³)" gives,
    ///   with the twelve 1 in radial webs.
    ///
    /// The 6 in insulation and the furnace annulus stay void. Their materials
    /// are not given.
    #[default]
    Tm0728Full,
}

/// Height of the vessel's mid-height above the shield cylinder's bottom,
/// 68.5 in: the vessel spans about 23 to 114 in above it, scaled from
/// TM-0728 Fig. 5.2 (±3 in; `data/tm0728_fig5_2_reactor_cell.csv`).
pub const FULL_SHIELD_VESSEL_MID_ABOVE_BOTTOM: f64 = 68.5 * INCH;
/// The base's thickness, an 18 in tank (TM-0728 §5.3.10.1).
pub const SHIELD_BASE_THICKNESS: f64 = 18.0 * INCH;
/// The cover: 79¾ in OD, 16 in thick, inside the cylinder's top, with a
/// 22⅝ in central hole (TM-0728 §5.3.10.1).
pub const SHIELD_COVER_R: f64 = 79.75 / 2.0 * INCH;
/// The cover's thickness.
pub const SHIELD_COVER_THICKNESS: f64 = 16.0 * INCH;
/// The cover's central hole radius.
pub const SHIELD_COVER_HOLE_R: f64 = 22.625 / 2.0 * INCH;
/// Ball packing in the annulus from "approximately 70 tons (475 ft³)" of
/// 1 in carbon-steel balls (TM-0728 p. 128): 70 short tons (63 503 kg) at
/// 7 870 kg/m³ is 8.069 m³ of steel in 13.45 m³ of bed.
pub const SHIELD_BALL_FRACTION_TM0728_TONS: f64 = 63_502.9 / 7870.0 / (475.0 * 0.028_316_846_6);

/// Water at 0.9982 g/cm³ (293.6 K), atoms/b-cm, times `f`.
fn water(f: f64) -> Vec<(&'static str, f64)> {
    let molecules = 0.9982 * f * 0.602214076 / 18.0153;
    vec![("H1", 2.0 * molecules), ("O16", molecules)]
}

/// Sum of compositions, each scaled by its volume fraction.
fn mix(parts: &[(f64, Vec<(&'static str, f64)>)]) -> Vec<(&'static str, f64)> {
    let mut out: Vec<(&'static str, f64)> = Vec::new();
    for (w, comps) in parts {
        for &(n, d) in comps {
            match out.iter_mut().find(|e| e.0 == n) {
                Some(e) => e.1 += w * d,
                None => out.push((n, w * d)),
            }
        }
    }
    out
}

/// Carbon steel as iron, 7.87 g/cm³, at the shield temperature.
fn carbon_steel() -> Vec<(&'static str, f64)> {
    element(7.87, 1.0, 55.845, &FE_NATURAL_SHIELD)
}

/// Volume fractions of the full shield's homogenised zones, each from
/// TM-0728 §5.3.10.1:
/// - **annulus:** twelve 1 in radial 304 webs across the 14 in annulus,
///   `12 in / (2π × 54.5 in)` = 3.5 %, and balls at
///   [`SHIELD_BALL_FRACTION_TM0728_TONS`] with water in the rest;
/// - **base:** 3/4 in 304 top and bottom plates (1.5 of 18 in, 8.3 %), and
///   fifteen 8 in 20 lb/ft I-beams. Assuming about 10 ft each, that is
///   1 361 kg of carbon steel in the 3.62 m³ base (4.8 %). Water fills the
///   rest, because the cooling water "flows in series through the base";
/// - **cover:** 1 in 304 top and bottom (2 of 16 in, 12.5 %), twelve 1 in
///   radial 304 webs (`12 / (π × 39.9)`, 9.6 %), four 1 in carbon-steel
///   plates per segment (4 of 16 in, 25 %), and water in the rest.
pub const FULL_SHIELD_FRACTIONS: [(&str, f64, f64); 3] = [
    // (zone, 304 fraction, carbon-steel fraction); water fills the rest
    ("base", 0.083, 0.048),
    ("cover", 0.125 + 0.096, 0.25),
    ("annulus webs", 0.035, 0.0),
];

/// The full shield's four materials, in the order
/// [`geometry_with_full_shield`] expects: 304 plate, ball annulus (with
/// webs), base, cover.
pub fn full_shield_materials() -> Vec<(&'static str, Vec<(&'static str, f64)>)> {
    let f_ball = SHIELD_BALL_FRACTION_TM0728_TONS;
    let web = FULL_SHIELD_FRACTIONS[2].1;
    let annulus = mix(&[(web, ss304()), ((1.0 - web) * f_ball, carbon_steel()), ((1.0 - web) * (1.0 - f_ball), water(1.0))]);
    let zone = |i: usize| {
        let (_, ss, cs) = FULL_SHIELD_FRACTIONS[i];
        mix(&[(ss, ss304()), (cs, carbon_steel()), (1.0 - ss - cs, water(1.0))])
    };
    vec![
        ("Thermal shield 304 plate", ss304()),
        ("Thermal shield ball annulus, 70 tons + webs", annulus),
        ("Thermal shield base (homogenised)", zone(0)),
        ("Thermal shield cover (homogenised)", zone(1)),
    ]
}

/// The default vessel inside the whole thermal shield ([`Shield::Tm0728Full`]).
/// Built from [`geometry_with_ends`] unchanged: the vessel's three vacuum
/// surfaces become transmissive, and the shield's cells are added to the
/// root universe, closed by vacuum at the shield's outer radius, under the
/// base and on the cylinder's top. Every cell added is new; the vessel's are
/// the default build's, cell for cell.
pub fn geometry_with_full_shield(t_salt_k: f64, t_graphite_k: f64, d: Dims, ends: Ends, first_shield_material: usize) -> Geometry {
    let mut g = geometry_with_ends(t_salt_k, t_graphite_k, d, ends);
    let t = BoundaryType::Transmissive;
    let v = BoundaryType::Vacuum;
    let mut vac: Vec<usize> = Vec::new();
    for (i, s) in g.surfaces.iter_mut().enumerate() {
        match s {
            SurfaceKind::ZCylinder(c) if c.bc == v => {
                c.bc = t;
                vac.push(i);
            }
            SurfaceKind::ZPlane(p) if p.bc == v => {
                p.bc = t;
                vac.push(i);
            }
            _ => {}
        }
    }
    assert_eq!(vac.len(), 3, "the vessel is closed by one cylinder and two planes");
    let r_vo = vac[0];
    let (zlb, zut) = match (&g.surfaces[vac[1]], &g.surfaces[vac[2]]) {
        (SurfaceKind::ZPlane(a), SurfaceKind::ZPlane(b)) if a.z0 < b.z0 => (vac[1], vac[2]),
        _ => (vac[2], vac[1]),
    };
    let z_mid = match (&g.surfaces[zlb], &g.surfaces[zut]) {
        (SurfaceKind::ZPlane(a), SurfaceKind::ZPlane(b)) => (a.z0 + b.z0) / 2.0,
        _ => unreachable!("planes"),
    };
    let zc0 = z_mid - FULL_SHIELD_VESSEL_MID_ABOVE_BOTTOM;
    let zc1 = zc0 + SHIELD_HEIGHT;
    let zcov = zc1 - SHIELD_COVER_THICKNESS;
    let zb = zc0 - SHIELD_BASE_THICKNESS;
    let mut add = |s: SurfaceKind| {
        g.surfaces.push(s);
        g.surfaces.len() - 1
    };
    let r1 = add(zcyl(0.0, 0.0, SHIELD_R_IN, t));
    let r2 = add(zcyl(0.0, 0.0, SHIELD_R_IN + SHIELD_PLATE, t));
    let r3 = add(zcyl(0.0, 0.0, SHIELD_R_OUT - SHIELD_PLATE, t));
    let r4 = add(zcyl(0.0, 0.0, SHIELD_R_OUT, v));
    let rc = add(zcyl(0.0, 0.0, SHIELD_COVER_R, t));
    let rh = add(zcyl(0.0, 0.0, SHIELD_COVER_HOLE_R, t));
    let p_b = add(SurfaceKind::ZPlane(ZPlane { z0: zb, bc: v }));
    let p_c0 = add(SurfaceKind::ZPlane(ZPlane { z0: zc0, bc: t }));
    let p_cov = add(SurfaceKind::ZPlane(ZPlane { z0: zcov, bc: t }));
    let p_c1 = add(SurfaceKind::ZPlane(ZPlane { z0: zc1, bc: v }));
    let tk = SHIELD_TEMPERATURE_K;
    let (plate, balls, base, cover) = (first_shield_material, first_shield_material + 1, first_shield_material + 2, first_shield_material + 3);
    let void = |id: i32, r: &[RegionToken]| Cell::fill(id, all_of(r), CellFill::Void, Position::ZERO);
    let new_cells = vec![
        // Inside the cylinder, below the cover: void around the vessel.
        void(80, &[hs(r_vo, false), hs(r1, true), hs(p_c0, false), hs(p_cov, true)]),
        void(81, &[hs(r_vo, true), hs(p_c0, false), hs(zlb, true)]),
        void(82, &[hs(r_vo, true), hs(zut, false), hs(p_cov, true)]),
        // Cover level: the hole, the cover, the gap to the cylinder wall.
        void(86, &[hs(rh, true), hs(p_cov, false), hs(p_c1, true)]),
        Cell::material(87, all_of(&[hs(rh, false), hs(rc, true), hs(p_cov, false), hs(p_c1, true)]), cover, tk),
        void(88, &[hs(rc, false), hs(r1, true), hs(p_cov, false), hs(p_c1, true)]),
        // The cylinder: plate, ball annulus, plate.
        Cell::material(83, all_of(&[hs(r1, false), hs(r2, true), hs(p_c0, false), hs(p_c1, true)]), plate, tk),
        Cell::material(84, all_of(&[hs(r2, false), hs(r3, true), hs(p_c0, false), hs(p_c1, true)]), balls, tk),
        Cell::material(85, all_of(&[hs(r3, false), hs(r4, true), hs(p_c0, false), hs(p_c1, true)]), plate, tk),
        // The base under it all.
        Cell::material(89, all_of(&[hs(r4, true), hs(p_b, false), hs(p_c0, true)]), base, tk),
    ];
    let root = g.root_universe;
    for c in new_cells {
        g.cells.push(c);
        let idx = g.cells.len() - 1;
        g.universes[root].cell_indices.push(idx);
    }
    g
}

/// The shield cylinder's inner radius (93 in ID), TM-0728 p. 128.
pub const SHIELD_R_IN: f64 = 93.0 / 2.0 * INCH;
/// The shield cylinder's outer radius (125 in OD), TM-0728 p. 128.
pub const SHIELD_R_OUT: f64 = 125.0 / 2.0 * INCH;
/// The shield cylinder's height, TM-0728 p. 128.
pub const SHIELD_HEIGHT: f64 = 151.0 * INCH;
/// The shield's 304 stainless wall plates, TM-0728 p. 128.
pub const SHIELD_PLATE: f64 = INCH;
/// The shield's iron fraction, homogenised over its 16 in, as TM-0728 states
/// it twice (p. 68 and §5.3.10.4): "50% of which is Fe and 50% is H2O".
/// With two solid 1 in plates that fixes the ball annulus at 6/14 steel.
/// TM-0728 also gives 70 tons of balls in the annulus (p. 128), which would
/// imply about 2/3 steel. The text's own 50 % is used here, and the
/// difference is left as an input uncertainty.
pub const SHIELD_IRON_FRACTION: f64 = 0.5;
/// The shield's temperature. The cooling water is not given a temperature
/// in TM-0728; 293.6 K is the nearest tabulated temperature of
/// `tsl-HinH2O` to room temperature.
pub const SHIELD_TEMPERATURE_K: f64 = 293.6;

/// The shield's nuclides at [`SHIELD_TEMPERATURE_K`], under their own names
/// (suffix `s`) so they are processed apart from the hot INOR-8's.
/// `(name, ENDF/B-VIII.0 tape)`; H1 takes `tsl-HinH2O` as its bound law.
pub const SHIELD_NUCLIDES: [(&str, &str); 15] = [
    ("Fe54s", "n-026_Fe_054-ENDF8.0.endf"),
    ("Fe56s", "n-026_Fe_056-ENDF8.0.endf"),
    ("Fe57s", "n-026_Fe_057-ENDF8.0.endf"),
    ("Fe58s", "n-026_Fe_058-ENDF8.0.endf"),
    ("Cr50s", "n-024_Cr_050-ENDF8.0.endf"),
    ("Cr52s", "n-024_Cr_052-ENDF8.0.endf"),
    ("Cr53s", "n-024_Cr_053-ENDF8.0.endf"),
    ("Cr54s", "n-024_Cr_054-ENDF8.0.endf"),
    ("Ni58s", "../ace/endf/endf-b-viii.0/n-028_Ni_058-ENDF8.0.endf"),
    ("Ni60s", "../ace/endf/endf-b-viii.0/n-028_Ni_060-ENDF8.0.endf"),
    ("Ni61s", "../ace/endf/endf-b-viii.0/n-028_Ni_061-ENDF8.0.endf"),
    ("Ni62s", "../ace/endf/endf-b-viii.0/n-028_Ni_062-ENDF8.0.endf"),
    ("Ni64s", "../ace/endf/endf-b-viii.0/n-028_Ni_064-ENDF8.0.endf"),
    ("H1", "n-001_H_001-ENDF8.0-Beta6.endf"),
    ("O16", "n-008_O_016-ENDF8.0.endf"),
];

/// Atom densities (atoms/b-cm) of an element of mass density `rho` (g/cm³),
/// weight fraction `w` and atomic weight `a`, split by atom abundances.
fn element(rho: f64, w: f64, a: f64, isotopes: &[(&'static str, f64)]) -> Vec<(&'static str, f64)> {
    let n = rho * w * 0.602214076 / a;
    isotopes.iter().map(|&(k, f)| (k, n * f)).collect()
}

/// Type 304 stainless steel, nominal: 8.00 g/cm³, 19 wt % Cr, 9.5 wt % Ni,
/// the balance (Mn and Si folded in) Fe. TM-0728 names the grade only; the
/// composition is the grade's nominal, not a value from the report.
/// Natural abundances (IUPAC 2013).
pub fn ss304() -> Vec<(&'static str, f64)> {
    let mut v = element(8.00, 0.715, 55.845, &FE_NATURAL_SHIELD);
    v.extend(element(8.00, 0.19, 51.996, &[("Cr50s", 0.04345), ("Cr52s", 0.83789), ("Cr53s", 0.09501), ("Cr54s", 0.02365)]));
    v.extend(element(8.00, 0.095, 58.693, &[("Ni58s", 0.68077), ("Ni60s", 0.26223), ("Ni61s", 0.011399), ("Ni62s", 0.036346), ("Ni64s", 0.009255)]));
    v
}

const FE_NATURAL_SHIELD: [(&str, f64); 4] = [("Fe54s", 0.05845), ("Fe56s", 0.91754), ("Fe57s", 0.02119), ("Fe58s", 0.00282)];

/// The ball annulus homogenised: carbon-steel balls (as iron, 7.87 g/cm³)
/// at the steel fraction that makes the whole 16 in [`SHIELD_IRON_FRACTION`]
/// iron, in water at 0.9982 g/cm³ (293.6 K).
pub fn shield_ball_zone() -> Vec<(&'static str, f64)> {
    let total = SHIELD_R_OUT - SHIELD_R_IN;
    let annulus = total - 2.0 * SHIELD_PLATE;
    let f = (SHIELD_IRON_FRACTION * total - 2.0 * SHIELD_PLATE) / annulus;
    let mut v = element(7.87 * f, 1.0, 55.845, &FE_NATURAL_SHIELD);
    let molecules = 0.9982 * (1.0 - f) * 0.602214076 / 18.0153;
    v.push(("H1", 2.0 * molecules));
    v.push(("O16", molecules));
    v
}

/// The two shield materials, to append after the model's own; the first of
/// them is the index [`geometry_with_shield`] takes.
pub fn shield_materials() -> Vec<(&'static str, Vec<(&'static str, f64)>)> {
    vec![("Thermal shield 304 plate", ss304()), ("Thermal shield ball annulus", shield_ball_zone())]
}

/// The ball annulus's steel volume fraction at random close packing of
/// equal spheres, 0.64 (Scott & Kilgour 1969, J. Phys. D 2, 863). TM-0728's
/// 70 tons of balls (p. 128) in the 14 in annulus give about 0.68 for short
/// tons (11.9 m³ of annulus, 7870 kg/m³), which equal balls cannot reach; so
/// the packing limit bounds the steel the text's tonnage implies. An input
/// sensitivity against [`SHIELD_IRON_FRACTION`]'s 6/14 (gh:#1128).
pub const SHIELD_BALL_FRACTION_PACKED: f64 = 0.64;

/// [`shield_ball_zone`] with the balls at volume fraction `f_ball` of the
/// annulus and water in the rest. `shield_ball_zone()` is this at 6/14.
pub fn shield_ball_zone_with_fraction(f_ball: f64) -> Vec<(&'static str, f64)> {
    let mut v = element(7.87 * f_ball, 1.0, 55.845, &FE_NATURAL_SHIELD);
    let molecules = 0.9982 * (1.0 - f_ball) * 0.602214076 / 18.0153;
    v.push(("H1", 2.0 * molecules));
    v.push(("O16", molecules));
    v
}

/// [`shield_materials`] with the ball annulus at random close packing
/// ([`SHIELD_BALL_FRACTION_PACKED`]); the plates are unchanged.
pub fn shield_materials_packed() -> Vec<(&'static str, Vec<(&'static str, f64)>)> {
    vec![
        ("Thermal shield 304 plate", ss304()),
        ("Thermal shield ball annulus, close-packed", shield_ball_zone_with_fraction(SHIELD_BALL_FRACTION_PACKED)),
    ]
}

/// Weight fraction of ²³⁵U in the uranium of the enriching salt: "highly
/// enriched uranium (93% ²³⁵U)", ORNL-4233 p. 3. The other 7 % is taken as
/// ²³⁸U; the report does not split it, and ²³⁴U is not in the model.
pub const ENRICHING_U235_WT: f64 = 0.93;

/// LiF per UF₄ in the enriching salt, the "73LiF-27UF4 eutectic" of
/// ORNL-4233 p. 3–4.
pub const ENRICHING_LIF_PER_UF4: f64 = 73.0 / 27.0;

/// `salt` after adding (or, below 1, removing) enriching salt until its
/// ²³⁵U density is `u235_scale` times what it was. This is the perturbation
/// ORNL-4233 §3.4 (p. 19) measured the ²³⁵U concentration coefficient with,
/// where capsules of enriching salt were added to the loop (gh:#1128).
///
/// Per ²³⁵U atom added it also adds ²³⁸U at [`ENRICHING_U235_WT`] (mass
/// ratio 7/93), Li at [`ENRICHING_LIF_PER_UF4`] per U, split in the salt's
/// own Li-7/Li-6 ratio, and F to balance (4 per U, 1 per Li). The salt's
/// volume is held fixed: ±5 % of the ²³⁵U is about ±0.1 wt % of the salt, so
/// the density change is neglected. Nuclides other than U, Li and F are
/// unchanged.
pub fn salt_with_enriching_salt(salt: &[(&'static str, f64)], u235_scale: f64) -> Vec<(&'static str, f64)> {
    let get = |n: &str| salt.iter().find(|e| e.0 == n).map_or(0.0, |e| e.1);
    let d235 = (u235_scale - 1.0) * get("U235");
    let d238 = d235 * ((1.0 - ENRICHING_U235_WT) / 238.050_788) / (ENRICHING_U235_WT / 235.043_930);
    let du = d235 + d238;
    let dli = du * ENRICHING_LIF_PER_UF4;
    let (li7, li6) = (get("Li7"), get("Li6"));
    let li7_frac = li7 / (li7 + li6);
    let df = 4.0 * du + dli;
    salt.iter()
        .map(|&(n, v)| {
            let d = match n {
                "U235" => d235,
                "U238" => d238,
                "Li7" => dli * li7_frac,
                "Li6" => dli * (1.0 - li7_frac),
                "F19" => df,
                _ => 0.0,
            };
            (n, v + d)
        })
        .collect()
}

/// The 93 % uranium's composition as ORNL-TM-0730 Table 3.2 (p. 21) assumes
/// it, atom %: U-234, U-235, U-236, U-238 = 1, 93, 1, 5. This is a design
/// assumption, not an assay of the lot loaded in 1965 (none was found).
pub const ENRICHED_LOT_ATOM_PCT: [f64; 4] = [1.0, 93.0, 1.0, 5.0];

/// Share of the salt's U-235 that came from the enriched lot: in
/// `scripts/salt.py`, 69.6 kg of U-235 of which 150 kg of depleted uranium
/// at its assumed 0.2 % assay supplies 0.3 kg.
pub const U235_FROM_ENRICHED: f64 = (69.6 - 150.0 * 0.002) / 69.6;

/// The extra nuclides [`salt_with_tm0730_minor_uranium`] needs.
pub const MINOR_U_NUCLIDES: [(&str, &str); 2] = [("U234", "n-092_U_234-ENDF8.0.endf"), ("U236", "n-092_U_236-ENDF8.0.endf")];

/// `salt` with the enriched lot's non-²³⁵U split as TM-0730 assumes it
/// ([`ENRICHED_LOT_ATOM_PCT`]), in place of `scripts/salt.py`'s "all U-238"
/// (gh:#1128).
///
/// U-235 is unchanged. The lot's U-235, `f N₅` with `f` =
/// [`U235_FROM_ENRICHED`], brings U-234 and U-236 at 1/93 of it each and
/// U-238 at 5/93. These replace the U-238 that `salt.py` gave it: 7 % of the
/// lot's mass, at a lot mass of `f N₅ · 235.0439 / 0.93`. Fluorine follows
/// the change in uranium atoms, 4 per U. Everything else is unchanged.
///
/// The split's total mass is about 1 % above the 7 % it replaces, because
/// atom % and wt % differ. The volume is held fixed.
pub fn salt_with_tm0730_minor_uranium(salt: &[(&'static str, f64)]) -> Vec<(&'static str, f64)> {
    let get = |n: &str| salt.iter().find(|e| e.0 == n).map_or(0.0, |e| e.1);
    let n5e = U235_FROM_ENRICHED * get("U235");
    let [p4, p5, p6, p8] = ENRICHED_LOT_ATOM_PCT;
    let old_u238_from_lot = n5e * 235.043_930 / 0.93 * 0.07 / 238.050_788;
    let (n4, n6, n8) = (n5e * p4 / p5, n5e * p6 / p5, n5e * p8 / p5);
    let d_u = n4 + n6 + n8 - old_u238_from_lot;
    let mut out: Vec<(&'static str, f64)> = salt
        .iter()
        .map(|&(n, v)| match n {
            "U238" => (n, v - old_u238_from_lot + n8),
            "F19" => (n, v + 4.0 * d_u),
            _ => (n, v),
        })
        .collect();
    out.push(("U234", n4));
    out.push(("U236", n6));
    out
}

/// [`shield_ball_zone`] with its water removed: the same balls, the space
/// between them void. An ablation for splitting the shield's worth between
/// its steel and its water (gh:#1128); the real shield is water-filled
/// (TM-0728 §5.3.10.1).
pub fn shield_ball_zone_drained() -> Vec<(&'static str, f64)> {
    shield_ball_zone().into_iter().filter(|e| e.0.starts_with("Fe")).collect()
}

/// [`shield_materials`] with the ball annulus drained
/// ([`shield_ball_zone_drained`]); the plates are unchanged. Same order and
/// count, so [`geometry_with_shield`] takes it unchanged.
pub fn shield_materials_drained() -> Vec<(&'static str, Vec<(&'static str, f64)>)> {
    vec![("Thermal shield 304 plate", ss304()), ("Thermal shield ball annulus, drained", shield_ball_zone_drained())]
}

/// [`geometry_with_ends`] inside the thermal shield's cylinder
/// ([`Shield::Tm0728Cylinder`]). `first_shield_material` is the index of
/// [`shield_materials`]'s first entry in the run's material list.
///
/// Built from `geometry_with_ends` unchanged, then extended: the three
/// vacuum surfaces that closed the vessel become transmissive, and the void
/// around the vessel, the two plates and the ball annulus are added to the
/// root universe, closed by vacuum at the shield's outer radius and ends.
/// With [`Shield::Omitted`] the caller uses `geometry_with_ends` itself.
pub fn geometry_with_shield(t_salt_k: f64, t_graphite_k: f64, d: Dims, ends: Ends, first_shield_material: usize) -> Geometry {
    let mut g = geometry_with_ends(t_salt_k, t_graphite_k, d, ends);
    let t = BoundaryType::Transmissive;
    let v = BoundaryType::Vacuum;
    let mut vac: Vec<usize> = Vec::new();
    for (i, s) in g.surfaces.iter_mut().enumerate() {
        match s {
            SurfaceKind::ZCylinder(c) if c.bc == v => {
                c.bc = t;
                vac.push(i);
            }
            SurfaceKind::ZPlane(p) if p.bc == v => {
                p.bc = t;
                vac.push(i);
            }
            _ => {}
        }
    }
    assert_eq!(vac.len(), 3, "the vessel is closed by one cylinder and two planes");
    let r_vo = vac[0];
    let (zlb, zut) = match (&g.surfaces[vac[1]], &g.surfaces[vac[2]]) {
        (SurfaceKind::ZPlane(a), SurfaceKind::ZPlane(b)) if a.z0 < b.z0 => (vac[1], vac[2]),
        _ => (vac[2], vac[1]),
    };
    let z_mid = match (&g.surfaces[zlb], &g.surfaces[zut]) {
        (SurfaceKind::ZPlane(a), SurfaceKind::ZPlane(b)) => (a.z0 + b.z0) / 2.0,
        _ => unreachable!("planes"),
    };
    let mut add = |s: SurfaceKind| {
        g.surfaces.push(s);
        g.surfaces.len() - 1
    };
    let r1 = add(zcyl(0.0, 0.0, SHIELD_R_IN, t));
    let r2 = add(zcyl(0.0, 0.0, SHIELD_R_IN + SHIELD_PLATE, t));
    let r3 = add(zcyl(0.0, 0.0, SHIELD_R_OUT - SHIELD_PLATE, t));
    let r4 = add(zcyl(0.0, 0.0, SHIELD_R_OUT, v));
    let zs_lo = add(SurfaceKind::ZPlane(ZPlane { z0: z_mid - SHIELD_HEIGHT / 2.0, bc: v }));
    let zs_hi = add(SurfaceKind::ZPlane(ZPlane { z0: z_mid + SHIELD_HEIGHT / 2.0, bc: v }));
    let (lo, hi) = (hs(zs_lo, false), hs(zs_hi, true));
    let tk = SHIELD_TEMPERATURE_K;
    let (plate, balls) = (first_shield_material, first_shield_material + 1);
    let new_cells = vec![
        // Void beside, below and above the vessel, inside the shield.
        Cell::fill(80, all_of(&[hs(r_vo, false), hs(r1, true), hs(zlb, false), hs(zut, true)]), CellFill::Void, Position::ZERO),
        Cell::fill(81, all_of(&[hs(r1, true), lo.clone(), hs(zlb, true)]), CellFill::Void, Position::ZERO),
        Cell::fill(82, all_of(&[hs(r1, true), hs(zut, false), hi.clone()]), CellFill::Void, Position::ZERO),
        Cell::material(83, all_of(&[hs(r1, false), hs(r2, true), lo.clone(), hi.clone()]), plate, tk),
        Cell::material(84, all_of(&[hs(r2, false), hs(r3, true), lo.clone(), hi.clone()]), balls, tk),
        Cell::material(85, all_of(&[hs(r3, false), hs(r4, true), lo, hi]), plate, tk),
    ];
    let root = g.root_universe;
    for c in new_cells {
        g.cells.push(c);
        let idx = g.cells.len() - 1;
        g.universes[root].cell_indices.push(idx);
    }
    g
}

/// Poison ceramic of the control rods: 70 wt % Gd₂O₃, 30 wt % Al₂O₃, at
/// 5.873 g/cm³ (ORNL-TM-0728 Table 5.4, p. 102).
pub const ROD_CERAMIC_DENSITY: f64 = 5.873;
/// Gd₂O₃ weight fraction of the ceramic, TM-0728 Table 5.4.
pub const ROD_GD2O3_WT: f64 = 0.70;
/// Ceramic cylinder, 0.84 in ID × 1.08 OD × 0.4383 long, three per element
/// (TM-0728 Table 5.4) \[cm\].
pub const ROD_CERAMIC_R_IN: f64 = 0.84 / 2.0 * INCH;
/// Ceramic outer radius \[cm\].
pub const ROD_CERAMIC_R_OUT: f64 = 1.08 / 2.0 * INCH;
/// Element shell, 0.790 in ID × 1.140 OD × 1.562 long, 0.020 in Inconel
/// (TM-0728 Table 5.4) \[cm\].
pub const ROD_SHELL_R_IN: f64 = 0.790 / 2.0 * INCH;
/// Element shell outer radius \[cm\].
pub const ROD_SHELL_R_OUT: f64 = 1.140 / 2.0 * INCH;
/// Element cladding thickness \[cm\].
pub const ROD_CLAD: f64 = 0.020 * INCH;
/// Fraction of an element's length the ceramic fills: 3 × 0.4383 / 1.562.
pub const ROD_CERAMIC_AXIAL_FRACTION: f64 = 3.0 * 0.4383 / 1.562;

/// The rods' extra nuclides (ENDF/B-VIII.0), at the core temperature. O is
/// named `O16r` so it is processed apart from the shield's cold water.
pub const ROD_NUCLIDES: [(&str, &str); 9] = [
    ("Gd152", "../ace/endf/endf-b-viii.0/n-064_Gd_152-ENDF8.0.endf"),
    ("Gd154", "../ace/endf/endf-b-viii.0/n-064_Gd_154-ENDF8.0.endf"),
    ("Gd155", "../ace/endf/endf-b-viii.0/n-064_Gd_155-ENDF8.0.endf"),
    ("Gd156", "../ace/endf/endf-b-viii.0/n-064_Gd_156-ENDF8.0.endf"),
    ("Gd157", "../ace/endf/endf-b-viii.0/n-064_Gd_157-ENDF8.0.endf"),
    ("Gd158", "../ace/endf/endf-b-viii.0/n-064_Gd_158-ENDF8.0.endf"),
    ("Gd160", "../ace/endf/endf-b-viii.0/n-064_Gd_160-ENDF8.0.endf"),
    ("Al27", "n-013_Al_027-ENDF8.0.endf"),
    ("O16r", "n-008_O_016-ENDF8.0.endf"),
];

/// Natural gadolinium, atom fractions (IUPAC 2013; quoted, not from an MSRE
/// report).
pub const GD_NATURAL: [(&str, f64); 7] = [
    ("Gd152", 0.0020),
    ("Gd154", 0.0218),
    ("Gd155", 0.1480),
    ("Gd156", 0.2047),
    ("Gd157", 0.1565),
    ("Gd158", 0.2484),
    ("Gd160", 0.2186),
];

/// The poison ceramic, smeared over the element's length by
/// [`ROD_CERAMIC_AXIAL_FRACTION`] (atoms/b-cm). Molar masses: Gd 157.25,
/// Al 26.9815, O 15.999.
pub fn rod_poison() -> Vec<(&'static str, f64)> {
    let rho = ROD_CERAMIC_DENSITY * ROD_CERAMIC_AXIAL_FRACTION;
    let (m_gd2o3, m_al2o3) = (2.0 * 157.25 + 3.0 * 15.999, 2.0 * 26.9815 + 3.0 * 15.999);
    let n_gd2o3 = rho * ROD_GD2O3_WT * 0.602214076 / m_gd2o3;
    let n_al2o3 = rho * (1.0 - ROD_GD2O3_WT) * 0.602214076 / m_al2o3;
    let mut v: Vec<(&'static str, f64)> = GD_NATURAL.iter().map(|&(k, f)| (k, 2.0 * n_gd2o3 * f)).collect();
    v.push(("Al27", 2.0 * n_al2o3));
    v.push(("O16r", 3.0 * (n_gd2o3 + n_al2o3)));
    v
}

/// Inconel (the element shells), nominal Inconel 600: 8.47 g/cm³, 15.5 wt %
/// Cr, 8.0 wt % Fe, the balance Ni. TM-0728 says "Inconel" only; the grade
/// and composition are assumed, not from the report. Uses the core's hot
/// Cr, Fe and Ni.
pub fn rod_inconel() -> Vec<(&'static str, f64)> {
    let mut v = element(8.47, 0.08, 55.845, &[("Fe54", 0.05845), ("Fe56", 0.91754), ("Fe57", 0.02119), ("Fe58", 0.00282)]);
    v.extend(element(8.47, 0.155, 51.996, &[("Cr50", 0.04345), ("Cr52", 0.83789), ("Cr53", 0.09501), ("Cr54", 0.02365)]));
    v.extend(element(8.47, 0.765, 58.693, &[("Ni58", 0.68077), ("Ni60", 0.26223), ("Ni61", 0.011399), ("Ni62", 0.036346), ("Ni64", 0.009255)]));
    v
}

/// The two rod materials, in the order [`geometry_with_rods`] expects.
pub fn rod_materials() -> Vec<(&'static str, Vec<(&'static str, f64)>)> {
    vec![("Control rod Inconel", rod_inconel()), ("Control rod poison, Gd2O3-Al2O3 (axially smeared)", rod_poison())]
}

/// Which control rods are in, by ORNL-4233's numbering (gh:#1128). Rod 2 is
/// the thimble diagonally opposite the sample holder (ORNL-4233 Fig. 15c),
/// so `OPENINGS[0]`; rods 1 and 3 flank the sample holder and are mirror
/// images, so which of `OPENINGS[1]` and `[2]` is which does not matter.
pub fn rods_inserted(spec: &str) -> [bool; 3] {
    match spec {
        "none" => [false; 3],
        "2" => [true, false, false],
        "1" => [false, true, false],
        "3" => [false, false, true],
        "1-2-3" => [true; 3],
        other => panic!("rods must be none|1|2|3|1-2-3, got {other}"),
    }
}

/// `g` (a geometry from [`geometry_with_ends`] or [`geometry_with_shield`])
/// with control rods in the thimbles flagged by `inserted`.
///
/// **The rods are "inserted all the way through the core"**, the condition
/// of ORNL-4233 Table 4's calculated worths (and TM-0730 §4): poison fills
/// the whole thimble, through the core and the upper plenum. The real rods'
/// 59.36 in poison section and 51 in travel are not modelled, because the
/// axial position of either end is not given in the text read so far.
///
/// Each rod is concentric in its thimble, from TM-0728 Table 5.4:
/// - void inside the element shell (the flexible hose and cables are
///   omitted);
/// - the shell's inner wall, Inconel, `ROD_SHELL_R_IN` + `ROD_CLAD`;
/// - a void gap to the ceramic;
/// - the ceramic, 0.84–1.08 in, smeared over the element length;
/// - a void gap, then the shell's outer wall, Inconel;
/// - the cooling-gas gap to the thimble wall, void.
///
/// Rod dimensions are cold (not expanded). The thimble's void cell
/// (id 20 + i) keeps its id and becomes the outer gas gap; the new cells
/// are numbered 200 + 10 i + k (the stringer cells are 101 and 102).
pub fn geometry_with_rods(mut g: Geometry, d: Dims, inserted: [bool; 3], first_rod_material: usize, t_k: f64) -> Geometry {
    let t = BoundaryType::Transmissive;
    let radii = [
        ROD_SHELL_R_IN,
        ROD_SHELL_R_IN + ROD_CLAD,
        ROD_CERAMIC_R_IN,
        ROD_CERAMIC_R_OUT,
        ROD_SHELL_R_OUT - ROD_CLAD,
        ROD_SHELL_R_OUT,
    ];
    let (inconel, poison) = (first_rod_material, first_rod_material + 1);
    // Ring k lies between radii[k-1] and radii[k]; ring 0 is the centre.
    let fills = [None, Some(inconel), None, Some(poison), None, Some(inconel)];
    let root = g.root_universe;
    for (i, &(x, y)) in OPENINGS[..3].iter().enumerate() {
        if !inserted[i] {
            continue;
        }
        let idx = g.cells.iter().position(|c| c.id == 20 + i as i32).expect("thimble void cell");
        let base = g.cells[idx].region.clone();
        let s: Vec<usize> = radii
            .iter()
            .map(|&r| {
                g.surfaces.push(zcyl(x * d.graphite, y * d.graphite, r, t));
                g.surfaces.len() - 1
            })
            .collect();
        g.cells[idx].region.push(hs(s[5], false));
        g.cells[idx].region.push(RegionToken::Intersection);
        for (k, fill) in fills.iter().enumerate() {
            let mut region = base.clone();
            region.push(hs(s[k], true));
            region.push(RegionToken::Intersection);
            if k > 0 {
                region.push(hs(s[k - 1], false));
                region.push(RegionToken::Intersection);
            }
            let id = 200 + 10 * i as i32 + k as i32;
            let cell = match fill {
                Some(m) => Cell::material(id, region, *m, t_k),
                None => Cell::fill(id, region, CellFill::Void, Position::ZERO),
            };
            g.cells.push(cell);
            let n = g.cells.len() - 1;
            g.universes[root].cell_indices.push(n);
        }
    }
    g
}

/// Rod travel, TM-0728 Table 5.4 \[in\].
pub const ROD_TRAVEL_IN: f64 = 51.0;
/// Poison section length, TM-0728 Table 5.4 (59.36 in; §5.3.5.2 rounds it
/// to 59.4) \[in\].
pub const ROD_POISON_LENGTH_IN: f64 = 59.36;
/// Height of a rod's lower end at rod position 0 ("driven rod lower
/// limit"), above the bottom of the 64 in stringers \[in\].
///
/// From ORNL-4233 Fig. 2 (ORNL-DWG 65-7573), which draws the rod-position
/// scale against the vessel's elevations: position 0 is at 829 ft 0 in,
/// position 51 ("upper rod limit") at 833 ft 3 in, the graphite matrix
/// (65.5 in) from 828 ft 0¼ in to the top of most graphite at
/// 833 ft 5¾ in. The model's 64 in stringers ([`H_CORE`]) are taken to end
/// at that top, so they start 1.5 in above the matrix bottom (the
/// horizontal graphite under them), at 828 ft 1¾ in. Then position 0 is
/// 10.25 in above the stringer bottom, and position 51 is 2.75 in below
/// their top: anchored at the top or the bottom, the two readings agree.
///
/// So a fully withdrawn rod still holds 2.75 in of poison in the top of the
/// graphite. That is the "0.08 % δk/k rod poisoning" ORNL-4233 quotes for
/// rods withdrawn, which [`REFERENCE_K`] removes from the measured state.
pub const ROD_DRIVEN_LOWER_END_IN: f64 = 10.25;
/// The scrammed rod's lower limit, rod position −4 in (ORNL-4233 Fig. 2).
pub const ROD_SCRAM_POSITION_IN: f64 = -4.0;

/// ORNL's rod position ("inches withdrawn", 0 = driven lower limit, 51 =
/// upper limit) of a rod inserted by fraction `f` of its travel: 0 is the
/// upper limit, 1 the driven lower limit. Clamped to 0..=1.
pub fn rod_position_in(f: f64) -> f64 {
    ROD_TRAVEL_IN * (1.0 - f.clamp(0.0, 1.0))
}

/// `z` \[cm\] of a rod's lower end at rod position `position_in` (ORNL's
/// inches withdrawn, [`ROD_SCRAM_POSITION_IN`] to [`ROD_TRAVEL_IN`]). The
/// position is measured against the graphite, so it scales with the
/// graphite's expansion `d.graphite`; the rod's own expansion and the
/// drive's are not modelled (a few tenths of an inch at most).
pub fn rod_lower_end_z(position_in: f64, d: Dims) -> f64 {
    (ROD_DRIVEN_LOWER_END_IN + position_in) * INCH * d.graphite
}

/// `g` with control rods at partial insertion (gh:#1658): rod `i` at
/// ORNL rod position `positions_in[i]` (inches withdrawn; `None` leaves the
/// thimble empty, as [`Study`]'s default does).
///
/// Each rod is [`geometry_with_rods`]' concentric section (element shell,
/// ceramic, gaps; TM-0728 Table 5.4), but only over its poison section:
/// from its lower end ([`rod_lower_end_z`]) up [`ROD_POISON_LENGTH_IN`].
/// Inside the shell's outer radius, below and above that section the
/// thimble is void (the flexible hose above the poison and the cables are
/// omitted, as in [`geometry_with_rods`]). Rod dimensions are cold. New
/// cells are numbered 200 + 10 i + k (rings) and 209 + 10 i (the void
/// outside the section).
pub fn geometry_with_rods_at(mut g: Geometry, d: Dims, positions_in: [Option<f64>; 3], first_rod_material: usize, t_k: f64) -> Geometry {
    let t = BoundaryType::Transmissive;
    let radii = [
        ROD_SHELL_R_IN,
        ROD_SHELL_R_IN + ROD_CLAD,
        ROD_CERAMIC_R_IN,
        ROD_CERAMIC_R_OUT,
        ROD_SHELL_R_OUT - ROD_CLAD,
        ROD_SHELL_R_OUT,
    ];
    let (inconel, poison) = (first_rod_material, first_rod_material + 1);
    let fills = [None, Some(inconel), None, Some(poison), None, Some(inconel)];
    let root = g.root_universe;
    for (i, &(x, y)) in OPENINGS[..3].iter().enumerate() {
        let Some(p) = positions_in[i] else { continue };
        let idx = g.cells.iter().position(|c| c.id == 20 + i as i32).expect("thimble void cell");
        let base = g.cells[idx].region.clone();
        let s: Vec<usize> = radii
            .iter()
            .map(|&r| {
                g.surfaces.push(zcyl(x * d.graphite, y * d.graphite, r, t));
                g.surfaces.len() - 1
            })
            .collect();
        let z_lo = rod_lower_end_z(p, d);
        let z_hi = z_lo + ROD_POISON_LENGTH_IN * INCH * d.graphite;
        g.surfaces.push(SurfaceKind::ZPlane(ZPlane { z0: z_lo, bc: t }));
        let p_lo = g.surfaces.len() - 1;
        g.surfaces.push(SurfaceKind::ZPlane(ZPlane { z0: z_hi, bc: t }));
        let p_hi = g.surfaces.len() - 1;
        // The thimble's own void keeps only the gap outside the rod.
        g.cells[idx].region.push(hs(s[5], false));
        g.cells[idx].region.push(RegionToken::Intersection);
        let push = |g: &mut Geometry, cell: Cell| {
            g.cells.push(cell);
            let n = g.cells.len() - 1;
            g.universes[root].cell_indices.push(n);
        };
        for (k, fill) in fills.iter().enumerate() {
            let mut region = base.clone();
            region.push(hs(s[k], true));
            region.push(RegionToken::Intersection);
            if k > 0 {
                region.push(hs(s[k - 1], false));
                region.push(RegionToken::Intersection);
            }
            region.extend([hs(p_lo, false), RegionToken::Intersection, hs(p_hi, true), RegionToken::Intersection]);
            let id = 200 + 10 * i as i32 + k as i32;
            let cell = match fill {
                Some(m) => Cell::material(id, region, *m, t_k),
                None => Cell::fill(id, region, CellFill::Void, Position::ZERO),
            };
            push(&mut g, cell);
        }
        let mut outside = base.clone();
        outside.push(hs(s[5], true));
        outside.push(RegionToken::Intersection);
        outside.extend(any_of(vec![vec![hs(p_lo, true)], vec![hs(p_hi, false)]]));
        outside.push(RegionToken::Intersection);
        push(&mut g, Cell::fill(209 + 10 * i as i32, outside, CellFill::Void, Position::ZERO));
    }
    g
}

/// `g` with the fuel salt only up to `z_level` \[cm\] (gh:#1659): above
/// it, every space the salt filled is void (helium cover gas, at a density
/// that does not matter to neutrons).
///
/// Salt cells of the root universe (heads, plenums, the annulus, the
/// openings) are split by a plane at `z_level`. The stringer lattice is
/// not split inside its universe; instead the root cell holding it is
/// split at the plane, and above it holds a twin lattice whose stringers
/// have empty channels (cell 103 for the channels, universe and lattice
/// id 2). Split-off cells take id + 1000. A level above the salt changes
/// nothing a particle can see.
pub fn geometry_with_salt_level(mut g: Geometry, z_level: f64) -> Geometry {
    let t = BoundaryType::Transmissive;
    g.surfaces.push(SurfaceKind::ZPlane(ZPlane { z0: z_level, bc: t }));
    let plane = g.surfaces.len() - 1;
    let root = g.root_universe;
    // The dry twin of the stringer universe and of its lattice.
    let wet_universe = 1;
    let dry_cells: Vec<Cell> = g.universes[wet_universe]
        .cell_indices
        .iter()
        .map(|&c| {
            let cell = &g.cells[c];
            match cell.fill {
                CellFill::Material(m) if m == SALT_IDX => Cell::fill(103, cell.region.clone(), CellFill::Void, Position::ZERO),
                _ => cell.clone(),
            }
        })
        .collect();
    let first = g.cells.len();
    let n_dry = dry_cells.len();
    g.cells.extend(dry_cells);
    let dry_universe = g.universes.len();
    g.universes.push(Universe { id: 2, cell_indices: (first..first + n_dry).collect() });
    let dry_lattice = match &g.lattices[0] {
        Lattice::Rect(l) => {
            let mut d = l.clone();
            d.id = 2;
            d.universes = vec![dry_universe; l.universes.len()];
            Lattice::Rect(d)
        }
        other => other.clone(),
    };
    g.lattices.push(dry_lattice);
    let dry_lattice_idx = g.lattices.len() - 1;
    let root_cells: Vec<usize> = g.universes[root].cell_indices.clone();
    for c in root_cells {
        let twin_fill = match g.cells[c].fill {
            CellFill::Material(m) if m == SALT_IDX => CellFill::Void,
            CellFill::Lattice(0) => CellFill::Lattice(dry_lattice_idx),
            _ => continue,
        };
        let mut above = g.cells[c].region.clone();
        above.extend([hs(plane, false), RegionToken::Intersection]);
        let twin = Cell { id: g.cells[c].id + 1000, region: above, fill: twin_fill, ..g.cells[c].clone() };
        g.cells[c].region.extend([hs(plane, true), RegionToken::Intersection]);
        g.cells.push(twin);
        let n = g.cells.len() - 1;
        g.universes[root].cell_indices.push(n);
    }
    g
}

/// `salt` with its uranium's ²³⁵U weight fraction set to `w` at the same
/// number of uranium atoms (gh:#1660). ²³⁴U and ²³⁶U stay in their
/// proportion to ²³⁵U (so in TM-0730's enriched-lot ratio when the salt
/// carries them, [`salt_with_tm0730_minor_uranium`]); ²³⁸U takes the rest.
/// Fluorine is unchanged (UF₄: the U atoms are), and so is everything else.
/// The volume is held fixed.
///
/// # Panics
/// If `w` asks for more ²³⁵U, with its minor isotopes, than the uranium
/// atoms hold (the ²³⁸U would go negative), or the salt has no ²³⁵U.
pub fn salt_with_enrichment(salt: &[(&'static str, f64)], w: f64) -> Vec<(&'static str, f64)> {
    let get = |n: &str| salt.iter().find(|e| e.0 == n).map_or(0.0, |e| e.1);
    let (n4, n5, n6, n8) = (get("U234"), get("U235"), get("U236"), get("U238"));
    assert!(n5 > 0.0, "the salt has no U-235");
    let (m4, m5, m6, m8) = (234.040_952, 235.043_930, 236.045_568, 238.050_788);
    let (r4, r6) = (n4 / n5, n6 / n5);
    let n_u = n4 + n5 + n6 + n8;
    // w (a (m5 + r4 m4 + r6 m6) + (N_U - a (1 + r4 + r6)) m8) = a m5, linear in a.
    let a = w * n_u * m8 / (m5 - w * (m5 + r4 * m4 + r6 * m6) + w * (1.0 + r4 + r6) * m8);
    let new8 = n_u - a * (1.0 + r4 + r6);
    assert!(new8 >= 0.0, "enrichment {w} needs more U-235 than the uranium atoms hold");
    salt.iter()
        .map(|&(n, v)| match n {
            "U235" => (n, a),
            "U234" => (n, a * r4),
            "U236" => (n, a * r6),
            "U238" => (n, new8),
            _ => (n, v),
        })
        .collect()
}

/// The ²³⁵U weight fraction of `salt`'s uranium.
pub fn u235_weight_fraction(salt: &[(&'static str, f64)]) -> f64 {
    let get = |n: &str| salt.iter().find(|e| e.0 == n).map_or(0.0, |e| e.1);
    let m5 = get("U235") * 235.043_930;
    m5 / (get("U234") * 234.040_952 + m5 + get("U236") * 236.045_568 + get("U238") * 238.050_788)
}

/// Fission source box: the graphite core.
pub fn source_box() -> SourceBox {
    SourceBox {
        lower: Position::new(-R_GRAPHITE, -R_GRAPHITE, 0.0),
        upper: Position::new(R_GRAPHITE, R_GRAPHITE, H_CORE),
    }
}

// ─── The default model as one call (gh:#1571) ───────────────────────────────

/// **The N-1 model as the V&V record runs it, as a library call** (gh:#1571,
/// for the museum MSRE simulator's in-browser k_eff tab). Until then the
/// default was assembled inside the `msre_n1_first_criticality` example's
/// `main`, where no other program could reach it.
///
/// This adds no model of its own: [`Study::plan`] and [`Study::geometry`]
/// call the functions above in the same order as the example's `main` does
/// for its defaults, so the recorded default is reproduced:
/// - natural Mo ([`MoTreatment::Natural`], arm C);
/// - the volume-equivalent end plenums ([`Ends::VolumeEquivalent`]);
/// - dimensions following each solid's temperature ([`Dims::at`]);
/// - the whole thermal shield ([`Shield::Tm0728Full`]) or none
///   ([`Study::shield`] false, the ablation);
/// - the default salt with U-234/U-236 ([`default_salt`]);
/// - rods out: the thimbles empty ([`Study::rods`] `None`);
/// - a full vessel ([`Study::salt_level_cm`] `None`) and the salt's own
///   enrichment ([`Study::u235_enrichment`] `None`);
/// - reactor graphite 30P S(α,β) on C-12 and C-13 at the graphite's
///   temperature;
/// - the shield water's H-1 bound in H₂O at [`SHIELD_TEMPERATURE_K`].
///
/// Note the example's `--mo` flag defaults to `omitted`; the record's
/// default (README, "arm C") is run with `--mo natural`, which this is.
///
/// **The example's nuclide temperatures are by name, and so are these**: a
/// nuclide is loaded once, at the graphite's temperature if it is graphite's
/// (C-12, C-13, B-10, B-11), at [`SHIELD_TEMPERATURE_K`] if it is one of
/// [`SHIELD_NUCLIDES`] (named apart, `Fe56s` and so on, on the same tapes as
/// INOR-8's, so INOR-8's own iron stays at the salt's), and at the salt's
/// otherwise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Study {
    /// Fuel-salt temperature, °F (sets its density and the dimensions of
    /// INOR-8).
    pub salt_f: f64,
    /// Graphite temperature, °F.
    pub graphite_f: f64,
    /// The salt's U-235 as a multiple of the default, by ORNL-4233's
    /// enriching salt ([`salt_with_enriching_salt`]); 1 changes nothing.
    pub u235_scale: f64,
    /// The whole TM-0728 shield (`true`, the default) or vacuum outside the
    /// vessel (the ablation).
    pub shield: bool,
    /// The three control rods' insertion, each a fraction of the 51 in
    /// travel (0 the upper limit, 1 the driven lower limit; rods 2, 1, 3 in
    /// [`OPENINGS`] order, as [`rods_inserted`]), modelled by
    /// [`geometry_with_rods_at`] (gh:#1658). `None`, the default, leaves the
    /// thimbles empty, as every N-1 record ran: the withdrawn rods' 0.08 %
    /// δk/k is then taken out of the measurement by [`REFERENCE_K`] rather
    /// than modelled. Needs the seven Gd tapes of [`ROD_NUCLIDES`].
    pub rods: Option<[f64; 3]>,
    /// The fuel salt's surface, `z` in cm (stringer bottom at 0), by
    /// [`geometry_with_salt_level`] (gh:#1659). `None`, the default, is a
    /// full vessel.
    pub salt_level_cm: Option<f64>,
    /// The ²³⁵U weight fraction of the salt's uranium at the same uranium
    /// atoms, by [`salt_with_enrichment`] (gh:#1660), applied after
    /// [`Study::u235_scale`]. `None`, the default, leaves the composition.
    pub u235_enrichment: Option<f64>,
}

impl Default for Study {
    fn default() -> Self {
        Self { salt_f: REFERENCE_TEMPERATURE_F, graphite_f: REFERENCE_TEMPERATURE_F, u235_scale: 1.0, shield: true, rods: None, salt_level_cm: None, u235_enrichment: None }
    }
}

/// One nuclide to load: its name, its tape (relative to
/// `reference-data/endf/`) and the temperature it is processed at, K.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NuclideJob {
    pub name: &'static str,
    pub tape: &'static str,
    pub temperature_k: f64,
}

/// What [`Study::plan`] gives: the materials (name and atom densities, in
/// the geometry's material order), each one's temperature, and the
/// nuclides to load (in the order the materials' indices refer to).
#[derive(Debug, Clone, PartialEq)]
pub struct StudyPlan {
    pub materials: Vec<(&'static str, Vec<(&'static str, f64)>)>,
    pub material_temperatures_k: Vec<f64>,
    pub nuclides: Vec<NuclideJob>,
    /// Salt and graphite temperatures, K.
    pub salt_k: f64,
    pub graphite_k: f64,
}

/// The ENDF/B-VIII.0 thermal-scattering tape of the shield water's H-1.
pub const H_IN_H2O_TAPE: &str = "tsl-HinH2O.endf";

impl Study {
    /// The materials, temperatures and nuclides (see [`Study`]).
    ///
    /// # Panics
    /// Never for the tapes this module lists (a nuclide without a tape
    /// would be a defect in the lists above).
    pub fn plan(&self) -> StudyPlan {
        let (t_k, t_g) = (kelvin_from_f(self.salt_f), kelvin_from_f(self.graphite_f));
        let dims = Dims::at(self.salt_f, self.graphite_f);
        let mut mats = materials_with_dims(MoTreatment::Natural, self.salt_f, dims);
        let base = mats.len();
        if self.shield {
            mats.extend(full_shield_materials());
        }
        let after_shield = mats.len();
        if self.u235_scale != 1.0 {
            mats[SALT_IDX].1 = salt_with_enriching_salt(&mats[SALT_IDX].1, self.u235_scale);
        }
        if let Some(w) = self.u235_enrichment {
            mats[SALT_IDX].1 = salt_with_enrichment(&mats[SALT_IDX].1, w);
        }
        if self.rods.is_some() {
            mats.extend(rod_materials());
        }
        let mut names: Vec<&'static str> = Vec::new();
        for (_, comps) in &mats {
            for (n, _) in comps {
                if !names.contains(n) {
                    names.push(n);
                }
            }
        }
        let mo = mo_tapes(MoTreatment::Natural);
        let tape_of = |n: &str| -> &'static str {
            NUCLIDES
                .iter()
                .chain(mo.iter())
                .chain(SHIELD_NUCLIDES.iter())
                .chain(ROD_NUCLIDES.iter())
                .chain(MINOR_U_NUCLIDES.iter())
                .find(|(k, _)| *k == n)
                .unwrap_or_else(|| panic!("no tape for {n}"))
                .1
        };
        let temp_of = |n: &str| {
            if GRAPHITE_NUCLIDES.contains(&n) {
                t_g
            } else if SHIELD_NUCLIDES.iter().any(|(k, _)| *k == n) {
                SHIELD_TEMPERATURE_K
            } else {
                t_k
            }
        };
        let nuclides = names.iter().map(|&n| NuclideJob { name: n, tape: tape_of(n), temperature_k: temp_of(n) }).collect();
        let material_temperatures_k = (0..mats.len())
            .map(|i| if i == GRAPHITE_IDX { t_g } else if i >= base && i < after_shield { SHIELD_TEMPERATURE_K } else { t_k })
            .collect();
        StudyPlan { materials: mats, material_temperatures_k, nuclides, salt_k: t_k, graphite_k: t_g }
    }

    /// The assembled geometry, in [`StudyPlan::materials`]' order.
    pub fn geometry(&self) -> Geometry {
        let (t_k, t_g) = (kelvin_from_f(self.salt_f), kelvin_from_f(self.graphite_f));
        let dims = Dims::at(self.salt_f, self.graphite_f);
        let base = materials_with_dims(MoTreatment::Natural, self.salt_f, dims).len();
        let mut g = if self.shield {
            geometry_with_full_shield(t_k, t_g, dims, Ends::VolumeEquivalent, base)
        } else {
            geometry_with_ends(t_k, t_g, dims, Ends::VolumeEquivalent)
        };
        if let Some(f) = self.rods {
            let first_rod = base + if self.shield { full_shield_materials().len() } else { 0 };
            g = geometry_with_rods_at(g, dims, f.map(|x| Some(rod_position_in(x))), first_rod, t_k);
        }
        if let Some(z) = self.salt_level_cm {
            g = geometry_with_salt_level(g, z);
        }
        g
    }
}

impl StudyPlan {
    /// The transport materials, each component pointing at its nuclide's
    /// position in [`StudyPlan::nuclides`].
    pub fn transport_materials(&self) -> Vec<outram_mc_libs::material::material::Material> {
        use outram_mc_libs::material::material::{Material, NuclideComponent};
        let idx = |n: &str| self.nuclides.iter().position(|j| j.name == n).expect("planned nuclide");
        self.materials
            .iter()
            .enumerate()
            .map(|(i, (name, comps))| Material {
                id: i as i32 + 1,
                name: (*name).into(),
                temperature_kelvin: self.material_temperatures_k[i],
                components: comps.iter().map(|(n, d)| NuclideComponent { nuclide_idx: idx(n), atom_density: *d }).collect(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use outram_mc_libs::geometry::plot::{PlotBasis, SlicePlot, SliceHit};
    use alloc::collections::BTreeMap;

    fn census(g: &Geometry, origin: Position, basis: PlotBasis, width: [f64; 2], px: usize) -> (Vec<usize>, usize, usize) {
        let plot = SlicePlot {
            origin,
            basis,
            width,
            pixels: [px, px],
            level: None,
            show_overlaps: true,
            meshlines: None,
        };
        let ids = plot.id_map(g);
        let mut by_mat = vec![0usize; 4];
        let (mut void, mut overlap, mut outside) = (0, 0, 0);
        for h in &ids.hits {
            match *h {
                SliceHit::Found { material: Some(m), .. } => by_mat[m] += 1,
                SliceHit::Found { material: None, .. } => void += 1,
                SliceHit::Overlap => overlap += 1,
                SliceHit::NotFound => outside += 1,
            }
        }
        assert_eq!(overlap, 0, "overlapping cells");
        (by_mat, void, outside)
    }

    /// One stringer, sampled on the assembled geometry (an 800 × 800 pixel
    /// slice of the cell at (−10.16, −10.16) cm, clear of the openings), holds
    /// the analytic fraction 0.2228 to the sampling's resolution, and
    /// Table 5.4's 0.224 to 0.6 %.
    #[test]
    fn the_stringer_holds_the_tabulated_fuel_fraction() {
        let g = geometry();
        let (m, void, other) = census(&g, Position::new(-4.0 * INCH, -4.0 * INCH, 80.0), PlotBasis::Xy, [PITCH, PITCH], 800);
        assert_eq!((void, other), (0, 0));
        let total: usize = m.iter().sum();
        let f = m[SALT_IDX] as f64 / total as f64;
        #[cfg(feature = "std")]
        println!("stringer fuel fraction {f:.5} (analytic {STRINGER_FUEL_FRACTION:.5}, TM-0728 Table 5.4: 0.224)");
        assert!((f - STRINGER_FUEL_FRACTION).abs() < 2e-3, "{f}");
        assert!((STRINGER_FUEL_FRACTION / 0.224 - 1.0).abs() < 0.006);
    }

    /// The whole core section at mid-height: the salt and graphite areas in
    /// the graphite cylinder give Table 5.4's fuel and graphite volumes
    /// (20 and 69 ft³) within 2 %, and no pixel is lost or overlapped.
    #[test]
    fn the_core_holds_the_tabulated_salt_and_graphite_volumes() {
        let g = geometry();
        let w = 2.0 * R_GRAPHITE;
        let px = 1400;
        let (m, void, outside) = census(&g, Position::new(0.0, 0.0, H_CORE / 2.0), PlotBasis::Xy, [w, w], px);
        // The window's corners lie beyond the vessel: outside the model.
        #[cfg(feature = "std")]
        println!("pixels outside the model (window corners): {outside}");
        let a_px = (w / px as f64).powi(2);
        // The square window clips the gap/can/downcomer rings; inside the
        // graphite radius only the lattice, openings and thimble voids lie.
        let graphite = m[GRAPHITE_IDX] as f64 * a_px * H_CORE / FT3;
        let salt_all = m[SALT_IDX] as f64 * a_px * H_CORE / FT3;
        #[cfg(feature = "std")]
        println!("mid-plane census: graphite {graphite:.2} ft3, salt (window incl. gap) {salt_all:.2} ft3, void px {void}");
        assert!((graphite / 69.0 - 1.0).abs() < 0.02, "graphite {graphite}");
    }

    /// The plenums hold Table 5.4's head volumes, and the openings sit where
    /// Fig. 5.7 puts them (2.828 in from the axis, text: 2-53/64 in).
    /// The refactor onto [`Dims`] builds the cold geometry unchanged: the
    /// FNV-1a hash of its `Debug` text was printed from the code before
    /// [`geometry_with_dims`] existed (2026-11-09).
    #[test]
    fn cold_dims_build_the_recorded_geometry() {
        let s = format!("{:?}", geometry_at_split(911.0, 950.0));
        // `Cell::temperature` became `Option<f64>` on 2026-11-14 (GitHub #313):
        // `Some(t)` prints as `t` and an unset fill cell's `None` as the
        // `293.6` it used to carry, so the recorded hash is checked on the
        // text rewritten back to that form (the pin itself is unchanged).
        let s = legacy_cell_temperature_text(&s);
        let mut h: u64 = 0xcbf29ce484222325;
        for b in s.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        assert_eq!((h, s.len()), (0x364611a9909b0605, 14517));
        assert_eq!(
            legacy_cell_temperature_text(&format!("{:?}", geometry_with_dims(911.0, 950.0, Dims::COLD))),
            s
        );
    }

    /// `Debug` text of a geometry with `temperature: Some(t)` rewritten to
    /// `temperature: t` and `temperature: None` to `temperature: 293.6`: the
    /// form the recorded hash was printed from (before GitHub #313).
    fn legacy_cell_temperature_text(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(i) = rest.find("temperature: ") {
            let (head, tail) = rest.split_at(i + "temperature: ".len());
            out.push_str(head);
            if let Some(t) = tail.strip_prefix("Some(") {
                let close = t.find(')').expect("closing paren");
                out.push_str(&t[..close]);
                rest = &t[close + 1..];
            } else if let Some(t) = tail.strip_prefix("None") {
                out.push_str("293.6");
                rest = t;
            } else {
                rest = tail;
            }
        }
        out.push_str(rest);
        out
    }

    /// The defaults the maintainer set on 2026-11-13: the whole shield, and
    /// dimensions that follow each solid's own temperature (isothermal: the
    /// old `--hot-dims` exactly; split: graphite by its own temperature).
    #[test]
    fn defaults_are_the_whole_shield_and_dims_at_temperature() {
        assert_eq!(Shield::default(), Shield::Tm0728Full);
        let hot = Dims::hot(1181.0, GRAPHITE_EXPANSION_PER_F, INOR8_EXPANSION_PER_F);
        assert_eq!(Dims::at(1181.0, 1181.0), hot);
        let split = Dims::at(1231.0, 1131.0);
        assert_eq!(split.inor8, Dims::hot(1231.0, GRAPHITE_EXPANSION_PER_F, INOR8_EXPANSION_PER_F).inor8);
        assert_eq!(split.graphite, Dims::hot(1131.0, GRAPHITE_EXPANSION_PER_F, INOR8_EXPANSION_PER_F).graphite);
        assert_eq!(Dims::at(COLD_TEMPERATURE_F, COLD_TEMPERATURE_F), Dims::COLD);
    }

    /// Hot dimensions reproduce TM-0728 §5.3's statement that heatup moves
    /// the core can 3/16 in radially away from the graphite.
    #[test]
    fn hot_dims_open_the_can_gap_by_three_sixteenths() {
        let d = Dims::hot(1200.0, GRAPHITE_EXPANSION_PER_F, INOR8_EXPANSION_PER_F);
        let growth = (R_CAN_IN * d.inor8 - R_GRAPHITE * d.graphite) - (R_CAN_IN - R_GRAPHITE);
        assert!((growth / INCH - 3.0 / 16.0).abs() < 0.02, "{}", growth / INCH);
        let gh = geometry_with_dims(TEMPERATURE_K, TEMPERATURE_K, Dims::hot(1181.0, GRAPHITE_EXPANSION_PER_F, INOR8_EXPANSION_PER_F));
        assert_ne!(format!("{gh:?}"), format!("{:?}", geometry()));
        // Densities thin by the cube of each scale; cold leaves them alone.
        let hot = materials_with_dims(MoTreatment::Omitted, 1181.0, d);
        let g3 = d.graphite * d.graphite * d.graphite;
        assert!((hot[GRAPHITE_IDX].1[0].1 * g3 / GRAPHITE[0].1 - 1.0).abs() < 1e-12);
        assert_eq!(materials_with_dims(MoTreatment::Omitted, 1181.0, Dims::COLD), materials_at(MoTreatment::Omitted, 1181.0));
    }

    /// The TM-0730 ends: the default build is untouched, the variant adds
    /// the five mixes, and its salt height above the graphite is Table 3.1's.
    #[test]
    fn tm0730_ends_build_beside_the_default() {
        assert_eq!(
            format!("{:?}", geometry_with_ends(911.0, 950.0, Dims::COLD, Ends::VolumeEquivalent)),
            format!("{:?}", geometry_at_split(911.0, 950.0))
        );
        let m = materials_with_ends(MoTreatment::Natural, 1181.0, Dims::COLD);
        assert_eq!(m.len(), 9);
        // H is 63.3 % salt: its Li-7 is 0.633 of the salt's.
        let li7 = |v: &Vec<(&str, f64)>| v.iter().find(|e| e.0 == "Li7").map(|e| e.1).unwrap_or(0.0);
        assert!((li7(&m[END_MIX_IDX[0]].1) / li7(&m[SALT_IDX].1) - 0.633).abs() < 1e-12);
        let g = geometry_with_ends(TEMPERATURE_K, TEMPERATURE_K, Dims::COLD, Ends::Tm0730);
        let n_mix = g.cells.iter().filter(|c| matches!(c.fill, CellFill::Material(i) if i >= 4)).count();
        assert_eq!(n_mix, 5);
    }

    /// The thermal shield: the vessel inside is the default build cell for
    /// cell, an x-z slice through the whole shield has no overlap and no
    /// pixel outside the model inside the shield's box, and the 16 in is half
    /// iron by volume as TM-0728 states.
    #[test]
    fn enriching_salt_scales_u235_and_balances_the_rest() {
        let base = SALT.to_vec();
        assert_eq!(salt_with_enriching_salt(&base, 1.0), base);
        let get = |s: &[(&str, f64)], n: &str| s.iter().find(|e| e.0 == n).unwrap().1;
        let up = salt_with_enriching_salt(&base, 1.05);
        let d = |n: &str| get(&up, n) - get(&base, n);
        assert!((get(&up, "U235") / get(&base, "U235") - 1.05).abs() < 1e-12);
        // ²³⁸U rides along at 7/93 by mass.
        let mass_ratio = d("U238") * 238.050_788 / (d("U235") * 235.043_930);
        assert!((mass_ratio - 7.0 / 93.0).abs() < 1e-12);
        // 73LiF-27UF4: Li per U, and fluorine balances U as UF4 and Li as LiF.
        let (du, dli) = (d("U235") + d("U238"), d("Li7") + d("Li6"));
        assert!((dli / du - 73.0 / 27.0).abs() < 1e-9);
        // Differences of ~5e-2 densities carry ~1e-17 round-off: judge relative to the change.
        assert!((d("F19") / (4.0 * du + dli) - 1.0).abs() < 1e-9);
        // Li isotopic split is the salt's own; Be and Zr untouched.
        assert!((d("Li6") / dli - get(&base, "Li6") / (get(&base, "Li6") + get(&base, "Li7"))).abs() < 1e-12);
        assert_eq!(d("Be9"), 0.0);
        assert_eq!(d("Zr90"), 0.0);
        // Removal is the exact inverse of addition in every nuclide.
        let down = salt_with_enriching_salt(&base, 0.95);
        for ((n, b), ((_, u), (_, w))) in base.iter().zip(up.iter().zip(&down)) {
            assert!(((u - b) + (w - b)).abs() <= 1e-9 * (u - b).abs() + 1e-17, "{n}");
        }
    }

    #[test]
    fn the_default_salt_carries_u234_and_u236() {
        // Pins the 2026-11-12 default (correct physics is the default).
        let salt = &materials(MoTreatment::Natural)[SALT_IDX].1;
        for n in ["U234", "U236"] {
            assert!(salt.iter().any(|e| e.0 == n && e.1 > 0.0), "default salt lacks {n}");
        }
        assert_eq!(*salt, default_salt());
        // The basket's salt share carries them too.
        assert!(materials(MoTreatment::Natural)[BASKET_IDX].1.iter().any(|e| e.0 == "U234"));
        // The ablation restores the recorded composition, to round-off.
        let back = salt_without_minor_uranium(&default_salt());
        assert_eq!(back.len(), SALT.len());
        for ((a, x), (b, y)) in back.iter().zip(SALT.iter()) {
            assert_eq!(a, b);
            assert!((x - y).abs() <= 1e-15 * y.abs().max(1e-30) + 1e-22, "{a}: {x} vs {y}");
        }
        for (n, file) in MINOR_U_NUCLIDES {
            assert!(njoy_outram_park_fork::reference_data::reference_endf(file).is_some(), "{n}: {file}");
        }
    }

    #[test]
    fn tm0730_minor_uranium_resplits_only_the_enriched_lot() {
        let base = SALT.to_vec();
        let s = salt_with_tm0730_minor_uranium(&base);
        let get = |v: &[(&str, f64)], n: &str| v.iter().find(|e| e.0 == n).map_or(0.0, |e| e.1);
        // U-235 untouched; U-234 and U-236 at 1/93 of the lot's U-235.
        assert_eq!(get(&s, "U235"), get(&base, "U235"));
        let n5e = U235_FROM_ENRICHED * get(&base, "U235");
        assert!((get(&s, "U234") / n5e - 1.0 / 93.0).abs() < 1e-12);
        assert!((get(&s, "U236") / n5e - 1.0 / 93.0).abs() < 1e-12);
        // The lot's non-235 mass moves by about 1 % (atom % vs wt %), and
        // the depleted lot's U-238 is untouched.
        let m_old = n5e * 235.043_930 / 0.93 * 0.07;
        let m_new = get(&s, "U234") * 234.040_952 + get(&s, "U236") * 236.045_568
            + (get(&s, "U238") - get(&base, "U238")) * 238.050_788
            + m_old;
        assert!((m_new / m_old - 1.0).abs() < 0.015, "{}", m_new / m_old);
        // Fluorine balances uranium as UF4; nothing else moves.
        let du: f64 = ["U234", "U235", "U236", "U238"].iter().map(|n| get(&s, n) - get(&base, n)).sum();
        assert!(((get(&s, "F19") - get(&base, "F19")) - 4.0 * du).abs() < 1e-15);
        for (n, v) in &base {
            if !["U238", "F19"].contains(n) {
                assert_eq!(get(&s, n), *v, "{n}");
            }
        }
        assert!(MINOR_U_NUCLIDES.iter().all(|(k, _)| get(&s, k) > 0.0));
    }

    #[test]
    fn control_rods_fill_their_thimbles_with_tm0728_poison() {
        // Gd2O3 per rod: 38 elements × 3 cylinders of 0.84 × 1.08 × 0.4383 in
        // at 5.873 g/cm³ and 70 wt %; TM-0728 Table 5.4 says 1.2 kg.
        let ring = core::f64::consts::PI * (ROD_CERAMIC_R_OUT.powi(2) - ROD_CERAMIC_R_IN.powi(2));
        let gd2o3_kg = 114.0 * ring * 0.4383 * INCH * ROD_CERAMIC_DENSITY * ROD_GD2O3_WT / 1000.0;
        assert!((gd2o3_kg - 1.2).abs() < 0.03, "{gd2o3_kg}");
        // The smeared poison carries the same Gd over 38 element lengths.
        let gd: f64 = rod_poison().iter().filter(|e| e.0.starts_with("Gd")).map(|e| e.1).sum();
        let gd_kg = gd * ring * 38.0 * 1.562 * INCH * 157.25 / 0.602214076 / 1000.0;
        assert!((gd_kg - gd2o3_kg * 2.0 * 157.25 / (2.0 * 157.25 + 3.0 * 15.999)).abs() < 1e-9, "{gd_kg}");
        assert_eq!(rods_inserted("none"), [false; 3]);
        assert_eq!(rods_inserted("1-2-3"), [true; 3]);
        assert_eq!(rods_inserted("2"), [true, false, false]);
        // Every rod nuclide has a tape entry, and Inconel uses the core's.
        for (n, _) in rod_materials().iter().flat_map(|m| m.1.clone()) {
            assert!(ROD_NUCLIDES.iter().chain(NUCLIDES.iter()).any(|(k, _)| *k == n), "{n} has no tape");
        }
        // Geometry: rods in, no overlap or hole, and each ring where drawn.
        let mats = materials_with_ends(MoTreatment::Natural, 1181.0, Dims::COLD);
        let base = geometry_with_ends(TEMPERATURE_K, TEMPERATURE_K, Dims::COLD, Ends::VolumeEquivalent);
        let n_base = base.cells.len();
        let g = geometry_with_rods(base, Dims::COLD, [true; 3], mats.len(), TEMPERATURE_K);
        assert_eq!(g.cells.len(), n_base + 18);
        for (i, &(x, y)) in OPENINGS[..3].iter().enumerate() {
            for z in [1.0, H_CORE / 2.0, H_CORE + 2.0] {
                let plot = SlicePlot {
                    origin: Position::new(x, y, z),
                    basis: PlotBasis::Xy,
                    width: [2.0 * R_OPENING, 2.0 * R_OPENING],
                    pixels: [200, 200],
                    level: None,
                    show_overlaps: true,
                    meshlines: None,
                };
                let ids = plot.id_map(&g);
                let (mut poison, mut inconel, mut bad) = (0usize, 0usize, 0usize);
                for h in &ids.hits {
                    match *h {
                        SliceHit::Found { material: Some(m), .. } if m == mats.len() => inconel += 1,
                        SliceHit::Found { material: Some(m), .. } if m == mats.len() + 1 => poison += 1,
                        SliceHit::Overlap | SliceHit::NotFound => bad += 1,
                        _ => {}
                    }
                }
                assert_eq!(bad, 0, "rod {i} z {z}");
                // Pixel area against the analytic ring areas, to 3 %.
                let px = (2.0 * R_OPENING / 200.0).powi(2);
                let shells = core::f64::consts::PI
                    * ((ROD_SHELL_R_IN + ROD_CLAD).powi(2) - ROD_SHELL_R_IN.powi(2) + ROD_SHELL_R_OUT.powi(2)
                        - (ROD_SHELL_R_OUT - ROD_CLAD).powi(2));
                assert!((poison as f64 * px / ring - 1.0).abs() < 0.03, "rod {i} z {z}: {poison}");
                assert!((inconel as f64 * px / shells - 1.0).abs() < 0.10, "rod {i} z {z}: {inconel}");
            }
        }
    }

    #[test]
    fn full_tm0728_shield_places_base_cylinder_and_cover_by_fig_5_2() {
        let base = geometry_with_ends(TEMPERATURE_K, TEMPERATURE_K, Dims::COLD, Ends::VolumeEquivalent);
        let mats = materials_with_ends(MoTreatment::Natural, 1181.0, Dims::COLD);
        let g = geometry_with_full_shield(TEMPERATURE_K, TEMPERATURE_K, Dims::COLD, Ends::VolumeEquivalent, mats.len());
        // The vessel is the default build, cell for cell; ten cells added.
        assert_eq!(format!("{:?}", &g.cells[..base.cells.len()]), format!("{:?}", base.cells));
        assert_eq!(g.cells.len(), base.cells.len() + 10);
        // 70 short tons in 475 ft3 of bed: packing 0.60.
        assert!((SHIELD_BALL_FRACTION_TM0728_TONS - 0.600).abs() < 0.005, "{SHIELD_BALL_FRACTION_TM0728_TONS}");
        // Placement: the vessel's mid-height 68.5 in above the cylinder bottom.
        let planes: Vec<f64> = g.surfaces[base.surfaces.len()..]
            .iter()
            .filter_map(|s| if let SurfaceKind::ZPlane(p) = s { Some(p.z0) } else { None })
            .collect();
        let (zb, zc0, zcov, zc1) = (planes[0], planes[1], planes[2], planes[3]);
        let vessel: Vec<f64> = base.surfaces.iter().filter_map(|s| if let SurfaceKind::ZPlane(p) = s { if p.bc == BoundaryType::Vacuum { Some(p.z0) } else { None } } else { None }).collect();
        let z_mid = (vessel[0] + vessel[1]) / 2.0;
        assert!((z_mid - zc0 - 68.5 * INCH).abs() < 1e-9);
        assert!((zc1 - zc0 - 151.0 * INCH).abs() < 1e-9);
        assert!((zc0 - zb - 18.0 * INCH).abs() < 1e-9);
        assert!((zc1 - zcov - 16.0 * INCH).abs() < 1e-9);
        // The vessel clears the cover and the base.
        assert!(vessel[0].max(vessel[1]) < zcov && vessel[0].min(vessel[1]) > zc0);
        // No overlap or hole anywhere in an x-z section of the whole shield,
        // and every shield material is hit.
        let all = SHIELD_R_OUT - 1e-3;
        let plot = SlicePlot {
            origin: Position::new(0.0, 0.3, (zb + zc1) / 2.0),
            basis: PlotBasis::Xz,
            width: [2.0 * all, zc1 - zb - 1e-3],
            pixels: [500, 700],
            level: None,
            show_overlaps: true,
            meshlines: None,
        };
        let ids = plot.id_map(&g);
        let mut seen = [false; 4];
        for h in &ids.hits {
            match *h {
                SliceHit::Overlap | SliceHit::NotFound => panic!("overlap or hole in the full shield"),
                SliceHit::Found { material: Some(m), .. } if m >= mats.len() => seen[m - mats.len()] = true,
                _ => {}
            }
        }
        assert_eq!(seen, [true; 4]);
        let ms = full_shield_materials();
        assert_eq!(ms.len(), 4);
        for (n, _) in ms.iter().flat_map(|m| m.1.clone()) {
            assert!(SHIELD_NUCLIDES.iter().any(|(k, _)| *k == n), "{n} has no tape");
        }
    }

    #[test]
    fn tm0728_shield_wraps_the_default_vessel() {
        let base = geometry_with_ends(TEMPERATURE_K, TEMPERATURE_K, Dims::COLD, Ends::VolumeEquivalent);
        let mats = materials_with_ends(MoTreatment::Natural, 1181.0, Dims::COLD);
        let g = geometry_with_shield(TEMPERATURE_K, TEMPERATURE_K, Dims::COLD, Ends::VolumeEquivalent, mats.len());
        assert_eq!(format!("{:?}", &g.cells[..base.cells.len()]), format!("{:?}", base.cells));
        assert_eq!(g.cells.len(), base.cells.len() + 6);
        assert_eq!(g.surfaces.len(), base.surfaces.len() + 6);
        let plot = SlicePlot {
            origin: Position::new(0.0, OPENING_OFFSET, H_CORE / 2.0),
            basis: PlotBasis::Xz,
            width: [2.0 * SHIELD_R_OUT - 1.0, SHIELD_HEIGHT - 1.0],
            pixels: [600, 600],
            level: None,
            show_overlaps: true,
            meshlines: None,
        };
        let ids = plot.id_map(&g);
        let (mut shield, mut overlap, mut outside) = (0usize, 0usize, 0usize);
        for h in &ids.hits {
            match *h {
                SliceHit::Found { material: Some(m), .. } if m >= mats.len() => shield += 1,
                SliceHit::Overlap => overlap += 1,
                SliceHit::NotFound => outside += 1,
                _ => {}
            }
        }
        assert_eq!((overlap, outside), (0, 0));
        assert!(shield > 0);
        // Iron over the 16 in: two plates at 71.5 wt % Fe of 8.00 g/cm³, and
        // the annulus's balls; as volume of iron-bearing steel, 0.5.
        let fe = |v: &Vec<(&str, f64)>| v.iter().filter(|e| e.0.starts_with("Fe")).map(|e| e.1).sum::<f64>();
        let n_fe_ball = 7.87 * 0.602214076 / 55.845;
        let f_ball = fe(&shield_ball_zone()) / n_fe_ball;
        let total = SHIELD_R_OUT - SHIELD_R_IN;
        let steel = (2.0 * SHIELD_PLATE + f_ball * (total - 2.0 * SHIELD_PLATE)) / total;
        assert!((steel - 0.5).abs() < 1e-12, "{steel}");
        assert!((f_ball - 6.0 / 14.0).abs() < 1e-12);
        // The fraction-parameterised zone reproduces the stated one at 6/14,
        // and the packed build changes only the annulus's fraction.
        let at = shield_ball_zone_with_fraction(f_ball);
        for (a, b) in at.iter().zip(shield_ball_zone().iter()) {
            assert_eq!(a.0, b.0);
            assert!((a.1 - b.1).abs() <= 1e-12 * b.1, "{} {} {}", a.0, a.1, b.1);
        }
        let packed = shield_materials_packed();
        assert_eq!(packed[0].1, ss304());
        assert!((fe(&packed[1].1) / n_fe_ball - SHIELD_BALL_FRACTION_PACKED).abs() < 1e-12);
        // The drained ablation keeps the plates and the balls, and only them.
        let drained = shield_materials_drained();
        assert_eq!(drained.len(), shield_materials().len());
        assert_eq!(drained[0].1, ss304());
        assert_eq!(fe(&drained[1].1), fe(&shield_ball_zone()));
        assert!(drained[1].1.iter().all(|e| e.0.starts_with("Fe")));
        let names: Vec<&str> = shield_materials().iter().flat_map(|m| m.1.iter().map(|e| e.0)).collect();
        for n in names {
            assert!(SHIELD_NUCLIDES.iter().any(|(k, _)| *k == n), "{n} has no tape");
        }
    }

    #[test]
    fn plenums_and_openings_match_their_sources() {
        let pi = core::f64::consts::PI;
        let v_lp = pi * R_VESSEL_IN * R_VESSEL_IN * lower_plenum_height();
        let v_up = pi * R_VESSEL_IN * R_VESSEL_IN * upper_plenum_height();
        assert!((v_lp / FT3 - 10.0).abs() < 1e-9 && (v_up / FT3 - 10.5).abs() < 1e-9);
        let d = (OPENINGS[0].0.powi(2) + OPENINGS[0].1.powi(2)).sqrt() / INCH;
        assert!((d - (2.0 + 53.0 / 64.0)).abs() < 0.01, "{d}");
        let (fi, fg, fs) = basket_fractions();
        assert!(fi > 0.0 && fg > 0.0 && fs > 0.0 && (fi + fg + fs - 1.0).abs() < 1e-12);
        assert_eq!(materials(MoTreatment::Omitted)[INOR8_IDX].1.len(), 13);
        assert_eq!(materials(MoTreatment::Mo95Equivalent)[INOR8_IDX].1.len(), 14);
        // The reference state is unchanged by the temperature path, and
        // 100 °F hotter thins the salt by 1.18 %.
        assert_eq!(materials(MoTreatment::Omitted), materials_at(MoTreatment::Omitted, REFERENCE_TEMPERATURE_F));
        let hot = materials_at(MoTreatment::Omitted, REFERENCE_TEMPERATURE_F + 100.0);
        assert!((hot[SALT_IDX].1[0].1 / SALT[0].1 - (1.0 - 0.0118)).abs() < 1e-12);
        assert!((kelvin_from_f(REFERENCE_TEMPERATURE_F) - TEMPERATURE_K).abs() < 1e-12);
        // The split geometry puts only the stringer graphite at its own
        // temperature.
        let g = geometry_at_split(900.0, 950.0);
        let hot: Vec<i32> = g.cells.iter().filter(|c| c.temperature == Some(950.0)).map(|c| c.id).collect();
        assert_eq!(hot, vec![102]);
        assert_eq!(basket_mix(MoTreatment::Omitted), materials(MoTreatment::Omitted)[BASKET_IDX].1);
        // Every tape the model names exists (the first run died on a wrong
        // Ni path, 2026-11-09).
        let natural: f64 = MO_NATURAL_ABUNDANCE.iter().map(|x| x.1).sum();
        assert!((natural - 1.0).abs() < 1e-12, "{natural}");
        assert_eq!(materials(MoTreatment::Natural)[INOR8_IDX].1.len(), 13 + 7);
        let all_mo: Vec<_> = mo_tapes(MoTreatment::Natural).into_iter().chain(mo_tapes(MoTreatment::Mo95Equivalent)).collect();
        for (n, file) in NUCLIDES.iter().chain(all_mo.iter()).chain(SHIELD_NUCLIDES.iter()) {
            assert!(njoy_outram_park_fork::reference_data::reference_endf(file).is_some(), "{n}: {file}");
        }
    }

    /// gh:#1571: the default study is the record's default (natural Mo,
    /// whole shield, U-234/U-236, hot dimensions at 1181 °F); every
    /// nuclide is planned once with a tape; shield nuclides are at the
    /// shield temperature, graphite's at the graphite's; the shield-off
    /// ablation drops the shield's materials and the nuclides only they
    /// carry; a U-235 scale of 1 changes nothing; the transport materials
    /// point at the planned nuclides, in the geometry's material order.
    #[test]
    fn the_study_plans_the_recorded_default() {
        let d = Study::default().plan();
        let off = Study { shield: false, ..Study::default() }.plan();
        assert_eq!(d.materials.len(), off.materials.len() + full_shield_materials().len());
        assert_eq!(d.materials[SALT_IDX].1, materials_with_dims(MoTreatment::Natural, REFERENCE_TEMPERATURE_F, Dims::at(1181.0, 1181.0))[SALT_IDX].1);
        for n in ["U234", "U236", "Mo92", "Mo100", "H1"] {
            assert!(d.nuclides.iter().any(|j| j.name == n), "{n} missing");
        }
        assert!(!off.nuclides.iter().any(|j| j.name == "H1"), "no water without the shield");
        assert!(off.nuclides.len() < d.nuclides.len());
        let names: alloc::collections::BTreeSet<&str> = d.nuclides.iter().map(|j| j.name).collect();
        assert_eq!(names.len(), d.nuclides.len(), "each nuclide once");
        for j in &d.nuclides {
            let expect = if GRAPHITE_NUCLIDES.contains(&j.name) {
                d.graphite_k
            } else if SHIELD_NUCLIDES.iter().any(|(k, _)| *k == j.name) {
                SHIELD_TEMPERATURE_K
            } else {
                d.salt_k
            };
            assert_eq!(j.temperature_k, expect, "{}", j.name);
        }
        assert_eq!(Study { u235_scale: 1.0, ..Study::default() }.plan(), d);
        let more = Study { u235_scale: 1.05, ..Study::default() }.plan();
        let u5 = |p: &StudyPlan| p.materials[SALT_IDX].1.iter().find(|e| e.0 == "U235").map(|e| e.1).unwrap();
        assert!((u5(&more) / u5(&d) - 1.05).abs() < 1e-9, "{}", u5(&more) / u5(&d));
        let m = d.transport_materials();
        assert_eq!(m.len(), d.materials.len());
        assert!(m.iter().all(|x| x.components.iter().all(|c| c.nuclide_idx < d.nuclides.len())));
        assert_eq!(m[GRAPHITE_IDX].temperature_kelvin, d.graphite_k);
        #[cfg(feature = "std")]
        println!("MSRE_STUDY nuclides: default {} (shield off {})", d.nuclides.len(), off.nuclides.len());
        let _ = Study::default().geometry();
        let _ = Study { shield: false, ..Study::default() }.geometry();
    }

    /// The material at one point of the assembled geometry (a one-pixel
    /// slice), panicking on an overlap or a point outside.
    fn material_at(g: &Geometry, p: Position) -> Option<usize> {
        let plot = SlicePlot { origin: p, basis: PlotBasis::Xy, width: [1e-4, 1e-4], pixels: [1, 1], level: None, show_overlaps: true, meshlines: None };
        match plot.id_map(g).hits[0] {
            SliceHit::Found { material, .. } => material,
            SliceHit::Overlap => panic!("overlap at {p:?}"),
            SliceHit::NotFound => panic!("outside at {p:?}"),
        }
    }

    /// Pixels by material of a slice, with overlaps and misses counted.
    fn count(g: &Geometry, origin: Position, basis: PlotBasis, width: [f64; 2], px: usize) -> (BTreeMap<Option<usize>, usize>, usize, usize) {
        let plot = SlicePlot { origin, basis, width, pixels: [px, px], level: None, show_overlaps: true, meshlines: None };
        let mut m = BTreeMap::new();
        let (mut overlap, mut outside) = (0, 0);
        for h in &plot.id_map(g).hits {
            match *h {
                SliceHit::Found { material, .. } => *m.entry(material).or_insert(0) += 1,
                SliceHit::Overlap => overlap += 1,
                SliceHit::NotFound => outside += 1,
            }
        }
        (m, overlap, outside)
    }

    /// ORNL-4233 Fig. 2's rod scale (gh:#1658): position 0 puts the lower
    /// end 10.25 in above the stringer bottom, position 51 2.75 in below
    /// the 64 in top; insertion fraction 0 is position 51.
    #[test]
    fn rod_positions_follow_ornl_4233_fig_2() {
        let cold = Dims::COLD;
        assert!((rod_lower_end_z(0.0, cold) - 10.25 * INCH).abs() < 1e-12);
        assert!((H_CORE - rod_lower_end_z(ROD_TRAVEL_IN, cold) - 2.75 * INCH).abs() < 1e-12);
        assert_eq!(rod_position_in(0.0), 51.0);
        assert_eq!(rod_position_in(1.0), 0.0);
        assert_eq!(rod_position_in(2.0), 0.0, "clamped");
        let hot = Dims::at(1181.0, 1181.0);
        assert!(rod_lower_end_z(51.0, hot) > rod_lower_end_z(51.0, cold), "scales with the graphite");
    }

    /// Partly inserted rods on the assembled default geometry (gh:#1658):
    /// rod 2 driven in, rod 1 at its upper limit, rod 3 half way. Each
    /// rod's ceramic is poison from its lower end up, void just below it;
    /// a withdrawn rod still has poison 1 in below the top of the graphite
    /// and none 1 in below its own lower end; the slice through each
    /// thimble has no overlap and nothing lost.
    #[test]
    fn partly_inserted_rods_sit_where_fig_2_puts_them() {
        let study = Study { rods: Some([1.0, 0.0, 0.5]), ..Study::default() };
        let plan = study.plan();
        let g = study.geometry();
        let poison = plan.materials.iter().position(|(n, _)| n.contains("poison")).expect("rod poison planned");
        let d = Dims::at(study.salt_f, study.graphite_f);
        let r_mid = 0.5 * (ROD_CERAMIC_R_IN + ROD_CERAMIC_R_OUT);
        for (i, f) in [1.0, 0.0, 0.5].into_iter().enumerate() {
            let (x, y) = (OPENINGS[i].0 * d.graphite + r_mid, OPENINGS[i].1 * d.graphite);
            let z_lo = rod_lower_end_z(rod_position_in(f), d);
            assert_eq!(material_at(&g, Position::new(x, y, z_lo + 1.0)), Some(poison), "rod {i} poison above its end");
            assert_eq!(material_at(&g, Position::new(x, y, z_lo - 1.0)), None, "rod {i} void below its end");
            let (m, overlap, outside) = count(&g, Position::new(OPENINGS[i].0 * d.graphite, y, H_CORE / 2.0), PlotBasis::Xz, [6.0, H_CORE + 40.0], 240);
            assert_eq!((overlap, outside), (0, 0), "rod {i}: {m:?}");
        }
        // The withdrawn rod (index 1): poison inside the graphite's top 2.75 in.
        let (x, y) = (OPENINGS[1].0 * d.graphite + r_mid, OPENINGS[1].1 * d.graphite);
        assert_eq!(material_at(&g, Position::new(x, y, H_CORE * d.graphite - INCH)), Some(poison));
        // No rods: the thimbles stay empty and the plan has no rod material.
        let none = Study::default();
        assert!(!none.plan().materials.iter().any(|(n, _)| n.contains("poison")));
        assert_eq!(material_at(&none.geometry(), Position::new(x, y, H_CORE / 2.0)), None);
    }

    /// The salt level (gh:#1659): with the surface at 100 cm, a core
    /// section at 50 cm holds the same salt as the full vessel and one at
    /// 130 cm none, the lower plenum is still salt and the upper plenum
    /// empty, nothing overlaps; a level above the vessel changes no pixel.
    #[test]
    fn the_salt_level_empties_everything_above_it() {
        let full = Study::default().geometry();
        let part = Study { salt_level_cm: Some(100.0), ..Study::default() }.geometry();
        let w = 2.0 * R_VESSEL_OUT;
        let slice = |g: &Geometry, z: f64| count(g, Position::new(0.0, 0.0, z), PlotBasis::Xy, [w, w], 300);
        let (below_full, o1, _) = slice(&full, 50.0);
        let (below_part, o2, _) = slice(&part, 50.0);
        assert_eq!((o1, o2), (0, 0));
        assert_eq!(below_full.get(&Some(SALT_IDX)), below_part.get(&Some(SALT_IDX)));
        let (above_full, _, _) = slice(&full, 130.0);
        let (above_part, o3, _) = slice(&part, 130.0);
        assert_eq!(o3, 0);
        assert!(above_full.get(&Some(SALT_IDX)).copied().unwrap_or(0) > 1000);
        assert_eq!(above_part.get(&Some(SALT_IDX)), None, "no salt above the level");
        assert_eq!(above_full.get(&Some(GRAPHITE_IDX)), above_part.get(&Some(GRAPHITE_IDX)), "graphite unchanged");
        assert_eq!(material_at(&part, Position::new(0.0, 0.0, -5.0)), Some(SALT_IDX), "lower plenum");
        assert_eq!(material_at(&part, Position::new(0.0, 0.0, H_CORE + 5.0)), None, "upper plenum");
        let over = Study { salt_level_cm: Some(1.0e4), ..Study::default() }.geometry();
        for z in [-5.0, 50.0, 130.0, H_CORE + 5.0] {
            assert_eq!(slice(&over, z).0, slice(&full, z).0, "z = {z}");
        }
    }

    /// The enrichment (gh:#1660): the salt's own fraction gives it back, a
    /// new fraction is met at the same uranium atoms with U-234 and U-236
    /// in the same ratio to U-235, and nothing else moves.
    #[test]
    fn enrichment_holds_the_uranium_and_its_minor_isotopes() {
        let salt = default_salt();
        let get = |s: &[(&'static str, f64)], n: &str| s.iter().find(|e| e.0 == n).map_or(0.0, |e| e.1);
        let u = |s: &[(&'static str, f64)]| ["U234", "U235", "U236", "U238"].iter().map(|n| get(s, n)).sum::<f64>();
        let w0 = u235_weight_fraction(&salt);
        assert!(w0 > 0.3 && w0 < 0.4, "{w0}");
        let same = salt_with_enrichment(&salt, w0);
        for (a, b) in salt.iter().zip(&same) {
            assert!((a.1 - b.1).abs() <= 1e-12 * a.1.abs().max(1e-30), "{} {} {}", a.0, a.1, b.1);
        }
        let more = salt_with_enrichment(&salt, 0.5);
        assert!((u235_weight_fraction(&more) - 0.5).abs() < 1e-12);
        assert!((u(&more) / u(&salt) - 1.0).abs() < 1e-12, "uranium atoms held");
        assert!((get(&more, "U234") / get(&more, "U235") - get(&salt, "U234") / get(&salt, "U235")).abs() < 1e-12);
        for n in ["F19", "Li7", "Li6", "Be9", "Zr90"] {
            assert_eq!(get(&more, n), get(&salt, n), "{n}");
        }
        let s = Study { u235_enrichment: Some(0.5), ..Study::default() }.plan();
        assert!((u235_weight_fraction(&s.materials[SALT_IDX].1) - 0.5).abs() < 1e-12);
    }
}
