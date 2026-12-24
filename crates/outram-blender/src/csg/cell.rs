// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// Ported from OpenMC (https://github.com/openmc-dev/openmc, MIT licence,
// Copyright (c) 2011-2026 Massachusetts Institute of Technology, UChicago
// Argonne LLC and OpenMC contributors; see LICENSE.openmc):
//   src/cell.cpp, include/openmc/cell.h
// CSG cells: RPN region evaluation and boundary distance.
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

//! CSG cells — regions bounded by surface half-spaces.
//!
//! C++ source: `src/cell.cpp` (1861 LOC), `include/openmc/cell.h` (493 LOC).
//!
//! A `Cell` is defined by a Boolean combination of surface half-spaces encoded
//! as a **Reverse Polish Notation (RPN)** token stream ([`RegionToken`]):
//! half-space operands are pushed, and the `Intersection` / `Union` /
//! `Complement` operators pop and combine them. A pure intersection cell — the
//! common case (fuel pin, moderator box) — is written as
//! `[HalfSpace, HalfSpace, Intersection, HalfSpace, Intersection, …]`.
//!
//! A cell may be a **material cell** (filled with a `Material`) or a **fill
//! cell** (filled with a nested `Universe` or `Lattice`).

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use core::sync::atomic::{AtomicUsize, Ordering};
use super::position::{Direction, Position};
use super::surface::{SurfaceKind, FP_COINCIDENT};

/// Which side of a surface a half-space token selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HalfSpaceSense {
    /// Negative side, `evaluate(r) < 0` — the interior of a sphere/cylinder.
    Inside,
    /// Positive side, `evaluate(r) > 0` — the exterior.
    Outside,
}

/// **Which surface a particle is sitting on, and which side of it it is on.**
///
/// This is OpenMC's *signed surface token* (`Particle::surface_`,
/// `include/openmc/particle_data.h:437`; `SURFACE_NONE == 0`), expressed as a
/// named type instead of a signed integer with a magic zero.
///
/// # Why a particle needs to carry this
///
/// Immediately after a boundary crossing the particle sits **exactly on** a
/// surface, where `Surface::evaluate(r)` is ~0 and its sign is decided by
/// round-off rather than by geometry. A membership test that re-evaluates that
/// sign can therefore put the particle back in the cell it was *leaving*; the
/// next `distance_to_boundary` then finds no forward surface (the one it is on
/// is suppressed as coincident), the particle streams to infinity and the
/// history leaks. That is GitHub #168 — 85 % of source neutrons lost on a
/// concentric-shell pebble (measured 2026-09-10: leakage 0.846 per source
/// neutron, k_eff 0.236 where ~1.30 was expected).
///
/// Carrying the crossed surface **plus the side it ended up on** removes the
/// ambiguity entirely: [`Cell::contains`] takes the recorded sense as fact for
/// that one surface instead of re-deriving it. Mirrors `Region::contains_simple`
/// / `contains_complex` (`src/cell.cpp:1046`, `:1069`), where a region token
/// equal to `on_surface` is satisfied outright and its negation fails outright.
///
/// [`SurfaceToken::NONE`] means "not on any surface" — the state after a
/// collision, at birth, and for any standalone geometry query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceToken {
    /// The particle is not sitting on any surface.
    None,
    /// The particle is on surface `surface_idx`, on the `sense` side of it.
    On {
        /// Index into the global surface array.
        surface_idx: usize,
        /// Which side of that surface the particle is on.
        sense: HalfSpaceSense,
    },
}

impl SurfaceToken {
    /// Not on any surface — OpenMC's `SURFACE_NONE`.
    pub const NONE: SurfaceToken = SurfaceToken::None;

    /// On surface `surface_idx`, on the `sense` side.
    #[inline]
    pub fn on(surface_idx: usize, sense: HalfSpaceSense) -> Self {
        Self::On { surface_idx, sense }
    }

    /// Whether this token names surface `surface_idx` (either sense) — the
    /// `coincident` test used when computing distances.
    #[inline]
    pub fn is_on(self, surface_idx: usize) -> bool {
        matches!(self, Self::On { surface_idx: i, .. } if i == surface_idx)
    }
}

/// One token in the RPN region definition. Maps to OpenMC's region token stream
/// (`src/cell.cpp`), but with the operators named rather than encoded as the
/// sentinel negative integers OpenMC uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionToken {
    /// Half-space of surface `surface_idx` (index into the global surface array).
    HalfSpace {
        surface_idx: usize,
        sense: HalfSpaceSense,
    },
    /// Logical AND of the two operands below it on the stack.
    Intersection,
    /// Logical OR of the two operands below it on the stack.
    Union,
    /// Logical NOT of the single operand below it on the stack.
    Complement,
}

/// A region written as algebra: `inside(0) & outside(1)`, `|` for union and
/// `!` for complement, ending in [`Rpn::tokens`]. The operators append in the
/// order written, so the token list is the one a hand-written RPN list gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rpn(Vec<RegionToken>);

impl Rpn {
    /// The RPN token list a [`Cell`] holds.
    #[must_use]
    pub fn tokens(self) -> Vec<RegionToken> {
        self.0
    }

    fn join(mut self, mut other: Rpn, operator: RegionToken) -> Rpn {
        self.0.append(&mut other.0);
        self.0.push(operator);
        self
    }
}

/// The negative side of surface `surface_idx` (OpenMC's `-surface`).
#[must_use]
pub fn inside(surface_idx: usize) -> Rpn {
    Rpn([RegionToken::HalfSpace { surface_idx, sense: HalfSpaceSense::Inside }].to_vec())
}

/// The positive side of surface `surface_idx` (OpenMC's `+surface`).
#[must_use]
pub fn outside(surface_idx: usize) -> Rpn {
    Rpn([RegionToken::HalfSpace { surface_idx, sense: HalfSpaceSense::Outside }].to_vec())
}

impl core::ops::BitAnd for Rpn {
    type Output = Rpn;
    fn bitand(self, other: Rpn) -> Rpn {
        self.join(other, RegionToken::Intersection)
    }
}

impl core::ops::BitOr for Rpn {
    type Output = Rpn;
    fn bitor(self, other: Rpn) -> Rpn {
        self.join(other, RegionToken::Union)
    }
}

impl core::ops::Not for Rpn {
    type Output = Rpn;
    fn not(mut self) -> Rpn {
        self.0.push(RegionToken::Complement);
        self
    }
}

/// What fills a cell. Maps to OpenMC's `Cell::type_` / `Fill`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellFill {
    /// Filled with a material (index into the materials list).
    Material(usize),
    /// Filled with a nested universe (index into the universe array).
    Universe(usize),
    /// Filled with a lattice (index into the lattice array).
    Lattice(usize),
    /// Void — no material, streams freely.
    Void,
}

/// **How a particle is transported through a region.**
///
/// This is NEW WORK, not a port — OpenMC is pure surface tracking and has no
/// equivalent. It exists so a single model can use delta (Woodcock) tracking
/// where the geometry is finely divided, and ordinary surface tracking
/// everywhere else. See `bn:op-867c.1`, gh #214.
///
/// # Why a per-region choice rather than one method per run
///
/// Delta tracking samples flights against a **majorant** — a bound on `Σ_t`
/// over everything the tracker might encounter — so one strong absorber
/// anywhere raises the cost *everywhere*. Measured on 2026-09-17
/// (`examples/majorant_absorber_price.rs`): adding one illustrative B4C control
/// rod to the bounded material set costs **26.3x in tracking steps at the
/// thermal peak**, and it costs that in reflector graphite metres from the rod
/// just as much as inside it. Above ~1 keV it costs nothing, because there the
/// rod is not the largest cross section in the problem.
///
/// Scoping the method — and with it the majorant — to the region that benefits
/// is what recovers that factor. Delta tracking is **unbiased** under any valid
/// majorant, so this is a cost decision and never an accuracy one.
///
/// # Inheritance
///
/// A region's method applies to everything nested inside it unless a deeper
/// region overrides it. [`super::geometry::GeometryPath::tracking`] reports the
/// method in force at the located point, which is the deepest declaration on
/// the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackingMethod {
    /// Conventional surface tracking: stream to the next boundary, collide on
    /// the local `Σ_t`. The default, and correct everywhere.
    #[default]
    Surface,
    /// Delta (Woodcock) tracking against the majorant at `majorant` in the
    /// caller's majorant table.
    ///
    /// The index is deliberately **not** a majorant by value: majorants live in
    /// `pebble_beds::delta_tracking`, and having `geometry` own one would
    /// invert the module dependency. The transport driver supplies the table.
    Delta {
        /// Index into the caller-supplied majorant table.
        majorant: usize,
    },
}

#[derive(Debug, Clone)]
/// A CSG cell. Maps to `openmc::Cell`.
pub struct Cell {
    /// User-facing cell id (for reporting/tallies).
    pub id: i32,
    /// Region definition as an RPN token stream (see [`RegionToken`]).
    pub region: Vec<RegionToken>,
    /// What the cell is filled with.
    pub fill: CellFill,
    /// Declared temperature of this cell in Kelvin, or `None` to **use the
    /// material's temperature**, as OpenMC does (`assign_temperatures`,
    /// `src/geometry_aux.cpp:170-198`: a cell with no `temperature` takes its
    /// material's; `Cell::sqrtkT_` is what every lookup reads).
    ///
    /// ~~(passed to the Doppler XS lookup)~~ **CORRECTED 2026-09-27: transport
    /// did not read this field.** ~~Changing it to 1200 K leaves `k`
    /// bit-identical (`tests/temperature_precedence.rs`).~~ **CHANGED
    /// 2026-11-14 (GitHub #313, maintainer direction): cell temperature is the
    /// transport default.** The `outrammc::Model::run*` drivers and `CsgPowerIteration`
    /// lower it through
    /// `outram_mc_libs::material::cell_temperature::bind_cell_temperatures`:
    /// a material cell whose `Some(t)` differs from its material's points at a
    /// copy of that material at `t`. `None` (the type of "unset", which
    /// `f64` could not express) changes nothing. The explicit ablation is
    /// `Geometry::without_cell_temperatures`.
    ///
    /// Constructors take `impl Into<Option<f64>>`, so a bare `293.6` is an
    /// explicit declaration (`Some`) and `None` is "unset". Fill cells carry
    /// `None`; only material cells are read.
    pub temperature: Option<f64>,
    /// Rigid translation \[cm\] applied to a fill universe's local frame
    /// (`coord.r -= translation`). Zero for material cells and untranslated fills.
    /// Mirrors `Cell::translation_` in `src/cell.cpp`.
    pub translation: Position,
    /// Rotation of a fill universe's frame, the row-major 3x3 matrix OpenMC
    /// stores (`Cell::rotation_`, `src/cell.cpp:set_rotation`): a child's
    /// position is `M (r - translation)` and its direction `M u`
    /// (`LocalCoord::rotate`). `None`, the usual case, rotates nothing. Set it
    /// with [`rotation_matrix_from_degrees`] (gh:#2201).
    ///
    /// Not supported in a rotated frame: a surface with a boundary condition
    /// (the transport refuses the crossing), and the GPU and ray-traced plot
    /// paths (the GPU flattening refuses the geometry).
    pub rotation: Option<[f64; 9]>,
    /// How particles are transported through this region, or `None` to
    /// **inherit** from the enclosing region.
    ///
    /// `None` and `Some(TrackingMethod::Surface)` are deliberately different:
    /// the first inherits, the second is an explicit override that carves a
    /// surface-tracked island out of a delta-tracked parent — a control-rod
    /// channel inside a pebble bed being exactly that case. Collapsing them
    /// into a bare `TrackingMethod` makes every nested universe silently reset
    /// its parent's choice, since `Surface` is the common default.
    ///
    /// NEW WORK, no OpenMC counterpart.
    pub tracking: Option<TrackingMethod>,
    /// Cells found on the far side of this one's surfaces so far: OpenMC's
    /// `Cell::neighbors_`. Filled during transport; start it empty
    /// (`Default::default()`).
    pub neighbors: NeighborList,
}

/// Capacity of a [`NeighborList`]. A cell with more neighbors than this finds
/// the rest by the exhaustive search, with the same result.
const NEIGHBOR_SLOTS: usize = 16;

/// **OpenMC's `NeighborList`** (`include/openmc/neighbor_list.h`): the cells a
/// particle leaving a cell has turned up in, searched before the whole
/// universe (`neighbor_list_find_cell`, `src/geometry.cpp`). Shared by every
/// history and thread. Lock-free: each slot is written once, holding the cell
/// index plus one (0 is empty).
#[derive(Default)]
pub struct NeighborList([AtomicUsize; NEIGHBOR_SLOTS]);

impl NeighborList {
    /// The recorded cell indices, in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0
            .iter()
            .map_while(|slot| slot.load(Ordering::Relaxed).checked_sub(1))
    }

    /// Record `cell`, once. Dropped when the list is full.
    pub fn push(&self, cell: usize) {
        for slot in &self.0 {
            match slot.compare_exchange(0, cell + 1, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => return,
                Err(held) if held == cell + 1 => return,
                Err(_) => {}
            }
        }
    }
}

impl Clone for NeighborList {
    fn clone(&self) -> Self {
        let out = Self::default();
        self.iter().for_each(|c| out.push(c));
        out
    }
}

impl core::fmt::Debug for NeighborList {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// The matrix `Cell::set_rotation` builds from the angles `[phi, theta, psi]`
/// **in degrees** about `x`, `y` and `z` (`src/cell.cpp:48-88`): the inverse
/// of the rotation applied to the universe, operation for operation.
#[must_use]
pub fn rotation_matrix_from_degrees(angles: [f64; 3]) -> [f64; 9] {
    #[allow(unused_imports)]
    use petir::mathf::RealMath as _;
    let pi = core::f64::consts::PI;
    let phi = -angles[0] * pi / 180.0;
    let theta = -angles[1] * pi / 180.0;
    let psi = -angles[2] * pi / 180.0;
    [
        theta.r_cos() * psi.r_cos(),
        -phi.r_cos() * psi.r_sin() + phi.r_sin() * theta.r_sin() * psi.r_cos(),
        phi.r_sin() * psi.r_sin() + phi.r_cos() * theta.r_sin() * psi.r_cos(),
        theta.r_cos() * psi.r_sin(),
        phi.r_cos() * psi.r_cos() + phi.r_sin() * theta.r_sin() * psi.r_sin(),
        -phi.r_sin() * psi.r_cos() + phi.r_cos() * theta.r_sin() * psi.r_sin(),
        -theta.r_sin(),
        phi.r_sin() * theta.r_cos(),
        phi.r_cos() * theta.r_cos(),
    ]
}

impl Cell {
    /// A position in this cell's fill frame: `r - translation`, rotated.
    #[must_use]
    pub fn to_fill_frame(&self, r: Position) -> Position {
        let r = r - self.translation;
        match &self.rotation {
            None => r,
            // `Position::rotate` (`src/position.cpp`).
            Some(m) => Position::new(
                r.x * m[0] + r.y * m[1] + r.z * m[2],
                r.x * m[3] + r.y * m[4] + r.z * m[5],
                r.x * m[6] + r.y * m[7] + r.z * m[8],
            ),
        }
    }

    /// A direction in this cell's fill frame.
    #[must_use]
    pub fn direction_in_fill_frame(&self, u: Direction) -> Direction {
        match &self.rotation {
            None => u,
            Some(m) => Direction {
                u: u.u * m[0] + u.v * m[1] + u.w * m[2],
                v: u.u * m[3] + u.v * m[4] + u.w * m[5],
                w: u.u * m[6] + u.v * m[7] + u.w * m[8],
            },
        }
    }

    /// Build a material cell with no translation — the common leaf case.
    pub fn material(
        id: i32,
        region: Vec<RegionToken>,
        material_idx: usize,
        temperature: impl Into<Option<f64>>,
    ) -> Self {
        Self {
            id,
            region,
            fill: CellFill::Material(material_idx),
            temperature: temperature.into(),
            translation: Position::ZERO,
            rotation: None,
            tracking: None,
            neighbors: Default::default(),
        }
    }

    /// Build a fill cell (nested universe or lattice) with an optional translation.
    pub fn fill(id: i32, region: Vec<RegionToken>, fill: CellFill, translation: Position) -> Self {
        Self {
            id,
            region,
            fill,
            temperature: None,
            translation,
            rotation: None,
            tracking: None,
            neighbors: Default::default(),
        }
    }

    /// Declare that this region is transported by **delta (Woodcock) tracking**
    /// against majorant `majorant_idx` in the caller's majorant table.
    ///
    /// Builder form so existing call sites are untouched and the non-default is
    /// always visible at the point of use:
    ///
    /// ```ignore
    /// let bed = Cell::fill(7, bed_region, CellFill::Lattice(0), Position::ZERO)
    ///     .delta_tracked(0);
    /// ```
    ///
    /// The method applies to everything nested inside the region unless a
    /// deeper cell overrides it. See [`TrackingMethod`] for why the majorant is
    /// scoped here rather than globally — measured at **26.3x** in tracking
    /// steps at thermal energies for a single control rod.
    #[must_use]
    pub fn delta_tracked(mut self, majorant_idx: usize) -> Self {
        self.tracking = Some(TrackingMethod::Delta {
            majorant: majorant_idx,
        });
        self
    }

    /// Declare this region **explicitly** surface-tracked, overriding an
    /// inherited delta region. Distinct from leaving `tracking` as `None`,
    /// which inherits — this is how a surface-tracked control-rod channel is
    /// carved out of a delta-tracked bed.
    #[must_use]
    pub fn surface_tracked(mut self) -> Self {
        self.tracking = Some(TrackingMethod::Surface);
        self
    }

    /// Whether a particle at `r` heading along `u` lies inside this cell's region.
    ///
    /// Evaluates the RPN token stream over a boolean stack (mirrors the semantics
    /// of `Region::contains` in `src/cell.cpp:1035`, generalised to explicit RPN so
    /// intersection, union and complement are all handled by one evaluator). A
    /// half-space pushes `sense_matches`; `Intersection`/`Union` pop two and push
    /// their AND/OR; `Complement` negates the top.
    ///
    /// # The `on_surface` override (why `u` and `on_surface` are arguments)
    ///
    /// For the one surface named by `on_surface` the recorded side is taken as
    /// **fact** and the surface equation is not evaluated at all: a half-space
    /// asking for that side is satisfied, one asking for the other side fails.
    /// Ported from `Region::contains_simple` (`src/cell.cpp:1046`), where
    /// `token == on_surface` and `-token == on_surface` short-circuit the sense
    /// test. Without it, a particle sitting exactly on a surface it has just
    /// crossed can be re-located in the cell it was leaving (see
    /// [`SurfaceToken`]).
    ///
    /// Every *other* surface is judged by [`SurfaceKind::sense`], which falls
    /// back to the direction of travel relative to the outward normal when the
    /// point is within `FP_COINCIDENT` of the surface — hence `u`.
    ///
    /// `surfaces` is the global surface array the tokens index into. A malformed
    /// (stack-underflowing) region conservatively returns `false`. Pass
    /// [`SurfaceToken::NONE`] for a standalone point query.
    ///
    /// # An empty region is all space (upstream behaviour, GitHub #504)
    ///
    /// A cell with no region tokens contains **every** point, as in OpenMC: an
    /// empty expression is a "simple" region, and `Region::contains_simple`
    /// (`src/cell.cpp:1046`) loops over the tokens and returns `true` when none
    /// fails, so with no tokens it returns `true`. ~~Until 2026-10-02 this port
    /// ended with `stack.pop().unwrap_or(false)`, so an empty region contained
    /// nothing~~ **CORRECTED 2026-10-02** (maintainer: follow upstream).
    #[inline]
    pub fn contains(
        &self,
        r: Position,
        u: Direction,
        surfaces: &[SurfaceKind],
        on_surface: SurfaceToken,
    ) -> bool {
        // Upstream `contains_simple` returns `true` when no token fails, so an
        // empty region is all space (`src/cell.cpp:1046`, GitHub #504).
        if self.region.is_empty() {
            return true;
        }
        if self.is_simple() {
            return self.contains_simple(r, u, surfaces, on_surface);
        }
        let mut stack: Vec<bool> = Vec::with_capacity(self.region.len());
        for tok in &self.region {
            match tok {
                RegionToken::HalfSpace { surface_idx, sense } => {
                    let inside_token = match on_surface {
                        // The particle is on this very surface: its side was
                        // recorded at the crossing, so trust it rather than
                        // re-deriving a sign that round-off owns.
                        SurfaceToken::On {
                            surface_idx: i,
                            sense: on_sense,
                        } if i == *surface_idx => on_sense == *sense,
                        // `sense()` is true on the positive (outside) half-space.
                        _ => {
                            let positive = surfaces[*surface_idx].sense(r, u);
                            match sense {
                                HalfSpaceSense::Outside => positive,
                                HalfSpaceSense::Inside => !positive,
                            }
                        }
                    };
                    stack.push(inside_token);
                }
                RegionToken::Intersection => {
                    let (Some(b), Some(a)) = (stack.pop(), stack.pop()) else {
                        return false;
                    };
                    stack.push(a && b);
                }
                RegionToken::Union => {
                    let (Some(b), Some(a)) = (stack.pop(), stack.pop()) else {
                        return false;
                    };
                    stack.push(a || b);
                }
                RegionToken::Complement => {
                    let Some(a) = stack.pop() else { return false };
                    stack.push(!a);
                }
            }
        }
        // Implicit intersection (GitHub #1576): operands left on the stack with
        // no operator between them are ANDed, as upstream inserts an
        // `OP_INTERSECTION` between adjacent operands when it parses an
        // expression (`src/cell.cpp:626`, `Region::Region`, OpenMC `8f79d9d0`).
        // ~~Until 2026-11-14 this returned only the last token's value~~
        // **CORRECTED 2026-11-14**: a region of bare half-spaces was judged by
        // its final half-space alone.
        !stack.is_empty() && stack.iter().all(|&b| b)
    }

    /// `Region::contains_simple` (`src/cell.cpp:1046`), OpenMC's fast path for a
    /// pure intersection: stop at the first half-space that fails, with no
    /// stack (gh:#2150). The answer is the stack evaluator's, including `false`
    /// for a token stream with too few operands for its `Intersection`s.
    #[inline]
    fn contains_simple(
        &self,
        r: Position,
        u: Direction,
        surfaces: &[SurfaceKind],
        on_surface: SurfaceToken,
    ) -> bool {
        let mut operands = 0_usize;
        for tok in &self.region {
            let RegionToken::HalfSpace { surface_idx, sense } = tok else {
                if operands < 2 {
                    return false;
                }
                operands -= 1;
                continue;
            };
            let inside = match on_surface {
                SurfaceToken::On {
                    surface_idx: i,
                    sense: on_sense,
                } if i == *surface_idx => on_sense == *sense,
                _ => {
                    let positive = surfaces[*surface_idx].sense(r, u);
                    match sense {
                        HalfSpaceSense::Outside => positive,
                        HalfSpaceSense::Inside => !positive,
                    }
                }
            };
            if !inside {
                return false;
            }
            operands += 1;
        }
        operands > 0
    }

    /// Whether the region has no union or complement, i.e. it is a pure
    /// intersection of half-spaces: OpenMC's `Region::simple_`.
    #[inline]
    pub fn is_simple(&self) -> bool {
        self.region
            .iter()
            .all(|t| matches!(t, RegionToken::HalfSpace { .. } | RegionToken::Intersection))
    }

    /// Distance along ray `(r, u)` to the nearest surface bounding this cell.
    ///
    /// Ported from `Region::distance` (`src/cell.cpp:950` at OpenMC
    /// `8f79d9d0`): a simple region takes the nearest surface of its tokens
    /// ([`Self::distance_to_nearest_surface`]); a complex one (union or
    /// complement) follows OpenMC #3934 ("Fix virtual surface crossing",
    /// `03b036aa6`) and skips surfaces whose crossing does not change region
    /// membership ([`Self::distance_complex`]). `on_surface` names the surface
    /// the particle currently sits on (see [`SurfaceToken`]) — that surface is
    /// queried with the `coincident` flag so round-off cannot re-report a zero
    /// crossing.
    ///
    /// Returns `(distance, surface_idx)`; `surface_idx == usize::MAX` when no
    /// bounding surface is crossed (distance `INFINITY`).
    ///
    /// **GPU mirror:** `gpu/csg_trace.wgsl` still evaluates every region as a
    /// plain nearest surface (the pre-#3934 rule, without the `FP_PRECISION` tie
    /// rule), so it differs from this for union / complement regions. It is
    /// exact for the simple regions the GPU tests use.
    #[inline]
    pub fn distance_to_boundary(
        &self,
        r: Position,
        u: Direction,
        surfaces: &[SurfaceKind],
        on_surface: SurfaceToken,
    ) -> (f64, usize) {
        if self.is_simple() {
            self.distance_to_nearest_surface(r, u, surfaces, on_surface, false)
        } else {
            self.distance_complex(r, u, surfaces, on_surface)
        }
    }

    /// `Region::distance_to_nearest_surface` (`src/cell.cpp`, `8f79d9d0`): the
    /// minimum surface distance over the region's half-space tokens.
    ///
    /// A candidate replaces the running minimum only when it is shorter by at
    /// least `FP_PRECISION` of it (`min_dist - d >= FP_PRECISION * min_dist`), so
    /// two surfaces at the same distance to round-off keep the first one found.
    /// With `ignore_coincident_surfaces` an intersection closer than
    /// `FP_COINCIDENT` is skipped: different surface definitions can describe the
    /// same geometric surface, and crossing between them repeatedly by round-off
    /// is what #3934 guards against.
    fn distance_to_nearest_surface(
        &self,
        r: Position,
        u: Direction,
        surfaces: &[SurfaceKind],
        on_surface: SurfaceToken,
        ignore_coincident_surfaces: bool,
    ) -> (f64, usize) {
        // upstream's INFTY is DBL_MAX; this port's surfaces report INFINITY
        let mut min_dist = f64::INFINITY;
        let mut i_surf = usize::MAX;
        for tok in &self.region {
            let RegionToken::HalfSpace { surface_idx, .. } = tok else {
                continue;
            };
            let coincident = on_surface.is_on(*surface_idx);
            let d = surfaces[*surface_idx].distance(r, u, coincident);
            if ignore_coincident_surfaces && d < FP_COINCIDENT {
                continue;
            }
            if d < min_dist && (min_dist - d >= FP_PRECISION * min_dist || min_dist.is_infinite()) {
                min_dist = d;
                i_surf = *surface_idx;
            }
        }
        (min_dist, i_surf)
    }

    /// `Region::distance_complex` (`src/cell.cpp`, `8f79d9d0`, OpenMC #3934):
    /// the oncoming boundary of a union/complement region. Walk to the nearest
    /// candidate surface; if crossing it does not change whether the point is in
    /// the region (a *virtual* crossing, e.g. an internal face of a union) go on
    /// from there, summing the distances. The side entered is taken from the
    /// surface normal, not from the surface equation, because accumulated
    /// round-off can put the point on the wrong side of a curved surface.
    fn distance_complex(
        &self,
        r: Position,
        u: Direction,
        surfaces: &[SurfaceKind],
        on_surface: SurfaceToken,
    ) -> (f64, usize) {
        let in_region = self.contains(r, u, surfaces, on_surface);
        let mut total_distance = 0.0_f64;
        let mut r = r;
        let mut on_surface = on_surface;
        loop {
            let (distance, i_surf) = self.distance_to_nearest_surface(
                r,
                u,
                surfaces,
                on_surface,
                !matches!(on_surface, SurfaceToken::None),
            );
            // upstream: `distance == INFTY` (DBL_MAX); surfaces here miss with INFINITY
            if !(distance < f64::MAX) {
                return (f64::INFINITY, usize::MAX);
            }
            // Move to the candidate surface and find which side the ray enters.
            r += u_scaled(u, distance);
            total_distance += distance;
            let n = surfaces[i_surf].normal_unnormalised(r);
            let entering_negative = u.u * n[0] + u.v * n[1] + u.w * n[2] <= 0.0;
            let sense = if entering_negative {
                HalfSpaceSense::Inside
            } else {
                HalfSpaceSense::Outside
            };
            let token = SurfaceToken::on(i_surf, sense);
            // A crossing that changes the membership is a true boundary;
            // otherwise continue from the virtual crossing.
            if self.contains(r, u, surfaces, token) != in_region {
                return (total_distance, i_surf);
            }
            on_surface = token;
        }
    }
}

/// `distance * u` as a position offset (`Position += double * Direction`).
#[inline]
fn u_scaled(u: Direction, d: f64) -> Position {
    Position { x: d * u.u, y: d * u.v, z: d * u.w }
}

/// `FP_PRECISION` (`include/openmc/constants.h`).
const FP_PRECISION: f64 = 1.0e-14;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csg::surface::{BoundaryType};

    /// **GitHub #504: an empty region is all space, as in OpenMC.**
    ///
    /// Upstream `Region::contains_simple` (`src/cell.cpp:1046`) returns `true`
    /// when no token fails, so a cell with no region contains every point.
    /// Probed far inside, far outside and on the axes of an unrelated surface,
    /// with and without an `on_surface` token, it must always answer `true`.
    #[test]
    fn an_empty_region_contains_every_point() {
        let surfaces = vec![SurfaceKind::sphere(0.0, 0.0, 0.0, 1.0, BoundaryType::Transmissive)];
        let everywhere = Cell::material(7, vec![], 0, 293.6);
        let u = Direction::new(0.0, 0.0, 1.0);
        for r in [
            Position::new(0.0, 0.0, 0.0),
            Position::new(1.0, 0.0, 0.0),
            Position::new(-3.0e5, 2.0e5, 7.0),
            Position::new(1.0e-300, -1.0e300, 0.0),
        ] {
            assert!(everywhere.contains(r, u, &surfaces, SurfaceToken::NONE));
            assert!(everywhere.contains(
                r,
                u,
                &surfaces,
                SurfaceToken::on(0, HalfSpaceSense::Outside)
            ));
        }
    }

    /// **GitHub #168 regression, at the level it is decided.**
    ///
    /// A particle sitting exactly on a shell's outer surface, heading out, must
    /// not be found in that shell — regardless of which way round-off happens to
    /// push `Surface::evaluate`. Both a point a hair *inside* the surface and a
    /// point a hair *outside* it are tested with the same outgoing
    /// [`SurfaceToken`]: the token decides, so both answer the same way.
    ///
    /// Geometry: spheres of radius 1 and 2; the shell is `outside(0) & inside(1)`.
    #[test]
    fn on_surface_token_overrides_a_roundoff_sense() {
        let sphere = |r: f64| {
            SurfaceKind::sphere(0.0, 0.0, 0.0, r, BoundaryType::Transmissive)
        };
        let surfaces = vec![sphere(1.0), sphere(2.0)];
        let shell = Cell::material(
            1,
            vec![
                RegionToken::HalfSpace {
                    surface_idx: 0,
                    sense: HalfSpaceSense::Outside,
                },
                RegionToken::HalfSpace {
                    surface_idx: 1,
                    sense: HalfSpaceSense::Inside,
                },
                RegionToken::Intersection,
            ],
            0,
            293.6,
        );
        let outward = Direction::new(1.0, 0.0, 0.0);
        // Having crossed surface 1 outward, the particle is on its Outside.
        let leaving = SurfaceToken::on(1, HalfSpaceSense::Outside);

        for eps in [-1.0e-12, 0.0, 1.0e-12] {
            let r = Position::new(2.0 + eps, 0.0, 0.0);
            assert!(
                !shell.contains(r, outward, &surfaces, leaving),
                "a particle recorded on the OUTSIDE of surface 1 must never be                  found back in the shell (eps={eps}) — GH #168 regressed"
            );
            // The opposite token puts it back in, at the same coordinates.
            assert!(
                shell.contains(
                    r,
                    outward,
                    &surfaces,
                    SurfaceToken::on(1, HalfSpaceSense::Inside)
                ),
                "the Inside token must select the shell (eps={eps})"
            );
        }

        // `is_on` names the surface regardless of side — it is the coincident
        // test `distance_to_boundary` uses.
        assert!(leaving.is_on(1));
        assert!(!leaving.is_on(0));
        assert!(!SurfaceToken::NONE.is_on(1));
    }

    /// With no token, a point safely away from every surface still resolves
    /// normally — the override must not change ordinary membership.
    #[test]
    fn membership_away_from_surfaces_is_unaffected() {
        let surfaces = vec![SurfaceKind::sphere(0.0, 0.0, 0.0, 1.0, BoundaryType::Transmissive)];
        let ball = Cell::material(
            1,
            vec![RegionToken::HalfSpace {
                surface_idx: 0,
                sense: HalfSpaceSense::Inside,
            }],
            0,
            293.6,
        );
        let u = Direction::new(1.0, 0.0, 0.0);
        assert!(ball.contains(
            Position::new(0.5, 0.0, 0.0),
            u,
            &surfaces,
            SurfaceToken::NONE
        ));
        assert!(!ball.contains(
            Position::new(1.5, 0.0, 0.0),
            u,
            &surfaces,
            SurfaceToken::NONE
        ));
    }
    /// **OpenMC #3934 (`03b036aa6`): a virtual crossing of a union is not a
    /// boundary.** Cell = inside A OR inside B, A and B overlapping spheres
    /// (radius 2 at x = 0 and x = 2). A ray from x = -1 along +x leaves A at
    /// x = 2, but that point is inside B, so the cell is not left there; the true
    /// boundary is B's far side at x = 4, 5 cm from the start. The pre-#3934
    /// nearest-surface rule returned 3 cm. A simple (intersection) region still
    /// returns its nearest surface, and an ignored coincident surface is skipped.
    #[test]
    fn a_union_skips_virtual_crossings_like_openmc_3934() {
        let sphere = |x0: f64| {
            SurfaceKind::sphere(x0, 0.0, 0.0, 2.0, BoundaryType::Transmissive)
        };
        let surfaces = vec![sphere(0.0), sphere(2.0)];
        let inside = |i: usize| RegionToken::HalfSpace { surface_idx: i, sense: HalfSpaceSense::Inside };
        let union_cell = Cell::material(
            1,
            vec![inside(0), inside(1), RegionToken::Union],
            0,
            293.6,
        );
        assert!(!union_cell.is_simple());
        let u = Direction::new(1.0, 0.0, 0.0);
        let r = Position::new(-1.0, 0.0, 0.0);
        let (d, i) = union_cell.distance_to_boundary(r, u, &surfaces, SurfaceToken::NONE);
        assert_eq!((d, i), (5.0, 1), "the union is left through B at x = 4");

        // The same two surfaces as an intersection (the lens): left through A at x = 2.
        let lens = Cell::material(2, vec![inside(0), inside(1), RegionToken::Intersection], 0, 293.6);
        assert!(lens.is_simple());
        let r = Position::new(1.0, 0.0, 0.0);
        let (d, i) = lens.distance_to_boundary(r, u, &surfaces, SurfaceToken::NONE);
        assert_eq!((d, i), (1.0, 0), "the lens is left through A at x = 2");

        // A ray that misses every surface of a union reports no boundary.
        let up = Direction::new(0.0, 0.0, 1.0);
        let far = Position::new(100.0, 0.0, 0.0);
        let (d, i) = union_cell.distance_to_boundary(far, up, &surfaces, SurfaceToken::NONE);
        assert!(d.is_infinite() && i == usize::MAX);

        // Standing on A's outer face (just crossed, outward, still inside B) the
        // union stays occupied and the boundary is B's far side.
        let on_a = SurfaceToken::on(0, HalfSpaceSense::Outside);
        let r = Position::new(2.0, 0.0, 0.0);
        let (d, i) = union_cell.distance_to_boundary(r, u, &surfaces, on_a);
        assert_eq!((d, i), (2.0, 1));
    }

    /// **GitHub #1576: bare half-spaces are an implicit intersection.**
    ///
    /// Upstream inserts `OP_INTERSECTION` between adjacent operands
    /// (`src/cell.cpp:626`). A shell written as `outside(0) inside(1)` with no
    /// operator must contain only the points between the spheres; the old
    /// last-token rule accepted everything inside sphere 1. Also checks the
    /// region-tree (plot bounds) route builds the same intersection.
    #[test]
    fn bare_halfspaces_are_an_implicit_intersection() {
        let sphere = |r: f64| {
            SurfaceKind::sphere(0.0, 0.0, 0.0, r, BoundaryType::Transmissive)
        };
        let surfaces = vec![sphere(1.0), sphere(2.0)];
        let outside = |i| RegionToken::HalfSpace { surface_idx: i, sense: HalfSpaceSense::Outside };
        let inside = |i| RegionToken::HalfSpace { surface_idx: i, sense: HalfSpaceSense::Inside };
        let implicit = Cell::material(1, vec![outside(0), inside(1)], 0, 293.6);
        let explicit = Cell::material(
            2,
            vec![outside(0), inside(1), RegionToken::Intersection],
            0,
            293.6,
        );
        let u = Direction::new(0.0, 0.0, 1.0);
        for x in [0.0, 0.5, 1.5, 2.5, -1.5] {
            let r = Position::new(x, 0.0, 0.0);
            let want = x.abs() > 1.0 && x.abs() < 2.0;
            assert_eq!(explicit.contains(r, u, &surfaces, SurfaceToken::NONE), want);
            assert_eq!(implicit.contains(r, u, &surfaces, SurfaceToken::NONE), want, "x = {x}");
        }
        let (nodes, root) =
            crate::csg::plot::model_plot::bounds::region_tree(&implicit.region).unwrap();
        assert!(matches!(nodes[root], crate::csg::plot::model_plot::bounds::Node::And(..)));
    }
}

#[cfg(test)]
mod rpn_tests {
    use super::*;

    #[test]
    fn the_algebra_writes_tokens_in_reading_order() {
        use RegionToken::{Complement, Intersection, Union};
        let h = |surface_idx, sense| RegionToken::HalfSpace { surface_idx, sense };
        let (i, o) = (HalfSpaceSense::Inside, HalfSpaceSense::Outside);
        assert_eq!(
            (inside(0) & outside(1) | !inside(2)).tokens(),
            [h(0, i), h(1, o), Intersection, h(2, i), Complement, Union]
        );
        assert_eq!(
            (inside(0) & (outside(1) & inside(2))).tokens(),
            [h(0, i), h(1, o), h(2, i), Intersection, Intersection]
        );
    }
}
