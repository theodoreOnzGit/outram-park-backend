// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// Ported from OpenMC (src/surface.cpp, src/geometry.cpp, src/particle.cpp;
// MIT licence, see LICENSE.openmc). Split out of this crate's former
// `geometry/surface.rs` and `geometry/geometry.rs` on 2026-10-02 (GitHub
// issue #486).
//
// This file is part of OUTRAM PARK. AGPL-3.0-only; see LICENSE.

//! **Transport-state work on the CSG types `outram-blender` owns.**
//!
//! Since GitHub issue #486 (2026-10-02) the CSG description and its pure
//! navigation kernel live in [`outram_blender::csg`]. What needs this crate's
//! random-number stream, scattering kinematics, materials or lattice
//! acceleration stays here, as extension traits (static dispatch, no `dyn`)
//! implemented on the moved types. They are re-exported from the old module
//! paths and from the prelude, so a `use outram_mc_libs::prelude::*` caller
//! sees no change; a caller importing the type by path brings the trait in
//! with one more `use`.
//!
//! | trait | on | methods |
//! |---|---|---|
//! | [`SurfaceKindExt`] | [`SurfaceKind`] | `diffuse_reflect`, `sphere_centre_radius`, `overlaps_voxel` |
//! | [`GeometryExt`] | [`Geometry`] | `cross_surface`, `cross_surface_in_frame`, `distance_out_of_level`, `sigma_t_at`, `validate_boundary_conditions` |

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use outram_blender::csg::cell::{HalfSpaceSense, RegionToken, SurfaceToken};
use petir::mathf::RealMath;
use outram_blender::csg::cell::TrackingMethod;
use outram_blender::csg::geometry::{BoundaryHit, Geometry, GeometryPath};
use outram_blender::csg::position::{stream, Direction, Position};
use outram_blender::csg::surface::{BoundaryType, FP_COINCIDENT};
use crate::material::material::Material;
use crate::material::nuclide::Nuclide;
use outram_blender::csg::surface::SurfaceKind;

/// Surface methods that stay in `outram-mc-libs` (GitHub #486): the white
/// boundary's cosine-law re-emission, which draws from this crate's RNG and
/// scattering kinematics, and the two virtual-lattice helpers.
pub trait SurfaceKindExt {
    /// **Diffuse** (white) reflection of `u` off this surface at `r`: re-emit
    /// into the half-space the particle came from with a **cosine-law** polar
    /// distribution about the normal and a uniform azimuth.
    ///
    /// Ported from `Surface::diffuse_reflect` (`src/surface.cpp:144`) at OpenMC
    /// `afa7a14`. Upstream, in full:
    ///
    /// ```text
    /// Direction n = this->normal(r);  n /= n.norm();
    /// const double projection = n.dot(u);
    /// const double mu = (projection >= 0.0) ? -std::sqrt(prn(seed))
    ///                                       :  std::sqrt(prn(seed));
    /// u = rotate_angle(n, mu, nullptr, seed);
    /// return u / u.norm();
    /// ```
    ///
    /// # Why `sqrt`, and why the sign flips on the projection
    ///
    /// The cosine (Lambert) law has `p(mu) = 2 mu` on `[0, 1]`, so `F(mu) = mu^2`
    /// and the inverse transform is `mu = sqrt(xi)`. That is the whole of the
    /// sampling; there is no rejection.
    ///
    /// The sign is chosen so the particle goes **back into the cell it came
    /// from**. `projection = n . u` is positive when the incident direction
    /// already points along the outward normal, and in that case the outgoing
    /// cosine about `n` must be negative. Getting this backwards does not crash:
    /// it emits the particle out of the problem, which reads as leakage and is
    /// the same silent-wrong-answer shape this whole boundary condition exists
    /// to remove.
    ///
    /// # This is NOT the Wigner-Seitz white boundary
    ///
    /// `examples/lump_self_shielding_scan.rs` has its own `CellBoundary::White`,
    /// which re-enters at a **uniformly random point** on the sphere with a
    /// cosine-distributed inward direction. That is the lattice-cell (Wigner-
    /// Seitz) closure and it is a *different* condition: it randomises position
    /// as well as direction, which is what destroys the impact-parameter memory
    /// that made specular reflection wrong by +39-50 % there. This one keeps the
    /// crossing point and randomises only the direction, exactly as upstream's
    /// surface `WhiteBC` does. Checked and deliberately not unified: they are
    /// two conditions that share a name, not one condition implemented twice.
    fn diffuse_reflect(&self, r: Position, u: Direction, seed: &mut u64) -> Direction;
    /// Centre `[x0, y0, z0]` (cm) and radius (cm), for surfaces that have them.
    ///
    /// `Some` for [`Sphere`] only; `None` for every other variant. Mirrors
    /// `Surface::get_center` / `Surface::get_radius` in the vendored
    /// `liangjg/openmc` `virtual_lattice` fork
    /// (`include/openmc/surface.h:88`, `src/surface.cpp:762`), where the base
    /// class returns an empty vector and only `SurfaceSphere` overrides them.
    ///
    /// Used by [`crate::geometry::virtual_lattice`] to place TRISO kernels in
    /// voxels and to test point containment.
    fn sphere_centre_radius(&self) -> Option<([f64; 3], f64)>;
    /// Does this surface overlap the axis-aligned voxel of half-extent
    /// `pitch/2` centred at `centre` (both cm)?
    ///
    /// Ported from `Surface::triso_in_mesh` in the vendored `liangjg/openmc`
    /// `virtual_lattice` fork (`src/surface.cpp`). Used by
    /// [`crate::geometry::virtual_lattice::VirtualLattice::build`] to decide
    /// bucket membership.
    ///
    /// # Only `Sphere` is implemented — and that matches upstream
    ///
    /// Upstream declares `triso_in_mesh` as a virtual on the base `Surface` and
    /// overrides it on all 15 concrete types, but **14 of those 15 overrides
    /// are five-line `return false;` stubs**. Only `SurfaceSphere`
    /// (`src/surface.cpp:724`, 42 lines) carries real logic. The arms below are
    /// written out one per variant rather than collapsed into a wildcard so the
    /// correspondence with upstream stays one-to-one and diffable, and so
    /// adding a variant forces a decision here.
    ///
    /// The practical consequence: a virtual lattice only ever accelerates
    /// spheres. Handing it a cylinder or plane registers that surface in no
    /// voxel, and a traversal will never report it — see
    /// [`crate::geometry::virtual_lattice::BuildReport::unregistered`], which
    /// makes the omission observable rather than silent.
    ///
    /// # Sphere test
    ///
    /// Standard sphere-versus-AABB check: accumulate the squared distance from
    /// the centre to the box along each axis (zero on axes where the centre
    /// lies within the slab), and compare against the radius.
    ///
    /// Upstream writes `sqrt(dis_x + dis_y + dis_z) < radius_`; this port
    /// compares `d2 < r*r` instead. The two are identical for non-negative
    /// operands, and the squared form avoids a `sqrt` in a build loop that runs
    /// 27 times per TRISO particle. The comparison stays **strict**, as
    /// upstream: a sphere exactly tangent to a voxel face is *not* registered
    /// in it.
    fn overlaps_voxel(&self, centre: [f64; 3], pitch: [f64; 3]) -> bool;
}

impl SurfaceKindExt for SurfaceKind {
    #[inline]
    fn diffuse_reflect(&self, r: Position, u: Direction, seed: &mut u64) -> Direction {
        // Upstream's order, bit for bit (gh:#2205): the normal as
        // `Surface::normal` returns it, divided by its length once, then
        // `rotate_angle` and `u / u.norm()`.
        let n = self.normal_unnormalised(r);
        let norm = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let n = Direction::new(n[0] / norm, n[1] / norm, n[2] / norm);

        let projection = n.u * u.u + n.v * u.v + n.w * u.w;
        let xi = crate::rng::lcg::prn(seed);
        let mu = if projection >= 0.0 {
            -xi.sqrt()
        } else {
            xi.sqrt()
        };

        // `rotate_angle`, not `rotate_direction`: the two differ when the
        // direction is along +-z, as a z-plane's normal is.
        unit_direction(crate::physics::scatter::rotate_angle_openmc(n, mu, None, seed))
    }

    #[inline]
    fn sphere_centre_radius(&self) -> Option<([f64; 3], f64)> {
        match self {
            Self::Sphere(s) => Some(([s.x0, s.y0, s.z0], s.r)),
            _ => None,
        }
    }

    #[inline]
    fn overlaps_voxel(&self, centre: [f64; 3], pitch: [f64; 3]) -> bool {
        match self {
            Self::Sphere(s) => {
                let c = [s.x0, s.y0, s.z0];
                let mut d2 = 0.0;
                for d in 0..3 {
                    let lo = centre[d] - pitch[d] / 2.0;
                    let hi = centre[d] + pitch[d] / 2.0;
                    let gap = if c[d] < lo {
                        lo - c[d]
                    } else if c[d] > hi {
                        c[d] - hi
                    } else {
                        0.0
                    };
                    d2 += gap * gap;
                }
                d2 < s.r * s.r
            }
            // The 14 upstream stubs. Not "unimplemented here" — upstream
            // returns false for all of these too (see the doc comment above).
            Self::XPlane(_) => false,
            Self::YPlane(_) => false,
            Self::ZPlane(_) => false,
            Self::Plane(_) => false,
            Self::XCylinder(_) => false,
            Self::YCylinder(_) => false,
            Self::ZCylinder(_) => false,
            Self::XCone(_) => false,
            Self::YCone(_) => false,
            Self::ZCone(_) => false,
            Self::Quadric(_) => false,
            Self::XTorus(_) => false,
            Self::YTorus(_) => false,
            Self::ZTorus(_) => false,
        }
    }
}

/// Post-crossing state returned by [`Geometry::cross_surface`].
///
/// Feed `r`, `u` and `on_surface` straight back into the transport loop's next
/// [`Geometry::locate`] call; `alive` is `false` only for a vacuum (leak)
/// crossing, where the other fields are the escape state.
#[derive(Debug, Clone, Copy)]
pub struct SurfaceCrossing {
    /// Position \[cm\] just across the surface (nudged off it — see
    /// [`Geometry::cross_surface`]).
    pub r: Position,
    /// Outgoing unit direction — reflected for a reflective surface, unchanged
    /// for a transmissive one.
    pub u: Direction,
    /// `false` if the crossing killed the particle (vacuum boundary = leak).
    pub alive: bool,
    /// The surface just crossed and **which side of it the particle is now on**.
    /// [`SurfaceToken::NONE`] for a vacuum crossing (the history is over).
    pub on_surface: SurfaceToken,
}

/// Which side of `surf` a particle leaving along `u_out` from the crossing point
/// `r` ends up on.
///
/// Purely geometric, and independent of any cell's region definition: the
/// outward normal points in the direction `evaluate` increases, so a particle
/// travelling with `u_out · n > 0` is heading into the positive (outside)
/// half-space. This is how OpenMC signs its surface token when the region is not
/// a simple intersection (`Region::distance_complex`, `src/cell.cpp:1013`), and
/// it is used here for every crossing because it needs no assumption about how
/// the region was written.
#[inline]
fn outgoing_side(surf: &SurfaceKind, r: Position, u_out: Direction, i_surf: usize) -> SurfaceToken {
    let n = surf.normal(r);
    let dot = u_out.u * n.u + u_out.v * n.v + u_out.w * n.w;
    let sense = if dot > 0.0 {
        HalfSpaceSense::Outside
    } else {
        HalfSpaceSense::Inside
    };
    SurfaceToken::on(i_surf, sense)
}

/// Geometry methods that stay in `outram-mc-libs` (GitHub #486): crossing a
/// surface (boundary conditions, nudging, corner and diffuse reflection),
/// leaving a tracking region, the cross-section lookup and the pre-run
/// boundary-condition check.
pub trait GeometryExt {
    /// **Distance to leave the region at coordinate level `level`** — the
    /// extent of a delta-tracked region, which [`Geometry::distance_to_boundary`]
    /// cannot give.
    ///
    /// NEW WORK, no OpenMC counterpart (`bn:op-867c.4`).
    ///
    /// # Why the ordinary query is the wrong one
    ///
    /// `distance_to_boundary` takes the minimum over **every** level, so inside
    /// a pebble bed it returns the next TRISO or pebble surface — metres inside
    /// the region, and of no interest to a delta tracker, which is precisely
    /// the machinery that exists to *not* stop at those surfaces. What a delta
    /// flight must stop at is the boundary of the region that chose delta
    /// tracking, i.e. the cell at [`GeometryPath::tracking_level`].
    ///
    /// # What it returns
    ///
    /// The distance along the ray at which the particle leaves that cell,
    /// counting both its bounding surfaces and — if that level is a lattice
    /// tile — the tile edge. `f64::INFINITY` if it does not leave.
    ///
    /// Levels **deeper** than `level` are deliberately ignored: they are inside
    /// the region. Levels **shallower** are also ignored, because leaving an
    /// ancestor implies leaving this cell, and that crossing will be found on
    /// the next `locate` anyway. Including them would truncate delta flights at
    /// boundaries the tracker should stream straight through.
    ///
    /// Returns `INFINITY` for an out-of-range `level` rather than panicking: a
    /// too-*large* exit distance is caught by the enclosing tracker on the next
    /// locate, whereas a panic would take down a run over a stale index.
    fn distance_out_of_level(&self, path: &GeometryPath, level: usize) -> f64;
    /// **Whether a delta flight may pass straight through the surfaces inside
    /// its region** (NEW WORK, no OpenMC counterpart).
    ///
    /// `false` if any cell declares surface tracking (a surface-tracked island
    /// inside a delta region must not be tunnelled through), or if a cell of a
    /// non-root universe uses a surface with a boundary condition (a flight
    /// bounded only by the outer levels would pass it). One pass over the
    /// cells.
    fn delta_can_skip_internal_surfaces(&self) -> bool;
    /// **The boundary a delta flight stops at**: the nearest surface or
    /// lattice edge over the levels from the root down to the one that
    /// declared the tracking method (`GeometryPath::tracking_level`). Surfaces
    /// deeper than that are inside the delta region and are not stops. NEW
    /// WORK; only valid when [`Self::delta_can_skip_internal_surfaces`].
    fn distance_to_delta_boundary(&self, path: &GeometryPath) -> BoundaryHit;
    /// Total macroscopic cross section of the cell a point is in — a convenience
    /// for delta-tracking majorant lookups. `None` if the point is lost (outside
    /// the geometry) or in a void cell.
    ///
    /// `materials`/`nuclides` are the global arrays the leaf material indexes into.
    fn sigma_t_at(
        &self,
        r: Position,
        u: Direction,
        e: f64,
        materials: &[Material],
        nuclides: &[Nuclide],
    ) -> Option<f64>;
    /// Reject boundary conditions this crate cannot honestly transport, **before**
    /// a run starts.
    ///
    /// # Why this exists (GitHub #259)
    ///
    /// Until 2026-09-22 `White` and `Periodic` both fell through to the
    /// specular-reflection arm of [`Self::cross_surface`] under a comment
    /// reading *"approximated as reflective (documented gap)"*. That is not an
    /// approximation in the useful sense: a periodic lattice without mirror
    /// symmetry -- a rotated hex assembly, a checkerboard, an off-centre rod
    /// bank -- has a genuinely different answer under the two conditions, and
    /// the run completed and returned a plausible `k` either way. It is the same
    /// failure shape as GitHub #187, where a specularly reflective sphere
    /// conserved impact parameter and produced a flat +39-50 % offset that read
    /// as a physics result.
    ///
    /// `White` is now implemented ([`SurfaceKind::diffuse_reflect`]), so it
    /// passes. ~~`Periodic` is not, so it is refused here rather than aliased.~~
    /// **CORRECTED 2026-11-14:** a translational periodic pair
    /// (`BoundaryType::PeriodicWith`, parallel planes) is ported and checked
    /// here by [`translational_periodic_translation`]; an unpaired `Periodic`
    /// is refused here rather than aliased. ~~A rotational pair is refused.~~
    /// **CORRECTED 2026-11-14 (later):** a rotational pair about a coordinate
    /// axis through the origin is ported too ([`periodic_transform`],
    /// `RotationalPeriodicBC`); only a malformed pair (not planes, no common
    /// zero normal component, off the origin, angle not dividing 360 degrees,
    /// no cell using the surface) is refused.
    ///
    /// # What it does not check
    ///
    /// Only the boundary conditions. It is not a geometry validator: it says
    /// nothing about whether surfaces close a region, whether cells overlap, or
    /// whether a lattice is filled.
    ///
    /// # Errors
    ///
    /// Returns the index and a description of the first surface carrying an
    /// unimplemented boundary condition.
    fn validate_boundary_conditions(&self) -> Result<(), String>;
    /// Apply a surface crossing to a global position/direction and return the
    /// post-crossing state.
    ///
    /// The particle is assumed already streamed to the surface at global `r`.
    /// A **reflective** surface reflects `u` about its outward normal; a
    /// **vacuum** surface kills the particle (leak); a transmissive crossing
    /// passes through unchanged. The returned position is nudged a hair
    /// **across the surface, along its normal**, and the returned
    /// [`SurfaceCrossing::on_surface`] records which side the particle ended up
    /// on, so the next [`Geometry::locate`] is unambiguous.
    ///
    /// # Why the outgoing side must be recorded, not re-derived
    ///
    /// After the crossing the particle sits (to within round-off) *on* the
    /// surface, where the sign of `Surface::evaluate` is decided by rounding
    /// rather than by geometry — worst at **grazing incidence on a curved
    /// surface**, where the tangential step dominates. A membership test that
    /// re-evaluates that sign can put the particle back in the cell it was
    /// leaving; the next `distance_to_boundary` then finds no forward surface
    /// (the one it sits on is suppressed as coincident), so the particle streams
    /// to infinity and the history leaks. On a concentric-shell pebble that lost
    /// 85 % of source neutrons (GitHub #168). The outgoing side is known exactly
    /// here — it is the sign of `u_out · n` — so it is recorded and carried,
    /// exactly as OpenMC carries its signed surface token
    /// (`src/particle.cpp:344`, and `surface() = -surface()` on reflection at
    /// `:795`).
    ///
    /// The nudge is a second, independent guard belonging to *this* crate's
    /// tracker (OpenMC does not nudge): it is taken along the surface **normal**
    /// so `evaluate` changes sign no matter how tangent `u_out` is, plus a step
    /// along `u_out` so a grazing particle makes tangential progress and does not
    /// re-hit the same point. See `nudge_across`.
    ///
    /// Mirrors the boundary-condition dispatch in `Particle::cross_surface`
    /// (`src/particle.cpp:659`), reduced to the ~~vacuum/reflective/transmissive
    /// cases this crate implements~~ **CORRECTED 2026-10-03:** cases this crate
    /// implements, which are vacuum, reflective, transmissive and **white**
    /// (diffuse re-emission, since GitHub #259); a **periodic** surface panics
    /// here, and [`Self::validate_boundary_conditions`] refuses it before a run.
    /// **Since 2026-11-14** a translational periodic pair
    /// (`BoundaryType::PeriodicWith`) is ported (`TranslationalPeriodicBC`);
    /// ~~only an unpaired or rotational periodic surface still panics~~
    /// **CORRECTED 2026-11-14 (later):** rotational pairs are ported
    /// (`RotationalPeriodicBC`); only an unpaired or malformed periodic
    /// surface still panics.
    fn cross_surface(
        &self,
        i_surf: usize,
        r: Position,
        u: Direction,
        seed: &mut u64,
    ) -> SurfaceCrossing;
    /// Apply a boundary condition **in the coordinate frame the surface actually
    /// lives in** — the only correct way to cross a surface inside a lattice or
    /// a filled universe.
    ///
    /// # Why [`Self::cross_surface`] alone is not enough
    ///
    /// `cross_surface` evaluates `surf.normal(r)` at the position it is handed.
    /// A surface declared inside a nested universe is defined about **that
    /// universe's origin**, so handing it a *global* position computes the
    /// normal about the wrong centre. For a plane the normal is constant and
    /// nothing goes wrong, which is why root-universe geometries never showed
    /// it; for a sphere the normal is radial and the error is total.
    ///
    /// The consequence is not a crash. `nudge_across` pushes the particle
    /// `1e-9` along that wrong normal, so it can land back on the side it came
    /// from, and the following `locate` then reports the cell it was leaving.
    /// The whole next flight segment is attributed to the wrong material.
    ///
    /// **Measured on the 3x3x3 TRISO lattice (2026-09-14): 37.4 % of kernel
    /// sphere crossings mis-assigned the next segment; 0.0 % of the
    /// root-universe box-plane crossings.** That perfect separation by frame is
    /// what identified this. It is invisible without a material contrast — the
    /// wrong cell holds the same material — and invisible to a static point
    /// check, because that never crosses anything.
    ///
    /// # How the conversion is exact
    ///
    /// **CORRECTED 2026-12-24** (gh:#2201): below a rotating cell the point and
    /// direction are taken down with [`Geometry::to_level_frame`] instead. In
    /// the unrotated case described here,
    /// nested frames in this crate are **pure translations** (no rotation), as
    /// [`Geometry::distance_to_boundary`] already relies on. So the global frame
    /// and level `coord_level` differ by a constant offset and a direction
    /// needs no transformation at all.
    ///
    /// That offset is read from [`Coord::offset`], which `locate` accumulates
    /// on the way down. It is **not** recovered as
    /// `levels[0].r - levels[coord_level].r`: that subtraction is catastrophic
    /// cancellation, and the ~1e-16 error it leaves is amplified to `1e-9` by
    /// the `dot == 0.0` branch in `nudge_across` — see [`Coord::offset`] and
    /// `tests/cell_translation.rs`.
    ///
    /// `r_global` is the crossing point in global coordinates — i.e. after
    /// streaming to the boundary, not the position the path was located at.
    fn cross_surface_in_frame(
        &self,
        i_surf: usize,
        path: &GeometryPath,
        coord_level: usize,
        r_global: Position,
        u: Direction,
        seed: &mut u64,
    ) -> SurfaceCrossing;
}

impl GeometryExt for Geometry {
    fn distance_out_of_level(&self, path: &GeometryPath, level: usize) -> f64 {
        let Some(coord) = path.levels.get(level) else {
            return f64::INFINITY;
        };
        let cell = &self.cells[coord.cell];
        let (d_surf, _) =
            cell.distance_to_boundary(coord.r, coord.u, &self.surfaces, path.token_at(level));
        let mut best = d_surf;
        if let Some(l_idx) = coord.lattice {
            let d_tile = self.lattices[l_idx]
                .distance(coord.r, coord.u, coord.lattice_index)
                .0;
            if d_tile < best {
                best = d_tile;
            }
        }
        best
    }

    fn delta_can_skip_internal_surfaces(&self) -> bool {
        if self.cells.iter().any(|c| c.tracking == Some(TrackingMethod::Surface)) {
            return false;
        }
        !self
            .universes
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != self.root_universe)
            .flat_map(|(_, universe)| universe.cell_indices.iter())
            .flat_map(|&c| self.cells[c].region.iter())
            .any(|token| match token {
                RegionToken::HalfSpace { surface_idx, .. } => {
                    !matches!(self.surfaces[*surface_idx].bc(), BoundaryType::Transmissive)
                }
                _ => false,
            })
    }

    fn distance_to_delta_boundary(&self, path: &GeometryPath) -> BoundaryHit {
        if path.levels.len() <= path.tracking_level + 1 {
            return self.distance_to_boundary(path);
        }
        let outer = GeometryPath {
            levels: path.levels[..=path.tracking_level].to_vec(),
            material: path.material,
            on_surface: path.on_surface,
            tracking: path.tracking,
            tracking_level: path.tracking_level,
            on_level: path.on_level,
        };
        self.distance_to_boundary(&outer)
    }

    fn sigma_t_at(
        &self,
        r: Position,
        u: Direction,
        e: f64,
        materials: &[Material],
        nuclides: &[Nuclide],
    ) -> Option<f64> {
        let path = self.locate(r, u, SurfaceToken::NONE)?;
        let m = path.material?;
        Some(materials[m].macro_xs_total(e, nuclides))
    }

    fn validate_boundary_conditions(&self) -> Result<(), String> {
        for (i, surf) in self.surfaces.iter().enumerate() {
            if let BoundaryType::PeriodicWith(j) = surf.bc() {
                periodic_transform(self, i, j)?;
                continue;
            }
            if surf.bc() == BoundaryType::Periodic {
                return Err(format!(
                    "surface {i} declares a Periodic boundary condition with no partner \
                     (GitHub #259). Name the partner with BoundaryType::PeriodicWith(j); \
                     OpenMC's search for an unnamed partner is not ported. Reflective is NOT a substitute -- the two differ on any \
                     lattice without mirror symmetry, which is the case periodic exists \
                     for. Use Reflective only if that is genuinely the problem you mean."
                ));
            }
        }
        Ok(())
    }

    fn cross_surface(
        &self,
        i_surf: usize,
        r: Position,
        u: Direction,
        seed: &mut u64,
    ) -> SurfaceCrossing {
        let surf = &self.surfaces[i_surf];
        match surf.bc() {
            BoundaryType::Vacuum => SurfaceCrossing {
                r,
                u,
                alive: false,
                on_surface: SurfaceToken::NONE,
            },
            // ~~"White/Periodic are approximated as reflective (documented
            // gap)."~~ **CORRECTED 2026-09-22 (GitHub #259).** White is now its
            // own condition and Periodic is refused rather than aliased. Both
            // used to fall through to the specular arm and return a plausible
            // `k` while answering a different problem.
            BoundaryType::White => {
                // Upstream applies `diffuse_reflect` to the struck surface and
                // nothing else (`WhiteBC::handle_particle`,
                // `src/boundary_condition.cpp:56`). It deliberately does NOT go
                // through any corner treatment:
                // fix for SPECULAR corners, where composing the mirror off each
                // coincident wall is what stops a corner leaking. A cosine
                // re-emission has no such composition -- the outgoing direction
                // is already distributed about one normal, and re-diffusing it
                // off a second wall would sample the wrong distribution rather
                // than fix anything.
                // `u /= u.norm()`, then `cross_reflective_bc`, which leaves
                // the particle on the surface (no nudge, gh:#2205).
                let u_new = unit_direction(surf.diffuse_reflect(r, u, seed));
                SurfaceCrossing {
                    r,
                    u: u_new,
                    alive: true,
                    on_surface: outgoing_side(surf, r, u_new, i_surf),
                }
            }
            BoundaryType::PeriodicWith(j) => {
                // `TranslationalPeriodicBC::handle_particle`
                // (`src/boundary_condition.cpp:133-145`): shift the position by
                // the pair's translation, keep the direction, and put the
                // particle on the partner surface on the side it was heading
                // to (`new_surface = p.surface() > 0 ? j+1 : -(j+1)`; the
                // partner's normal is parallel, so that is the sign of
                // `u . n_j`). A ROTATIONAL pair (`RotationalPeriodicBC::
                // handle_particle`, `:227`) also rotates the position and the
                // direction about the axis, by [`PeriodicTransform::apply`];
                // its `flip_sense_` bookkeeping is replaced by the same
                // `u_out . n_j` sign, which is the side the particle enters
                // on by construction. Albedo is not ported (no albedo field here).
                // Upstream then relocates from the root
                // (`Particle::cross_periodic_bc`); the caller's `locate`
                // after this crossing does the same.
                let transform = periodic_transform(self, i_surf, j)
                    .unwrap_or_else(|e| panic!("{e}"));
                let partner = &self.surfaces[j];
                let (r_new, u_new) = transform.apply(r, u);
                // Left on the partner surface, as upstream (gh:#2205).
                // ~~Nudged off it~~ until 2026-12-24 (gh:#2201).
                SurfaceCrossing {
                    r: r_new,
                    u: u_new,
                    alive: true,
                    on_surface: outgoing_side(partner, r_new, u_new, j),
                }
            }
            BoundaryType::Periodic => {
                // A loud failure, on purpose. Periodic needs a PARTNER surface
                // and a translation or rotation between the two
                // (`TranslationalPeriodicBC` / `RotationalPeriodicBC`,
                // `include/openmc/boundary_condition.h:124`, `:141`), and a
                // plain `Periodic` carries no partner (a named one is
                // `PeriodicWith`, handled above). With none there is no honest
                // behaviour available here: reflecting is a different problem
                // and so is vacuum.
                //
                // ~~[`Geometry::validate_boundary_conditions`] rejects these at
                // construction so a run cannot reach this point.~~ **CORRECTED
                // 2026-10-03:** nothing calls `validate_boundary_conditions` at
                // construction or in a driver (only
                // `tests/white_boundary_vs_openmc.rs` does), so a run CAN reach
                // this point unless its caller validates first. This arm is the
                // backstop that turns that into a loud failure.
                panic!(
                    "surface {i_surf} declares a Periodic boundary condition, which is not \
                     implemented (GitHub #259). Until 2026-09-22 it was silently aliased to \
                     Reflective, which answers a DIFFERENT problem on any lattice without \
                     mirror symmetry. Call Geometry::validate_boundary_conditions() at \
                     construction to catch this before transport starts."
                );
            }
            BoundaryType::Reflective => {
                // Off the crossed surface only, as `ReflectiveBC::handle_particle`
                // does; at a corner the next crossing reflects off the other.
                // ~~Every reflective surface through the point was composed in
                // one step.~~ **REMOVED 2026-12-24** (gh:#2201): a workaround for
                // the old 1e-9 cm nudge, not in OpenMC, and it left OpenMC's
                // `quadric_surfaces` regression deck different in one generation.
                // `u /= u.norm()`.
                let u_new = unit_direction(surf.reflect(r, u));
                // ~~The particle was nudged 1e-9 cm back inside.~~ **CHANGED
                // 2026-12-22 (gh:#2150):** `cross_reflective_bc` leaves the
                // position on the surface and flips the surface token, as the
                // transmissive arm below does.
                SurfaceCrossing {
                    r,
                    u: u_new,
                    alive: true,
                    on_surface: outgoing_side(surf, r, u_new, i_surf),
                }
            }
            BoundaryType::Transmissive => {
                // Keep `r` exact on the surface, matching OpenMC's
                // `Particle::cross_surface`: `on_surface` carries the outgoing
                // side so the next `locate` selects the far-side cell without a
                // 1e-9 cm nudge (with the `TINY_BIT` retry in `transport_csg`
                // as the grazing-incidence fallback).
                SurfaceCrossing {
                    r,
                    u,
                    alive: true,
                    on_surface: outgoing_side(surf, r, u, i_surf),
                }
            }
        }
    }

    fn cross_surface_in_frame(
        &self,
        i_surf: usize,
        path: &GeometryPath,
        coord_level: usize,
        r_global: Position,
        u: Direction,
        seed: &mut u64,
    ) -> SurfaceCrossing {
        // Root level, or a malformed level index: global IS the local frame.
        if coord_level == 0 || coord_level >= path.levels.len() {
            return self.cross_surface(i_surf, r_global, u, seed);
        }
        // The exact offset carried down by `locate`, NOT `levels[0].r -
        // levels[coord_level].r`. The subtraction form is catastrophic
        // cancellation and its ~1e-16 error is amplified to 1e-9 by the
        // `dot == 0.0` branch in `nudge_across` — see [`Coord::offset`].
        // In a rotated frame `global - offset` is not the local point: take
        // the point and direction down the levels, so the side of the surface
        // the particle is on is judged in the surface's own frame. A
        // transmissive surface moves neither; a boundary condition in a
        // rotated frame is not ported (`Cell::rotation`).
        if self.rotated_above(path, coord_level) {
            assert!(
                self.surfaces[i_surf].bc() == crate::geometry::surface::BoundaryType::Transmissive,
                "surface {i_surf} has a boundary condition inside a rotated universe, which is not supported"
            );
            let (r_local, u_local) = self.to_level_frame(path, coord_level, r_global, u);
            let crossed = self.cross_surface(i_surf, r_local, u_local, seed);
            return SurfaceCrossing { r: r_global, u, ..crossed };
        }
        let offset = path.levels[coord_level].offset;
        let local = r_global - offset;
        let crossed = self.cross_surface(i_surf, local, u, seed);
        // A crossing that did not move the point keeps the global position bit
        // for bit: `(r - offset) + offset` can differ from `r` by an ulp, which
        // made the transport loop search again from the root and re-derive the
        // tile-local position, where OpenMC keeps each level's (gh:#2150).
        let unmoved = crossed.r.x.to_bits() == local.x.to_bits()
            && crossed.r.y.to_bits() == local.y.to_bits()
            && crossed.r.z.to_bits() == local.z.to_bits();
        SurfaceCrossing {
            r: if unmoved { r_global } else { crossed.r + offset },
            ..crossed
        }
    }
}

/// `FP_PRECISION` (`include/openmc/constants.h`).
const FP_PRECISION: f64 = 1.0e-14;

/// What a periodic pair does to a particle crossing from `i_surf` to its
/// partner: the **translational** shift of `TranslationalPeriodicBC`, or the
/// **rotation about a coordinate axis** of `RotationalPeriodicBC`
/// (GitHub #259). Chosen by upstream's own test in
/// `prepare_boundary_conditions` (`src/surface.cpp:1405-1430`): parallel
/// normals give a translation, anything else a rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PeriodicTransform {
    /// Shift the position by this vector; the direction is untouched.
    Translation(Position),
    /// Rotate position and direction about the coordinate axis through the
    /// origin whose index is `axis` (0 = x, 1 = y, 2 = z) by `angle` \[rad\].
    Rotation {
        /// `zero_axis_idx_` upstream: the axis the planes are parallel to.
        axis: usize,
        /// Signed rotation angle \[rad\], right-handed about `axis`.
        angle: f64,
    },
}

impl PeriodicTransform {
    /// Apply the transform to a crossing at `r` with direction `u`, returning
    /// the new position and (unit) direction.
    ///
    /// Translation: `(r + t, u)`, with `u` returned bit for bit. Rotation:
    /// `RotationalPeriodicBC::handle_particle` (`src/boundary_condition.cpp:
    /// 227-262`, OpenMC `8f79d9d`), i.e. for the axis triple
    /// `(zero, a1, a2)` (x: y, z; y: z, x; z: x, y) the zero component is
    /// kept and `a1' = cos a1 - sin a2`, `a2' = sin a1 + cos a2`, then the
    /// direction is renormalised. `cos`/`sin` go through petir's `RealMath`
    /// (GitHub #1504), not the platform libm.
    pub fn apply(&self, r: Position, u: Direction) -> (Position, Direction) {
        match *self {
            Self::Translation(t) => (r + t, u),
            Self::Rotation { axis, angle } => {
                let (c, s) = (angle.r_cos(), angle.r_sin());
                let a1 = (axis + 1) % 3;
                let a2 = (axis + 2) % 3;
                let rotate = |v: [f64; 3]| {
                    let mut o = [0.0; 3];
                    o[axis] = v[axis];
                    o[a1] = c * v[a1] - s * v[a2];
                    o[a2] = s * v[a1] + c * v[a2];
                    o
                };
                let ro = rotate([r.x, r.y, r.z]);
                let uo = rotate([u.u, u.v, u.w]);
                let n = (uo[0] * uo[0] + uo[1] * uo[1] + uo[2] * uo[2]).sqrt();
                (
                    Position::new(ro[0], ro[1], ro[2]),
                    Direction::new(uo[0] / n, uo[1] / n, uo[2] / n),
                )
            }
        }
    }
}

/// The sense (+1 outside / -1 inside) in which `surf` first appears in a cell
/// region: upstream's `periodic_sense_map` fill (`prepare_boundary_conditions`,
/// `src/surface.cpp:1347-1360`). The sign is read off the raw token, ignoring
/// operators, exactly as `Cell::surfaces()` does upstream.
fn periodic_surface_sense(geom: &Geometry, surf: usize) -> Option<f64> {
    for cell in &geom.cells {
        for tok in &cell.region {
            if let RegionToken::HalfSpace { surface_idx, sense } = tok {
                if *surface_idx == surf {
                    return Some(match sense {
                        HalfSpaceSense::Outside => 1.0,
                        HalfSpaceSense::Inside => -1.0,
                    });
                }
            }
        }
    }
    None
}

/// The transform carrying a particle from periodic surface `i_surf` to its
/// partner `j_surf`, with every upstream pairing check applied.
///
/// Ports the `TranslationalPeriodicBC` constructor
/// (`src/boundary_condition.cpp:73-131`), the `RotationalPeriodicBC`
/// constructor (`:152-225`) and the pairing logic of
/// `prepare_boundary_conditions` (`src/surface.cpp:1411-1470`), OpenMC
/// `8f79d9d`. Both surfaces must be planes and the partner must name
/// `i_surf` back (new here: upstream stores the pair once). If the unit
/// normals at the origin are parallel (`|1 - n1 . n2| < FP_PRECISION`) the pair
/// is translational. Otherwise it is rotational, and then:
///
/// * each normal needs a component that is zero, and the two must share one:
///   the first of x, y, z that is zero in both is the rotation axis;
/// * both planes must pass through the origin (`|evaluate(0)| <= FP_COINCIDENT`),
///   since only rotations about the origin are supported;
/// * the angle is `atan2((n1 x n2) . a, n1 . n2)` with `n1 = s_i n_i` and
///   `n2 = -s_j n_j`, where `s` is the sense with which the surface bounds a
///   cell. `n1` is the normal pointing into that cell at surface `i`, `n2`
///   the one pointing out of it at surface `j`, so the rotation takes a
///   particle leaving through `i` to one entering through `j`. Surface `j`'s
///   own transform gets the opposite angle.
///
/// Upstream warns when the angle does not divide 360 degrees; this port
/// refuses, because a wedge that does not tile the circle cannot be a
/// periodic cell and a warning is easy to miss.
///
/// # Errors
///
/// A description of the first violated condition.
pub fn periodic_transform(
    geom: &Geometry,
    i_surf: usize,
    j_surf: usize,
) -> Result<PeriodicTransform, String> {
    let n = geom.surfaces.len();
    if j_surf >= n || j_surf == i_surf {
        return Err(format!(
            "surface {i_surf} is periodic with partner {j_surf}, which is not another \
             surface of this geometry ({n} surfaces) (GitHub #259)"
        ));
    }
    let surf1 = &geom.surfaces[i_surf];
    let surf2 = &geom.surfaces[j_surf];
    if surf2.bc() != BoundaryType::PeriodicWith(i_surf) {
        return Err(format!(
            "surface {i_surf} is periodic with partner {j_surf}, but surface {j_surf} \
             declares {:?}, not PeriodicWith({i_surf}) (GitHub #259)",
            surf2.bc()
        ));
    }
    for (k, s) in [(i_surf, surf1), (j_surf, surf2)] {
        if !matches!(
            s,
            SurfaceKind::XPlane(_)
                | SurfaceKind::YPlane(_)
                | SurfaceKind::ZPlane(_)
                | SurfaceKind::Plane(_)
        ) {
            return Err(format!(
                "Surface {k} is an invalid type for periodic BCs. Only \
                 planes are supported for these BCs."
            ));
        }
    }
    let origin = Position::new(0.0, 0.0, 0.0);
    let n1 = unit_direction(surf1.normal(origin));
    let n2 = unit_direction(surf2.normal(origin));
    let dot = n1.u * n2.u + n1.v * n2.v + n1.w * n2.w;
    if (1.0 - dot).abs() < FP_PRECISION {
        // Signed distance from the origin to each plane along surf1's normal,
        // computed exactly as upstream does: along `(A, B, C)` as written,
        // not the unit normal (gh:#2201: the two differ in the last bit).
        let [a, b, c] = surf1.normal_unnormalised(origin);
        let u = Direction::new(a, b, c);
        let d = signed_plane_offset(surf2, u) - signed_plane_offset(surf1, u);
        return Ok(PeriodicTransform::Translation(Position::new(u.u * d, u.v * d, u.w * d)));
    }

    // Rotational pair.
    for (k, nk) in [(i_surf, n1), (j_surf, n2)] {
        if nk.u.abs() > FP_PRECISION && nk.v.abs() > FP_PRECISION && nk.w.abs() > FP_PRECISION {
            return Err(format!(
                "The normal ({}, {}, {}) of the periodic surface ({k}) does not contain any \
                 component with a zero value. A rotational periodic BC requires one \
                 component which is zero for both plane normals (GitHub #259).",
                nk.u, nk.v, nk.w
            ));
        }
    }
    let zero = |d: Direction| {
        [d.u.abs() <= FP_PRECISION, d.v.abs() <= FP_PRECISION, d.w.abs() <= FP_PRECISION]
    };
    let (z1, z2) = (zero(n1), zero(n2));
    let Some(axis) = (0..3).find(|&k| z1[k] && z2[k]) else {
        return Err(format!(
            "surfaces {i_surf} and {j_surf} are a periodic pair with no component that is \
             0.0 in both normals: the planes are not periodic about the X, Y or Z axis, \
             which is not supported (GitHub #259)."
        ));
    };
    for (k, s) in [(i_surf, surf1), (j_surf, surf2)] {
        if s.evaluate(origin).abs() > FP_COINCIDENT {
            return Err(format!(
                "Rotational periodic BCs are only supported for rotations about the origin, \
                 but surface {k} does not intersect the origin (GitHub #259)."
            ));
        }
    }
    let (Some(s_i), Some(s_j)) =
        (periodic_surface_sense(geom, i_surf), periodic_surface_sense(geom, j_surf))
    else {
        return Err(format!(
            "periodic surfaces {i_surf} and {j_surf} must both bound a cell: a rotational \
             pair takes its orientation from the sense the cell uses (OpenMC's \
             periodic_sense_map) (GitHub #259)."
        ));
    };
    let a = Direction::new(n1.u * s_i, n1.v * s_i, n1.w * s_i);
    let b = Direction::new(-n2.u * s_j, -n2.v * s_j, -n2.w * s_j);
    let cross = [
        a.v * b.w - a.w * b.v,
        a.w * b.u - a.u * b.w,
        a.u * b.v - a.v * b.u,
    ];
    let angle = cross[axis].r_atan2(a.u * b.u + a.v * b.v + a.w * b.w);
    // Upstream only warns here; a wedge that does not tile the circle is not
    // a periodic cell, so this port refuses.
    let turns = core::f64::consts::TAU / angle;
    if (turns.round() - turns).abs() > 1.0e-10 {
        return Err(format!(
            "rotational periodic pair ({i_surf}, {j_surf}) has a rotation angle of {} degrees, \
             which does not evenly divide 360 degrees (OpenMC warns, this port refuses; \
             GitHub #259).",
            angle.to_degrees()
        ));
    }
    Ok(PeriodicTransform::Rotation { axis, angle })
}

/// Translation carrying a particle from periodic surface `i_surf` to its
/// partner `j_surf`: [`periodic_transform`] restricted to the translational
/// case (parallel planes).
///
/// # Errors
///
/// Any error of [`periodic_transform`], or a description saying the pair is
/// rotational.
pub fn translational_periodic_translation(
    geom: &Geometry,
    i_surf: usize,
    j_surf: usize,
) -> Result<Position, String> {
    match periodic_transform(geom, i_surf, j_surf)? {
        PeriodicTransform::Translation(t) => Ok(t),
        PeriodicTransform::Rotation { angle, .. } => Err(format!(
            "surfaces {i_surf} and {j_surf} are a ROTATIONAL periodic pair (angle {angle} rad), \
             not a translational one (GitHub #259); use periodic_transform."
        )),
    }
}

/// `d1`/`d2` of the `TranslationalPeriodicBC` constructor
/// (`src/boundary_condition.cpp:108-129`): the signed distance from the
/// origin to plane `s` along `u`.
fn signed_plane_offset(s: &SurfaceKind, u: Direction) -> f64 {
    let origin = Position::new(0.0, 0.0, 0.0);
    let e = s.evaluate(origin);
    if e > FP_COINCIDENT {
        -s.distance(origin, Direction::new(-u.u, -u.v, -u.w), false)
    } else if e < -FP_COINCIDENT {
        s.distance(origin, u, false)
    } else {
        0.0
    }
}

/// `norm1 /= norm1.norm()` in `prepare_boundary_conditions`.
fn unit_direction(d: Direction) -> Direction {
    let m = (d.u * d.u + d.v * d.v + d.w * d.w).sqrt();
    Direction::new(d.u / m, d.v / m, d.w / m)
}

/// Move a particle sitting on surface `surf` (at `r`) decisively onto the
/// correct side of it, then along its outgoing direction.
///
/// - `u_in` is the **incoming** direction (used only for its sign relative to
///   the surface normal — which way the particle was crossing).
/// - `u_out` is the direction the particle leaves with (`= u_in` for a
///   transmissive crossing, the reflected direction for a reflective one).
/// - `through`: `true` for a transmissive crossing (end up on the *far* side),
///   `false` for a reflective one (bounce back to the *incoming* side).
///
/// The normal-direction step is what makes this robust at grazing incidence on
/// a curved surface — see [`Geometry::cross_surface`]. `Surface::evaluate`
/// increases along `+normal`, so stepping `±normal·NUDGE` flips its sign in the
/// intended direction no matter how tangent `u_out` is; the extra `u_out` step
/// keeps a grazing particle from re-hitting the same point.
fn nudge_across(
    surf: &SurfaceKind,
    r: Position,
    u_in: Direction,
    u_out: Direction,
    through: bool,
) -> Position {
    const NUDGE: f64 = 1.0e-9;
    let n = surf.normal(r);
    let dot = u_in.u * n.u + u_in.v * n.v + u_in.w * n.w;
    // Preserve prior behaviour for the (non-physical) exactly-tangent case.
    if dot == 0.0 {
        return stream(r, u_out, NUDGE);
    }
    // `+normal` raises `evaluate`. Transmissive: end up where evaluate has the
    // sign of the crossing direction (`dot`). Reflective: the opposite sign.
    let side = if through { dot.signum() } else { -dot.signum() };
    let across = Direction::new(n.u * side, n.v * side, n.w * side);
    let p = stream(r, u_out, NUDGE);
    stream(p, across, NUDGE)
}

#[cfg(test)]
mod periodic_tests;
#[cfg(test)]
mod rotational_periodic_tests;
#[cfg(test)]
mod tests;
