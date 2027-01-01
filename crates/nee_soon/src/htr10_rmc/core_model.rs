// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors

//! **Assembled HTR-10 core geometry** — `bn:op-867c.14`, gh #214.
//!
//! Puts together the pieces gated separately elsewhere: the hex-prism bed
//! ([`super::bed`]), the reflector ([`super::reflector`]), the TRISO array
//! (`outram_mc_libs::pebble_beds::sphere_packing::cubic_array_in_ball`) and
//! hybrid delta/surface tracking (`outram_mc_libs` `TrackingMethod`).
//!
//! # Parameterised by SIZE, deliberately
//!
//! The full core is ~24,000 hex tiles with a nested TRISO lattice in each
//! fuelled one. The largest lattice ever built in this crate before today was
//! **37 tiles**, so full scale is ~650x beyond anything exercised, and the
//! runtime, the memory and whether depth-3 transport holds up there are all
//! unmeasured.
//!
//! Building it only at full size would be one all-or-nothing attempt. Taking
//! `n_rings` and `n_axial` as parameters makes the measurement incremental and
//! lets the cost be extrapolated rather than guessed — which is what
//! `op-867c.14` actually asks for.
//!
//! # What this is NOT
//!
//! ~~Not yet a benchmark model. The pebbles here carry a **homogenised** fuel
//! sphere rather than an explicit TRISO lattice, so the double heterogeneity is
//! absent and `k` from this is not comparable to the paper. That is deliberate:
//! this exists to measure the cost of the BED, which is the part at unprecedented
//! scale. The TRISO nesting multiplies on top and is priced separately.~~
//! **CORRECTED 2026-10-01 (gh:#428):** that described [`assemble`], which is
//! withdrawn and panics (its one-ball tile cuts pebbles). The production path
//! is [`assemble_explicit_triso`]: an explicit TRISO lattice in every fuel
//! pebble, Şeker & Çolak (2003)'s 13-ball bed (every ball whole, gh:#472), the
//! explicit TECDOC-1382 reflector (PR #327) and the withdrawn rods. It is the
//! model compared against RMC. It is still AI-drafted and awaiting human
//! review, so its results are tentative (see the parent module docs).

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use petir::mathf::RealMath;
use outram_mc_libs::geometry::cell::SurfaceToken;
use outram_mc_libs::geometry::geometry::{Geometry, GeometryPath};
use outram_mc_libs::geometry::lattice::Lattice;
use outram_mc_libs::geometry::position::{Direction, Position};
use outram_mc_libs::material::material::Material;
use outram_mc_libs::outrammc::{self as openmc, cm_exact};

use super::bed::{
    hex_ring, DischargeTube, FuelAssignment, HexBedCell, PebbleBed, SekerBed,
    SekerCell, TwoBallBed,
};
use super::core_design::Htr10CoreDesign;
use super::core_shell::{CoreFrame, CoreShell};
use super::csg::Slots;
use outram_mc_libs::outrammc::hex_levels;

/// Material slots the assembled geometry expects, in order.
///
/// The first five mirror `DhUniverse::pebble`'s TRISO layer order so
/// `pebble_beds::htr10::fuel_pebble_materials` can be used directly.
/// Pebble-bed filling fraction stated by Li, Yu & Wei (2014) for the HTR-10
/// core — the fraction of bed volume occupied by pebbles. Sets the fuel per
/// unit volume. ~~so the assembled geometry is solved to realise it~~
/// ~~**CORRECTED 2026-09-25:** [`assemble_explicit_triso`] realises it by
/// construction (the paper's two-ball cell, [`HexBedCell::from_paper`], whose
/// pitch is derived from it); only [`assemble`] still solves its pitch for it.~~
/// **CORRECTED 2026-10-01 (gh:#428):** neither builder uses it for the bed any
/// more. [`assemble`] is withdrawn, and [`assemble_explicit_triso`] builds
/// Şeker's 13-ball cell, which is not built to a filling fraction (its
/// interior is 0.6448; whole-ball rejection at the wall brings the bed to
/// about 0.60). This constant still sets the discharge-tube smear
/// (`mat::HOMOG_DUMMY`), which is only the `OUTRAM_HTR10_HOMOG_TUBE` ablation,
/// ~~which since the two-ball cell agrees with the bed it homogenises (sampled
/// 0.6096-0.6097)~~ and it is the stated value the geometry closures compare
/// against.
pub const PAPER_FILLING_FRACTION: f64 = 0.61;

/// HTR-10 active core radius \[cm\] — 180 cm diameter (IAEA-TECDOC-1382).
/// The bed cylinder is built at this radius and the hex lattice is sized to
/// tile it completely.
pub const HTR10_CORE_RADIUS_CM: f64 = 90.0;

/// Outer radius \[cm\] of the graphite reflector, where the boronated carbon
/// bricks begin — Terry et al. (2005) Fig. 2, via
/// `kovan-literature/derived/terry2005-htr10-rz-zone-geometry.md`.
pub const HTR10_GRAPHITE_OUTER_CM: f64 = 167.793;

/// Inner radius \[cm\] of the cold coolant flow annulus — Terry (2005) Fig. 2,
/// independently corroborated as channel r 144.6 − diameter 8.0 / 2.
pub const HTR10_COOLANT_INNER_CM: f64 = 140.6;

/// Outer radius \[cm\] of the cold coolant flow annulus (144.6 + 8.0 / 2).
pub const HTR10_COOLANT_OUTER_CM: f64 = 148.6;

/// Total height \[cm\] of the **core cavity**, conus top to cavity top.
///
/// Terry (2005) Fig. 2 / IAEA-TECDOC-1382: `z = 130.0` to `351.818`. This is
/// **fixed geometry** — it does not depend on how much fuel is loaded.
pub const HTR10_CORE_CAVITY_CM: f64 = 221.818;

/// Void height \[cm\] above a bed of `bed_full_height` cm.
///
/// # There is only one treatment, and this is it
///
/// The core cavity is **fixed hardware** ([`HTR10_CORE_CAVITY_CM`], Terry 2005
/// Fig. 2: `z = 130.0` to `351.818`). It does not grow when fuel is added — it
/// is the *void above the bed* that shrinks. So the void is simply whatever
/// the bed does not occupy.
///
/// ## What was here before, and why it is gone
///
/// ~~The model applied a constant 98.758 cm of void at every loading, behind
/// an `OUTRAM_HTR10_FIXED_CAVITY=1` opt-in, "so no committed result moves
/// silently".~~ **REMOVED 2026-09-24 (maintainer direction).** That constant
/// is the void at **one** loading — ~~the benchmark's~~ the **experimental**
/// first-criticality loading of 123.06 cm (CORRECTED 2026-10-01, gh:#428:
/// IAEA-TECDOC-1382 p. 251, 16 890 balls in 15 °C air with as-built materials;
/// RMC's tabulated benchmark row is 123.576 cm), where
/// `221.818 - 123.06 = 98.758` — and applying it everywhere silently grows the
/// whole cavity with the bed.
///
/// It was wrong in a known direction away from that point: at lower loading
/// the model had too little void, so reflector graphite sat where the reactor
/// has helium and `k` read HIGH; at higher loading it had too much void and
/// `k` read LOW. Measured 2026-09-18 across four loadings (dk vs RMC,
/// height-matched): `-54` at 102.9 cm, `-1259` at 122.5 cm, `-2194` at
/// 147.0 cm, `-1640` at 171.5 cm — exactly that signature. **The -54 pcm
/// agreement at 102.9 cm was two errors cancelling, not correctness.**
///
/// Keeping the correct treatment behind an opt-in meant nobody passed it and a
/// loading sweep could be run incoherently with nothing to catch it (gh:#292);
/// it also violated the workspace rule that correct physics is the default and
/// an ablation must be the explicit act. Both the flag and the constant are
/// now deleted, so every caller gets the fixed cavity with no way to opt out.
///
/// **This changes results measured under the old default.** Any recorded
/// number that did not set `OUTRAM_HTR10_FIXED_CAVITY=1` was computed with the
/// constant void and must be re-measured before it is quoted again; the shift
/// is ~zero at the benchmark loading and grows with distance from it.
#[must_use]
pub fn cavity_above_bed(bed_full_height_cm: f64) -> f64 {
    (HTR10_CORE_CAVITY_CM - bed_full_height_cm).max(0.0)
}

/// Axial reflector thickness \[cm\] beyond the core cavity / bed.
///
/// The full benchmark model is 610 cm tall (Terry 2005, corroborated against
/// Table 2), with the core cavity ending 130 cm below the model top — so there
/// is ~130 cm of graphite above the cavity, not the ~1 cm an unextended
/// `bed_half_height + 100` leaves once the cavity is carved out of it.
pub const HTR10_AXIAL_REFLECTOR_CM: f64 = 130.0;

/// Bottom reflector thickness \[cm\] below the conus floor.
///
/// Terry (2005) Fig. 2: the conus ends at `z = 388.764` and the model at
/// `z = 610.0`, so **221.236 cm, fixed** -- it does not depend on the loading.
///
/// ## What was here before, and why it is gone
///
/// ~~The outer box was symmetric: its bottom plane was the mirror of the top,
/// `-(bed_half_height + cavity + 130)`.~~ **REMOVED 2026-09-25.** Because the
/// origin is the bed's MID-HEIGHT, the mirrored bottom rode up with the bed, so
/// the bottom reflector was `314.872 - bed_height` cm: 216.9 cm at the lowest
/// loading (97.98 cm), 192.4 cm at the benchmark (122.47 cm), **114.0 cm** at
/// the tallest (200.86 cm) -- up to 107 cm thinner than the reactor's, by an
/// amount that grew with the bed, and a model 581 cm tall rather than 610. Same
/// failure class as the constant-cavity void: a loading-dependent geometry
/// error hidden by a construction that is exact at one point. Every result
/// computed before this change used the mirrored bottom.
pub const HTR10_BOTTOM_REFLECTOR_CM: f64 = 610.0 - 388.764;

/// Full axial extent \[cm\] of the benchmark model, Terry (2005) Fig. 2
/// (`z = 0` to `610`): top reflector + core cavity + conus + bottom reflector.
pub const HTR10_MODEL_HEIGHT_CM: f64 = 610.0;

/// Height \[cm\] of the **conus** — the sloping bottom of the pebble bed,
/// tapering from the core radius to the discharge tube.
///
/// Terry (2005) Fig. 2: z = 351.818 (conus top, "zero core height") to
/// z = 388.764, corroborated against ~~TECDOC-1382 Table 2's~~ **Terry (2005)
/// Table 2's** stated 36.946 (CORRECTED 2026-10-01, gh:#428: the TECDOC text
/// carries no 36.946; checked by search of its chapter 4 text. Whether its
/// Fig. 4.10 labels give it is Not re-checked: the figure has no text layer).
/// ~~**It is full of pebbles**, so omitting it omits fuel.~~ **CORRECTED
/// 2026-10-01 (gh:#428):** it is full of **dummy** pebbles only, so omitting it
/// omits graphite, not fuel: TECDOC-1382 p. 235 (*"dummy balls ... will be
/// firstly placed into the discharge tube and the bottom conus region"*),
/// Şeker & Çolak (2003) p. 267, and the code (the conus balls are all dummy,
/// `tests::the_built_bed_is_57_percent_fuel_balls_and_the_conus_none`).
pub const HTR10_CONUS_HEIGHT_CM: f64 = 36.946;

/// Fuel-discharge-tube radius \[cm\] — the conus's lower radius.
pub const HTR10_DISCHARGE_TUBE_RADIUS_CM: f64 = 25.0;

/// Outer radius \[cm\] of the boronated carbon bricks = reflector outer
/// boundary (380 cm diameter / 2).
pub const HTR10_REFLECTOR_OUTER_CM: f64 = 190.0;

/// Inner radius \[cm\] of the side-reflector band carrying the control-rod
/// borings — Terry (2005) Fig. 2, corroborated as channel r 102.1 − 13/2.
pub const HTR10_CONTROL_ROD_INNER_CM: f64 = 95.6;

/// Outer radius \[cm\] of that band (102.1 + 13/2).
pub const HTR10_CONTROL_ROD_OUTER_CM: f64 = 108.6;

/// Carbon atom density \[atoms/b·cm\] of the **bored** side-reflector band.
///
/// IAEA-TECDOC-1382 Table 4-3 zones 31–40 — ten consecutive zones sharing one
/// reduced density, which is what a homogenised boring region looks like.
/// Against zone 22's 8.82418e-2 this is **28.1 % less carbon**.
///
/// Modelling that band as solid zone-22 graphite (as this did) over-reflects
/// and over-moderates in the reflector band *nearest the core*, which is the
/// highest-leverage place in the whole reflector to get wrong.
///
/// **Not placed by [`assemble_explicit_triso`] since 2026-09-25** (noted
/// 2026-10-01, gh:#428): the borings are explicit there, so this smear only
/// fills the unused `mat::BORED_GRAPHITE` slot and is read by the
/// `htr10_deterministic_vs_mc` and `htr10_mgxs_genfoam` examples. It duplicates zones 31-40 of
/// [`super::reflector::zone_composition`] (they agree today; a drift risk).
pub const HTR10_BORED_CARBON: f64 = 0.634459E-01;

/// Natural-boron atom density \[atoms/b·cm\] of the same zones 31–40.
pub const HTR10_BORED_BORON: f64 = 0.340640E-06;

pub mod mat {
    /// TRISO UO2 kernel.
    pub const KERNEL: usize = 0;
    /// Buffer PyC.
    pub const BUFFER: usize = 1;
    /// Inner PyC.
    pub const IPYC: usize = 2;
    /// SiC.
    pub const SIC: usize = 3;
    /// Outer PyC.
    pub const OPYC: usize = 4;
    /// Matrix graphite inside the fuel zone, and the pebble shell.
    pub const GRAPHITE: usize = 5;
    /// The coolant: between pebbles, in the core cavity, the empty channels
    /// and between the discharge-tube balls. Natural helium (ideal gas at
    /// 300.15 K and 101.33 kPa) since 2026-10-01 (gh:#426); until then an empty
    /// material, i.e. exact vacuum, which is now the
    /// `OUTRAM_HTR10_VACUUM_COOLANT` ablation (`htr10_rmc::data::Coolant`).
    pub const HELIUM: usize = 6;
    /// Reflector graphite (TECDOC Table 4-3).
    pub const REFLECTOR: usize = 7;
    /// Boronated carbon brick — the outermost reflector annulus.
    pub const BORONATED: usize = 8;
    /// Side-reflector graphite homogenised with its control-rod borings
    /// (TECDOC zones 31–40): 28 % less carbon than solid zone-22 graphite.
    ///
    /// **No longer placed by [`super::assemble_explicit_triso`] (2026-09-25).**
    /// The borings are explicit geometry there (`super::super::reflector_geometry`),
    /// and the smeared band and its `OUTRAM_HTR10_BORINGS` knob are gone. The
    /// slot is kept so every index after it stays put.
    pub const BORED_GRAPHITE: usize = 9;
    /// **Homogenised dummy pebbles** — pebble graphite at the bed's filling
    /// fraction.
    ///
    /// ~~What the discharge tube actually contains.~~ **CORRECTED 2026-09-25:**
    /// the tube contains whole graphite balls, and since then
    /// [`super::assemble_explicit_triso`] places them explicitly (Li, Yu & Wei
    /// 2014, following Şeker & Çolak 2003 p.267: *"The cone region and
    /// discharge tube are formed by only graphite balls"*, arranged in
    /// hexagonal geometry, and balls intersecting the cone or tube surface are
    /// rejected). This smear is only the `OUTRAM_HTR10_HOMOG_TUBE`
    /// ablation now.
    pub const HOMOG_DUMMY: usize = 10;
    /// Homogenised fuel zone, used only by [`super::assemble`] (withdrawn
    /// 2026-10-01; it panics).
    pub const FUEL: usize = KERNEL;

    /// First slot of the IAEA-TECDOC-1382 Table 4-3 zone materials that keep a
    /// composition of their own in the Monte Carlo model.
    pub const ZONE_TABLE_FIRST: usize = 11;

    /// Table 4-3 zones that keep a composition of their own once the borings
    /// are explicit, in slot order from [`ZONE_TABLE_FIRST`], with the factor
    /// TECDOC p. 242 applies to each (1.0 = the table value unchanged).
    ///
    /// Which zones, and the factors, are p. 242's: zones 29 and 42 are
    /// multiplied by 1.29978 and zone 60 by 1.16051, which puts back exactly
    /// the boring void those zones had homogenised (see
    /// `kovan-literature/derived/tecdoc1382-htr10-mc-borings-and-zone-map.md`,
    /// § 3). Zone 18 is the plain carbon brick; zones 51 and 68 share zone 24's
    /// row of the table and use its slot.
    ///
    /// Zones 0-4, 8-16, 19-21, 48 and 57 are **homogenised by the source**:
    /// it gives no geometry for what is inside them (the cold helium chamber,
    /// the hot-gas borings under the conus, the bottom structures). They are
    /// explicit regions at their Fig. 4.10 positions carrying the source's
    /// composition. ~~That is an open item~~ **Accepted 2026-09-27 (maintainer,
    /// gh:#332)** as the model: undocumented internals are modelled as the
    /// TECDOC gives them. Not a modelling choice made here.
    pub const TABLE_4_3_ZONES: [(usize, f64); 24] = [
        (0, 1.0),
        (1, 1.0),
        (2, 1.0),
        (3, 1.0),
        (4, 1.0),
        (8, 1.0),
        (9, 1.0),
        (10, 1.0),
        (11, 1.0),
        (12, 1.0),
        (13, 1.0),
        (14, 1.0),
        (15, 1.0),
        (16, 1.0),
        (18, 1.0),
        (19, 1.0),
        (20, 1.0),
        (21, 1.0),
        (24, 1.0),
        (29, 1.29978),
        (42, 1.29978),
        (48, 1.0),
        (57, 1.0),
        (60, 1.16051),
    ];
    /// B4C of the control-rod absorber rings (TECDOC ~~§ 4.1.2~~ § 4.1.1.5
    /// "Control of HTR-10", pp. 235-236: 1.7 g/cm³; CORRECTED 2026-10-01,
    /// gh:#428). ~~natural boron~~ The section gives no isotopics: natural
    /// boron is this model's reading (consistent with MIT's TECDOC Table 4-36).
    pub const ROD_B4C: usize = ZONE_TABLE_FIRST + TABLE_4_3_ZONES.len();
    /// Stainless steel of the control-rod sleeves (TECDOC ~~§ 4.1.2~~
    /// § 4.1.1.5, pp. 235-236: 7.9 g/cm³, Cr 18 / Fe 68.1 / Ni 10 / Si 1 /
    /// Mn 2 / C 0.1 / Ti 0.8 wt%; section CORRECTED 2026-10-01, gh:#428).
    pub const ROD_STEEL: usize = ROD_B4C + 1;
    /// Iron of the control-rod joints and ends (TECDOC ~~§ 4.1.2~~ § 4.1.1.5,
    /// pp. 235-236: Fe only, 0.04 atoms/(b cm), for 27.5 mm < R < 55 mm;
    /// section CORRECTED 2026-10-01, gh:#428).
    pub const ROD_IRON: usize = ROD_STEEL + 1;
    /// Number of material slots.
    pub const COUNT: usize = ROD_IRON + 1;

    /// Slot of a Table 4-3 zone listed in [`TABLE_4_3_ZONES`].
    #[must_use]
    pub fn table_zone_slot(zone: usize) -> Option<usize> {
        TABLE_4_3_ZONES
            .iter()
            .position(|&(z, _)| z == zone)
            .map(|i| ZONE_TABLE_FIRST + i)
    }

    /// **Material slot of a Fig. 4.10 zone in the Monte Carlo model**, with
    /// IAEA-TECDOC-1382 p. 242's corrections for explicit borings applied.
    ///
    /// - zones 23, 25-26, 28, 30-41, 43-45, 49-50, 52-54, 58-59, 61-63, 66-67,
    ///   69-71, 80, 82 take zone 22's density: [`REFLECTOR`];
    /// - zones 27, 46, 55, 64, 72, 74-79 take zone 17's: [`BORONATED`];
    /// - zones 47, 56, 65, 73 take zone 18's (carbon brick);
    /// - zones 29, 42 and 60 are scaled, and every other zone keeps its own
    ///   Table 4-3 value: see [`TABLE_4_3_ZONES`].
    ///
    /// # Panics
    ///
    /// For zone 5 (the void cavity) and zones 6, 7 and 81 (the discharge tube,
    /// which holds explicit graphite balls), none of which is a material zone
    /// in this model, and for zones that do not exist.
    #[must_use]
    pub fn for_zone_mc(zone: usize) -> usize {
        match zone {
            22 | 23 | 25 | 26 | 28 | 30..=41 | 43..=45 | 49 | 50 | 52..=54 | 58 | 59
            | 61..=63 | 66 | 67 | 69..=71 | 80 | 82 => REFLECTOR,
            17 | 27 | 46 | 55 | 64 | 72 | 74..=79 => BORONATED,
            47 | 56 | 65 | 73 => table_zone_slot(18).expect("zone 18 is listed"),
            51 | 68 => table_zone_slot(24).expect("zone 24 is listed"),
            z => table_zone_slot(z)
                .unwrap_or_else(|| panic!("zone {z} is not a material zone of the MC model")),
        }
    }

    /// **ABLATION** (`OUTRAM_HTR10_NO_ZONE_MAP`): the reflector this model had
    /// before the zone map, i.e. zone-22 graphite everywhere except the
    /// boronated bricks at r > 167.793 cm (zones 75-79).
    #[must_use]
    pub fn for_zone_uniform(zone: usize) -> usize {
        if (75..=79).contains(&zone) {
            BORONATED
        } else {
            REFLECTOR
        }
    }

    // --- Temperature zones (gh:#1138) -------------------------------------
    //
    // A design with `temperature_zones` on places these slots as well, so
    // that every material slot belongs to exactly one temperature zone
    // (`super::super::zones::zone_of_slot`). Without it they are never
    // placed and the geometry is the record's, cell for cell.

    /// **The graphite (dummy) balls**: [`GRAPHITE`]'s composition in a slot
    /// of its own, so the moderator pebbles can sit at another temperature
    /// than the fuel pebbles' matrix and shell.
    pub const MODERATOR_BALL: usize = COUNT;

    /// The reflector composition slots that get one copy per reflector
    /// region (top, side, bottom): [`REFLECTOR`] and every Table 4-3 zone
    /// slot. [`BORONATED`] is not among them: the boronated bricks are a
    /// temperature zone of their own wherever they sit.
    pub const REGIONAL_BASES: [usize; 1 + TABLE_4_3_ZONES.len()] = regional_bases();

    const fn regional_bases() -> [usize; 1 + TABLE_4_3_ZONES.len()] {
        let mut a = [0; 1 + TABLE_4_3_ZONES.len()];
        a[0] = REFLECTOR;
        let mut i = 0;
        while i < TABLE_4_3_ZONES.len() {
            a[i + 1] = ZONE_TABLE_FIRST + i;
            i += 1;
        }
        a
    }

    /// First regional copy: [`REGIONAL_BASES`] for the top reflector, then
    /// the side, then the bottom.
    pub const REGIONAL_FIRST: usize = MODERATOR_BALL + 1;

    /// Number of material slots of a zoned design.
    pub const ZONED_COUNT: usize = REGIONAL_FIRST + 3 * REGIONAL_BASES.len();

    /// The copy of composition slot `base` for reflector region `region`
    /// (0 top, 1 side, 2 bottom), or `None` if `base` has no regional copies.
    #[must_use]
    pub fn regional_slot(base: usize, region: usize) -> Option<usize> {
        let i = REGIONAL_BASES.iter().position(|&b| b == base)?;
        (region < 3).then(|| REGIONAL_FIRST + region * REGIONAL_BASES.len() + i)
    }

    /// The composition slot a zoned slot copies: [`GRAPHITE`] for
    /// [`MODERATOR_BALL`], the base for a regional copy, and the slot itself
    /// otherwise.
    #[must_use]
    pub fn composition_of(slot: usize) -> usize {
        if slot == MODERATOR_BALL {
            GRAPHITE
        } else if (REGIONAL_FIRST..ZONED_COUNT).contains(&slot) {
            REGIONAL_BASES[(slot - REGIONAL_FIRST) % REGIONAL_BASES.len()]
        } else {
            slot
        }
    }

    /// Region (0 top, 1 side, 2 bottom) of a regional copy, if `slot` is one.
    #[must_use]
    pub fn region_of_regional(slot: usize) -> Option<usize> {
        (REGIONAL_FIRST..ZONED_COUNT)
            .contains(&slot)
            .then(|| (slot - REGIONAL_FIRST) / REGIONAL_BASES.len())
    }

    /// **Material slot of a Fig. 4.10 zone in a zoned design**: the slot
    /// [`for_zone_mc`] (or, under the `zone_map` ablation, [`for_zone_uniform`])
    /// gives, moved to its copy for `region` (0 top, 1 side, 2 bottom);
    /// [`BORONATED`] stays itself.
    ///
    /// # Panics
    /// As [`for_zone_mc`], and for a region above 2.
    #[must_use]
    pub fn for_zone_zoned(zone: usize, region: usize, zone_map: bool) -> usize {
        let base = if zone_map {
            for_zone_mc(zone)
        } else {
            for_zone_uniform(zone)
        };
        if base == BORONATED {
            return BORONATED;
        }
        regional_slot(base, region)
            .unwrap_or_else(|| panic!("zone {zone}: slot {base} has no regional copy"))
    }
}

impl AssembledCore {
    /// `openmc.Model(geometry, settings)` for this core, with `materials` in
    /// its slots.
    #[must_use]
    pub fn model(&self, materials: &[Material], settings: openmc::Settings) -> openmc::Model {
        let mut model = openmc::Model::new(self.model_geometry.clone(), settings);
        model.materials = materials.to_vec();
        // Cell temperatures a caller set on the lowered geometry
        // (`set_cell_temperatures`) are the run's.
        for (cell, built) in model.geometry.cells.iter_mut().zip(&self.geometry.cells) {
            cell.temperature = built.temperature;
        }
        model
    }
}

/// A built core and the sizes that describe it.
pub struct AssembledCore {
    /// The geometry, lowered: what the drawings and checks read.
    pub geometry: Geometry,
    /// The same geometry as `openmc.Geometry`, which [`AssembledCore::model`]
    /// runs, taking cell temperatures from [`Self::geometry`].
    pub model_geometry: openmc::Geometry,
    /// Hex tiles in the bed lattice (every axial level, conus included).
    pub tiles: usize,
    /// Cells in the geometry.
    pub cells: usize,
    /// Universes in the geometry.
    pub universes: usize,
    /// Bed cylinder radius \[cm\].
    pub bed_radius: f64,
    /// Bed half-height \[cm\].
    pub bed_half_height: f64,
    /// Hex pitch \[cm\] of the bed lattice. [`assemble_explicit_triso`]:
    /// Şeker's 13-ball prism, 16.392 cm ([`SekerCell::from_paper`], since
    /// 2026-10-01); the two-ball ~~ablation's~~ cell's 6.6106 cm
    /// ([`HexBedCell::from_paper`]; withdrawn 2026-10-01).
    /// [`assemble`] (withdrawn 2026-10-01, it panics): ~~solved from the
    /// fuel-zone target~~ was solved so its axially clipped one-ball tile
    /// realised the paper's fuel-zone fraction, 6.6086 cm (gh:#308).
    pub lat_pitch: f64,
    /// Axial tile height \[cm\]. [`assemble_explicit_triso`]: 9.798 cm, one
    /// Şeker layer (or, in the withdrawn two-ball cell, one A-B pair).
    /// [`assemble`] (withdrawn): 4.899 cm, one ball. The bed height is `2 * bed_half_height`: `9.798 N +
    /// 6` cm for Şeker's bed, `n_axial x 4.899` cm for the others.
    pub lat_height: f64,
    /// Bottom of the conus \[cm\] — the deepest fuelled z. Equal to
    /// `-bed_half_height` when no conus is modelled.
    pub conus_floor: f64,
    /// Top of the empty core cavity \[cm\], i.e. where the axial reflector
    /// begins. Equals `bed_half_height` when no reflector is built.
    pub cavity_top: f64,
    /// Top of the whole assembled model \[cm\]: cavity top + the 130 cm axial
    /// reflector. Equals `bed_half_height` when no reflector is built.
    pub refl_top: f64,
    /// Bottom of the whole assembled model \[cm\] (negative): conus floor less
    /// the fixed [`HTR10_BOTTOM_REFLECTOR_CM`]. Equals `-bed_half_height` when
    /// no reflector is built.
    ///
    /// The model is **not** symmetric about `z = 0` (the bed mid-height): see
    /// [`HTR10_BOTTOM_REFLECTOR_CM`] for why the old mirrored bottom was wrong.
    /// With a reflector, `refl_top - refl_bottom` is [`HTR10_MODEL_HEIGHT_CM`]
    /// at every loading.
    pub refl_bottom: f64,
    /// The ball-level description of the bed (every ball's centre, identity and
    /// presence) that [`assemble_explicit_triso`] built its lattice from;
    /// `None` for the one-ball [`assemble`]. Added 2026-09-26 so plots can cut
    /// through ball centres chosen from the built bed rather than from constants.
    /// ~~`Option<TwoBallBed>`~~ **CHANGED 2026-10-01 (gh:#472):** a
    /// [`PebbleBed`], Şeker's cell by default; `PebbleBed::Explicit` when
    /// built by [`super::explicit_bed::assemble_explicit_triso_from_centres`]
    /// (2026-10-05), whose lattice uses Şeker's tile shape purely as a
    /// spatial index.
    pub bed: Option<PebbleBed>,
    /// Whole TRISO particles the built lattice places in each fuel zone
    /// (gh:#566): the design's `particles_per_pebble` when the pitch search
    /// reaches it, else the closest count it found. `None` for the one-ball
    /// [`assemble`].
    pub triso_particles: Option<usize>,
    /// TECDOC `z_T` \[cm\] (downward from the model top) of the ten control
    /// rods' lower end as built (gh:#580): 119.2 withdrawn to 394.2 fully
    /// inserted. `None` when no rods are built (no reflector, the
    /// `OUTRAM_HTR10_NO_WITHDRAWN_RODS` ablation, or the one-ball [`assemble`])
    /// **and, since 2026-10-23 (gh:#1025), when the rods are not all at one
    /// position**: read [`Self::rod_lower_ends_zt_cm`] then.
    pub rod_lower_end_zt_cm: Option<f64>,
    /// `z_T` \[cm\] of EACH rod's lower end as built, in the order of
    /// [`super::reflector_geometry::control_rod_azimuths_deg`] (gh:#1025).
    /// `None` exactly when no rods are built.
    pub rod_lower_ends_zt_cm: Option<[f64; super::control_rod::N_CONTROL_RODS]>,
}

/// **Assemble a delta-tracked pebble bed inside a surface-tracked reflector.**
///
/// **WITHDRAWN 2026-10-01 (maintainer): this function panics.** Its one-ball
/// tile clips every pebble at the tile faces, so its pebbles are cut, and
/// *"the cut pebble is wrong physics, never run it for ablation again"*. It
/// is not to be run as a diagnostic or an ablation. Use
/// [`assemble_explicit_triso`], whose balls are all whole. The body is kept
/// only as the record of what earlier numbers were computed on.
///
/// # NOT a benchmark model, and not only because the fuel is homogenised
///
/// **This is a COST INSTRUMENT.** Beyond the homogenised fuel zone its
/// reflector is a single zone-22 graphite cell filling everything inside
/// r = 190 cm that is not the bed, so it is missing the **empty core cavity**
/// (solid graphite sits there), the **boronated carbon bricks**, the **cold
/// coolant annulus**, the **conus**, the **discharge tube** and the **bored
/// control-rod band**. Materials 8-10 of [`super::materials::htr10_material_set`]
/// are never referenced. Against [`assemble_explicit_triso`] that is roughly
/// **+15 500 pcm** in terms the V&V record has already priced individually.
/// Use [`assemble_explicit_triso`] for anything that reports `k` or feeds
/// group constants to another solver. gh:#308.
///
/// ~~The bed cell's pitch and layer height come from [`HexBedCell::from_paper`],
/// so the geometry is the paper's even when the size is scaled down.~~
/// **CORRECTED 2026-09-25:** only the layer height does, halved (one ball per
/// 4.899 cm tile); the pitch is SOLVED (6.6086 cm) so the clipped one-ball
/// tile realises the paper's fuel-zone fraction, and the pebbles
/// interpenetrate (gh:#309/#310, fixed in [`assemble_explicit_triso`] only).
///
/// # Parameters
/// - `n_rings` — a FLOOR on the lattice ring count. The bed radius is fixed at
///   the physical [`HTR10_CORE_RADIUS_CM`] and the lattice is sized to tile it
///   completely, so this cannot shrink the core; it can only over-tile.
/// - `n_axial` — axial layers, each [`HexBedCell::height`]/2 tall.
/// - `majorant_index` — which entry of the caller's majorant table the bed uses.
#[allow(unused_variables)]
pub fn assemble(n_rings: usize, n_axial: usize, majorant_index: usize) -> AssembledCore {
    panic!(
        "core_model::assemble is withdrawn (2026-10-01): its one-ball tile cuts pebbles, which \
         is wrong physics. Use assemble_explicit_triso."
    );
}

/// **Assemble the core with an EXPLICIT TRISO lattice in each fuelled pebble** —
/// the double-heterogeneous model the benchmark actually specifies.
///
/// ~~**Open defects in this construction:** gh:#309 (pebble-shell carbon
/// clipped), gh:#310 (pebbles in axial contact).~~ **FIXED 2026-09-25 — the
/// bed is now the paper's two-ball prism cell** (see "The bed" below): no ball
/// is clipped by its own tile, no two balls overlap, and every pebble is the
/// whole 6 cm sphere. ~~gh:#311 (no B-11)~~ **CORRECTED 2026-09-25:** #311 is
/// closed and B-11 is placed (`materials::htr10_material_set`, the `b11`
/// closure). Results from it are tentative — see the module docs,
/// "Verification status".
///
/// # The bed: Şeker & Çolak (2003)'s 13-ball cell (default since 2026-10-01, gh:#472)
///
/// The hex lattice tile is [`SekerCell::from_paper`]:
/// - pitch 16.392 cm, height 9.798 cm;
/// - per tile, 7 basal balls (a flower at each face, half each) and 6 central
///   balls (a 6-ball triangle, 3 of them crossing into neighbours);
/// - every tile universe holds pieces of **23** balls ([`super::bed::SekerSite`]).
///
/// The bed is a [`SekerBed`]:
/// - `layers` Şeker layers, `9.798 N + 6` cm from the bottom of the lowest ball
///   to the top of the highest, i.e. Şeker's and Li's own height axis;
/// - every ball whole, rejected wherever it would cross the side wall, the
///   cone or the tube;
/// - the conus and tube hold graphite balls of the same lattice.
///
/// Each tile gets the universe for its (fuel, presence) masks, built only once
/// per distinct pair. Source and derivation: [`SekerCell`], [`SekerBed`].
///
/// ~~**Ablation:** `OUTRAM_HTR10_TWO_BALL_CELL=1` builds the two-ball bed below
/// instead, with `n_axial = 2 N + 1` half-layers. With it,
/// `OUTRAM_HTR10_REJECT_SIDE_WALL=1` rejects wall-crossers there too.~~
/// **WITHDRAWN 2026-10-01 (maintainer):** *"The cut pebble is wrong physics,
/// never run it for ablation again."* The two-ball bed cuts pebbles: at the
/// side wall by default, and at the bed-top plane always. A cut pebble is not
/// a pebble, so an ablation against it measures nothing physical. The knob now
/// panics. The code below is kept only as the record of what the earlier
/// numbers were computed on.
///
/// # The two-ball bed (gh:#309 step 2, gh:#310), WITHDRAWN 2026-10-01 (history)
///
/// The hex lattice tile IS the paper's prism, [`HexBedCell::from_paper`]:
/// pitch 6.6106 cm, height 9.798 cm = one A-B layer pair, two balls per tile,
/// packing 0.610. Each tile universe holds pieces of five balls
/// ([`super::bed::BallSite`]): two A balls on its axis at its top and bottom
/// faces (half each), and three B balls at alternate vertices at mid-height (a
/// third each). The spheres are centred OUTSIDE or ON the tile boundary; that
/// is exact here, because `Geometry::locate` evaluates a tile universe's cell
/// regions in tile-local coordinates only for points the lattice has already
/// placed in that tile, so each tile draws exactly its own piece and the
/// neighbours holding the rest of the same ball draw theirs.
///
/// Fuel/dummy is a property of the BALL ([`super::bed::TwoBallBed`]), and a
/// tile's universe is the variant for its five balls' identities (up to 2^5,
/// only those used are built), so a ball split across 2 or 3 tiles is the same
/// kind of pebble in all of them.
///
/// Nearest centre distances: in-plane 6.6106 cm, A to B
/// `hypot(pitch/sqrt(3), height/2)` = 6.2102 cm, A to A (axial) 9.798 cm, all
/// greater than the 6.0 cm diameter; the smallest gap is 0.210 cm.
/// `htr10_rmc::tests::no_two_balls_of_the_built_bed_overlap` checks it on the
/// built geometry.
///
/// # Parameters
/// - `n_rings` — a FLOOR on the lattice ring count (the bed radius is the
///   physical 90 cm and the lattice is sized to tile it).
/// - `layers` — the fuel loading in **Şeker layers N** (since 2026-10-01): the
///   bed is `9.798 N + 6` cm, so N = 9 … 20 are exactly the rows of
///   [`super::RMC_KEFF_VS_HEIGHT`] (N = 12 is the critical 123.576 cm).
///   ~~`n_axial`, the loading height in half-layers of 4.899 cm (20 / 25 / 41
///   gave 97.980 / 122.474 / 200.858 cm)~~: that is now only the two-ball
///   ablation's internal `2 N + 1`.
/// - `majorant_index` — which entry of the caller's majorant table the bed
///   uses; `usize::MAX` surface-tracks the bed.
///
/// Universes: 0 root, [`TRISO_PARTICLE_UNIVERSE`], [`TRISO_MATRIX_UNIVERSE`],
/// then one per distinct bed-tile (fuel, presence) mask pair. ~~(35 in all at 14
/// rings, all 32 masks occur)~~ **CORRECTED 2026-10-01:** on Şeker's bed most
/// tiles are unique, 1 502 universes at 14 x 12 (printed by
/// `examples/htr10_geometry_images.rs`). Tile cell ids encode their role, see
/// [`tile_cell_role`].
///
/// ~~Four coordinate levels~~ **CORRECTED 2026-09-25 — three coordinate
/// levels**: root → (bed hex lattice) → bed-tile universe (pieces of 23
/// pebbles on Şeker's cell since 2026-10-01; five on the two-ball cell; one
/// before that) → (TRISO rect lattice, entered
/// through the fuel-zone cell's translation to its ball centre) → TRISO
/// particle universe. A lattice selects the next level's universe but is not a
/// level itself. Verified by locating a kernel in the assembled core:
/// `path.levels.len() == 3`, lattices `[None, Some(0), Some(1)]`
/// (`examples/htr10_geometry_images.rs` prints it; re-checked on the two-ball
/// cell 2026-09-25, and on Şeker's cell at 14 x 12 on 2026-10-01). Depth-3 descent was gated
/// in `outram-mc-libs` `tests/nested_lattice_depth3.rs`, which also counts
/// `levels.len()`; ~~this is depth 4~~ this is the **same** depth.
///
/// # The TRISO lattice
///
/// A cubic array clipped to the fuel zone, keeping only whole particles, per
/// `cubic_array_in_ball`. Expressed as a `RectLattice` whose tiles hold either a
/// particle universe or matrix graphite, with `outer` = matrix so anything
/// beyond the array's extent is graphite.
///
/// ~~The realised particle count is **8340**, not the paper's stated 8335.~~
/// **CHANGED 2026-10-01 (gh:#430):** the realised count is the stated
/// **8335**, through a generic lattice offset (see `TRISO_OFFSET` in the body).
/// The struck history follows.
/// ~~See `cubic_array_in_ball`'s docs for why 8335 is unattainable (the count
/// moves in symmetry shells).~~ **CORRECTED 2026-10-01 (gh:#430):** 8335 **is**
/// attainable: a generic lattice offset gives exactly 8335, and Şeker & Çolak
/// (2003) p.266 build the same whole-particle cubic lattice and state that
/// *"the number of full fuel particles inside a fuel ball is verified to be
/// 8335"*. Only the symmetric offsets tried here miss it. That is +0.060 % in
/// fuel volume, < 5 pcm.
pub fn assemble_explicit_triso(
    n_rings: usize,
    layers: usize,
    majorant_index: usize,
) -> AssembledCore {
    assemble_explicit_triso_with(n_rings, layers, majorant_index, &Htr10CoreDesign::default())
}

/// [`assemble_explicit_triso`] built to `design` (gh:#566, gh:#580): the
/// fuel-ball fraction, fuel-zone radius, TRISO radii and count, and the
/// control-rod insertion are the design's. With
/// [`Htr10CoreDesign::default`] the geometry is the record's, cell for cell
/// (`the_default_design_builds_the_geometry_unchanged`). What a design cannot
/// change (the 6 cm ball, materials, fertile or poison balls) is listed in
/// [`super::core_design`].
///
/// # Panics
/// As [`assemble_explicit_triso`], and if `design` fails
/// [`Htr10CoreDesign::check`].
#[must_use]
pub fn assemble_explicit_triso_with(
    n_rings: usize,
    layers: usize,
    majorant_index: usize,
    design: &Htr10CoreDesign,
) -> AssembledCore {
    let (sh, lattice, tiles, pitch, height, bed) =
        explicit_triso_shell(n_rings, layers, majorant_index, design, Slots::new());
    sh.finish(lattice, tiles, pitch, height, bed)
}

/// The record's surface-tracked core as `openmc.Geometry`, with `materials`
/// (`htr10_openmc_material_set`) in the slots, so `model_xml` can write it.
/// Lowered, it is [`assemble_explicit_triso`]'s geometry with the bed surface
/// tracked.
#[must_use]
pub fn htr10_openmc_core_geometry(
    n_rings: usize,
    layers: usize,
    materials: &[openmc::Material],
) -> openmc::Geometry {
    let design = Htr10CoreDesign::default();
    let slots = Slots::from_materials(materials);
    let (sh, lattice, ..) = explicit_triso_shell(n_rings, layers, usize::MAX, &design, slots);
    sh.openmc_geometry(&lattice)
}

/// [`assemble_explicit_triso_with`] up to the point where the shell is closed.
fn explicit_triso_shell(
    n_rings: usize,
    layers: usize,
    majorant_index: usize,
    design: &Htr10CoreDesign,
    slots: Slots,
) -> (CoreShell, openmc::HexLattice, usize, f64, f64, PebbleBed) {
    // The graphite balls' slot: the record's `mat::GRAPHITE`, or their own
    // with temperature zones (gh:#1138).
    let moderator_slot = design.moderator_ball_slot();
    // The two-ball bed CUTS pebbles (side wall, bed top): wrong physics, never
    // to be run, not even as an ablation (maintainer, 2026-10-01). Refuse the
    // old knob loudly rather than ignore it silently.
    assert!(
        crate::env::var("OUTRAM_HTR10_TWO_BALL_CELL").is_err(),
        "OUTRAM_HTR10_TWO_BALL_CELL is withdrawn: the two-ball bed cuts pebbles, which is \
         wrong physics (maintainer, 2026-10-01). Unset it; Şeker's bed keeps every ball whole."
    );
    let two_ball = false;
    let n_axial = 2 * layers + 1;
    // The argument changed meaning on 2026-10-01 (half-layers -> Şeker layers);
    // an old half-layer count (20 / 25 / 41) would build a bed taller than the
    // reactor. Refuse it loudly rather than build it.
    assert!(
        layers <= 21,
        "layers = {layers}: since 2026-10-01 this is Şeker layers N (bed 9.798 N + 6 cm, \
         N = 12 is 123.576 cm), not half-layers; an old half-layer count n maps to (n - 1) / 2"
    );

    let cell = HexBedCell::from_paper();
    let seker_cell = SekerCell::from_paper();
    let r_pebble = cell.ball_diameter * 0.5;
    // 2.5 cm in the default design (Li 2014 Table 2); gh:#566.
    let r_fuel_zone = design.fuel_zone_radius_cm;

    // TWO BALLS PER TILE: the lattice tile IS the paper's prism (gh:#309 step
    // 2, gh:#310, 2026-09-25).
    //
    // ~~ONE BALL PER TILE, so the lattice pitch is NOT the paper's cell
    // pitch.~~ **REPLACED 2026-09-25.** Until then each tile held one 6 cm
    // ball in a tile HALF the paper's prism (height 4.899 cm), with the pitch
    // solved (6.6086 cm) so the clipped fuel zone realised 0.61 (2.5/3)^3.
    // That construction dropped the paper's A-B lateral offset, so every ball
    // in a column sat at the same (x, y), 4.899 cm from its axial neighbours:
    // **the pebbles interpenetrated by 1.101 cm**, the tile face cut each one
    // on the plane where the two spheres cross, and each sphere lost two
    // 2.6816 cm^3 lenses -- 4.74 % of every pebble, essentially all of it
    // carbon. Core graphite was 4.76 % low (0.59988 -> 0.57131), helium 39.0 %
    // -> 41.9 %, the heavy metal exact to +0.06 %, so C/U was 4.8 % low
    // (gh:#309); the fuel zones of axial neighbours met on a 1 cm disc
    // (gh:#310). A shrunk-pebble ablation that removed the overlap changed k
    // by -6.88 +/- 1.48 pcm/cm across 98-201 cm, equal and opposite to the
    // gh:#218 height drift.
    //
    // Now: pitch and height are the paper's cell, taken straight from
    // `HexBedCell::from_paper` -- pitch 6.6106 cm (the touching pitch diluted
    // to the stated 0.61), height 9.798 cm (two close-packed layers, the
    // paper's stated layer). Nothing is solved or clipped: two whole 6 cm
    // balls per tile give 0.610 exactly, the fuel zone 0.61 (2.5/3)^3 exactly,
    // and the shell and dummy graphite with them. The ball sites, the per-ball
    // identity and the axial phase are `super::bed::TwoBallBed`'s.
    let (lat_pitch, lat_height) = if two_ball {
        (cell.pitch, cell.height)
    } else {
        (seker_cell.pitch(), seker_cell.height)
    };

    // The bed cylinder must be INSCRIBED in the hexagon the lattice actually
    // tiles, not circumscribed about it.
    //
    // `n_rings` rings of tiles cover a hexagon of INRADIUS (n_rings - 0.5)*pitch.
    // This was `(n_rings + 0.5)*pitch`, which puts the cylinder OUTSIDE the
    // tiled region: at 14 rings the cylinder was 93.55 cm against a tiled
    // inradius of 87.10 cm, so 28.3 % of the bed area fell outside every tile
    // and picked up the lattice's `outer` universe -- the DUMMY graphite
    // pebble. The realised fuel fraction was therefore 0.409 against the
    // intended 0.570, a 28 % fuel deficit, and it was silent: no history is
    // lost, no distance is negative, the geometry simply contains less fuel
    // than the model says it does.
    //
    // `n_rings` is now derived from the physical core radius rather than the
    // radius from `n_rings`, so the cylinder is fully tiled by construction.
    // The caller's `n_rings` is now a FLOOR, not the size: the radius is
    // physical and the lattice is sized to tile it. A larger request simply
    // over-tiles; rings beyond the cylinder lie outside the bed cell and are
    // inert, so the knob stays useful for scaling tests without being able to
    // silently shrink the core.
    let bed_radius = HTR10_CORE_RADIUS_CM;
    // Ring count needed to tile the bed cylinder.
    //
    // A Y-oriented hex lattice steps (sqrt(3)/2)*pitch in x (see
    // `HexLattice::center_offset`), so ring `n_rings-1` reaches only
    // `(n_rings-1) * (sqrt(3)/2) * pitch` along that axis -- NOT
    // `(n_rings-1) * pitch`. Using the pitch directly overstates the tiled
    // radius by 15 %: at 15 rings it claimed 95.8 cm where the lattice
    // actually reached ~80 cm, leaving the outer bed untiled and filled with
    // dummy pebbles. Measured, not derived -- `examples/htr10_fuel_fraction.rs`
    // reports the untiled fraction against radius.
    let ring_reach = (3.0_f64.sqrt() / 2.0) * lat_pitch;
    let n_rings = n_rings.max((bed_radius / ring_reach).ceil() as usize + 1);
    // `n_axial` counts HALF-layers (one ball layer, 4.899 cm, each) -- the
    // loading step the old one-ball tile had -- so the loading heights, and
    // every comparison against RMC, are unchanged: n 20 / 25 / 41 are still
    // 97.980 / 122.474 / 200.858 cm. The tile is now a whole layer pair.
    //
    // Şeker's bed (the default since 2026-10-01): `layers` layers of 9.798 cm
    // plus one ball diameter, bottom of the lowest ball to top of the highest.
    let bed_half_height = if two_ball {
        0.25 * lat_height * n_axial as f64
    } else {
        0.5 * (lat_height * layers as f64 + seker_cell.ball_diameter)
    };
    let frame = CoreFrame::new(bed_radius, bed_half_height);
    let explicit_tube = frame.explicit_tube;
    // FUEL / DUMMY IDENTITY IS PER BALL (gh:#309 step 2).
    //
    // `TwoBallBed` hands the 57:43 split out over the BALLS with volume in the
    // bed, from the floor up, by the same low-discrepancy rule the tiles used
    // to get; the conus (every ball centred below the bed floor) is all dummy,
    // Terry et al. (2005) section 2: *"the conus and discharge tube contained
    // only dummy pebbles"* (quoted in
    // `kovan-literature/derived/terry2005-htr10-rz-zone-geometry.md:256`).
    // Filling the conus with fuel was once worth +4578 +/- 158 pcm.
    //
    // OUTRAM_HTR10_ALLFUEL=1 makes EVERY ball fuelled and
    // OUTRAM_HTR10_FUEL_CONUS=1 gives the conus the 57:43 split too. Neither is
    // physical; both are ablation arms, kept from the one-ball construction.
    let assignment = if crate::env::var("OUTRAM_HTR10_ALLFUEL").is_ok() {
        FuelAssignment::AllFuel
    } else if crate::env::var("OUTRAM_HTR10_FUEL_CONUS").is_ok() {
        FuelAssignment::FuelledConus
    } else {
        FuelAssignment::Paper
    };
    // AXIAL EXTENT: the lattice reaches below the conus floor -- to the model
    // bottom, through the discharge tube, when the tube holds explicit balls --
    // and above the bed top; `TwoBallBed` places its faces on the A layers
    // (anchored at the bed floor) and its centre accordingly. `n_axial` stays
    // the fuel LOADING HEIGHT. Levels outside the bed cell's region are never
    // reached.
    //
    // The lattice centre is NOT z = 0 any more, and that is deliberate, not
    // the old "bottom-referenced centre" defect (which put the lattice 58.79 cm
    // low and replaced 48 % of the bed with dummies): the centre passed here is
    // the true mid-height of the stack `TwoBallBed` laid out, and
    // `the_built_bed_matches_the_two_ball_description` checks every tile centre
    // of the built lattice against it.
    // OUTRAM_HTR10_REJECT_SIDE_WALL=1 (gh:#331 ablation, 2026-09-27): also
    // reject balls crossing the r = 90 cm side wall instead of cutting them.
    // Two-ball bed only; Şeker's bed always rejects (maintainer, 2026-10-01).
    let reject_side_wall = crate::env::var("OUTRAM_HTR10_REJECT_SIDE_WALL").is_ok();
    let bed = if two_ball {
        let b = TwoBallBed::new_with_tube(
            cell,
            n_rings,
            n_axial,
            HTR10_CONUS_HEIGHT_CM,
            bed_radius,
            explicit_tube.then_some(DischargeTube {
                radius: HTR10_DISCHARGE_TUBE_RADIUS_CM,
                depth: HTR10_BOTTOM_REFLECTOR_CM,
            }),
            assignment,
        );
        PebbleBed::TwoBall(if reject_side_wall {
            b.rejecting_side_wall_crossers()
        } else {
            b
        })
    } else {
        // Şeker's rejection is part of the bed (every kept ball whole). With
        // the smeared-tube ablation the container ends at the conus floor.
        let b = SekerBed::new(
            seker_cell,
            n_rings,
            layers,
            HTR10_CONUS_HEIGHT_CM,
            bed_radius,
            HTR10_DISCHARGE_TUBE_RADIUS_CM,
            explicit_tube.then_some(HTR10_BOTTOM_REFLECTOR_CM),
            assignment,
        );
        // The design's fuel fraction (gh:#566); the paper's 0.57 leaves the
        // bed exactly as `SekerBed::new` assigned it.
        PebbleBed::Seker(if design.fuel_ball_fraction == b.fuel_fraction {
            b
        } else {
            b.with_fuel_fraction(design.fuel_ball_fraction)
        })
    };
    debug_assert!((bed.bed_top() - bed_half_height).abs() < 1e-9);
    let site_centres = bed.site_centres();
    let n_sites = site_centres.len();

    // Everything around the bed -- TRISO, envelope, cavity, zone 0 -- is
    // `super::core_shell` (extracted from this function 2026-10-05 so the
    // explicit DEM bed reuses it). Surfaces 0..21 are unchanged.
    let mut sh = CoreShell::new(&frame, site_centres[0], design, r_pebble, majorant_index, slots);
    // (fuel zone, pebble) sphere pairs of the other ball sites, in tile-local
    // coordinates; site 0's pair is the shell's. Since 2026-10-01 the sites
    // are the bed's (23 for Şeker's cell, 5 for the two-ball ablation).
    let mut site_surfaces = vec![sh.site0.clone(); n_sites];
    for (i, pair) in site_surfaces.iter_mut().enumerate().skip(1) {
        let [x, y, z] = site_centres[i].map(cm_exact);
        let sphere = |r: f64| openmc::SphereAt([x, y, z], cm_exact(r));
        *pair = (sphere(r_fuel_zone), sphere(r_pebble));
    }

    // One universe per (fuel mask, presence mask) in use: bit i = ball site i
    // fuelled / present. A rejected ball (Li's rule, `DischargeTube`) is simply
    // absent from its tiles, and its space is helium. The all-dummy,
    // all-present variant is always built, as the lattice `outer`.
    let nr = n_rings as i32;
    let all_present: u32 = (1u32 << n_sites) - 1;
    // The lattice `outer`: every ball present and dummy for the two-ball bed
    // (as before); every ball ABSENT (helium) for Şeker's, whose lattice
    // covers the whole container, so a point beyond it is outside every kept
    // ball.
    let outer_key: (u32, u32) = if two_ball { (0, all_present) } else { (0, 0) };
    let mut keys_used: Vec<(u32, u32)> = vec![outer_key];
    let mut tile_keys: Vec<(i32, i32, i32, (u32, u32))> = Vec::new();
    for level in 0..bed.n_levels() as i32 {
        for a in -(nr - 1)..=(nr - 1) {
            for b in -(nr - 1)..=(nr - 1) {
                if hex_ring(a, b) > n_rings - 1 {
                    continue;
                }
                let key = bed.tile_masks(a, b, level);
                if !keys_used.contains(&key) {
                    keys_used.push(key);
                }
                tile_keys.push((a, b, level, key));
            }
        }
    }
    keys_used.sort_unstable();
    // The tile universes: `build_tile_universes` (extracted 2026-10-13,
    // gh:#849, so `htr10_mgxs::cells` builds the same pebbles).
    let key_universe = build_tile_universes(
        &keys_used,
        &site_centres,
        &site_surfaces,
        &sh.triso_lattice,
        moderator_slot,
        &sh.slots,
    );
    let outer_universe = key_universe[&outer_key].clone();

    let levels = hex_levels(
        n_rings,
        bed.n_levels(),
        lat_pitch,
        lat_height,
        tile_keys.iter().map(|&(a, b, level, key)| (a, b, level, key_universe[&key].clone())),
        &outer_universe,
    );
    let mut bed_lattice = openmc::HexLattice::stacked_from_cm(
        [0.0, 0.0, bed.lattice_centre_z()],
        [lat_pitch, lat_height],
        levels,
    );
    // See the OUTRAM_HTR10_NO_OUTER note in `assemble`.
    if crate::env::var("OUTRAM_HTR10_NO_OUTER").is_err() {
        bed_lattice = bed_lattice.outer(&outer_universe);
    }
    let tiles = tile_keys.len();

    // THE REFLECTOR, explicit: see `CoreShell::add_reflector`.
    sh.add_reflector();
    (sh, bed_lattice, tiles, lat_pitch, lat_height, bed)
}

/// One universe per `(fuel mask, presence mask)` in `keys_used` (sorted): bit
/// `i` = ball site `i` fuelled / present. Site `i` is centred at
/// `site_centres[i]` (tile-local \[cm\]) with its fuel-zone and pebble
/// spheres at `site_surfaces[i]`; a fuelled ball's fuel zone is filled with
/// `triso_lattice`, translated to the ball centre. A rejected (absent) ball's
/// space is helium. A graphite ball is filled with `moderator_slot`
/// (`mat::GRAPHITE`, or `mat::MODERATOR_BALL` with temperature zones,
/// gh:#1138). Returns the universe of each key.
///
/// **Extracted 2026-10-13 (gh:#849)** out of [`assemble_explicit_triso_with`],
/// so the cells of [`crate::htr10_mgxs::cells`] build exactly the core's
/// pebbles.
///
/// # Panics
/// If `keys_used` needs more than [`TILE_VARIANTS_MAX`] variants.
pub(crate) fn build_tile_universes(
    keys_used: &[(u32, u32)],
    site_centres: &[[f64; 3]],
    site_surfaces: &[(openmc::Surface, openmc::Surface)],
    triso_lattice: &openmc::RectLattice,
    moderator_slot: usize,
    slots: &Slots,
) -> alloc::collections::BTreeMap<(u32, u32), openmc::Universe> {
    let mut key_universe = alloc::collections::BTreeMap::new();
    assert!(
        keys_used.len() < TILE_VARIANTS_MAX,
        "tile cell ids hold at most {TILE_VARIANTS_MAX} variants, {} needed",
        keys_used.len()
    );
    let helium = slots.m(mat::HELIUM);
    for (v, &(m, p)) in keys_used.iter().enumerate() {
        let base = TILE_SITE_STRIDE * v as i32;
        let mut cells = Vec::new();
        // All space until a ball is taken out of it.
        let mut helium_region = openmc::Region::all();
        let mut any = false;
        for (i, &[x, y, z]) in site_centres.iter().enumerate() {
            if p & (1 << i) == 0 {
                continue; // rejected: no ball here, its space is helium
            }
            let (fz, pb) = &site_surfaces[i];
            let id = base + i as i32;
            if m & (1 << i) != 0 {
                // Fuel zone: the TRISO lattice, translated to the ball centre.
                cells.push(
                    openmc::Cell::new(triso_lattice, -fz)
                        .id(TILE_FUEL_ZONE_CELL_ID + id)
                        .translation_at(Position::new(x, y, z)),
                );
                cells.push(openmc::Cell::new(slots.m(mat::GRAPHITE), !fz & -pb).id(TILE_FUEL_SHELL_CELL_ID + id));
            } else {
                cells.push(openmc::Cell::new(slots.m(moderator_slot), -pb).id(TILE_DUMMY_BALL_CELL_ID + id));
            }
            helium_region = helium_region & !pb;
            any = true;
        }
        if any {
            cells.push(openmc::Cell::new(helium, helium_region).id(TILE_HELIUM_CELL_ID + base));
        } else {
            // Every ball of the tile rejected: all helium. Two cells,
            // because an empty region is FALSE (see the TRISO matrix). Each
            // half has its own id: OpenMC refuses a repeated cell id.
            let pb = &site_surfaces[0].1;
            for (half, region) in [(0, -pb), (1, !pb)] {
                cells.push(openmc::Cell::new(helium, region).id(TILE_HELIUM_CELL_ID + base + half));
            }
        }
        key_universe.insert((m, p), openmc::Universe::new(cells).id(TILE_UNIVERSE_ID_BASE + v as i32));
    }
    key_universe
}

/// First universe id of the bed tiles.
pub(crate) const TILE_UNIVERSE_ID_BASE: i32 = 1_000;

/// Universe **id** of one TRISO particle (kernel, four coatings, matrix
/// beyond) in [`assemble_explicit_triso`]'s geometry — what the TRISO
/// `RectLattice` places where a whole particle fits.
pub const TRISO_PARTICLE_UNIVERSE: usize = 1;

/// Universe **id** of plain matrix graphite, the TRISO lattice's `outer` and
/// its non-particle tiles.
pub const TRISO_MATRIX_UNIVERSE: usize = 2;

/// Cell-id bases of the pebble cells inside a bed tile universe of
/// [`assemble_explicit_triso`]. A tile cell's id is
/// `base + TILE_SITE_STRIDE*v + site` (`site` the index in the bed's site list,
/// [`super::bed::SekerSite::ALL`] or [`super::bed::BallSite::ALL`]; `v` the ordinal of the tile's
/// universe variant, i.e. its (fuel mask, presence mask) pair, see
/// [`PebbleBed::tile_masks`]), or `base + TILE_SITE_STRIDE*v` for the helium
/// cell. Read back with [`tile_cell_role`].
///
/// ~~`base + 10*mask`, bases 1000-4000~~ **CHANGED 2026-09-25**: a variant
/// is now a pair of 5-bit masks (up to 1024 combinations), so the bases moved
/// to 10 000-40 000 and `v` counts the variants actually built.
/// ~~`base + 10*v`, bases 10 000-40 000~~ **CHANGED 2026-10-01 (gh:#472)**:
/// Şeker's tile holds 23 sites and the bed needs thousands of variants (most
/// tiles are unique), so the stride is 100 and the bases 1 000 000-4 000 000,
/// clear of the reflector's ids (from
/// [`super::reflector_geometry::REFLECTOR_CELL_ID_BASE`]).
pub const TILE_FUEL_ZONE_CELL_ID: i32 = 1_000_000;
/// See [`TILE_FUEL_ZONE_CELL_ID`].
pub const TILE_FUEL_SHELL_CELL_ID: i32 = 2_000_000;
/// See [`TILE_FUEL_ZONE_CELL_ID`].
pub const TILE_DUMMY_BALL_CELL_ID: i32 = 3_000_000;
/// See [`TILE_FUEL_ZONE_CELL_ID`].
pub const TILE_HELIUM_CELL_ID: i32 = 4_000_000;
/// Id stride between tile-universe variants (more than the 23 sites).
pub const TILE_SITE_STRIDE: i32 = 100;
/// Variants the id scheme can hold: `1_000_000 / TILE_SITE_STRIDE`.
pub const TILE_VARIANTS_MAX: usize = 10_000;

/// What a cell of a bed tile universe is: which kind of pebble a point in it
/// belongs to. Lets a sampler measure the realised fuel-BALL fraction from the
/// assembled geometry rather than from the assignment that built it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileCellRole {
    /// Inside a fuelled pebble's 2.5 cm fuel zone (the TRISO lattice).
    FuelZone,
    /// In a fuelled pebble's fuel-free graphite shell.
    FuelShell,
    /// Inside a dummy (all-graphite) pebble.
    DummyBall,
    /// Helium between pebbles.
    Helium,
}

/// The role of a bed-tile cell from its id, or `None` for any other cell.
#[must_use]
pub fn tile_cell_role(cell_id: i32) -> Option<TileCellRole> {
    match cell_id.div_euclid(1_000_000) {
        1 => Some(TileCellRole::FuelZone),
        2 => Some(TileCellRole::FuelShell),
        3 => Some(TileCellRole::DummyBall),
        4 => Some(TileCellRole::Helium),
        _ => None,
    }
}

/// The first fuel kernel a point scan of `g` finds: from `start`, in 0.01 cm
/// steps, `nx` steps in x (innermost), 40 in y and 20 in z (outermost), which
/// covers about one TRISO pitch in y and z, so a scan through a pebble cannot
/// miss every kernel (the lattice puts particle centres at fractional-pitch
/// offsets, `TRISO_OFFSET`). Returns the located path of the first point
/// whose material is [`mat::KERNEL`] at coordinate depth at least `min_depth`
/// (the pebble is `levels[len - 2]`, the particle `levels[len - 1]` at depth 3
/// and more).
///
/// For drawing and checking the assembled geometry, not for transport.
/// Moved here from two image examples that each carried a private copy of
/// this scan (2026-11-17); the scan order and positions are theirs exactly.
pub fn find_kernel_near(g: &Geometry, start: Position, nx: usize, min_depth: usize) -> Option<GeometryPath> {
    let u = Direction::new(0.0, 0.0, 1.0);
    for kz in 0..20 {
        for j in 0..40 {
            for i in 0..nx {
                let p = Position::new(
                    start.x + 0.01 * i as f64,
                    start.y + 0.01 * j as f64,
                    start.z + 0.01 * kz as f64,
                );
                if let Some(path) = g.locate(p, u, SurfaceToken::NONE) {
                    if path.material == Some(mat::KERNEL) && path.levels.len() >= min_depth {
                        return Some(path);
                    }
                }
            }
        }
    }
    None
}
