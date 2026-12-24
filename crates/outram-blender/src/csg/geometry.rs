// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// Ported from OpenMC (https://github.com/openmc-dev/openmc, MIT licence,
// Copyright (c) 2011-2026 Massachusetts Institute of Technology, UChicago
// Argonne LLC and OpenMC contributors; see LICENSE.openmc):
//   src/geometry.cpp, include/openmc/geometry.h
// locate_particle (find_cell_inner) and distance_to_boundary.
// Moved here unchanged in substance from `outram-mc-libs`
// (`src/geometry/`) on 2026-10-02, GitHub issue #486: outram-blender owns the
// CSG description and its pure navigation kernel, outram-mc-libs keeps the
// transport-state work and re-exports these items under its old paths.
//
// This file is part of OUTRAM PARK.
//
// OUTRAM PARK is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or (at your
// option) any later version.
//
// OUTRAM PARK is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// General Public License for more details.
//
// You should have received a copy of the GNU General Public License along
// with OUTRAM PARK.  If not, see <https://www.gnu.org/licenses/>.

//! High-level geometry navigation: particle location and boundary crossing.
//!
//! C++ source: `src/geometry.cpp` (495 LOC), `include/openmc/geometry.h`.
//!
//! These are the two innermost queries of the transport algorithm:
//!   1. [`Geometry::locate`] — descend the universe/lattice hierarchy from the
//!      root universe to find the leaf cell and its material at a point (ported
//!      from `find_cell_inner`, `src/geometry.cpp:102`).
//!   2. [`Geometry::distance_to_boundary`] — over every coordinate level, find
//!      the nearest surface **or** lattice-tile crossing (ported from
//!      `distance_to_boundary`, `src/geometry.cpp:361`).
//!
//! A [`Geometry`] owns the flat arrays every index refers to: `surfaces`,
//! `cells`, `universes`, `lattices`, plus the `root_universe`. It is read-only
//! after construction, so transport threads share it as `Arc<Geometry>`.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use super::cell::{CellFill, SurfaceToken};
use super::lattice::Lattice;
use super::position::{Direction, Position};
use super::universe::Universe;
use crate::csg::cell::{Cell, TrackingMethod};
use super::surface::SurfaceKind;

/// One coordinate level in a located particle's nesting chain.
///
/// Mirrors an OpenMC `LocalCoord`: the universe searched at this level, the cell
/// found there, and the particle's position/direction expressed in that level's
/// local frame. `lattice` is `Some` when this level's universe was reached by
/// descending into a lattice (so a lattice-tile crossing is possible here).
#[derive(Debug, Clone, Copy)]
pub struct Coord {
    /// Universe index searched at this level.
    pub universe: usize,
    /// Cell index (global) found containing the particle at this level.
    pub cell: usize,
    /// Position \[cm\] in this level's local frame.
    pub r: Position,
    /// Direction (unit) in this level's local frame.
    pub u: Direction,
    /// Lattice index if this level was entered via a lattice, else `None`.
    pub lattice: Option<usize>,
    /// Lattice tile index `[ix, iy, iz]` for this level (only meaningful if
    /// `lattice` is `Some`).
    pub lattice_index: [i32; 3],
    /// **Exact global -> local frame offset for this level**: `r` here equals
    /// the global position minus this, and a direction needs no transformation
    /// because every nested frame in this crate is a pure translation.
    ///
    /// **CORRECTED 2026-12-24** (gh:#2201): a cell may now rotate its fill
    /// ([`super::cell::Cell::rotation`]); below such a level this offset and
    /// that sentence do not hold, and [`Geometry::to_level_frame`] gives the
    /// local frame.
    ///
    /// Accumulated on the way down (`parent.offset + cell.translation`, plus the
    /// lattice tile centre for a lattice level) rather than recovered afterwards
    /// as `levels[0].r - levels[k].r`. That subtraction is catastrophic
    /// cancellation — with a probe at `y = -9` and a translation of `0.2` it
    /// returns `0.19999999999999929` — and the ~1e-16 error it leaves in the
    /// local coordinate is enough to put a crossing point exactly on
    /// `dot == 0.0` in `nudge_across`, flipping that branch and displacing the
    /// particle by `1e-9`, a 10^6 amplification. Carrying the offset removes the
    /// cancellation entirely. Found by `tests/cell_translation.rs`; it affects
    /// lattice tile centres too, not only non-zero cell translations.
    pub offset: Position,
}

/// A fully located particle: its coordinate-level chain plus the leaf material.
pub struct GeometryPath {
    /// Coordinate levels from root (index 0) down to the material leaf.
    pub levels: Vec<Coord>,
    /// Leaf material index, or `None` for a void cell.
    pub material: Option<usize>,
    /// The surface the particle currently sits on and which side of it it is on
    /// ([`SurfaceToken::NONE`] if it is on none). Used for coincident-distance
    /// handling and for unambiguous cell membership after a crossing.
    pub on_surface: SurfaceToken,
    /// **How this point is to be transported** — the deepest
    /// [`TrackingMethod`] declared on the path from root to leaf.
    ///
    /// A region's method is inherited by everything nested inside it, so a
    /// delta-tracked bed makes its pebble and TRISO universes delta-tracked
    /// too, without each of them restating it. A deeper cell may override,
    /// which is how a surface-tracked control-rod channel is carved out of a
    /// delta-tracked bed.
    ///
    /// NEW WORK, no OpenMC counterpart — see [`TrackingMethod`] (`bn:op-867c.1`).
    pub tracking: TrackingMethod,
    /// Index into [`Self::levels`] of the cell that **declared** [`Self::tracking`],
    /// or `0` when nothing on the path declared anything (the default,
    /// surface-tracked case).
    ///
    /// This is what makes a delta region's *extent* knowable. Delta tracking
    /// must stop at the edge of the region that chose it, and
    /// [`Geometry::distance_to_boundary`] cannot answer that: it returns the
    /// nearest boundary at **any** level, which inside a finely divided bed is
    /// usually a pebble or TRISO surface far inside the region. Pair this with
    /// outram-mc-libs' `GeometryExt::distance_out_of_level`.
    ///
    /// NEW WORK, no OpenMC counterpart (`bn:op-867c.4`).
    pub tracking_level: usize,
    /// The coordinate level at which [`Self::on_surface`] names a surface, or
    /// `None` for "every level" (the behaviour of [`Geometry::locate`]). Set by
    /// [`Geometry::locate_at_level`] (gh:#698): a surface index names the same
    /// physical plane only at the level where the particle crossed it, so the
    /// token is not consulted at any other level.
    pub on_level: Option<usize>,
}

impl GeometryPath {
    /// The surface token to apply to the cell at coordinate level `level`:
    /// [`Self::on_surface`] where it names a surface, [`SurfaceToken::NONE`]
    /// at every other level when [`Self::on_level`] is set (gh:#698).
    #[inline]
    pub fn token_at(&self, level: usize) -> SurfaceToken {
        match self.on_level {
            Some(l) if l != level => SurfaceToken::NONE,
            _ => self.on_surface,
        }
    }

    /// The leaf (lowest) coordinate level — where the material fill lives.
    #[inline]
    pub fn leaf(&self) -> &Coord {
        self.levels
            .last()
            .expect("a located path has at least one level")
    }
}

/// What the nearest boundary along a flight is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crossing {
    /// A CSG surface with this global index is crossed.
    Surface(usize),
    /// A lattice-tile boundary is crossed (re-locate into the neighbouring tile).
    Lattice,
    /// No boundary within a finite distance (particle streams to infinity).
    None,
}

/// Result of a [`Geometry::distance_to_boundary`] query.
#[derive(Debug, Clone, Copy)]
pub struct BoundaryHit {
    /// Distance \[cm\] to the nearest boundary (`INFINITY` if none).
    pub distance: f64,
    /// What is crossed at that distance.
    pub crossing: Crossing,
    /// Coordinate level (index into [`GeometryPath::levels`]) of the crossing.
    pub coord_level: usize,
}

/// The whole CSG model — the flat arrays every geometry index refers to.
///
/// Read-only after construction; share across threads as `Arc<Geometry>`.
/// Maps to OpenMC's `model::{surfaces,cells,universes,lattices}` globals plus
/// `model::root_universe`.
#[derive(Debug, Clone)]
pub struct Geometry {
    /// Global surface array; region tokens and `on_surface` index into it.
    pub surfaces: Vec<SurfaceKind>,
    /// Global cell array; universes and paths index into it.
    pub cells: Vec<Cell>,
    /// Global universe array; the root and every fill index into it.
    pub universes: Vec<Universe>,
    /// Global lattice array; lattice-fill cells index into it. Each entry is a
    /// [`Lattice`] enum ([`Lattice::Rect`] or [`Lattice::Hex`]).
    pub lattices: Vec<Lattice>,
    /// Index of the root universe tracking starts in.
    pub root_universe: usize,
    /// `(surface index, albedo)`: the fraction of weight a reflective, white
    /// or periodic boundary sends back (`BoundaryCondition::albedo_`). A
    /// surface not listed sends back all of it.
    pub albedos: Vec<(usize, f64)>,
}

impl Geometry {
    /// A geometry from its parts; `root_universe` indexes `universes`.
    #[must_use]
    pub fn new(
        surfaces: Vec<SurfaceKind>,
        cells: Vec<Cell>,
        universes: Vec<Universe>,
        lattices: Vec<Lattice>,
        root_universe: usize,
    ) -> Self {
        Geometry { surfaces, cells, universes, lattices, root_universe, albedos: Vec::new() }
    }

    /// The same geometry with surface `surface`'s boundary given `albedo`
    /// (`<surface albedo="..">`).
    #[must_use]
    pub fn with_albedo(mut self, surface: usize, albedo: f64) -> Self {
        self.albedos.push((surface, albedo));
        self
    }

    /// The albedo of surface `surface`'s boundary, if one was given.
    #[must_use]
    pub fn albedo(&self, surface: usize) -> Option<f64> {
        self.albedos.iter().find(|(s, _)| *s == surface).map(|&(_, a)| a)
    }

    /// **Ablate cell temperatures** (GitHub #313): a copy in which every cell
    /// is "unset" (`temperature: None`), so every material cell takes its
    /// material's temperature and `bind_cell_temperatures` changes nothing.
    ///
    /// Cell temperature is the transport default, as in OpenMC; this is the
    /// explicit, visible way to run without it.
    #[must_use]
    pub fn without_cell_temperatures(&self) -> Self {
        let mut g = self.clone();
        for c in &mut g.cells {
            c.temperature = None;
        }
        g
    }

    /// Locate the particle at global position `r` moving along `u`.
    ///
    /// Descends from the root universe: at each level it finds the containing
    /// cell; a `Material`/`Void` fill terminates the descent, a `Universe` fill
    /// recurses into that universe (applying the cell translation), and a
    /// `Lattice` fill resolves the tile index and recurses into the tile's
    /// universe (recentring the position to the tile). Ported from
    /// `find_cell_inner` (`src/geometry.cpp:102`).
    ///
    /// `on_surface` records which surface the particle sits on and on which side
    /// (see [`SurfaceToken`]); pass [`SurfaceToken::NONE`] for a standalone
    /// point query. It is used to resolve cell membership on that surface
    /// exactly — without it a particle sitting on a boundary it has just crossed
    /// can be re-located in the cell it was leaving — and is carried through into
    /// the returned path for coincident-distance handling. Returns `None` if the
    /// particle is in no cell at some level (a "lost" particle — outside the
    /// geometry).
    pub fn locate(
        &self,
        r: Position,
        u: Direction,
        on_surface: SurfaceToken,
    ) -> Option<GeometryPath> {
        self.locate_impl(r, u, on_surface, None, None)
    }

    /// [`Self::locate`] with `on_surface` applied only at coordinate level
    /// `token_level` (gh:#698): the level of the crossing that produced the token
    /// (`BoundaryHit::coord_level`). OpenMC restarts the cell search at the
    /// crossing's own level (`cross_surface`, `particle.cpp:345`), so a surface
    /// index never constrains a cell in another level or another tile of a
    /// repeated universe, where it names a different physical plane. The returned
    /// path carries `on_level = Some(token_level)`, which the distance queries
    /// honour through [`GeometryPath::token_at`].
    pub fn locate_at_level(
        &self,
        r: Position,
        u: Direction,
        on_surface: SurfaceToken,
        token_level: usize,
    ) -> Option<GeometryPath> {
        self.locate_impl(r, u, on_surface, Some(token_level), None)
    }

    /// [`Self::locate_at_level`] after a surface crossing out of cell `left`
    /// (the cell at `token_level` before the flight), searching that cell's
    /// neighbor list first: `neighbor_list_find_cell`, `src/geometry.cpp` (gh:#2150).
    /// On a miss the whole universe is searched and the cell found is recorded.
    pub fn locate_after_crossing(
        &self,
        r: Position,
        u: Direction,
        on_surface: SurfaceToken,
        token_level: usize,
        left: usize,
    ) -> Option<GeometryPath> {
        self.locate_impl(r, u, on_surface, Some(token_level), Some(left))
    }

    fn locate_impl(
        &self,
        r: Position,
        u: Direction,
        on_surface: SurfaceToken,
        token_level: Option<usize>,
        from: Option<usize>,
    ) -> Option<GeometryPath> {
        let levels: Vec<Coord> = Vec::new();
        let level = Coord {
            universe: self.root_universe,
            cell: usize::MAX,
            r,
            u,
            lattice: None,
            lattice_index: [0; 3],
            offset: Position::ZERO,
        };
        self.descend(levels, level, on_surface, token_level, from)
    }

    /// The cell search from `level` downwards, `levels` holding its ancestors
    /// (`find_cell_inner`, `src/geometry.cpp`).
    fn descend(
        &self,
        mut levels: Vec<Coord>,
        mut level: Coord,
        on_surface: SurfaceToken,
        token_level: Option<usize>,
        from: Option<usize>,
    ) -> Option<GeometryPath> {
        // Inheritance: a cell that declares nothing (`None`) keeps whatever the
        // enclosing region chose, so a delta-tracked bed makes its pebble and
        // TRISO universes delta-tracked without each restating it. A cell that
        // declares `Some(..)` overrides — including `Some(Surface)`, which is
        // how a surface-tracked rod channel sits inside a delta-tracked bed.
        let mut tracking = TrackingMethod::Surface;
        let mut tracking_level = 0_usize;
        for (i, c) in levels.iter().enumerate() {
            if let Some(declared) = self.cells[c.cell].tracking {
                tracking = declared;
                tracking_level = i;
            }
        }
        loop {
            let token = match token_level {
                Some(l) if l != levels.len() => SurfaceToken::NONE,
                _ => on_surface,
            };
            // The cell left behind at the crossing's level, if the particle
            // is still in its universe.
            let universe = &self.universes[level.universe];
            let left = from
                .filter(|i| token_level == Some(levels.len()) && universe.cell_indices.contains(i));
            let near = left.and_then(|i| {
                self.cells[i].neighbors.iter().find(|&n| {
                    universe.cell_indices.contains(&n)
                        && self.cells[n].contains(level.r, level.u, &self.surfaces, token)
                })
            });
            let i_cell = match near {
                Some(n) => n,
                None => {
                    let n = universe.find_cell(level.r, level.u, &self.surfaces, &self.cells, token)?;
                    if let Some(i) = left {
                        self.cells[i].neighbors.push(n);
                    }
                    n
                }
            };
            level.cell = i_cell;
            let cell = &self.cells[i_cell];
            if let Some(declared) = cell.tracking {
                tracking = declared;
                // `levels` holds the ancestors; this cell's own level is next.
                tracking_level = levels.len();
            }

            match cell.fill {
                CellFill::Material(m) => {
                    levels.push(level);
                    return Some(GeometryPath {
                        levels,
                        material: Some(m),
                        on_surface,
                        tracking,
                        tracking_level,
                        on_level: token_level,
                    });
                }
                CellFill::Void => {
                    levels.push(level);
                    return Some(GeometryPath {
                        levels,
                        material: None,
                        on_surface,
                        tracking,
                        tracking_level,
                        on_level: token_level,
                    });
                }
                CellFill::Universe(u_idx) => {
                    let child = Coord {
                        universe: u_idx,
                        cell: usize::MAX,
                        r: cell.to_fill_frame(level.r),
                        u: cell.direction_in_fill_frame(level.u),
                        lattice: None,
                        lattice_index: [0; 3],
                        offset: level.offset + cell.translation,
                    };
                    levels.push(level);
                    level = child;
                }
                CellFill::Lattice(l_idx) => {
                    let lat = &self.lattices[l_idx];
                    let coord_r = cell.to_fill_frame(level.r);
                    let coord_u = cell.direction_in_fill_frame(level.u);
                    let idx = lat.get_indices(coord_r, coord_u);
                    let uni = lat.universe_at(idx)?; // out of grid + no outer ⇒ lost
                    let local = lat.get_local_position(coord_r, idx);
                    let child = Coord {
                        universe: uni,
                        cell: usize::MAX,
                        r: local,
                        u: coord_u,
                        lattice: Some(l_idx),
                        lattice_index: idx,
                        offset: level.offset + cell.translation + lat.tile_center(idx),
                    };
                    levels.push(level);
                    level = child;
                }
            }
        }
    }

    /// **Search again from coordinate level `level`, keeping the levels above
    /// it and every kept position**, as OpenMC does after a surface crossing
    /// (`cross_surface`: `neighbor_list_find_cell` with `n_coord` cut to the
    /// crossing's level, `src/particle.cpp`), gh:#2150. The neighbor list of
    /// the cell at `level` is searched first. `None` if no cell is found: the
    /// caller searches from the root, as upstream does.
    pub fn relocate(
        &self,
        mut path: GeometryPath,
        level: usize,
        on_surface: SurfaceToken,
        token_level: Option<usize>,
    ) -> Option<GeometryPath> {
        let mut start = *path.levels.get(level)?;
        let left = start.cell;
        start.cell = usize::MAX;
        path.levels.truncate(level);
        let token_level = token_level.or(Some(level));
        self.descend(path.levels, start, on_surface, token_level, Some(left))
    }

    /// **Cross a lattice tile boundary at `level`** (`cross_lattice`,
    /// `src/geometry.cpp`, gh:#2150): step the tile indices, take the new
    /// tile's local position from the level above, and search that tile.
    /// `path` is the path at the START of the flight and `d` its length; the
    /// kept levels are advanced by `d` here. `None` when the particle left
    /// the lattice or no cell is found: the caller searches from the root.
    pub fn cross_lattice(&self, mut path: GeometryPath, level: usize, d: f64) -> Option<GeometryPath> {
        let coord = *path.levels.get(level)?;
        let l_idx = coord.lattice?;
        let lat = &self.lattices[l_idx];
        let (_, step) = self.lattice_distance(&path, level, l_idx);
        let idx = [
            coord.lattice_index[0] + step[0],
            coord.lattice_index[1] + step[1],
            coord.lattice_index[2] + step[2],
        ];
        path.advance(d);
        path.levels.truncate(level);
        let upper = *path.levels.last()?;
        if !lat.are_valid_indices(idx) {
            return None;
        }
        let cell = &self.cells[upper.cell];
        let r = cell.to_fill_frame(upper.r);
        let child = Coord {
            universe: lat.universe_at(idx)?,
            cell: usize::MAX,
            r: lat.get_local_position(r, idx),
            u: cell.direction_in_fill_frame(upper.u),
            lattice: Some(l_idx),
            lattice_index: idx,
            offset: upper.offset + cell.translation + lat.tile_center(idx),
        };
        self.descend(path.levels, child, SurfaceToken::NONE, None, None)
    }

    /// Distance from level `level` of `path` to its lattice tile's edge, and
    /// the index step across it, called as OpenMC calls it
    /// (`src/geometry.cpp:449-458`, gh:#2201): a hexagonal lattice takes `x, y`
    /// from the level **above** and `z` from the tile. Rebuilding `x, y` as
    /// `tile-local + tile offset` differs in the last bits.
    fn lattice_distance(&self, path: &GeometryPath, level: usize, lattice: usize) -> (f64, [i32; 3]) {
        let coord = &path.levels[level];
        match &self.lattices[lattice] {
            Lattice::Hex(hex) if level > 0 => {
                let above = &path.levels[level - 1];
                let mut r = self.cells[above.cell].to_fill_frame(above.r);
                r.z = coord.r.z;
                hex.distance_in_lattice_frame(r, coord.u, coord.lattice_index)
            }
            other => other.distance(coord.r, coord.u, coord.lattice_index),
        }
    }

    /// Give the path the global direction `u`, rotated down each level whose
    /// parent cell rotates its fill (`src/particle.cpp:466-475`).
    pub fn set_direction(&self, path: &mut GeometryPath, mut u: Direction) {
        for i in 0..path.levels.len() {
            path.levels[i].u = u;
            u = self.cells[path.levels[i].cell].direction_in_fill_frame(u);
        }
    }

    /// The global point `r` and direction `u` in the frame of level `level`
    /// of `path`, taken down each fill (translation, rotation, lattice tile).
    pub fn to_level_frame(&self, path: &GeometryPath, level: usize, mut r: Position, mut u: Direction) -> (Position, Direction) {
        for pair in path.levels.windows(2).take(level) {
            let (above, below) = (&pair[0], &pair[1]);
            let cell = &self.cells[above.cell];
            r = cell.to_fill_frame(r);
            u = cell.direction_in_fill_frame(u);
            if let Some(l) = below.lattice {
                r = self.lattices[l].get_local_position(r, below.lattice_index);
            }
        }
        (r, u)
    }

    /// Whether any cell above level `level` of `path` rotates its fill.
    pub fn rotated_above(&self, path: &GeometryPath, level: usize) -> bool {
        path.levels.iter().take(level).any(|c| self.cells[c.cell].rotation.is_some())
    }

    /// The first level whose cell no longer contains the particle, if any:
    /// the test of OpenMC's `reconcile_cell_after_collision`
    /// (`src/geometry.cpp`), for a new direction near a surface.
    pub fn first_inconsistent_level(&self, path: &GeometryPath) -> Option<usize> {
        path.levels
            .iter()
            .position(|c| !self.cells[c.cell].contains(c.r, c.u, &self.surfaces, SurfaceToken::NONE))
    }

    /// Distance to the nearest boundary — surface or lattice tile — over all
    /// coordinate levels of `path`.
    ///
    /// Ported from `distance_to_boundary` (`src/geometry.cpp:480-518`): each level
    /// contributes its cell's nearest bounding-surface distance and, if the level
    /// is a lattice tile, the distance to the next tile edge. A lower level wins
    /// only by `FP_REL_PRECISION` (1e-5) relative, so a boundary coincident with a
    /// higher-level one resolves to the higher level (gh:#698).
    ///
    /// ~~Because nested frames here are pure translations, the global
    /// `on_surface` index is valid at every level.~~ **CORRECTED 2026-11-19**
    /// (gh:#698): false for a universe repeated in a lattice, where surface index
    /// `i` names a different physical plane in every tile; that is why the
    /// higher-level boundary must win a coincident tie.
    ///
    /// (Doc comment restored 2026-10-02, GitHub #486: in the former
    /// outram-mc-libs file it sat above `distance_out_of_level`'s and was
    /// rendered as part of that method's docs.)
    pub fn distance_to_boundary(&self, path: &GeometryPath) -> BoundaryHit {
        // `distance_to_boundary`, OpenMC `src/geometry.cpp:480-518` (gh:#698).
        // Levels run from the highest (root) downwards. A lower level replaces
        // the best so far only if it is shorter by `FP_REL_PRECISION` relative,
        // so a lower-level surface coincident with a higher-level boundary (a
        // lattice tile edge, the parent cell's wall) never wins on round-off.
        // Within one level the surface wins only if it is shorter than the
        // lattice distance by `FP_COINCIDENT` (upstream's `d_surf < d_lat -
        // FP_COINCIDENT`), else the lattice edge.
        // ~~`FP_REL = 1e-14`, a surface preferred on a 1e-9 cm tie, and the
        // lower level winning on round-off~~ **CORRECTED 2026-11-19** (gh:#698).
        const FP_REL_PRECISION: f64 = 1.0e-5;
        let mut best = BoundaryHit {
            distance: f64::INFINITY,
            crossing: Crossing::None,
            coord_level: 0,
        };

        for (i, coord) in path.levels.iter().enumerate() {
            let cell = &self.cells[coord.cell];
            let (d_surf, i_surf) =
                cell.distance_to_boundary(coord.r, coord.u, &self.surfaces, path.token_at(i));
            let d_lat = match coord.lattice {
                Some(l_idx) => self.lattice_distance(path, i, l_idx).0,
                None => f64::INFINITY,
            };
            let beats = |d: f64, best_d: f64| {
                best_d == f64::INFINITY || (best_d - d) / best_d >= FP_REL_PRECISION
            };

            if d_surf < d_lat - super::surface::FP_COINCIDENT {
                if beats(d_surf, best.distance) {
                    best.distance = d_surf;
                    best.crossing = if i_surf == usize::MAX {
                        Crossing::None
                    } else {
                        Crossing::Surface(i_surf)
                    };
                    best.coord_level = i;
                }
            } else if coord.lattice.is_some() && beats(d_lat, best.distance) {
                best.distance = d_lat;
                best.crossing = Crossing::Lattice;
                best.coord_level = i;
            }
        }
        best
    }
}

impl GeometryPath {
    /// Move every level along its direction, `r += d * u`
    /// (`GeometryState::move_distance`, `src/particle_data.cpp`). OpenMC
    /// carries each level's local position this way; recomputing it from the
    /// global one rounds differently (gh:#2150).
    pub fn advance(&mut self, d: f64) {
        for c in &mut self.levels {
            c.r = Position::new(c.r.x + d * c.u.u, c.r.y + d * c.u.v, c.r.z + d * c.u.w);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::csg::cell::{inside, outside};
    use super::*;
    use crate::csg::cell::{Cell, HalfSpaceSense, RegionToken};
    use crate::csg::surface::{BoundaryType, SurfaceKind};
    use crate::csg::surface::{XPlane, ZCylinder};

    /// Two concentric regions in one universe: fuel inside a cylinder, moderator
    /// outside it but inside a reflective square box. Verifies `locate` picks the
    /// right cell/material on both sides of the cylinder, and that
    /// `distance_to_boundary` returns the cylinder wall from inside the fuel.
    #[test]
    fn locate_pincell_two_region() {
        let r_fuel = 0.4;
        let half = 0.63;
        let surfaces = vec![
            SurfaceKind::z_cylinder(0.0, 0.0, r_fuel, BoundaryType::Transmissive),
            SurfaceKind::x_plane(-half, BoundaryType::Reflective),
            SurfaceKind::x_plane(half, BoundaryType::Reflective),
            SurfaceKind::y_plane(-half, BoundaryType::Reflective),
            SurfaceKind::y_plane(half, BoundaryType::Reflective),
        ];
        // Fuel cell: inside the cylinder.
        let fuel = Cell::material(
            1,
            inside(0).tokens(),
            0,
            293.6,
        );
        // Moderator cell: outside cylinder AND inside the four planes.
        let mod_region = (outside(0) & outside(1) & inside(2) & outside(3) & inside(4)).tokens();
        let moder = Cell::material(2, mod_region, 1, 293.6);
        let cells = vec![fuel, moder];
        let universes = vec![Universe::new(0, vec![0, 1])];
        let geom = Geometry::new(surfaces, cells, universes, vec![], 0);

        // At the origin: inside the fuel.
        let p = geom
            .locate(
                Position::new(0.0, 0.0, 0.0),
                Direction::new(1.0, 0.0, 0.0),
                SurfaceToken::NONE,
            )
            .unwrap();
        assert_eq!(p.material, Some(0), "origin is fuel");
        let hit = geom.distance_to_boundary(&p);
        assert!(
            (hit.distance - r_fuel).abs() < 1e-9,
            "fuel→wall distance {}",
            hit.distance
        );
        assert_eq!(hit.crossing, Crossing::Surface(0));

        // Between cylinder and box: moderator.
        let p2 = geom
            .locate(
                Position::new(0.5, 0.0, 0.0),
                Direction::new(1.0, 0.0, 0.0),
                SurfaceToken::NONE,
            )
            .unwrap();
        assert_eq!(p2.material, Some(1), "0.5 cm out is moderator");

        // Outside the box: lost.
        assert!(geom
            .locate(
                Position::new(1.0, 0.0, 0.0),
                Direction::new(1.0, 0.0, 0.0),
                SurfaceToken::NONE
            )
            .is_none());
    }

    /// gh:#698: a pin universe bounded by its own planes at the tile edges, in a
    /// 2x2 lattice. At a point whose local `x = +h` plane and the lattice tile
    /// edge coincide, `distance_to_boundary` must return the LATTICE crossing, as
    /// OpenMC does (`d_surf < d_lat - FP_COINCIDENT` is false), not the tile-local
    /// plane whose index names a different plane in the next tile.
    #[test]
    fn coincident_tile_local_plane_loses_to_the_lattice_edge() {
        use crate::csg::cell::CellFill;
        use crate::csg::lattice::RectLattice;
        let pitch = 1.26;
        let h = 0.63;
        let plane = |x0: f64| SurfaceKind::x_plane(x0, BoundaryType::Transmissive);
        let yplane = |y0: f64| SurfaceKind::y_plane(y0, BoundaryType::Transmissive);
        let surfaces = vec![
            plane(0.0),
            plane(2.0 * pitch),
            yplane(0.0),
            yplane(2.0 * pitch),
            plane(-h),
            plane(h),
            yplane(-h),
            yplane(h),
        ];
        let hs = |i: usize, sense| RegionToken::HalfSpace { surface_idx: i, sense };
        let and = RegionToken::Intersection;
        let root = Cell::fill(
            1,
            vec![
                hs(0, HalfSpaceSense::Outside),
                hs(1, HalfSpaceSense::Inside),
                and,
                hs(2, HalfSpaceSense::Outside),
                and,
                hs(3, HalfSpaceSense::Inside),
                and,
            ],
            CellFill::Lattice(0),
            Position::ZERO,
        );
        let pin_mod = Cell::material(
            2,
            vec![
                hs(4, HalfSpaceSense::Outside),
                hs(5, HalfSpaceSense::Inside),
                and,
                hs(6, HalfSpaceSense::Outside),
                and,
                hs(7, HalfSpaceSense::Inside),
                and,
            ],
            0,
            293.6,
        );
        let lattice = RectLattice::new(1, [2, 2, 1], Position::new(0.0, 0.0, -0.5), [pitch, pitch, 1.0], vec![1, 1, 1, 1]);
        let geom = Geometry::new(surfaces, vec![root, pin_mod], vec![
                Universe::new(0, vec![0]),
                Universe::new(1, vec![1]),
            ], vec![crate::csg::lattice::Lattice::Rect(lattice)], 0);
        // Tile (0,0), local x = 0.37: the local x = +h plane and the tile edge are
        // both 0.26 cm away along +x.
        let p = geom
            .locate(
                Position::new(1.0, 0.63, 0.0),
                Direction::new(1.0, 0.0, 0.0),
                SurfaceToken::NONE,
            )
            .unwrap();
        let hit = geom.distance_to_boundary(&p);
        assert!((hit.distance - 0.26).abs() < 1e-12, "d = {}", hit.distance);
        assert_eq!(hit.crossing, Crossing::Lattice, "tile edge must beat the coincident local plane");
    }

    /// gh:#698 (token level): surface 0 is used by the ROOT cell (global `x > 0`)
    /// and by the pin universe in a lattice tile centred at x = 10.5 (local
    /// `x < 0`, i.e. a different physical plane at x = 10.5). A particle that has
    /// just crossed the tile-local plane moving to its inside carries the token
    /// (0, Inside). Applied at every level (`locate`) the token is also forced on
    /// the root cell, whose region wants Outside(0), so the search fails; applied
    /// only at the crossing's level (`locate_at_level`) the root cell is judged by
    /// the particle's real position and the particle is found in the inside pin
    /// cell.
    #[test]
    fn the_surface_token_applies_only_at_the_crossing_level() {
        use crate::csg::cell::CellFill;
        use crate::csg::lattice::{Lattice, RectLattice};
        let plane = |x0: f64| SurfaceKind::x_plane(x0, BoundaryType::Transmissive);
        let hs = |i: usize, sense| RegionToken::HalfSpace { surface_idx: i, sense };
        let (out, ins, and) = (HalfSpaceSense::Outside, HalfSpaceSense::Inside, RegionToken::Intersection);
        let root = Cell::fill(
            1,
            vec![hs(0, out), hs(1, ins), and],
            CellFill::Lattice(0),
            Position::ZERO,
        );
        let inside_pin = Cell::material(2, vec![hs(0, ins)], 7, 293.6);
        let outside_pin = Cell::material(3, vec![hs(0, out)], 8, 293.6);
        let geom = Geometry::new(vec![plane(0.0), plane(20.0)], vec![root, inside_pin, outside_pin], vec![
                Universe::new(0, vec![0]),
                Universe::new(1, vec![1, 2]),
            ], vec![Lattice::Rect(RectLattice::new(1, [1, 1, 1], Position::new(10.0, -0.5, -0.5), [1.0, 1.0, 1.0], vec![1]))], 0);
        let r = Position::new(10.5 - 1.0e-9, 0.0, 0.0);
        let u = Direction::new(-1.0, 0.0, 0.0);
        let token = SurfaceToken::on(0, HalfSpaceSense::Inside);
        assert!(geom.locate(r, u, token).is_none(), "token at every level rejects the root cell");
        let p = geom.locate_at_level(r, u, token, 1).expect("found with the token at its own level");
        assert_eq!(p.material, Some(7), "the inside pin cell");
        assert_eq!(p.token_at(0), SurfaceToken::NONE);
        assert_eq!(p.token_at(1), token);
    }
}

#[cfg(test)]
mod openmc_search_tests {
    //! OpenMC's two cell-search shortcuts give what the long way gives
    //! (gh:#2150): `contains_simple` against the RPN stack evaluator, and the
    //! neighbor lists against the exhaustive search. Result 2026-12-22: every
    //! one of 20 000 points agrees in both.
    use crate::csg::cell::{inside, outside};
    use super::*;
    use crate::csg::cell::{Cell, CellFill, HalfSpaceSense, RegionToken};
    use crate::csg::position::{Direction, Position};
    use crate::csg::surface::{BoundaryType, SurfaceKind, XPlane, ZCylinder};
    use crate::csg::universe::Universe;

    fn half(surface_idx: usize, sense: HalfSpaceSense) -> RegionToken {
        RegionToken::HalfSpace { surface_idx, sense }
    }

    /// A pin and three slabs of moderator around it, four cells.
    fn model() -> Geometry {
        use HalfSpaceSense::{Inside, Outside};
        let bc = BoundaryType::Transmissive;
        let surfaces = vec![
            SurfaceKind::z_cylinder(0.0, 0.0, 1.0, bc),
            SurfaceKind::x_plane(-1.5, bc),
            SurfaceKind::x_plane(1.5, bc),
        ];
        let and = RegionToken::Intersection;
        let cells = vec![
            Cell::material(1, inside(0).tokens(), 0, None),
            Cell::material(2, inside(1).tokens(), 1, None),
            Cell::material(3, outside(2).tokens(), 1, None),
            Cell::material(4, vec![half(0, Outside), half(1, Outside), and, half(2, Inside), and], 1, None),
        ];
        Geometry::new(surfaces, cells, vec![Universe::new(0, vec![0, 1, 2, 3])], Vec::new(), 0)
    }

    #[test]
    fn neighbor_lists_and_simple_regions_change_no_answer() {
        let g = model();
        // A complement of a complement forces the stack evaluator.
        let long: Vec<Cell> = g
            .cells
            .iter()
            .map(|c| {
                let mut c = c.clone();
                c.region.push(RegionToken::Complement);
                c.region.push(RegionToken::Complement);
                c
            })
            .collect();
        let mut seed = 1_u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 11) as f64 / (1_u64 << 53) as f64
        };
        for _ in 0..20_000 {
            let r = Position::new(6.0 * next() - 3.0, 4.0 * next() - 2.0, 0.0);
            let phi = 6.283185307179586 * next();
            let u = Direction::new(petir::real::Real::cos(phi), petir::real::Real::sin(phi), 0.0);
            for (short, long) in g.cells.iter().zip(&long) {
                assert_eq!(
                    short.contains(r, u, &g.surfaces, SurfaceToken::NONE),
                    long.contains(r, u, &g.surfaces, SurfaceToken::NONE)
                );
            }
            let left = (next() * 4.0) as usize;
            let near = g.locate_after_crossing(r, u, SurfaceToken::NONE, 0, left);
            let full = g.locate_at_level(r, u, SurfaceToken::NONE, 0);
            assert_eq!(near.map(|p| p.leaf().cell), full.map(|p| p.leaf().cell));
        }
        assert!(g.cells.iter().all(|c| c.neighbors.iter().count() > 0), "the lists were filled");
    }

    /// A rotated universe fill: the child sees `M (r - t)` and `M u`, after a
    /// collision too, and `to_level_frame` agrees with the located path
    /// (gh:#2201). A quarter turn about `z` (`rotation="0 0 90"`) takes the
    /// global `+y` half onto the child's `+x` half.
    #[test]
    fn a_rotated_fill_is_entered_in_its_own_frame() {
        use crate::csg::cell::{rotation_matrix_from_degrees, CellFill};
        let surfaces = vec![
            SurfaceKind::z_cylinder(0.0, 0.0, 10.0, BoundaryType::Vacuum),
            SurfaceKind::x_plane(0.0, BoundaryType::Transmissive),
        ];
        let mut root = Cell::fill(1, inside(0).tokens(), CellFill::Universe(1), Position::ZERO);
        root.rotation = Some(rotation_matrix_from_degrees([0.0, 0.0, 90.0]));
        let low = Cell::material(2, inside(1).tokens(), 0, 293.6);
        let high = Cell::material(3, outside(1).tokens(), 1, 293.6);
        let geom = Geometry::new(surfaces, vec![root, low, high], vec![
            Universe::new(0, vec![0]),
            Universe::new(1, vec![1, 2]),
        ], vec![], 0);
        let (r, u) = (Position::new(0.0, 2.0, 0.0), Direction::new(1.0, 0.0, 0.0));
        let mut path = geom.locate(r, u, SurfaceToken::NONE).unwrap();
        assert_eq!(path.material, Some(1), "global +y is the child's +x");
        let leaf = path.levels[1];
        assert!((leaf.r.x - 2.0).abs() < 1e-12 && (leaf.u.v + 1.0).abs() < 1e-12, "{:?} {:?}", leaf.r, leaf.u);
        let (r_local, u_local) = geom.to_level_frame(&path, 1, r, u);
        assert_eq!((r_local.x, r_local.y, u_local.u, u_local.v), (leaf.r.x, leaf.r.y, leaf.u.u, leaf.u.v));
        assert!(geom.rotated_above(&path, 1) && !geom.rotated_above(&path, 0));
        geom.set_direction(&mut path, Direction::new(0.0, -1.0, 0.0));
        assert!((path.levels[1].u.u + 1.0).abs() < 1e-12, "{:?}", path.levels[1].u);
    }
}
