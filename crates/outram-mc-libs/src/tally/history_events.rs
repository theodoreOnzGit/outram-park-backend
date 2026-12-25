// SPDX-License-Identifier: AGPL-3.0-only

//! **History-event tally driver** — supplies the event-history fields of
//! [`FilterEvent`] that the transport loop does not (GitHub #261).
//!
//! # Why this exists
//!
//! [`FilterEvent`] carries `cell_from`, `cell_born`, `material_from`,
//! `surface_mu`, `position_born`, `n_collision` and `weight`, and the filters
//! [`CellFromFilter`](super::filter_extra::CellFromFilter),
//! [`CellBornFilter`](super::filter_extra::CellBornFilter),
//! [`MaterialFromFilter`](super::filter_extra::MaterialFromFilter),
//! [`MuSurfaceFilter`](super::filter_extra::MuSurfaceFilter),
//! [`MeshBornFilter`](super::filter_extra::MeshBornFilter),
//! [`MeshSurfaceFilter`](super::filter_extra::MeshSurfaceFilter),
//! [`CollisionFilter`](super::filter_extra::CollisionFilter) and
//! [`WeightFilter`](super::filter_extra::WeightFilter) read them. Measured by
//! `grep` on 2026-11-18, **before** the wiring below: ~~no code outside
//! `tally/filter*.rs` sets any of those fields~~ **CORRECTED 2026-11-18 (gh:#261,
//! maintainer-confirmed): the surface-tracking path of the real transport now
//! sets them** (see "Live path" below); the collision-estimator, scatter-matrix
//! and delta-tracking scoring paths still build their events with
//! `..Default::default()`, so a history-field filter on those scores at the
//! default value there.
//!
//! Two routes exist, and both are kept. The **live** route
//! ([`EventHistory`], [`score_crossing`], [`score_mesh_surface_segment`], and
//! `score_track_length_hist` in `scoring.rs`) is called from
//! `transport_history_vr_urr`, the body behind the kovan-reviewed
//! `transport_history_vr` wrapper (the wrapper itself is not edited). The
//! **driver** route below consumes the [`TraceEvent`] stream
//! (`trace_csg_history`) and rebuilds the same events after the fact; it is
//! the oracle the live route is checked against (it is the older, separately
//! verified implementation), and the only route for the analog-scatter
//! Legendre tally. Neither draws a random number or changes a transport result.
//! They differ in one place: after a collision the driver's re-locate resets
//! `material_last`, where the live route follows OpenMC and leaves it cleared;
//! only a history that collides and then leaks in the same cell can tell them
//! apart, and no recorded comparison contains one.
//!
//! # Upstream semantics mirrored (OpenMC 0.15.3, `27e38e89`)
//!
//! - `cell_born`: `particle.cpp:188`, the lowest-level cell of the first locate.
//! - `cell_from`, `material_from`: the cell / material the particle was in
//!   **before the surface crossing** (`particle.cpp:290-295`, `geometry.cpp:176`).
//! - `surface_mu`: `filter_musurface.cpp:13-30`. The unit normal is flipped when
//!   the crossing token is negative, which (`geometry.cpp:426-434`) happens
//!   exactly when `u . n < 0`, so the cosine is `|u . n|`.
//! - the sign of a `current` score through a surface filter:
//!   `filter_surface.cpp:55-60`, `-1` when `p.surface() < 0`, else `+1`. This
//!   crate's [`SurfaceFilter`](super::filter::SurfaceFilter) carries no sign, so
//!   the sign is applied here, in the scorer, and is stated in the V&V record.
//! - `n_collision`: collisions completed **before** the segment being scored
//!   (the track-length estimator scores in `event_advance`, before
//!   `event_collide` increments the count).
//! - ~~mesh-surface currents are scored per flight segment from its start to its
//!   end (`filter_meshsurface.cpp`), so each [`HistoryEventKind::Segment`]
//!   carries both end points.~~ **CORRECTED 2026-11-22 (gh:#1709):** mesh-surface
//!   currents are one raytrace from `r_last_current` (birth or last collision)
//!   to where the particle collides, leaks or changes direction
//!   (`particle.cpp:411,743-748,785-788,835-838`), through upstream's
//!   `raytrace_mesh`; a transmissive crossing scores nothing. Each
//!   [`HistoryEventKind::Segment`] carries that span, if its flight ends one
//!   ([`mesh_surface_span`]).
//!
//! # Limits, stated
//!
//! Scores supported: [`ScoreType::Flux`] on segments (`w * d`) and
//! [`ScoreType::Current`] on crossings and, for a mesh-surface tally, on
//! segments. ~~A tally with a mesh-surface filter must carry no other filter
//! (one event can match several faces; combining would need a product over
//! multi-match filters).~~ **CORRECTED 2026-11-22 (gh:#1713):** a mesh-surface
//! filter combines with single-bin filters as upstream's `FilterBinIter` does
//! ([`mesh_surface_bins`]); a second multi-match filter beside it is still
//! refused. Time is not reconstructed (`time = 0`).

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::tally::scoring::{SegmentPoint};
use crate::geometry::cell::{RegionToken, SurfaceToken};
use crate::geometry::geometry::Coord;
use crate::geometry::distribcell::DistribcellOffsets;
use crate::geometry::geometry::Geometry;
use crate::geometry::position::{Direction, Position};
use crate::physics::track_output::TrackEvent;
use crate::physics::tracking_trace::TraceEvent;
use crate::tally::filter::{FilterEvent, FilterKind};
use crate::tally::mesh::{MeshKind, RegularMesh, RegularMeshExt};
use crate::tally::tally::{ScoreType, Tally};

/// What kind of tallying event a [`HistoryEvent`] is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HistoryEventKind {
    /// One flight segment (a track-length event) of the given length \[cm\].
    Segment {
        /// Segment length \[cm\].
        distance: f64,
    },
    /// A surface crossing. `sign` is OpenMC's `p.surface() < 0 ? -1 : +1`.
    Crossing {
        /// `+1.0` when the particle moves along the outward normal, else `-1.0`.
        sign: f64,
    },
    /// A real collision. `scatter` is set once the outcome is known to be a
    /// scatter (then `ev.mu` is the lab-frame cosine and `ev.energy_out` the
    /// outgoing energy).
    Collision {
        /// The collision ended in a scattering event.
        scatter: bool,
    },
}

/// One tallying event with the filter-facing state it was scored in.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEvent {
    /// Segment, crossing or collision.
    pub kind: HistoryEventKind,
    /// The state every filter reads.
    pub ev: FilterEvent,
    /// For a segment: the point the flight ended at, as OpenMC's
    /// `score_surface_tally` sees it for a mesh-surface tally (`p.r()`), with a
    /// vacuum leak moved on by `TINY_BIT` along `u` (`particle.cpp:638-642`).
    /// [`FilterEvent::position`] is the segment *midpoint* and cannot serve.
    /// For other events, equal to `ev.position`.
    pub track_end: Position,
    /// For a segment: the mesh-surface raytrace upstream makes when this flight
    /// ends ([`mesh_surface_span`]), `None` when it makes none (gh:#1709). For
    /// other events, `None`.
    pub mesh_surface_span: Option<(Position, Position)>,
}

/// OpenMC's `TINY_BIT` (`constants.h`): how far a particle is pushed past a
/// vacuum boundary so a mesh face lying on that boundary still counts.
pub const TINY_BIT: f64 = 1.0e-8;

/// The sign OpenMC gives a crossing of `surface` (`p.surface() < 0 ? -1 : +1`).
///
/// `levels` is the coordinate stack of the cell the particle leaves, `d` the
/// distance to the surface and `surface` its **global** index. The surface
/// lives in the frame of the deepest level whose cell region references it, so
/// the crossing is evaluated there (`geometry.cpp:426-434`: the sign is that of
/// `u . n` with `n` taken at the hit point in that level's local frame). Using
/// the global frame instead gives the wrong sign for any surface inside a
/// translated universe or a lattice tile; the first version of this function
/// did, and the Experiment A cell-from tally caught it.
pub fn crossing_sign(geom: &Geometry, levels: &[Coord], surface: usize, d: f64) -> f64 {
    let level = levels.iter().rev().find(|lv| {
        geom.cells[lv.cell].region.iter().any(|t| {
            matches!(t, RegionToken::HalfSpace { surface_idx, .. } if *surface_idx == surface)
        })
    });
    let Some(lv) = level else { return 1.0 };
    let hit = advance(lv.r, lv.u, d);
    let n = geom.surfaces[surface].normal(hit);
    let dot = lv.u.u * n.u + lv.u.v * n.v + lv.u.w * n.w;
    if dot < 0.0 {
        -1.0
    } else {
        1.0
    }
}

/// `mu` of `filter_musurface.cpp:13-30`: the unit normal **at the global
/// position** `p.r()` (upstream passes the global position, whatever frame the
/// surface is defined in, so for a surface inside a lattice tile this is the
/// normal of the surface evaluated at the wrong point; reproduced, not fixed),
/// flipped when `sign < 0`, dotted with the **global** direction, clamped.
pub fn crossing_mu(
    geom: &Geometry,
    surface: usize,
    p_global: Position,
    u_global: Direction,
    sign: f64,
) -> f64 {
    // Upstream's `Surface::normal` is the unnormalised one (`2 (r - centre)`
    // for a cylinder); `SurfaceKind::normal` has already divided it once.
    let [x, y, z] = geom.surfaces[surface].normal_unnormalised(p_global);
    let n = Direction { u: x, v: y, w: z };
    let norm = (n.u * n.u + n.v * n.v + n.w * n.w).sqrt();
    // Normalise the normal first, then dot, in upstream's order: the other
    // order differs in the last bit.
    let mut dot = u_global.u * (n.u / norm) + u_global.v * (n.v / norm) + u_global.w * (n.w / norm);
    if sign < 0.0 {
        dot = -dot;
    }
    dot.clamp(-1.0, 1.0)
}

fn advance(r: Position, u: Direction, d: f64) -> Position {
    Position { x: r.x + d * u.u, y: r.y + d * u.v, z: r.z + d * u.w }
}

// ────────────────────────────────────────────────────────────────────────────
// Live path (gh:#261, 2026-11-18, maintainer-confirmed): the same event-history
// fields, kept by the real transport loop and scored while it runs.
// ────────────────────────────────────────────────────────────────────────────

/// Per-particle event-history state the real transport keeps so that the
/// history-field filters have something to read (gh:#261).
///
/// One is made per particle popped from the history stack, because OpenMC
/// resets these on every `from_source` (`particle.cpp:115-121,135`: `cell_born`,
/// `n_collision`, `r_born`), which also covers (n,2n) secondaries and weight-
/// window daughters, which come back through the bank. Updating it draws no
/// random number and takes no decision, so a run with it is the run without it
/// bit for bit.
///
/// `material_last` follows OpenMC: it is set to the previous material by every
/// cell search (`geometry.cpp:176`) and cleared by a collision
/// (`particle.cpp:392`); the relocation the CSG loop does after a collision is
/// **not** a cell search upstream, so it leaves `material_last` cleared.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EventHistory {
    /// Set while scoring a collision-estimator tally: the flux `w / Σ_t` the
    /// scores multiply, in place of `w d`.
    pub(crate) collision_flux: Option<f64>,
    /// The flux derivative of the tally being scored (`p.flux_derivs`), set
    /// per differential tally.
    pub(crate) deriv_flux: f64,
    /// The energy after the collision \[eV\], once known: the collision
    /// estimator's `1/v` is of `p.speed()`, which upstream reads there.
    pub(crate) energy_after: Option<f64>,
    /// The running `k` of an eigenvalue run, which re-weights the non-fission
    /// part of the neutron kerma (`get_nuclide_neutron_heating`); `None` for a
    /// fixed source.
    pub(crate) heating_k: Option<f64>,
    /// MT of the collision being scored (OpenMC's `p.event_mt()`), for a
    /// reaction filter; `0` (which matches no bin) on a flight.
    pub(crate) event_mt: i32,
    /// Lowest-level cell of the first locate (`particle.cpp:188`).
    pub cell_born: Option<usize>,
    /// Birth position (`particle.cpp:135`).
    pub position_born: Position,
    /// Collisions completed so far by this particle (`physics.cpp:46`).
    pub n_collision: u32,
    /// Material of the cell the particle is in (`None` in a void).
    pub material: Option<usize>,
    /// OpenMC's `material_last`.
    pub material_last: Option<usize>,
    /// The current flight began at a surface or lattice crossing, whose 1e-9 cm
    /// nudge [`score_mesh_surface_segment`] undoes.
    pub after_boundary: bool,
    after_collision: bool,
    /// OpenMC's `r_last_current` (`particle_data.h:430`), where a mesh-surface
    /// raytrace starts (gh:#1709): the birth point (`particle.cpp:174`), then
    /// each collision site (`:464`). `None` after a reflective, white or
    /// periodic crossing, where upstream sets `r() + TINY_BIT * u()`
    /// (`:812,860`): the next flight's start supplies it.
    pub r_last_current: Option<Position>,
    /// Start and end of the flight segment being scored (OpenMC's `r_last`
    /// and `r`), for the filters that split a segment (gh:#2201). `None`
    /// where the caller has only the midpoint.
    pub flight: Option<(Position, Position)>,
    /// Cell and universe of each coordinate level of the current path, root
    /// first (gh:#677); see [`EventHistory::set_levels`].
    pub levels: [(usize, usize); super::filter::MAX_PATH_LEVELS],
    /// The instance of each level's cell, `usize::MAX` where not numbered;
    /// see [`Self::set_level_instances`].
    pub level_instances: [usize; super::filter::MAX_PATH_LEVELS],
    /// Valid entries of [`Self::levels`].
    pub n_levels: usize,
    /// The nuclide bin being scored, for a
    /// [`super::filter::NuclideFilter`] (gh:#2201).
    pub nuclide_bin: Option<usize>,
    /// The cells of OpenMC's `cell_last`, root first: the levels the particle
    /// was in before its last boundary crossing (`particle.cpp:333`).
    /// `n_levels_last == 0` until the first crossing, when `cell_last` is the
    /// birth cell, which is the current one.
    pub levels_last: [usize; super::filter::MAX_PATH_LEVELS],
    /// Valid entries of [`Self::levels_last`].
    pub n_levels_last: usize,
}

impl Default for EventHistory {
    /// The state of no history at all: what a caller that does not track one
    /// gets, equal to the fields `FilterEvent::default()` carries.
    fn default() -> Self {
        EventHistory {
            collision_flux: None,
            deriv_flux: 0.0,
            energy_after: None,
            heating_k: None,
            event_mt: 0,
            cell_born: None,
            position_born: Position::ZERO,
            n_collision: 0,
            material: None,
            material_last: None,
            after_boundary: false,
            after_collision: false,
            r_last_current: None,
            flight: None,
            levels: [(usize::MAX, usize::MAX); super::filter::MAX_PATH_LEVELS],
            level_instances: [usize::MAX; super::filter::MAX_PATH_LEVELS],
            n_levels: 0,
            nuclide_bin: None,
            levels_last: [usize::MAX; super::filter::MAX_PATH_LEVELS],
            n_levels_last: 0,
        }
    }
}

impl EventHistory {
    /// A particle born at `r`.
    pub fn at_birth(r: Position) -> Self {
        EventHistory { position_born: r, r_last_current: Some(r), ..Default::default() }
    }

    /// The flight `r_flight + d * u` just ended, on `crossing` (`None` for a
    /// collision or a lattice boundary) or in a collision: update
    /// [`Self::r_last_current`] as upstream does (gh:#1709). Call it once per
    /// flight, after the flight is scored and before [`Self::collided`] or
    /// [`Self::crossed_boundary`].
    pub fn end_flight(
        &mut self,
        geom: &Geometry,
        crossing: Option<usize>,
        collides: bool,
        r_flight: Position,
        u: Direction,
        d: f64,
    ) {
        if collides {
            self.r_last_current = Some(advance(r_flight, u, d));
        } else if crossing.is_some_and(|sf| changes_direction(geom.surfaces[sf].bc())) {
            self.r_last_current = None;
        } else if self.r_last_current.is_none() {
            // The first flight after a reflection: upstream's
            // `r() + TINY_BIT * u()` (`particle.cpp:813, 861`) stays the
            // raytrace's start across the surfaces that follow.
            self.r_last_current = Some(advance(r_flight, u, TINY_BIT));
        }
    }

    /// The loop located the particle in `cell` with `material`.
    pub fn located(&mut self, cell: usize, material: Option<usize>) {
        if !self.after_collision {
            self.material_last = self.material;
        }
        self.after_collision = false;
        self.material = material;
        if self.cell_born.is_none() {
            self.cell_born = Some(cell);
        }
    }

    /// Record the `(cell, universe)` of every coordinate level of the path just
    /// located, root first (gh:#677). Levels with no cell yet (a lattice-tile
    /// coordinate, `usize::MAX`) are kept as they are; beyond
    /// [`super::filter::MAX_PATH_LEVELS`] the deeper levels are not recorded.
    pub fn set_levels(&mut self, levels: impl Iterator<Item = (usize, usize)>) {
        self.n_levels = 0;
        for (cell, universe) in levels.take(super::filter::MAX_PATH_LEVELS) {
            self.levels[self.n_levels] = (cell, universe);
            self.n_levels += 1;
        }
    }

    /// Number each level's cell for a cell-instance filter of `tally`. Call
    /// after [`Self::set_levels`] with the same path.
    pub(crate) fn set_level_instances(&mut self, geom: &Geometry, path: &[Coord], tally: Option<&crate::tally::tally::Tally>) {
        let Some(tally) = tally else {
            return;
        };
        for f in &tally.filters {
            if let FilterKind::CellInstance(f) = f {
                self.level_instances = [usize::MAX; super::filter::MAX_PATH_LEVELS];
                for (l, level) in path.iter().take(super::filter::MAX_PATH_LEVELS).enumerate() {
                    if let Some(table) = f.tables.iter().find(|t| t.target == level.cell) {
                        self.level_instances[l] = table.instance_of(geom, path).unwrap_or(usize::MAX);
                    }
                }
            }
        }
    }

    /// A real collision was completed.
    pub fn collided(&mut self) {
        self.n_collision += 1;
        self.material_last = None;
        self.after_collision = true;
        self.after_boundary = false;
    }

    /// The flight ended at a surface or lattice boundary.
    pub fn crossed_boundary(&mut self) {
        self.after_boundary = true;
        self.levels_last = core::array::from_fn(|l| self.levels[l].0);
        self.n_levels_last = self.n_levels;
    }
}

/// A boundary condition that sends the particle on in a new direction, where
/// upstream scores mesh-surface currents `TINY_BIT` short of the surface and
/// restarts `r_last_current` `TINY_BIT` past it (`particle.cpp:785-812,
/// 835-860`; white is a reflection with a sampled direction, `:875`).
fn changes_direction(bc: crate::geometry::surface::BoundaryType) -> bool {
    use crate::geometry::surface::BoundaryType;
    match bc {
        BoundaryType::Reflective | BoundaryType::White | BoundaryType::Periodic | BoundaryType::PeriodicWith(_) => {
            true
        }
        BoundaryType::Transmissive | BoundaryType::Vacuum => false,
    }
}

/// The mesh-surface raytrace OpenMC makes when a flight ends, if it makes one
/// (gh:#1709): `score_meshsurface_tally` from `r_last_current` to the point
/// where the particle collides (`particle.cpp:411`), leaks (pushed on by
/// `TINY_BIT`, `:743-748`) or changes direction at a reflective, white or
/// periodic surface (moved back by `TINY_BIT`, `:785-788, 835-838`). A flight
/// that ends at a transmissive surface or a lattice boundary scores nothing;
/// its crossings are counted by the raytrace that ends the straight track.
///
/// `r_last_current` is the history's (`None`: the flight's own start, moved
/// back over the transport's crossing nudge and on by `TINY_BIT`, as upstream's
/// `r() + TINY_BIT * u()` after a reflection). Returns `(start, end)`.
pub fn mesh_surface_span(
    geom: &Geometry,
    r_last_current: Option<Position>,
    r_flight: Position,
    u: Direction,
    d: f64,
    crossing: Option<usize>,
    collides: bool,
) -> Option<(Position, Position)> {
    let end = advance(r_flight, u, d);
    let r1 = if collides {
        end
    } else {
        let bc = geom.surfaces[crossing?].bc();
        if matches!(bc, crate::geometry::surface::BoundaryType::Vacuum) {
            advance(end, u, TINY_BIT)
        } else if changes_direction(bc) {
            advance(end, u, -TINY_BIT)
        } else {
            return None;
        }
    };
    // ~~Moved back over a 1e-9 cm crossing nudge~~ **CORRECTED 2026-12-24**
    // (gh:#2201): the transport has not nudged since gh:#2205.
    let r0 = r_last_current.unwrap_or_else(|| advance(r_flight, u, TINY_BIT));
    Some((r0, r1))
}

/// Whether `tally` is one [`score_crossing`] scores, by OpenMC's rule for a
/// surface tally (`Tally::set_scores`, `src/tallies/tally.cpp:588-643`): a
/// `current` score, or a `flux` score with a surface, cell-from or
/// material-from filter; never one with a mesh-surface filter (that one scores
/// per flight).
pub fn scores_crossings(tally: &Tally) -> bool {
    let from = tally.filters.iter().any(|f| matches!(f, FilterKind::Surface(_) | FilterKind::CellFrom(_) | FilterKind::MaterialFrom(_)));
    let surface = tally.scores.iter().any(|s| matches!(s, ScoreType::Current) || (from && matches!(s, ScoreType::Flux)));
    surface && !tally.filters.iter().any(|f| matches!(f, FilterKind::MeshSurface(_)))
}

/// What OpenMC's `score_surface_tally` reads from the particle at one surface
/// crossing. The particle has already crossed: the cell filters see the cell
/// it is in **now**, the from-filters the one it left.
#[derive(Debug, Clone, Copy)]
pub struct SurfaceEvent {
    /// Global index of the surface.
    pub surface: usize,
    /// Position on the surface \[cm\], global.
    pub r: Position,
    /// Direction **when scored** (a reflection is scored before and after it).
    pub u: Direction,
    /// OpenMC's sign of `p.surface()` ([`crossing_sign`], in the surface's
    /// own frame), negated after a reflection.
    pub sense: f64,
    /// Energy \[eV\].
    pub energy: f64,
    /// `wgt_last`.
    pub weight: f64,
    /// Time since birth \[s\].
    pub time: f64,
    /// Cell the particle is in when scored.
    pub cell_idx: usize,
    /// Its universe.
    pub universe_idx: usize,
    /// Its instance.
    pub cell_instance: Option<usize>,
    /// `cell_last`, deepest level.
    pub cell_from: usize,
    /// `material_last`.
    pub material_from: Option<usize>,
}

/// Score one surface crossing into `batch` (`tally.bins.len()` entries) for a
/// tally [`scores_crossings`] accepts; any other tally is left alone
/// (`score_surface_tally`, `src/tallies/tally_scoring.cpp`, gh:#261, #2201).
/// `current` is `wgt` signed by the direction through the surface normal; every
/// other score is the surface-crossing flux `wgt / |mu|`, with OpenMC's default
/// grazing cutoff. `hist` holds the levels of the cell the particle is in when
/// scored and of `cell_last`.
pub fn score_crossing(batch: &mut [f64], tally: &Tally, geom: &Geometry, hist: &EventHistory, ev: &SurfaceEvent) {
    if !scores_crossings(tally) || tally.estimator == super::tally::TallyEstimator::Analog {
        return;
    }
    // `p.u().dot(normal)`, both global, clamped. ~~`MuSurfaceFilter` sees
    // `|mu|`~~ **CORRECTED 2026-12-25** (gh:#2201): it turns that normal by
    // `p.surface()`, which comes from the surface's own frame, so inside a
    // translated universe or lattice tile it can be negative.
    let mu = crossing_mu(geom, ev.surface, ev.r, ev.u, 1.0);
    let sign = if mu.is_sign_negative() { -1.0 } else { 1.0 };
    let mut abs_mu = mu.abs();
    // `settings::surface_grazing_cutoff` and `_ratio`, at their defaults.
    if abs_mu < 0.001 {
        abs_mu = 0.5 * 0.001;
    }
    let event = FilterEvent {
        cell_idx: ev.cell_idx,
        material_idx: hist.material.unwrap_or(usize::MAX),
        universe_idx: ev.universe_idx,
        cell_levels: core::array::from_fn(|l| hist.levels[l].0),
        universe_levels: core::array::from_fn(|l| hist.levels[l].1),
        level_instances: hist.level_instances,
        n_levels: hist.n_levels,
        levels_last: if hist.n_levels_last > 0 { hist.levels_last } else { core::array::from_fn(|l| hist.levels[l].0) },
        n_levels_last: if hist.n_levels_last > 0 { hist.n_levels_last } else { hist.n_levels },
        energy: ev.energy,
        surface_idx: ev.surface,
        position_last: ev.r,
        position: ev.r,
        direction: ev.u,
        time: ev.time,
        n_collision: hist.n_collision,
        cell_from: Some(ev.cell_from),
        cell_born: hist.cell_born,
        material_from: ev.material_from,
        surface_mu: ev.sense * mu,
        position_born: hist.position_born,
        weight: ev.weight,
        cell_instance: ev.cell_instance,
        ..Default::default()
    };
    let mut bin = 0usize;
    for f in &tally.filters {
        match f.get_bin(&event) {
            Some(b) => bin = bin * f.n_bins() + b,
            None => return,
        }
    }
    let n_scores = tally.scores.len();
    for (s, sc) in tally.scores.iter().enumerate() {
        batch[bin * n_scores + s] += if matches!(sc, ScoreType::Current) { ev.weight * sign } else { ev.weight / abs_mu };
    }
}

/// Score the mesh faces crossed since [`EventHistory::r_last_current`] into
/// `batch`, for a tally with a mesh-surface filter and a `Current` score
/// (`filter_meshsurface.cpp`, `tally_scoring.cpp:2612-2650`); any other tally
/// is left alone. `crossing` is the surface the flight ended on (`None` for a
/// collision or a lattice boundary), `collides` whether it ended in a
/// collision.
///
/// ~~Scored per flight, from the flight's start to its end.~~ **CORRECTED
/// 2026-11-22 (gh:#1709):** upstream scores one raytrace from
/// `r_last_current` to where the particle collides, leaks or changes
/// direction ([`mesh_surface_span`]), not one per geometry segment; per
/// segment, every segment that ended on a mesh plane made a tie. Call
/// [`EventHistory::end_flight`] after scoring.
///
/// ~~Only a tally whose only filter is the mesh-surface filter is scored.~~
/// **CHANGED 2026-11-22 (gh:#1713):** other single-bin filters may sit beside
/// it ([`mesh_surface_bins`]). They read the state upstream's
/// `score_meshsurface_tally` sees (`particle.cpp:411,743,785,835`, all before
/// the event changes it): `energy`, the cell, material and universe of the
/// flight (`hist.material`, `universe_idx`, `cell_instance`, the levels in
/// `hist`), and the raytrace's end point as `position`. A tally that pairs it
/// with another multi-match filter is not scored here (the history driver
/// [`score_history_event`] returns an error for it). Called from both the
/// surface-tracking and the delta-tracking arm of `transport_history_vr_urr`,
/// once per flight (delta tracking: new work, not upstream).
#[allow(clippy::too_many_arguments)]
pub fn score_mesh_surface_segment(batch: &mut [f64], tally: &Tally, geom: &Geometry, hist: &EventHistory, point: &SegmentPoint, crossing: Option<usize>, collides: bool) {
    let SegmentPoint { cell_idx, universe_idx, cell_instance, energy, weight, r_flight, u, d } = *point;
    if !tally.filters.iter().any(|f| matches!(f, FilterKind::MeshSurface(_))) {
        return;
    }
    let Some((start, track_end)) =
        mesh_surface_span(geom, hist.r_last_current, r_flight, u, d, crossing, collides)
    else {
        return;
    };
    let ev = FilterEvent {
        cell_idx,
        material_idx: hist.material.unwrap_or(usize::MAX),
        universe_idx,
        cell_levels: core::array::from_fn(|l| hist.levels[l].0),
        universe_levels: core::array::from_fn(|l| hist.levels[l].1),
        level_instances: hist.level_instances,
        n_levels: hist.n_levels,
        energy,
        position_last: start,
        position: track_end,
        direction: u,
        n_collision: hist.n_collision,
        cell_born: hist.cell_born,
        position_born: hist.position_born,
        weight,
        cell_instance,
        ..Default::default()
    };
    let Ok(bins) = mesh_surface_bins(tally, &ev) else { return };
    let n_scores = tally.scores.len();
    for (b, fw) in bins {
        for (s, sc) in tally.scores.iter().enumerate() {
            if matches!(sc, ScoreType::Current) {
                batch[b * n_scores + s] += weight * fw;
            }
        }
    }
}

/// The flattened filter bins and filter weights one mesh-surface event scores
/// into: OpenMC's `FilterBinIter` (`tally_scoring.cpp:33-60,96-141`) for a
/// tally holding exactly one mesh-surface filter and any number of single-bin
/// filters (gh:#1713).
///
/// The mesh-surface filter contributes every face
/// [`MeshSurfaceFilter::matches`](super::filter_extra::MeshSurfaceFilter::matches)
/// returns for `ev.position_last -> ev.position` (weight 1,
/// `filter_meshsurface.cpp:10-22`); every other filter its one
/// [`FilterKind::get_bin`] (weight 1), or for an
/// [`EnergyFunctionFilter`](super::filter_extra::EnergyFunctionFilter) bin 0
/// with weight `y(E)` (`filter_energyfunc.cpp`). The index is
/// `sum_i bin_i * stride_i` with the last filter fastest (`tally.cpp:496-509`,
/// the same row-major product [`score_crossing`] forms), the weight the
/// product of the filters' weights. Any filter without a match: no bins
/// (`tally_scoring.cpp:47-51`). With the mesh-surface filter alone this is
/// `(face, 1.0)` per face, so a lone mesh-surface tally scores exactly what it
/// scored before (`w * 1.0 == w`).
///
/// # Errors
///
/// No mesh-surface filter, or a second filter that can match several bins at
/// once (another mesh-surface, mesh-material, particle-production, or a
/// functional expansion): those combinations are not implemented.
pub fn mesh_surface_bins(tally: &Tally, ev: &FilterEvent) -> Result<Vec<(usize, f64)>, String> {
    let mut ms: Option<(usize, &super::filter_extra::MeshSurfaceFilter)> = None;
    let mut base = 0usize;
    let mut weight = 1.0f64;
    let mut stride = 1usize;
    let mut no_match = false;
    for f in tally.filters.iter().rev() {
        match f {
            FilterKind::MeshSurface(m) => {
                if ms.is_some() {
                    return Err("a tally may carry only one mesh-surface filter".into());
                }
                ms = Some((stride, m));
            }
            FilterKind::MeshMaterial(_) | FilterKind::ParticleProduction(_) => {
                return Err("a mesh-surface filter cannot be combined with another multi-match filter".into());
            }
            _ if f.is_expansion() => {
                return Err("a mesh-surface filter cannot be combined with an expansion filter".into());
            }
            FilterKind::EnergyFunction(ef) => match ef.response(ev.energy) {
                Some(y) => weight *= y,
                None => no_match = true,
            },
            _ => match f.get_bin(ev) {
                Some(b) => base += b * stride,
                None => no_match = true,
            },
        }
        stride *= f.n_bins();
    }
    let Some((ms_stride, m)) = ms else {
        return Err("no mesh-surface filter on this tally".into());
    };
    if no_match {
        return Ok(Vec::new());
    }
    Ok(m.matches(ev).into_iter().map(|face| (base + face * ms_stride, weight)).collect())
}

/// Rebuild the tallying events of one history from its [`TraceEvent`] stream.
///
/// `tables` are the distribcell offset tables, one per target cell; the table
/// whose `target` equals the located cell supplies `cell_instance`. Pass `&[]`
/// when no per-instance filter is used.
pub fn history_events(
    geom: &Geometry,
    trace: &[TraceEvent],
    tables: &[DistribcellOffsets],
) -> Vec<HistoryEvent> {
    let mut out: Vec<HistoryEvent> = Vec::new();
    let mut u = Direction { u: 0.0, v: 0.0, w: 1.0 };
    let mut e = 0.0f64;
    let mut w = 1.0f64;
    let mut r_born = Position::ZERO;
    let mut cell_born: Option<usize> = None;
    let mut n_coll = 0u32;
    // Current located state.
    let mut r = Position::ZERO;
    let mut cell = usize::MAX;
    let mut material: Option<usize> = None;
    let mut universe = usize::MAX;
    let mut instance: Option<usize> = None;
    // Pending segment (surface, segment start, segment end).
    let mut pending: Option<(usize, Position, Position, f64)> = None;
    let mut levels: Vec<Coord> = Vec::new();
    // OpenMC's `material_last` (`geometry.cpp:176`, `particle.cpp:392`): set to
    // the previous material at every cell search, cleared by a collision.
    let mut material_last: Option<usize> = None;
    // True when the current flight began at a boundary the transport nudged past.
    // OpenMC's `r_last_current` (gh:#1709); see [`EventHistory::r_last_current`].
    let mut r_last_current: Option<Position> = None;

    for t in trace {
        match *t {
            TraceEvent::Start { r: r0, u: u0, e: e0 } => {
                r_born = r0;
                r_last_current = Some(r0);
                u = u0;
                e = e0;
            }
            TraceEvent::Located { r: r1, cell: c, material: m, .. } => {
                r = r1;
                cell = c;
                material_last = material;
                material = m;
                universe = usize::MAX;
                instance = None;
                levels.clear();
                if let Some(path) = geom.locate(r1, u, SurfaceToken::NONE) {
                    universe = path.leaf().universe;
                    levels = path.levels.clone();
                    instance = tables
                        .iter()
                        .find(|tb| tb.target == c)
                        .and_then(|tb| tb.instance_of(geom, &path.levels));
                }
                if cell_born.is_none() {
                    cell_born = Some(c);
                }
            }
            TraceEvent::Segment { d_collision, d_boundary, surface, .. } => {
                let collides = d_collision < d_boundary;
                let d = d_collision.min(d_boundary);
                let end = advance(r, u, d);
                let leaks = !collides
                    && surface.is_some_and(|sf| {
                        matches!(geom.surfaces[sf].bc(), crate::geometry::surface::BoundaryType::Vacuum)
                    });
                let track_end = if leaks { advance(end, u, TINY_BIT) } else { end };
                let start = r;
                let span = mesh_surface_span(geom, r_last_current, r, u, d, surface, collides);
                if collides {
                    r_last_current = Some(end);
                } else if surface.is_some_and(|sf| changes_direction(geom.surfaces[sf].bc())) {
                    r_last_current = None;
                } else if r_last_current.is_none() {
                    r_last_current = Some(advance(r, u, TINY_BIT));
                }
                let ev = FilterEvent {
                    cell_idx: cell,
                    material_idx: material.unwrap_or(usize::MAX),
                    universe_idx: universe,
                    energy: e,
                    position_last: start,
                    position: advance(r, u, 0.5 * d),
                    direction: u,
                    n_collision: n_coll,
                    cell_born,
                    position_born: r_born,
                    weight: w,
                    cell_instance: instance,
                    ..Default::default()
                };
                out.push(HistoryEvent { kind: HistoryEventKind::Segment { distance: d }, track_end, mesh_surface_span: span, ev });
                // The next flight starts at a boundary unless a collision ended this one.
                pending = match (collides, surface) {
                    (false, Some(s)) => Some((s, r, end, crossing_sign(geom, &levels, s, d))),
                    _ => None,
                };
            }
            TraceEvent::Collision { r: rc, .. } => {
                let ev = FilterEvent {
                    cell_idx: cell,
                    material_idx: material.unwrap_or(usize::MAX),
                    universe_idx: universe,
                    energy: e,
                    position_last: rc,
                    position: rc,
                    direction: u,
                    n_collision: n_coll,
                    cell_born,
                    position_born: r_born,
                    weight: w,
                    cell_instance: instance,
                    ..Default::default()
                };
                out.push(HistoryEvent { kind: HistoryEventKind::Collision { scatter: false }, track_end: ev.position, mesh_surface_span: None, ev });
                n_coll += 1;
                material_last = None;
                pending = None;
            }
            TraceEvent::State(s) => {
                if matches!(s.event, TrackEvent::SurfaceCrossing | TrackEvent::Leak) {
                    if let Some((surf, start, end, sense)) = pending.take() {
                        let mu = crossing_mu(geom, surf, end, u, sense);
                        // The current's sign is `u . n` at the global point
                        // (`score_surface_tally`), not the sense.
                        let sign = if crossing_mu(geom, surf, end, u, 1.0).is_sign_negative() { -1.0 } else { 1.0 };
                        // A surface crossing finds the next cell, which sets
                        // `material_last` to the material left; a vacuum leak
                        // finds none and keeps what the last search left.
                        let material_from =
                            if s.event == TrackEvent::Leak { material_last } else { material };
                        let ev = FilterEvent {
                            cell_idx: cell,
                            material_idx: material.unwrap_or(usize::MAX),
                            universe_idx: universe,
                            energy: e,
                            surface_idx: surf,
                            position_last: start,
                            position: end,
                            direction: u,
                            n_collision: n_coll,
                            cell_from: Some(cell),
                            cell_born,
                            material_from,
                            surface_mu: mu,
                            position_born: r_born,
                            weight: w,
                            cell_instance: instance,
                            ..Default::default()
                        };
                        out.push(HistoryEvent { kind: HistoryEventKind::Crossing { sign }, track_end: end, mesh_surface_span: None, ev });
                    }
                }
                if s.event == TrackEvent::Scatter {
                    if let Some(last) = out.last_mut() {
                        if let HistoryEventKind::Collision { scatter } = &mut last.kind {
                            *scatter = true;
                            // Lab-frame scattering cosine `p.mu()`: pre- vs post-collision direction.
                            last.ev.mu = (u.u * s.u.u + u.v * s.u.v + u.w * s.u.w).clamp(-1.0, 1.0);
                            last.ev.energy_out = Some(s.energy);
                        }
                    }
                }
                u = s.u;
                e = s.energy;
                w = s.weight;
            }
            TraceEvent::Flight { .. } | TraceEvent::Tentative { .. } => {}
        }
    }
    out
}

/// Split a straight flight `r0 -> r1` among the elements of a regular mesh:
/// `(element, fraction of the flight length)`, in order of travel, stopping at
/// the mesh edge. This is the track-length splitting OpenMC's
/// `MeshFilter::get_all_bins` / `MeshMaterialFilter::get_all_bins` do through
/// `mesh.bins_crossed`; the midpoint rule the single-bin
/// [`Filter::get_bin`](crate::tally::filter) path uses is exact only for a
/// flight that stays inside one element.
pub fn regular_mesh_split(mesh: &RegularMesh, r0: Position, r1: Position) -> Vec<(usize, f64)> {
    let w = mesh.width();
    let a = [r0.x, r0.y, r0.z];
    let d = [r1.x - r0.x, r1.y - r0.y, r1.z - r0.z];
    let mut ts: Vec<f64> = vec![0.0, 1.0];
    for k in 0..3 {
        if d[k] == 0.0 || !(w[k] > 0.0) {
            continue;
        }
        for i in 0..=mesh.dimension[k] {
            let plane = mesh.lower_left[k] + i as f64 * w[k];
            let t = (plane - a[k]) / d[k];
            if t > 0.0 && t < 1.0 {
                ts.push(t);
            }
        }
    }
    ts.sort_by(|p, q| p.partial_cmp(q).unwrap_or(core::cmp::Ordering::Equal));
    let mut out: Vec<(usize, f64)> = Vec::new();
    for pair in ts.windows(2) {
        let frac = pair[1] - pair[0];
        if frac <= 0.0 {
            continue;
        }
        let tm = 0.5 * (pair[0] + pair[1]);
        let mid = Position { x: a[0] + tm * d[0], y: a[1] + tm * d[1], z: a[2] + tm * d[2] };
        if let Some(e) = mesh.get_bin(mid) {
            out.push((e, frac));
        }
    }
    out
}

/// Add one event's contribution to `out` (`tally.bins.len()` entries, laid out
/// `[filter_bin * n_scores + score]`). Returns an error for a tally this driver
/// does not support (see the module docs) so that nothing is silently dropped.
pub fn score_history_event(
    tally: &Tally,
    he: &HistoryEvent,
    out: &mut [f64],
) -> Result<(), String> {
    let n_scores = tally.scores.len();
    if tally.filters.iter().any(|f| matches!(f, FilterKind::MeshSurface(_))) {
        // ~~A mesh-surface tally must carry no other filter here.~~ **CHANGED
        // 2026-11-22 (gh:#1713):** single-bin filters combine with it as
        // upstream's `FilterBinIter` does ([`mesh_surface_bins`]).
        if let (HistoryEventKind::Segment { .. }, Some((r0, r1))) = (he.kind, he.mesh_surface_span) {
            let mut ev = he.ev.clone();
            ev.position_last = r0;
            ev.position = r1;
            for (b, fw) in mesh_surface_bins(tally, &ev)? {
                for (s, sc) in tally.scores.iter().enumerate() {
                    match sc {
                        ScoreType::Current => out[b * n_scores + s] += he.ev.weight * fw,
                        _ => return Err(format!("score {sc:?} unsupported on mesh-surface")),
                    }
                }
            }
        } else {
            // Refuse an unsupported combination on every event, not only on
            // those that carry a span.
            mesh_surface_bins(tally, &he.ev)?;
        }
        return Ok(());
    }
    // A lone expansion filter (Legendre, ...) deposits `w * P_n(mu)` into every
    // moment bin on a scattering collision (`filter_legendre.cpp`, analog).
    if tally.filters.len() == 1 {
        if let HistoryEventKind::Collision { scatter } = he.kind {
            if let Some(moments) = tally.filters[0].expansion_moments(&he.ev) {
                if scatter {
                    for (s, sc) in tally.scores.iter().enumerate() {
                        match sc {
                            ScoreType::Scatter => {
                                for (n, pn) in moments.iter().enumerate() {
                                    out[n * n_scores + s] += he.ev.weight * pn;
                                }
                            }
                            _ => return Err(format!("score {sc:?} unsupported with an expansion filter")),
                        }
                    }
                }
                return Ok(());
            }
        }
    }
    let mm = tally.filters.iter().position(|f| matches!(f, FilterKind::MeshMaterial(_)));
    if let Some(i) = mm {
        if tally.filters.len() != 1 {
            return Err("a mesh-material tally must carry no other filter here".into());
        }
        let FilterKind::MeshMaterial(f) = &tally.filters[i] else { unreachable!() };
        let MeshKind::Regular(mesh) = &f.mesh else {
            return Err("track-length splitting is implemented for regular meshes only".into());
        };
        if let HistoryEventKind::Segment { distance } = he.kind {
            let half = 0.5 * distance;
            let u = he.ev.direction;
            let r0 = advance(he.ev.position, u, -half);
            let r1 = advance(he.ev.position, u, half);
            for (elem, frac) in regular_mesh_split(mesh, r0, r1) {
                if let Some(b) = f.pairs.iter().position(|&(e, m)| e == elem && m == he.ev.material_idx) {
                    for (s, sc) in tally.scores.iter().enumerate() {
                        match sc {
                            ScoreType::Flux => out[b * n_scores + s] += he.ev.weight * distance * frac,
                            _ => return Err(format!("score {sc:?} unsupported on mesh-material")),
                        }
                    }
                }
            }
        }
        return Ok(());
    }
    let mut bin = 0usize;
    for f in &tally.filters {
        match f.get_bin(&he.ev) {
            Some(b) => bin = bin * f.n_bins() + b,
            None => return Ok(()),
        }
    }
    let has_surface = tally.filters.iter().any(|f| matches!(f, FilterKind::Surface(_)));
    for (s, sc) in tally.scores.iter().enumerate() {
        let v = match (sc, he.kind) {
            (ScoreType::Flux, HistoryEventKind::Segment { distance }) => he.ev.weight * distance,
            (ScoreType::Current, HistoryEventKind::Crossing { sign }) if has_surface => {
                he.ev.weight * sign
            }
            (ScoreType::Scatter, HistoryEventKind::Collision { scatter: true }) => he.ev.weight,
            (ScoreType::Flux | ScoreType::Current | ScoreType::Scatter, _) => 0.0,
            _ => return Err(format!("score {sc:?} unsupported by the history driver")),
        };
        out[bin * n_scores + s] += v;
    }
    Ok(())
}

/// Score a whole history's events into `out`.
pub fn score_history(
    tally: &Tally,
    events: &[HistoryEvent],
    out: &mut [f64],
) -> Result<(), String> {
    for he in events {
        score_history_event(tally, he, out)?;
    }
    Ok(())
}

#[cfg(test)]
mod surface_event_tests {
    use super::*;
    use crate::geometry::cell::Cell;
    use crate::geometry::surface::{BoundaryType, SurfaceKind};
    use crate::geometry::universe::Universe;
    use crate::tally::filter::SurfaceFilter;

    /// A surface tally scores `current` as the weight signed through the
    /// normal and `flux` as `w / |mu|`; a tally with a `current` score is a
    /// surface tally, a mesh-surface one is not (gh:#2201).
    #[test]
    fn a_crossing_scores_current_and_surface_flux() {
        let geom = Geometry::new(
            vec![SurfaceKind::x_plane(0.0, BoundaryType::Transmissive)],
            vec![Cell::material(1, Vec::new(), 0, 293.6)],
            vec![Universe::new(0, vec![0])],
            vec![],
            0,
        );
        let surfaces = FilterKind::Surface(SurfaceFilter { surface_indices: vec![0] });
        let tally = Tally::new(1, "", vec![surfaces], vec![ScoreType::Current, ScoreType::Flux]);
        assert!(scores_crossings(&tally));
        assert!(!scores_crossings(&Tally::new(2, "", vec![], vec![ScoreType::Flux])));
        let mut batch = vec![0.0; 2];
        let event = SurfaceEvent { surface: 0, r: Position::default(), u: Direction::new(-0.5, 0.0, 0.75_f64.sqrt()), sense: -1.0, energy: 1.0, weight: 2.0, time: 0.0, cell_idx: 0, universe_idx: 0, cell_instance: None, cell_from: 0, material_from: None };
        score_crossing(&mut batch, &tally, &geom, &EventHistory::default(), &event);
        assert_eq!(batch, [-2.0, 4.0]);
    }
}
