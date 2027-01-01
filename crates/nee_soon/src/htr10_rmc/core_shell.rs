// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
// This file is part of OUTRAM PARK. See the module header of `htr10_rmc` for
// licence terms.

//! # The HTR-10 core AROUND the pebble bed
//!
//! Everything [`super::core_model::assemble_explicit_triso`] builds that does
//! not depend on how the pebbles are arranged: the TRISO particle and its
//! lattice, the bed envelope (cylinder, conus, discharge tube), the empty core
//! cavity, TECDOC zone 0, the explicit reflector with its borings and rods,
//! and the final `Geometry`.
//!
//! **Extracted 2026-10-05, not rewritten.** The code and its comments were
//! moved verbatim out of `assemble_explicit_triso` so that a second bed
//! builder, the explicit (DEM) bed of [`super::explicit_bed`], reuses the same
//! construction instead of duplicating it. Comments written for the Şeker
//! builder still say so; "the ABottom ball site" for surfaces 5/6 is now
//! "whatever site 0 the bed builder passes". Surface indices 0..21, the root
//! cells and universes 0..2 are exactly those the Şeker path always built,
//! in the same order, so every surface index callers and tests use is
//! unchanged.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::outrammc::{self as openmc, cm_exact, BoundaryType};
use outram_mc_libs::pebble_beds::sphere_packing::cubic_pitch_for_count;

use super::bed::PebbleBed;
use super::core_design::Htr10CoreDesign;
use super::core_model::{
    cavity_above_bed, mat, AssembledCore, HTR10_AXIAL_REFLECTOR_CM, HTR10_BOTTOM_REFLECTOR_CM,
    HTR10_CONTROL_ROD_INNER_CM, HTR10_CONTROL_ROD_OUTER_CM, HTR10_CONUS_HEIGHT_CM,
    HTR10_COOLANT_INNER_CM, HTR10_COOLANT_OUTER_CM, HTR10_CORE_RADIUS_CM,
    HTR10_DISCHARGE_TUBE_RADIUS_CM, HTR10_GRAPHITE_OUTER_CM, HTR10_REFLECTOR_OUTER_CM,
    TRISO_MATRIX_UNIVERSE, TRISO_PARTICLE_UNIVERSE,
};
use super::csg::{Slots, Surfaces};
use super::reflector_geometry::{
    build_reflector, Fig410Box, ReflectorFrame, ReflectorMaterials, ReflectorOptions,
};
use super::zones::{region_of_box, ReflectorRegion};

/// The radial and axial layout of the model around a bed of half-height
/// `bed_half_height` \[cm\] (bed floor at `-bed_half_height`), with the
/// environment ablations (`OUTRAM_HTR10_NOREFL`, `OUTRAM_HTR10_HOMOG_TUBE`)
/// read once.
#[derive(Debug, Clone, Copy)]
pub(super) struct CoreFrame {
    pub bed_radius: f64,
    pub bed_half_height: f64,
    pub refl_thickness: f64,
    pub refl_radius: f64,
    pub graphite_outer: f64,
    pub refl_top: f64,
    pub refl_bottom: f64,
    pub has_refl: bool,
    pub explicit_tube: bool,
}

impl CoreFrame {
    pub(super) fn new(bed_radius: f64, bed_half_height: f64) -> Self {
        // OUTRAM_HTR10_NOREFL=1 collapses the reflector to zero thickness. With
        // OUTRAM_HTR10_REFLECTIVE=1 and OUTRAM_HTR10_ALLFUEL=1 that makes the model
        // an INFINITE MEDIUM of fuel pebbles at the paper's filling fraction -- the
        // one configuration directly comparable to the independently measured
        // single-pebble k_inf from the DhUniverse path. Two implementations, one
        // physical problem: they must agree or one of them is wrong.
        let refl_thickness = if crate::env::var("OUTRAM_HTR10_NOREFL").is_ok() {
            0.0
        } else {
            100.0
        };
        // Radial reflector structure is PHYSICAL, from Terry (2005) Fig. 2, not
        // `bed_radius + 100`: graphite out to 167.793 cm, then BORONATED CARBON
        // BRICKS to the 190 cm outer boundary. Modelling the whole reflector as
        // clean graphite omits that absorber entirely and is optimistic -- measured
        // at +8496 pcm against RMC with it missing.
        let refl_radius = if refl_thickness > 0.0 {
            HTR10_REFLECTOR_OUTER_CM
        } else {
            bed_radius
        };
        let graphite_outer = if refl_thickness > 0.0 {
            HTR10_GRAPHITE_OUTER_CM
        } else {
            bed_radius
        };
        // The axial reflector must sit ABOVE the cavity, not be consumed by it.
        // With `bed_half_height + 100` the cavity top (bed + 98.758) left barely a
        // centimetre of graphite before vacuum, so the cavity vented almost
        // directly to the outside -- measured at 15.7 % leakage.
        let refl_top = if refl_thickness > 0.0 {
            bed_half_height + cavity_above_bed(2.0 * bed_half_height) + HTR10_AXIAL_REFLECTOR_CM
        } else {
            bed_half_height
        };
        // The bottom is placed from the reactor, NOT mirrored from the top: the
        // conus floor, then the fixed 221.236 cm bottom reflector (Terry 2005
        // Fig. 2, z 388.764 -> 610). See `HTR10_BOTTOM_REFLECTOR_CM`.
        let refl_bottom = if refl_thickness > 0.0 {
            -bed_half_height - HTR10_CONUS_HEIGHT_CM - HTR10_BOTTOM_REFLECTOR_CM
        } else {
            -bed_half_height
        };

        let has_refl = refl_thickness > 0.0;
        let explicit_tube = has_refl && crate::env::var("OUTRAM_HTR10_HOMOG_TUBE").is_err();
        Self {
            bed_radius,
            bed_half_height,
            refl_thickness,
            refl_radius,
            graphite_outer,
            refl_top,
            refl_bottom,
            has_refl,
            explicit_tube,
        }
    }
}

/// The built core minus the bed lattice: the surfaces around the bed, the
/// root universe's other cells, and the TRISO lattice. A bed builder makes
/// its tiles, then calls [`Self::add_reflector`] and [`Self::finish`].
pub(super) struct CoreShell {
    pub slots: Slots,
    pub surfaces: Surfaces,
    /// The TRISO lattice, the record's regular one.
    pub triso_lattice: openmc::RectLattice,
    /// One TRISO particle (universe [`TRISO_PARTICLE_UNIVERSE`]).
    pub particle: openmc::Universe,
    /// Site 0's fuel-zone and pebble spheres, at the tile-local `site0`.
    pub site0: (openmc::Surface, openmc::Surface),
    pub frame: CoreFrame,
    pub conus_floor: f64,
    pub cavity_top: f64,
    bed_region: openmc::Region,
    /// The root universe's cells after the bed's, then the reflector's.
    root: Vec<openmc::Cell>,
    majorant_index: usize,
    zone_map: bool,
    /// Place the temperature-zone slots (gh:#1138), from the design.
    temperature_zones: bool,
    withdrawn_rods: bool,
    /// `z_T` \[cm\] of each rod's lower end (gh:#580; one per rod since
    /// 2026-10-23, gh:#1025).
    rod_lower_ends_zt_cm: [f64; super::control_rod::N_CONTROL_RODS],
    /// Whole particles the TRISO lattice holds per fuel zone.
    triso_particles: usize,
    reflector_built: bool,
}

impl CoreShell {
    /// Build everything but the bed tiles and the reflector. `site0` is the
    /// tile-local centre \[cm\] given to surfaces 5 (fuel zone) and 6
    /// (pebble); `r_pebble` \[cm\]; `majorant_index` as for
    /// `assemble_explicit_triso`. The fuel-zone radius, the TRISO radii, the
    /// particle count and the rod position come from `design` (gh:#566,
    /// gh:#580); its default is the record's model, built exactly as before.
    ///
    /// # Panics
    /// If `design` fails [`Htr10CoreDesign::check`].
    pub(super) fn new(
        frame: &CoreFrame,
        site0: [f64; 3],
        design: &Htr10CoreDesign,
        r_pebble: f64,
        majorant_index: usize,
        slots: Slots,
    ) -> Self {
        if let Err(e) = design.check() {
            panic!("HTR-10 design refused: {e}");
        }
        let r_fuel_zone = design.fuel_zone_radius_cm;
        let rod_lower_ends_zt_cm = design.rod_lower_ends_zt_cm();
        let CoreFrame {
            bed_radius,
            bed_half_height,
            refl_thickness,
            refl_radius,
            graphite_outer,
            refl_top,
            refl_bottom,
            has_refl,
            explicit_tube,
        } = *frame;
        // The TRISO particle and its lattice: `TrisoBuild` (extracted
        // 2026-10-13, gh:#849, so the cells of `htr10_mgxs::cells` build the
        // same particle and lattice; moved verbatim, geometry unchanged).
        let triso = TrisoBuild::new(design);
        let n_particles = triso.n_particles;

        let mut surfaces = Surfaces::default();
        // The surfaces are made in the order the index-based builder pushed
        // them, so the lowered geometry numbers them the same way.
        let shells = triso.shells();
        // The fuel zone and pebble of ball site 0, in TILE-local coordinates.
        let [x0, y0, z0] = site0;
        let sphere = |r: f64| openmc::SphereAt([cm_exact(x0), cm_exact(y0), cm_exact(z0)], cm_exact(r));
        let site0 = (sphere(r_fuel_zone), sphere(r_pebble));
        // The bed envelope. With no reflector (OUTRAM_HTR10_NOREFL=1) the bed
        // cylinder IS the edge of the model, so it carries the outer boundary.
        // ~~The reflector surfaces were collapsed onto the bed's, leaving
        // zero-volume shells whose boundary condition acted on nothing.~~
        // **CHANGED 2026-09-25**: with no reflector, no reflector cells are built.
        //
        // OUTRAM_HTR10_REFLECTIVE=1 closes the outer boundary. NOT physical -- it is
        // a DIAGNOSTIC that separates the two ways k can be low: with no leakage at
        // all, whatever k remains is pure in-model absorption or lost histories.
        let obc = if crate::env::var("OUTRAM_HTR10_REFLECTIVE").is_ok() {
            BoundaryType::Reflective
        } else {
            BoundaryType::Vacuum
        };
        let bed_bc = if has_refl { BoundaryType::Transmissive } else { obc };
        let cylinder = |s: &mut Surfaces, r: f64, bc: BoundaryType| {
            s.keep_cylinder(0.0, 0.0, r, openmc::ZCylinder(cm_exact(r)).boundary_type(bc))
        };
        let plane = |s: &mut Surfaces, z: f64, bc: BoundaryType| {
            s.keep_plane(z, openmc::ZPlane(cm_exact(z)).boundary_type(bc))
        };
        let bed_cyl = cylinder(&mut surfaces, bed_radius, bed_bc);
        let bed_floor = plane(&mut surfaces, -bed_half_height, bed_bc);
        let bed_top = plane(&mut surfaces, bed_half_height, bed_bc);
        // The outer boundary.
        cylinder(&mut surfaces, refl_radius, obc);
        let model_bottom = plane(&mut surfaces, refl_bottom, obc);
        plane(&mut surfaces, refl_top, obc);
        // Graphite / boronated-brick interface (Terry 2005 Fig. 2).
        let transmit = BoundaryType::Transmissive;
        cylinder(&mut surfaces, graphite_outer, transmit);
        // The COLD COOLANT FLOW annulus radii, 140.6 and 148.6 cm. ~~Modelling it
        // as solid graphite (as this did) overstates the reflector: it is a helium
        // flow path, i.e. effectively void, and leaving it solid suppresses
        // leakage that the real reactor has.~~ CORRECTED 2026-10-01 (gh:#428): no
        // annulus is built. Since 2026-09-25 the twenty coolant channels are
        // explicit 8 cm bores in solid graphite (`reflector_geometry`); these two
        // cylinders bound the Fig. 4.10 boxes at those radii.
        let (cool_in, cool_out) = if refl_thickness > 0.0 {
            (HTR10_COOLANT_INNER_CM, HTR10_COOLANT_OUTER_CM)
        } else {
            (graphite_outer, graphite_outer)
        };
        cylinder(&mut surfaces, cool_in, transmit);
        cylinder(&mut surfaces, cool_out, transmit);
        // 17, 18: the CONUS — the sloping bottom of the pebble bed.
        //
        // A cone from r = 90 cm at the bed bottom down to the 25 cm discharge tube
        // over 36.946 cm. `ZCone` is the OpenMC quadric
        // `(x-x0)^2 + (y-y0)^2 - r_sq*(z-z0)^2`, so `z0` is the APEX (where r = 0)
        // and `r_sq` is the slope squared. The apex sits below the conus bottom
        // because the conus is a frustum, not a full cone: with slope
        // (90-25)/36.946 = 1.759324 the apex is 90/1.759324 = 51.156 cm below the
        // bed bottom. `conus_floor` then truncates it at the discharge-tube radius.
        let conus_slope =
            (HTR10_CORE_RADIUS_CM - HTR10_DISCHARGE_TUBE_RADIUS_CM) / HTR10_CONUS_HEIGHT_CM;
        let conus_apex_z = -bed_half_height - HTR10_CORE_RADIUS_CM / conus_slope;
        let conus_floor = -bed_half_height - HTR10_CONUS_HEIGHT_CM;
        // Top of the empty core cavity above the pebble bed.
        let cavity_top = if refl_thickness > 0.0 {
            bed_half_height + cavity_above_bed(2.0 * bed_half_height)
        } else {
            bed_half_height
        };
        let cavity_lid = plane(&mut surfaces, cavity_top, transmit);
        let cone = openmc::ZCone(cm_exact(0.0), cm_exact(0.0), cm_exact(conus_apex_z), conus_slope * conus_slope);
        let cone_floor = plane(&mut surfaces, conus_floor, transmit);
        // The side-reflector band carrying the control-rod borings, 95.6 ->
        // 108.6 cm. ~~A homogenised band of TECDOC zones 31-40 behind
        // `OUTRAM_HTR10_BORINGS` (default off: its core-height placement was
        // unrecorded).~~ **REPLACED 2026-09-25:** the borings are explicit
        // geometry (`super::reflector_geometry`), placed from TECDOC-1382 p. 242
        // and Fig. 4.10, and the knob is gone. The reflector builder reuses these
        // two as the band's boundaries.
        for r in [HTR10_CONTROL_ROD_INNER_CM, HTR10_CONTROL_ROD_OUTER_CM] {
            cylinder(&mut surfaces, r, transmit);
        }
        // The FUEL DISCHARGE TUBE wall, r = 25 cm (TECDOC-1382 p. 242:
        // 0 < R < 250 mm, from the conus floor to the model bottom). It holds
        // whole graphite balls: see `DischargeTube`. ~~`OUTRAM_HTR10_NO_DISCHARGE=1`
        // collapsed it to restore graphite.~~ **REMOVED 2026-09-25**: the tube is
        // explicit; `OUTRAM_HTR10_HOMOG_TUBE=1` is the ablation now.
        let tube = cylinder(&mut surfaces, HTR10_DISCHARGE_TUBE_RADIUS_CM, transmit);

        // Ablations of the explicit reflector and discharge tube (2026-09-25).
        // Each is a named, visible act; the default builds everything.
        //
        // - OUTRAM_HTR10_HOMOG_TUBE=1: the discharge tube is the old smear
        //   (`mat::HOMOG_DUMMY`) and the cone CUTS partial balls, instead of whole
        //   graphite balls with Li (2014)'s rejection at the cone and tube.
        // - OUTRAM_HTR10_NO_ZONE_MAP=1: every Fig. 4.10 zone is zone-22 graphite
        //   except the boronated bricks at r > 167.793 cm (the reflector before the
        //   zone map), the borings still explicit.
        // - OUTRAM_HTR10_NO_WITHDRAWN_RODS=1: the rod channels are empty.
        let zone_map = crate::env::var("OUTRAM_HTR10_NO_ZONE_MAP").is_err();
        let withdrawn_rods = crate::env::var("OUTRAM_HTR10_NO_WITHDRAWN_RODS").is_err();
        let temperature_zones = design.temperature_zones;
        // Zone 0 lies between the cone and r = 90 cm, below the bed: the
        // bottom reflector when temperature zones are on (gh:#1138).
        let zone_material = move |z: usize| {
            if temperature_zones {
                mat::for_zone_zoned(z, ReflectorRegion::Bottom.index(), zone_map)
            } else if zone_map {
                mat::for_zone_mc(z)
            } else {
                mat::for_zone_uniform(z)
            }
        };

        // Root cells, in search order: the bed first (every history starts there
        // and spends most of its time there), then the cavity and zone 0, then
        // the reflector (appended by `build_reflector`).
        let bed_region = {
            let cyl = -&bed_cyl & !&bed_floor & -&bed_top;
            if has_refl {
                // The bed is the cylinder UNION the conus (UNION the discharge
                // tube, when it holds explicit balls).
                //
                // This is the whole mechanism -- no per-tile omission is needed.
                // `Geometry::locate` calls `find_cell` (a CSG region test) BEFORE
                // descending into the lattice, so a point is only given a tile if
                // it is inside this region. The cone clips the pebble lattice
                // exactly as the bed cylinder clips it to r < 90 cm. With the
                // rejection rule (Şeker & Çolak 2003 p.267, which Li follows;
                // `SekerBed` since 2026-10-01) no kept ball reaches the cone, the
                // tube or the side wall, so there the cut only ever passes
                // through helium.
                let conus = -&cone & -&bed_floor & !&cone_floor;
                let r = cyl | conus;
                if explicit_tube {
                    r | (-&tube & -&cone_floor & !&model_bottom)
                } else {
                    r
                }
            } else {
                cyl
            }
        };
        let mut root = Vec::new();
        if has_refl {
            // The EMPTY CORE CAVITY above the pebble bed -- helium, not graphite.
            root.push(openmc::Cell::new(slots.m(mat::HELIUM), -&bed_cyl & !&bed_top & -&cavity_lid).id(5));
            // TECDOC zone 0: between the cone and r = 90 cm, from the conus top to
            // the conus floor (Fig. 4.10) -- the bottom reflector with its hot
            // helium borings, whose geometry the source does not give.
            let region = -&bed_cyl & !&cone & -&bed_floor & !&cone_floor;
            root.push(openmc::Cell::new(slots.m(zone_material(0)), region).id(2));
            if !explicit_tube {
                // ABLATION: the smeared discharge tube, conus floor to model bottom.
                let region = -&tube & -&cone_floor & !&model_bottom;
                root.push(openmc::Cell::new(slots.m(mat::HOMOG_DUMMY), region).id(17));
            }
        }
        let [particle, matrix] = TrisoBuild::universes(&shells, &slots);
        let triso_lattice = triso.lattice(&particle, &matrix);

        Self {
            slots,
            surfaces,
            triso_lattice,
            particle,
            site0,
            frame: *frame,
            conus_floor,
            cavity_top,
            bed_region,
            root,
            majorant_index,
            zone_map,
            temperature_zones,
            withdrawn_rods,
            rod_lower_ends_zt_cm,
            triso_particles: n_particles,
            reflector_built: false,
        }
    }

    /// Whole TRISO particles a fuel zone holds (the lattice's count; a random
    /// packing holds the same, gh:#1243).
    pub(super) fn triso_particles(&self) -> usize {
        self.triso_particles
    }

    /// Append the explicit reflector (no-op without one). Call once; its root
    /// cells go to the end of the root universe.
    pub(super) fn add_reflector(&mut self) {
        assert!(!self.reflector_built, "the reflector is built once");
        self.reflector_built = true;
        let zone_map = self.zone_map;
        let temperature_zones = self.temperature_zones;
        let slots = &self.slots;
        // Each Fig. 4.10 box by its zone, and with temperature zones
        // (gh:#1138) its region's copy of that composition.
        let zone_material = |b: &Fig410Box| {
            let slot = if temperature_zones {
                mat::for_zone_zoned(b.zone, region_of_box(b).index(), zone_map)
            } else if zone_map {
                mat::for_zone_mc(b.zone)
            } else {
                mat::for_zone_uniform(b.zone)
            };
            slots.m(slot).clone()
        };
        // THE REFLECTOR, explicit: every boring at its own position in solid
        // graphite, inside TECDOC Fig. 4.10's zone map. See
        // `super::reflector_geometry` for the specification and what it leaves
        // open.
        if self.frame.has_refl {
            let cells = build_reflector(
                &mut self.surfaces,
                ReflectorFrame { refl_top: self.frame.refl_top },
                ReflectorOptions {
                    withdrawn_rods: self.withdrawn_rods,
                    rod_lower_ends_zt_cm: self.rod_lower_ends_zt_cm,
                },
                &ReflectorMaterials {
                    helium: slots.m(mat::HELIUM).clone(),
                    b4c: slots.m(mat::ROD_B4C).clone(),
                    steel: slots.m(mat::ROD_STEEL).clone(),
                    iron: slots.m(mat::ROD_IRON).clone(),
                },
                zone_material,
            );
            self.root.extend(cells);
        }
    }

    /// The core as `openmc.Geometry`, before lowering: the bed lattice in
    /// its cell, then every other root cell, with the slots' materials.
    ///
    /// # Panics
    /// If [`Self::add_reflector`] has not run.
    pub(super) fn openmc_geometry(&self, bed_lattice: &openmc::HexLattice) -> openmc::Geometry {
        assert!(self.reflector_built, "call add_reflector before the geometry");
        let mut bed_cell = openmc::Cell::new(bed_lattice, self.bed_region.clone()).id(1);
        // `usize::MAX` means "surface-track the bed too", so the SAME
        // geometry can be run both ways. That is the discriminator for the
        // k = 0 failure: if surface tracking gives a sensible k on this
        // model, the delta path is at fault; if it does not, the model is.
        if self.majorant_index != usize::MAX {
            bed_cell = bed_cell.delta_tracked(self.majorant_index);
        }
        let cells = core::iter::once(bed_cell).chain(self.root.iter().cloned()).collect();
        openmc::Geometry::new(cells).materials(&self.slots.all())
    }

    /// Close the geometry around the bed lattice and return the assembled
    /// core.
    pub(super) fn finish(
        self,
        bed_lattice: openmc::HexLattice,
        tiles: usize,
        lat_pitch: f64,
        lat_height: f64,
        bed: PebbleBed,
    ) -> AssembledCore {
        let model_geometry = self.openmc_geometry(&bed_lattice);
        let geometry = model_geometry.lower().geometry;
        let Self {
            frame,
            conus_floor,
            cavity_top,
            triso_particles,
            rod_lower_ends_zt_cm,
            withdrawn_rods,
            ..
        } = self;
        let CoreFrame {
            bed_radius,
            bed_half_height,
            refl_top,
            refl_bottom,
            has_refl,
            ..
        } = frame;
        let (c, u) = (geometry.cells.len(), geometry.universes.len());
        AssembledCore {
            geometry,
            model_geometry,
            tiles,
            cells: c,
            universes: u,
            bed_radius,
            bed_half_height,
            lat_pitch,
            lat_height,
            conus_floor,
            cavity_top,
            refl_top,
            refl_bottom,
            bed: Some(bed),
            triso_particles: Some(triso_particles),
            rod_lower_end_zt_cm: (has_refl && withdrawn_rods)
                .then_some(rod_lower_ends_zt_cm[0])
                .filter(|z| rod_lower_ends_zt_cm.iter().all(|w| w.to_bits() == z.to_bits())),
            rod_lower_ends_zt_cm: (has_refl && withdrawn_rods).then_some(rod_lower_ends_zt_cm),
        }
    }
}

/// The TRISO particle and the cubic lattice that fills a 2.5 cm fuel zone
/// with it: the five shell spheres, the eight cells, and the `RectLattice`
/// with the whole-particle rejection applied per tile.
///
/// **Extracted 2026-10-13 (gh:#849), not rewritten.** The code and its
/// comments moved verbatim out of [`CoreShell::new`] so the cells of
/// [`crate::htr10_mgxs::cells`] build exactly the core's particle and
/// lattice. The core's geometry is unchanged: the full-core `Debug`
/// fingerprint was compared before and after (recorded in the commit).
pub(crate) struct TrisoBuild {
    /// Whole particles the lattice holds.
    pub(crate) n_particles: usize,
    /// TRISO layer outer radii \[cm\]: kernel, buffer, IPyC, SiC, OPyC.
    radii: [f64; 5],
    pitch_triso: f64,
    triso_axes: [(usize, f64); 3],
    r_fuel_zone: f64,
    r_part: f64,
}

impl TrisoBuild {
    /// Count and lay out the particles of one fuel zone of `design`.
    pub(crate) fn new(design: &Htr10CoreDesign) -> Self {
        let r_fuel_zone = design.fuel_zone_radius_cm;
        // Adjudicated radii (op-867c.12): TECDOC-1382, 90 um buffer -- the
        // default design's `core_design::TRISO_RADII_CM` (gh:#566).
        let tr = design.triso_radii_cm;
        let r_part = tr[4];
        // ONE offset, used both to COUNT the particles and to BUILD the lattice
        // (gh:#316). Until 2026-09-25 the count used [0.5, 0.5, 0.0] -- 8340
        // particles -- while the RectLattice below was built with (i + 0.5) centres
        // on ALL three axes (26 cells each), which holds only 8240. Every fuel
        // pebble carried 1.2 % less heavy metal than reported; sampling the built
        // core measured 0.9875 +/- 0.0014 of the paper-implied kernel fraction,
        // against 8240/8340 = 0.9880.
        //
        // ~~`[0.5, 0.5, 0.0]`, 8340 particles (+0.06 %)~~ **CHANGED 2026-10-01
        // (gh:#430):** a generic offset reaches the stated 8335 exactly. Şeker &
        // Çolak (2003) p.266 build the same whole-particle cubic lattice and state
        // that the count *"is verified to be 8335"*. The symmetric offsets tried
        // before can only move the count in symmetry shells; this one breaks the
        // symmetry, and the pitch search finds 8335 at 0.1951235 cm. That is the
        // source's specification realised, not a comparison tuned: 8335 is an
        // INPUT (Li Table 2, Şeker p.266), and the `assert_eq!` below checks the
        // built lattice holds exactly the counted number.
        const TRISO_OFFSET: [f64; 3] = [0.13, 0.37, 0.71];
        let (pitch_triso, n_particles) =
            cubic_pitch_for_count(r_part, r_fuel_zone, design.particles_per_pebble, TRISO_OFFSET);
        // A cubic lattice spanning the fuel zone; tiles outside it fall through to
        // `outer` = matrix graphite, which is exactly the "not occupied is filled
        // with graphite" the paper specifies.
        // The lattice spans the fuel-zone DIAMETER, but its tiles are assigned
        // per-tile: a particle universe where the tile centre lies within the
        // whole-particle radius, matrix graphite elsewhere. That is how a cube
        // lattice expresses a sphere-clipped array -- the same technique the bed
        // uses for its 57:43 split.
        //
        // Two earlier attempts were wrong and are recorded because each failed
        // differently. Sizing the lattice to the zone DIAMETER leaves its corner
        // tiles poking outside the sphere (26 tiles x 0.194963 = 5.069 cm against
        // 5.0 cm), which produced a stuck crossing loop -- 90 s for 400 histories.
        // Inscribing it instead (half = r/sqrt(3)) removed the loop but cut the
        // fuel from 8340 particles to 2744, making the model too dilute to multiply.
        // CEIL, not floor. The lattice must COVER the fuel-zone sphere it fills:
        // with `floor` the lattice half-width is 2.4370 cm inside a 2.5 cm sphere,
        // so the shell between them lies inside the cell but OUTSIDE the lattice.
        // `Lattice::distance` then reports a tile boundary BEHIND the particle -- a
        // negative distance-to-boundary, measured at 3.3e8 occurrences (worst
        // -2.8e4 cm), which steps the neutron backwards until it oscillates and the
        // event budget kills it. That single sign error was ending 83 % of all
        // histories. The extra ring of tiles simply carries the matrix universe.
        //
        // Per axis, the cells whose centres sit at `(k + offset) * pitch` and
        // together COVER [-r_fuel_zone, r_fuel_zone]: an offset of 0.5 gives an
        // even count centred on a cell face (26 here), 0.0 an odd count centred on
        // a cell (27 here). The covering rule is the CEIL rule above, per axis.
        let triso_axis = |off: f64| -> (usize, f64) {
            let k_lo = (-r_fuel_zone / pitch_triso - off + 0.5).floor();
            let k_hi = (r_fuel_zone / pitch_triso - off - 0.5).ceil();
            ((k_hi - k_lo) as usize + 1, (k_lo + off - 0.5) * pitch_triso)
        };
        let triso_axes = TRISO_OFFSET.map(triso_axis);
        Self {
            n_particles,
            radii: tr,
            pitch_triso,
            triso_axes,
            r_fuel_zone,
            r_part,
        }
    }

    /// The five TRISO shell spheres, in PARTICLE-local coordinates.
    pub(crate) fn shells(&self) -> Vec<openmc::Surface> {
        self.radii.iter().map(|&r| openmc::Sphere(cm_exact(r))).collect()
    }

    /// The particle universe (kernel, four coatings, matrix beyond; id
    /// [`TRISO_PARTICLE_UNIVERSE`]) and the pure-matrix universe
    /// ([`TRISO_MATRIX_UNIVERSE`]), the TRISO lattice's `outer`.
    pub(crate) fn universes(shells: &[openmc::Surface], slots: &Slots) -> [openmc::Universe; 2] {
        let cell = |id: i32, m: usize, region: openmc::Region| openmc::Cell::new(slots.m(m), region).id(id);
        let shell = |i: usize| !&shells[i] & -&shells[i + 1];
        let particle = openmc::Universe::new(vec![
            cell(8, mat::KERNEL, -&shells[0]),
            cell(9, mat::BUFFER, shell(0)),
            cell(10, mat::IPYC, shell(1)),
            cell(11, mat::SIC, shell(2)),
            cell(12, mat::OPYC, shell(3)),
            cell(13, mat::GRAPHITE, !&shells[4]),
        ])
        .id(TRISO_PARTICLE_UNIVERSE as i32);
        // TWO cells, because a cell region cannot be "everything": a single
        // outside cell leaves an undefined 0.0455 cm hole at the centre of
        // every non-particle tile, where `locate` finds no cell and the
        // history is lost. Splitting it into inside/outside the same surface
        // covers the tile completely with one material.
        let matrix = openmc::Universe::new(vec![
            cell(14, mat::GRAPHITE, !&shells[4]),
            cell(15, mat::GRAPHITE, -&shells[4]),
        ])
        .id(TRISO_MATRIX_UNIVERSE as i32);
        [particle, matrix]
    }

    /// The lattice placing the `particle` universe where a whole particle fits
    /// and `matrix` elsewhere and outside.
    ///
    /// # Panics
    /// If the built count differs from the counted one (gh:#316).
    pub(crate) fn lattice(&self, particle: &openmc::Universe, matrix: &openmc::Universe) -> openmc::RectLattice {
        let Self {
            n_particles,
            pitch_triso,
            triso_axes,
            r_fuel_zone,
            r_part,
            ..
        } = *self;
        // Whole-particle rejection, the benchmark's own rule, applied per
        // tile: keep a particle only where it lies wholly inside the zone.
        let r_keep = r_fuel_zone - r_part;
        let [(nx, x0), (ny, y0), (nz, z0)] = triso_axes;
        let c = |lo: f64, n: usize| lo + (n as f64 + 0.5) * pitch_triso;
        let mut built = 0;
        // z ascending; each plane's rows top (largest y) first, as
        // `openmc.RectLattice.universes` is written.
        let planes: Vec<Vec<Vec<openmc::Universe>>> = (0..nz)
            .map(|k| {
                (0..ny)
                    .rev()
                    .map(|j| {
                        (0..nx)
                            .map(|i| {
                                let (x, y, z) = (c(x0, i), c(y0, j), c(z0, k));
                                if x * x + y * y + z * z <= r_keep * r_keep {
                                    built += 1;
                                    particle.clone()
                                } else {
                                    matrix.clone()
                                }
                            })
                            .collect()
                    })
                    .collect()
            })
            .collect();
        // The built count MUST be the counted one -- the whole of #316.
        assert_eq!(built, n_particles, "TRISO lattice holds {built} particles but {n_particles} were counted");
        openmc::RectLattice::from_cm([triso_axes[0].1, triso_axes[1].1, triso_axes[2].1], [pitch_triso; 3], planes)
            .outer(matrix)
    }
}
