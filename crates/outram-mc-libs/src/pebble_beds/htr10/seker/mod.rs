// SPDX-License-Identifier: AGPL-3.0-only

//! **The full Şeker bed of HTR-10, stacked, inside the core**, written with
//! the Python-like `outrammc` API ([`bed()`]). Rewritten 2026-12-26
//! (maintainer: "Rewrite the bed"); the version through the beginner
//! assembly builder, which tutorial 8 teaches, is
//! `examples/common/seker_bed_model.rs`, and
//! `tests/seker_bed_outrammc_vs_assembly.rs` holds the two bit for bit.
//!
//! # The case
//!
//! Tutorial 7 built one Şeker layer (a tile of 13 balls, repeated without
//! end). Here that tile is **stacked** in the plane and in height inside the
//! core cavity, and the balls that would cross the wall, the cone or the tube
//! are **rejected**:
//!
//! - the **cavity** is a [`Hopper`]: a cylinder of radius 90 cm, a cone 36.946
//!   cm tall narrowing to the 25 cm discharge tube, and the tube down to the
//!   bottom of the model (IAEA-TECDOC-1382 and Terry et al. 2005 Fig. 2, via
//!   `nee_soon::htr10_rmc::core_model`: `HTR10_CORE_RADIUS_CM`,
//!   `HTR10_CONUS_HEIGHT_CM`, `HTR10_DISCHARGE_TUBE_RADIUS_CM`,
//!   `HTR10_BOTTOM_REFLECTOR_CM`). Its floor, the top of the cone, is z = 0;
//! - the **bed** is loaded to Şeker & Çolak's height `9.798 N + 6` cm (`N`
//!   layers; the lowest ball's bottom to the highest ball's top), every ball
//!   whole, the cone and tube filled with graphite balls on the same lattice
//!   (Şeker p.267);
//! - the **fuel : moderator** split is 0.57 : 0.43 of the balls above the
//!   floor by the core's low-discrepancy rule, every ball in the cone and the
//!   tube moderator;
//! - around the cavity: the **reflector** of solid graphite (TECDOC Table 4-3
//!   zone 22) out to 167.793 cm, **boronated carbon bricks** (zone 17) to
//!   190 cm, an empty cavity (helium) above the bed up to z = 221.818 cm, 130
//!   cm of graphite above that, vacuum outside. The model is 610 cm tall
//!   (Terry et al. 2005 Fig. 2).
//!
//! # What this reflector leaves out (stated, not hidden)
//!
//! `nee_soon::htr10_rmc` builds the TECDOC-1382 reflector with its zone map
//! (82 zones with their own densities), the 20 coolant channels, the control-
//! rod borings and the withdrawn rods. **This tutorial's reflector is solid
//! graphite and boronated brick, with none of those.** The tutorial's bed is
//! nee_soon's; the shell around it is the simplified one, and tutorial 13
//! (the HTR-10 helpers) is where the full shell goes. Every one of those
//! omissions makes the reflector better than the real one, so k from this
//! model is expected **above** nee_soon's record (open, not measured: see
//! the page).


#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::model::prelude::*;

pub mod bed;
pub mod layer;
pub use bed::{bed, bed_surface_tracked, BedMaterials, SekerBed};
#[allow(unused_imports)]
pub use layer::{
    height_cm, materials, own_sites, pitch_cm, site_centre, Materials, Site, BALL_DIAMETER_CM,
    FUEL_BALL_FRACTION, T_K,
};

/// HTR-10 active-core radius \[cm\] (`HTR10_CORE_RADIUS_CM`, 180 cm
/// diameter, IAEA-TECDOC-1382).
pub const CORE_RADIUS_CM: f64 = 90.0;
/// The cone's height \[cm\] (`HTR10_CONUS_HEIGHT_CM`, Terry et al. 2005 Fig.
/// 2: z = 351.818 to 388.764).
pub const CONE_HEIGHT_CM: f64 = 36.946;
/// The discharge tube's radius \[cm\] (`HTR10_DISCHARGE_TUBE_RADIUS_CM`).
pub const TUBE_RADIUS_CM: f64 = 25.0;
/// The tube's depth \[cm\], to the bottom of the model
/// (`HTR10_BOTTOM_REFLECTOR_CM = 610 - 388.764`).
pub const TUBE_DEPTH_CM: f64 = 221.236;
/// The core cavity's height \[cm\], from the floor of the bed to its top
/// (`HTR10_CORE_CAVITY_CM`, Terry 2005 Fig. 2: z = 130.0 to 351.818).
pub const CAVITY_HEIGHT_CM: f64 = 221.818;
/// Graphite above the cavity \[cm\] (`HTR10_AXIAL_REFLECTOR_CM`).
pub const TOP_REFLECTOR_CM: f64 = 130.0;
/// Outer radius of the graphite reflector \[cm\] (`HTR10_GRAPHITE_OUTER_CM`,
/// Terry 2005 Fig. 2).
pub const GRAPHITE_OUTER_CM: f64 = 167.793;
/// Outer radius of the boronated bricks \[cm\] (`HTR10_REFLECTOR_OUTER_CM`).
pub const REFLECTOR_OUTER_CM: f64 = 190.0;
/// The whole model's height \[cm\] (`HTR10_MODEL_HEIGHT_CM`).
pub const MODEL_HEIGHT_CM: f64 = 610.0;

/// Reflector graphite, TECDOC-1382 Table 4-3 zone 22: carbon and natural
/// boron in atoms per barn-cm (`nee_soon::htr10_rmc::reflector::ROWS`).
pub const ZONE_22_CARBON: f64 = 0.882418e-1;
/// See [`ZONE_22_CARBON`].
pub const ZONE_22_BORON: f64 = 0.473769e-6;
/// Boronated carbon brick, Table 4-3 zone 17.
pub const ZONE_17_CARBON: f64 = 0.765984e-1;
/// See [`ZONE_17_CARBON`].
pub const ZONE_17_BORON: f64 = 0.346349e-2;

/// Şeker & Çolak (2003) Table 3: balls in the bed at `N` layers, `1346 N +
/// 733` (`nee_soon::htr10_rmc::SEKER_BALLS_PER_LAYER`,
/// `SEKER_BALLS_EXTRA_PLANE`); 733 per basal plane and 613 per central plane.
pub fn seker_reference_balls(layers: usize) -> usize {
    1346 * layers + 733
}

/// Şeker's loading height \[cm\] for `N` layers: `9.798 N + 6`, from the
/// lowest ball's bottom to the highest ball's top (the exact tile height, not
/// the rounded 9.798).
pub fn loading_height_cm(layers: usize) -> f64 {
    height_cm() * layers as f64 + BALL_DIAMETER_CM
}

/// The reflector's two materials, the bound-graphite law of the pebbles.
#[derive(Clone)]
pub struct ReflectorMaterials {
    /// Solid reflector graphite (TECDOC zone 22).
    pub graphite: Material,
    /// Boronated carbon brick (TECDOC zone 17).
    pub brick: Material,
}

/// The reflector materials: carbon at the table's atom density with its
/// natural boron, bound in graphite as tutorial 7's pebbles are.
pub fn reflector_materials() -> ReflectorMaterials {
    let graphite_law = Moderator::Graphite(GraphiteKind::ReactorPorosity30);
    let make = |carbon: f64, boron: f64, name: &str| {
        Material::from_atom_densities([
            (Element::Carbon.natural(), atoms_per_barn_cm(carbon)),
            (Element::Boron.natural(), atoms_per_barn_cm(boron)),
        ])
        .bound_in(graphite_law)
        .named(name)
    };
    ReflectorMaterials {
        graphite: make(ZONE_22_CARBON, ZONE_22_BORON, "reflector graphite"),
        brick: make(ZONE_17_CARBON, ZONE_17_BORON, "boronated carbon brick"),
    }
}

