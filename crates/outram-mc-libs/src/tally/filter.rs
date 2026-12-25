#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use petir::mathf::RealMath;
/// Tally filters — constrain which phase-space events are scored.
///
/// C++ source: `src/tallies/filter_*.cpp` (30+ files), `include/openmc/tallies/filter.h`.
///
/// Filters work as a conjunction: a particle event is scored only if it passes
/// ALL filters attached to a tally.  Each filter maps the event to a bin index.
///
/// Implemented here: Cell, Material, Energy, Universe, Mesh
/// ([`super::mesh::RegularMesh`]), Surface, Mu, PolarAzimuthal, Time, Particle,
/// DelayedGroup, and the functional expansions [`SpatialLegendreFilter`],
/// [`ZernikeFilter`] and [`SphericalHarmonicsFilter`].
///
/// # Dispatch is by enum, not by trait object (2026-09-16)
///
/// [`FilterKind`] is what a [`super::tally::Tally`] stores. The [`Filter`] trait
/// remains as the **compiler-enforced contract** each concrete filter satisfies,
/// which is exactly the split the workspace's Rust design rules prescribe:
/// traits for the contract, enums for dispatch. `Tally` previously held
/// `Vec<Box<dyn Filter>>`, which violated both the "no trait objects" and "no
/// `Box<T>`" rules and cost the exhaustiveness check that makes adding a filter
/// safe.
use super::mesh::MeshKind;
use crate::geometry::position::{Direction, Position};
use crate::particle::particle::ParticleType;
use crate::tally::mesh::MeshKindExt;

/// Base trait for all filters.  Maps to `openmc::Filter`.
pub trait Filter: Send + Sync {
    /// Number of bins this filter produces.
    fn n_bins(&self) -> usize;

    /// Map particle state to a bin index, or `None` if the event doesn't match.
    fn get_bin(&self, event: &FilterEvent) -> Option<usize>;

    /// Functional-expansion weights: for an expansion filter (e.g.
    /// [`SpatialLegendreFilter`]) return the per-moment weights `[w_0, …, w_order]`
    /// deposited into bins `0..n_bins`, or `None` if the event is outside the
    /// filter's domain. All non-expansion filters return `None` (the default) and
    /// are handled by the single-bin [`Filter::get_bin`] path instead.
    ///
    /// Maps to the multi-`(bin, weight)` return of OpenMC's
    /// `Filter::get_all_bins` for expansion filters
    /// (`src/tallies/filter_sptl_legendre.cpp`, `get_all_bins`).
    fn expansion_moments(&self, _event: &FilterEvent) -> Option<Vec<f64>> {
        None
    }

    /// Track-length splitting: for a filter that divides a streamed segment
    /// `r0 -> r1` \[cm\] among several bins, the `(bin, length fraction)`
    /// pairs — the multi-`(bin, weight)` return of OpenMC's
    /// `MeshFilter::get_all_bins` under the track-length estimator
    /// (`src/tallies/filter_mesh.cpp:60-69`). `None` (the default) means the
    /// filter bins the segment by [`Filter::get_bin`] at its midpoint.
    ///
    /// Only a [`MeshFilter`] on an unstructured mesh returns `Some` today
    /// (GitHub #492).
    fn track_length_bins(&self, _r0: Position, _r1: Position) -> Option<Vec<(usize, f64)>> {
        None
    }
}
/// Coordinate levels a [`FilterEvent`] carries for the multi-level cell and
/// universe filters (gh:#677).
pub const MAX_PATH_LEVELS: usize = 8;

#[derive(Debug, Clone, PartialEq)]

/// Snapshot of particle state passed to filters at scoring time.
///
/// Every field a filter in this module needs lives here; a filter that wants
/// something absent cannot be written honestly, which is the point. The fields
/// below `position` were added on 2026-09-16 alongside the filters that consume
/// them — before that the struct could not express an angle, a time or a
/// particle type at all, so those filters could not have been written even as
/// stubs.
pub struct FilterEvent {
    /// OpenMC's `cell_last` at every level, root first, for the length-like
    /// estimators; `n_levels_last == 0` elsewhere, where
    /// [`Self::cell_from`] alone is read.
    pub levels_last: [usize; MAX_PATH_LEVELS],
    /// Valid entries of [`Self::levels_last`].
    pub n_levels_last: usize,
    /// The nuclide bin being scored, set by the caller that walks a
    /// [`NuclideFilter`]'s bins; `None` elsewhere.
    pub nuclide_bin: Option<usize>,
    /// Cells and universes of every coordinate level of the particle's path,
    /// root first, `usize::MAX` where a level has none (gh:#677). Only the
    /// first [`MAX_PATH_LEVELS`] levels are kept. Filled on the track-length
    /// path from the caller's [`super::history_events::EventHistory`]; empty
    /// (`n_levels == 0`) elsewhere, where [`CellFilter`] and
    /// [`UniverseFilter`] fall back to the leaf indices.
    pub cell_levels: [usize; MAX_PATH_LEVELS],
    /// The instance of each level's cell, `usize::MAX` where not numbered.
    /// Only cells a [`super::filter_extra::CellInstanceFilter`] lists are.
    pub level_instances: [usize; MAX_PATH_LEVELS],
    /// See [`Self::cell_levels`].
    pub universe_levels: [usize; MAX_PATH_LEVELS],
    /// How many entries of the two level arrays are valid.
    pub n_levels: usize,
    pub cell_idx: usize,
    pub material_idx: usize,
    pub universe_idx: usize,
    pub energy: f64,
    /// Surface crossed (usize::MAX if not a surface-crossing event).
    pub surface_idx: usize,
    /// Start of the track segment \[cm\], for the filters that need the whole
    /// segment rather than a representative point —
    /// [`super::filter_extra::MeshSurfaceFilter`].
    pub position_last: Position,
    /// Representative spatial position of the event \[cm\] — the streamed
    /// segment's midpoint for the track-length estimator. Used by the spatial
    /// filters ([`MeshFilter`], [`SpatialLegendreFilter`], [`ZernikeFilter`]);
    /// ignored by the cell/material/universe/energy filters.
    pub position: Position,
    /// Direction of travel (unit vector). Consumed by
    /// [`PolarAzimuthalFilter`] and [`SphericalHarmonicsFilter`].
    pub direction: Direction,
    /// Change-of-direction cosine `mu` of a scattering event, in the
    /// **laboratory** frame. Meaningful only for a scatter; `MuFilter` is a
    /// collision-estimator filter and this is what it bins.
    pub mu: f64,
    /// Time since the particle was born \[s\]. Consumed by [`TimeFilter`].
    pub time: f64,
    /// Particle type. Consumed by [`ParticleFilter`].
    pub particle: ParticleType,
    /// Delayed-neutron precursor group of a fission event, `0`-based, or `None`
    /// for a prompt neutron or a non-fission event. Consumed by
    /// [`DelayedGroupFilter`].
    pub delayed_group: Option<usize>,
    /// Post-collision (outgoing) neutron energy \[eV\] of a scattering event,
    /// or `None` for any event that produced no secondary — an absorption, a
    /// surface crossing, or a pure track-length segment. Consumed by
    /// [`EnergyOutFilter`].
    ///
    /// This is deliberately separate from [`Self::energy`], which is always the
    /// **incoming** energy. A group-to-group scattering matrix needs both at
    /// once, so a tally carrying an [`EnergyFilter`] and an [`EnergyOutFilter`]
    /// bins `(g_in, g_out)` from a single event.
    pub energy_out: Option<f64>,

    // ── Added for GitHub #261 ───────────────────────────────────────────────
    /// MT number of the event. Consumed by
    /// [`super::filter_extra::ReactionFilter`]; `0` for an event that is not a
    /// reaction (a surface crossing, a track-length segment).
    pub event_mt: i32,
    /// Number of collisions this particle has had. Consumed by
    /// [`super::filter_extra::CollisionFilter`], which matches it EXACTLY --
    /// it is a set of collision numbers, not a range.
    pub n_collision: u32,
    /// Cell the particle came **from**, or `None` when it has no previous cell
    /// (its first event). [`super::filter_extra::CellFromFilter`].
    pub cell_from: Option<usize>,
    /// Cell the particle was **born** in.
    /// [`super::filter_extra::CellBornFilter`].
    pub cell_born: Option<usize>,
    /// Material the particle came **from**.
    /// [`super::filter_extra::MaterialFromFilter`].
    pub material_from: Option<usize>,
    /// Particle weight at the event. [`super::filter_extra::WeightFilter`].
    ///
    /// ~~**1.0 in analog transport**, which is every run today -- see #258. A
    /// weight filter is therefore not useful yet~~ **CORRECTED 2026-09-22** —
    /// #258 landed, so this is now a real varying weight whenever survival
    /// biasing or weight windows are on, and a weight filter bins something.
    /// It is still exactly 1.0 on an analog run, which is still the default.
    /// The field defaults to 1.0 rather than 0.0 so that a filter binning it
    /// does not silently drop every event against a `[0, 1]` grid.
    pub weight: f64,
    /// Cosine between the direction of travel and the **surface normal** at a
    /// surface crossing, with the normal already flipped to the side the
    /// particle came from. [`super::filter_extra::MuSurfaceFilter`].
    ///
    /// Deliberately separate from [`Self::mu`], which is a SCATTERING cosine at
    /// a collision. They are different quantities at different events and
    /// conflating them would tally scattering angles into a surface tally.
    pub surface_mu: f64,

    // ── Added for GitHub #261, second batch ────────────────────────────────
    /// Position the particle was **born** at \[cm\].
    /// [`super::filter_extra::MeshBornFilter`].
    pub position_born: Position,
    /// Instance number of [`Self::cell_idx`] within its repeated universe, or
    /// `None` outside a lattice. [`super::filter_extra::CellInstanceFilter`].
    pub cell_instance: Option<usize>,
    /// Nuclide this particle descends from.
    /// [`super::filter_extra::ParentNuclideFilter`].
    pub parent_nuclide: Option<usize>,
    /// Secondaries this collision produced.
    /// [`super::filter_extra::ParticleProductionFilter`].
    ///
    /// A `Vec` on a per-event struct looks expensive and is not: an empty
    /// `Vec` does not allocate, and every event that is not a
    /// secondary-producing collision leaves it empty. The alternative — a
    /// borrowed slice — would need a lifetime parameter on `FilterEvent`,
    /// which the workspace Rust rules forbid.
    pub secondaries: Vec<SecondarySite>,
}

/// One secondary particle emitted by a collision, as
/// [`super::filter_extra::ParticleProductionFilter`] sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SecondarySite {
    /// What was emitted.
    pub particle: ParticleType,
    /// Its birth energy \[eV\].
    pub energy: f64,
    /// Its statistical weight.
    pub weight: f64,
}

impl Default for FilterEvent {
    /// An event with no geometry, no angle, zero energy and zero time.
    ///
    /// Provided so a caller adding one field to a constructed event does not
    /// have to spell out the rest, and so a test can build the one field it
    /// cares about. **Not** a physically meaningful event: `cell_idx` and the
    /// other indices are `0`, which is a real cell, so a `Default` event passed
    /// to a `CellFilter` will match bin 0.
    fn default() -> Self {
        FilterEvent {
            levels_last: [usize::MAX; MAX_PATH_LEVELS],
            n_levels_last: 0,
            nuclide_bin: None,
            cell_levels: [usize::MAX; MAX_PATH_LEVELS],
            level_instances: [usize::MAX; MAX_PATH_LEVELS],
            universe_levels: [usize::MAX; MAX_PATH_LEVELS],
            n_levels: 0,
            cell_idx: 0,
            material_idx: 0,
            universe_idx: 0,
            energy: 0.0,
            surface_idx: usize::MAX,
            position_last: Position {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            position: Position {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            direction: Direction {
                u: 0.0,
                v: 0.0,
                w: 1.0,
            },
            mu: 0.0,
            time: 0.0,
            particle: ParticleType::Neutron,
            delayed_group: None,
            energy_out: None,
            event_mt: 0,
            n_collision: 0,
            cell_from: None,
            cell_born: None,
            material_from: None,
            position_born: Position {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            cell_instance: None,
            parent_nuclide: None,
            secondaries: Vec::new(),
            // 1.0, not 0.0: analog transport has unit weight, and a weight
            // filter binning a default event against a [0, 1] grid would
            // otherwise drop it silently.
            weight: 1.0,
            surface_mu: 0.0,
        }
    }
}

// ── Concrete filters ──────────────────────────────────────────────────────────
#[derive(Debug, Clone, PartialEq)]

/// Filter by cell.  Maps to `openmc::CellFilter`.
///
/// **Every coordinate level on the track-length path (gh:#677, 2026-11-19).**
/// OpenMC matches the cell at EVERY coordinate level (`filter_cell.cpp:51-56`).
/// ~~This port matched only the leaf cell, so a tally on a cell filled with a
/// universe or lattice scored 0 with no error.~~ **CORRECTED 2026-11-19, extended
/// 2026-11-20:** where the event carries its path ([`FilterEvent::cell_levels`]:
/// the track-length estimator, the scatter matrix and fission-birth scores) a
/// container cell now matches. Only the delta-tracking collision-point score
/// still matches the leaf alone. Upstream emits one bin per
/// matching level; this returns the deepest match only.
///
/// **These are 0-based indices into the geometry's cell array, not cell IDs.**
/// OpenMC's C++ filters bin by user-assigned global ID; this port bins by
/// array position, matching [`FilterEvent::cell_idx`]. Passing an ID here
/// silently produces wrong bins rather than an error, so the distinction
/// matters more than it looks.
///
/// ```
/// use outram_mc_libs::prelude::*;
/// // the first and third cells of the geometry, not cells with IDs 1 and 3
/// let f = CellFilter { cell_indices: vec![0, 2] };
/// assert_eq!(f.n_bins(), 2);
/// ```
pub struct CellFilter {
    /// 0-based positions in the cell array. One tally bin per entry.
    pub cell_indices: Vec<usize>,
}
impl CellFilter {
    /// Every bin the event is in: one per geometry level whose cell is listed
    /// (`CellFilter::get_all_bins`, `src/tallies/filter_cell.cpp:45-57`,
    /// OpenMC v0.16.0), leaf first.
    pub fn matching_bins<'a>(&'a self, ev: &'a FilterEvent) -> impl Iterator<Item = usize> + 'a {
        let leaf = self.cell_indices.iter().position(|&c| c == ev.cell_idx);
        let above = (0..ev.n_levels).rev().filter_map(move |l| {
            let cell = ev.cell_levels[l];
            // The path may carry the leaf itself; it is counted once.
            if cell == ev.cell_idx {
                return None;
            }
            self.cell_indices.iter().position(|&c| c == cell)
        });
        leaf.into_iter().chain(above)
    }
}

impl Filter for CellFilter {
    fn n_bins(&self) -> usize {
        self.cell_indices.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        // Leaf first (the previous behaviour, unchanged where the path is not
        // carried), then every ancestor level (gh:#677: OpenMC matches every
        // level, `filter_cell.cpp:51-56`). A single bin is the deepest one;
        // the track-length scorer takes every matching level through
        // [`CellFilter::matching_bins`] (gh:#2201, 2026-12-24). The other
        // estimators still take the deepest only.
        if let Some(i) = self.cell_indices.iter().position(|&c| c == ev.cell_idx) {
            return Some(i);
        }
        (0..ev.n_levels)
            .rev()
            .find_map(|l| self.cell_indices.iter().position(|&c| c == ev.cell_levels[l]))
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by material.  Maps to `openmc::MaterialFilter`.
///
/// **These are 0-based indices into the material array, not material IDs** --
/// same convention as [`CellFilter`], and the same silent-wrong-answer trap if
/// you pass an ID.
pub struct MaterialFilter {
    /// 0-based positions in the material array. One tally bin per entry.
    pub material_indices: Vec<usize>,
}
impl Filter for MaterialFilter {
    fn n_bins(&self) -> usize {
        self.material_indices.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        self.material_indices
            .iter()
            .position(|&m| m == ev.material_idx)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by energy bin (contiguous group boundaries in eV).
/// Maps to `openmc::EnergyFilter`.
///
/// **`bins` holds bin EDGES, not bin centres and not counts.** `n + 1`
/// ascending edges define `n` bins. The name is short for "bin boundaries";
/// read it as edges every time.
///
/// Energies outside `[bins[0], bins[last])` are not scored at all -- the event
/// is dropped, not clamped into the end bin.
///
/// ```
/// use outram_mc_libs::prelude::*;
/// // 3 edges -> 2 bins: [0, 1) MeV and [1, 20) MeV, in eV
/// let f = EnergyFilter { bins: vec![0.0, 1.0e6, 20.0e6] };
/// assert_eq!(f.n_bins(), 2);
/// ```
pub struct EnergyFilter {
    /// Ascending bin EDGES in eV. `n + 1` edges produce `n` bins.
    pub bins: Vec<f64>,
}
/// OpenMC's `lower_bound_index` (`include/openmc/search.h:17-19`) on ascending
/// `edges` (at least two, `x` within `[edges[0], edges[last]]`): `0` if `x` is
/// the first edge, else `lower_bound(x) - 1`. An interior edge therefore belongs
/// to the LOWER bin and the top edge to the last bin (gh:#687).
pub fn lower_bound_index(edges: &[f64], x: f64) -> usize {
    if x == edges[0] {
        return 0;
    }
    edges.partition_point(|&e| e < x).saturating_sub(1)
}

impl Filter for EnergyFilter {
    fn n_bins(&self) -> usize {
        if self.bins.len() < 2 {
            0
        } else {
            self.bins.len() - 1
        }
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        // OpenMC `EnergyFilter::get_all_bins`: `E >= front && E <= back`, then
        // `lower_bound_index` (gh:#687). ~~An event on an interior edge went to
        // the upper bin, and one on the top edge was dropped~~ **CORRECTED
        // 2026-11-19.** An empty `bins` no longer panics.
        let (first, last) = (self.bins.first()?, self.bins.last()?);
        if self.bins.len() < 2 || ev.energy < *first || ev.energy > *last {
            return None;
        }
        Some(lower_bound_index(&self.bins, ev.energy))
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by **outgoing** (post-collision) energy. Maps to
/// `openmc::EnergyoutFilter`.
///
/// Bins [`FilterEvent::energy_out`], the secondary neutron's energy, where
/// [`EnergyFilter`] bins the incoming energy. Pairing the two on one tally is
/// what produces a group-to-group scattering matrix `Sigma_s,g->g'`, which is
/// the form the deterministic solvers consume (GeN-Foam's `ZoneNuclearData`
/// stores `scattering[moment][g_out][g_in]`).
///
/// An event with no secondary — an absorption, a surface crossing, or a pure
/// track-length segment — has `energy_out == None` and does **not** pass this
/// filter, so it contributes to no bin.
///
/// # Units
///
/// Bin edges are in **eV**, ascending, exactly as [`EnergyFilter`]. `n + 1`
/// edges produce `n` bins. Note that multigroup structures are conventionally
/// quoted with group 0 as the *highest* energy; this filter does not reorder,
/// so bin 0 is the lowest-energy bin and the caller reverses if it wants
/// group-index order.
pub struct EnergyOutFilter {
    /// Ascending bin EDGES in eV. `n + 1` edges produce `n` bins.
    pub bins: Vec<f64>,
}
impl Filter for EnergyOutFilter {
    fn n_bins(&self) -> usize {
        if self.bins.len() < 2 {
            0
        } else {
            self.bins.len() - 1
        }
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        // No secondary produced: this event is not a scatter, so it belongs in
        // no outgoing-energy bin at all.
        let e_out = ev.energy_out?;
        if self.bins.len() < 2 || e_out < self.bins[0] || e_out > *self.bins.last().unwrap() {
            return None;
        }
        Some(lower_bound_index(&self.bins, e_out))
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by universe.  Maps to `openmc::UniverseFilter`.
///
/// **Every coordinate level on the track-length path (gh:#677, 2026-11-19):** see
/// [`CellFilter`]; OpenMC `filter_universe.cpp:50-55`. Deepest match only.
pub struct UniverseFilter {
    pub universe_indices: Vec<usize>,
}
impl UniverseFilter {
    /// Every bin the event is in: one per geometry level whose universe is
    /// listed (`UniverseFilter::get_all_bins`,
    /// `src/tallies/filter_universe.cpp`, OpenMC v0.16.0), leaf first.
    pub fn matching_bins<'a>(&'a self, ev: &'a FilterEvent) -> impl Iterator<Item = usize> + 'a {
        let leaf = self.universe_indices.iter().position(|&u| u == ev.universe_idx);
        let above = (0..ev.n_levels).rev().filter_map(move |l| {
            let universe = ev.universe_levels[l];
            // The path may carry the leaf itself; it is counted once.
            if universe == ev.universe_idx {
                return None;
            }
            self.universe_indices.iter().position(|&u| u == universe)
        });
        leaf.into_iter().chain(above)
    }
}

impl Filter for UniverseFilter {
    fn n_bins(&self) -> usize {
        self.universe_indices.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        // As [`CellFilter::get_bin`]: leaf, then the deepest ancestor (gh:#677).
        if let Some(i) = self.universe_indices.iter().position(|&u| u == ev.universe_idx) {
            return Some(i);
        }
        (0..ev.n_levels).rev().find_map(|l| {
            self.universe_indices.iter().position(|&u| u == ev.universe_levels[l])
        })
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by a regular spatial mesh.  Maps to `openmc::MeshFilter`.
///
/// Bins an event by the [`RegularMesh`] cell that contains its representative
/// position ([`FilterEvent::position`], the segment midpoint for the track-length
/// estimator). `n_bins` is the mesh cell count `nx·ny·nz`; a position outside the
/// mesh box is unbinned (`get_bin` returns `None`, so the tally drops it).
///
/// Ported from `src/tallies/filter_mesh.cpp` (`MeshFilter::get_all_bins`, the
/// non-track-length branch: `mesh->get_bin(r)`; a single bin, weight 1). The
/// track-length "bins crossed" sub-segmentation
/// (`StructuredMesh::bins_crossed`) is split at the grid surfaces for ALL four
/// structured kinds (gh:#678, 2026-11-19: planes for regular and rectilinear,
/// quadratic cuts for cylindrical and spherical); ~~a documented gap for the four
/// structured kinds, scored whole into the midpoint's cell~~. **On [`MeshKind::Unstructured`] (2026-10-03, GitHub
/// #492) the segment IS split** across the cells it crosses
/// ([`Filter::track_length_bins`], after `MOABMesh::bins_crossed`).
/// **CHANGED 2026-09-22 (GitHub #260, scope item 4).** `mesh` was a concrete
/// [`RegularMesh`]; it is now a [`MeshKind`], so the same filter serves the
/// regular, rectilinear, cylindrical and spherical meshes. Enum dispatch rather
/// than a trait object, per the workspace Rust design rule.
///
/// A cylindrical mesh filter is what an R-Z power profile actually needs, and
/// before this it had to be faked through a Cartesian mesh (wrong bin shapes at
/// the radial edge) or hand-built CSG cells (no mesh filter at all).
pub struct MeshFilter {
    pub mesh: MeshKind,
}
impl Filter for MeshFilter {
    fn n_bins(&self) -> usize {
        self.mesh.n_bins()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        self.mesh.bin(ev.position)
    }
    /// Unstructured meshes split the segment across the cells it crosses
    /// (GitHub #492), as do all four structured kinds (gh:#678).
    fn track_length_bins(&self, r0: Position, r1: Position) -> Option<Vec<(usize, f64)>> {
        self.mesh.bins_crossed(r0, r1)
    }
}

/// A [`MeshFilter`] carrying OpenMC's filter translation and rotation: the
/// position and direction are shifted by `-translation`, then rotated, before
/// the mesh sees them (`MeshFilter::get_all_bins` and `set_rotation`,
/// `src/tallies/filter_mesh.cpp:44-139`, OpenMC v0.16.0; gh:#2201).
#[derive(Debug, Clone, PartialEq)]
pub struct TransformedMeshFilter {
    pub mesh: MeshKind,
    translation: [f64; 3],
    /// The nine matrix entries, row by row.
    rotation: Option<[f64; 9]>,
}

impl TransformedMeshFilter {
    /// `translation` \[cm\] and `rotation_deg`, OpenMC's three angles
    /// `(phi, theta, psi)` in degrees, as its XML takes them.
    #[must_use]
    pub fn new(mesh: MeshKind, translation: [f64; 3], rotation_deg: Option<[f64; 3]>) -> Self {
        let rotation = rotation_deg.map(|rot| {
            let radians = |a: f64| -a * core::f64::consts::PI / 180.0;
            let (phi, theta, psi) = (radians(rot[0]), radians(rot[1]), radians(rot[2]));
            let c = petir::real::cos;
            let s = petir::real::sin;
            [
                c(theta) * c(psi),
                -c(phi) * s(psi) + s(phi) * s(theta) * c(psi),
                s(phi) * s(psi) + c(phi) * s(theta) * c(psi),
                c(theta) * s(psi),
                c(phi) * c(psi) + s(phi) * s(theta) * s(psi),
                -s(phi) * c(psi) + c(phi) * s(theta) * s(psi),
                -s(theta),
                s(phi) * c(theta),
                c(phi) * c(theta),
            ]
        });
        Self { mesh, translation, rotation }
    }

    fn rotate(&self, v: [f64; 3]) -> [f64; 3] {
        match &self.rotation {
            Some(m) => [
                v[0] * m[0] + v[1] * m[1] + v[2] * m[2],
                v[0] * m[3] + v[1] * m[4] + v[2] * m[5],
                v[0] * m[6] + v[1] * m[7] + v[2] * m[8],
            ],
            None => v,
        }
    }

    /// A position in the mesh's frame.
    #[must_use]
    pub fn point(&self, r: Position) -> Position {
        let t = self.translation;
        let [x, y, z] = self.rotate([r.x - t[0], r.y - t[1], r.z - t[2]]);
        Position::new(x, y, z)
    }

    /// The track-length split of `r0 -> r1` flown along `u`, or along the
    /// direction of the segment where `u` is not known.
    #[must_use]
    pub fn split(&self, r0: Position, r1: Position, u: Option<Direction>) -> Option<Vec<(usize, f64)>> {
        let (a, b) = (self.point(r0), self.point(r1));
        match u {
            Some(u) => {
                let [x, y, z] = self.rotate([u.u, u.v, u.w]);
                crate::tally::mesh::bins_crossed_along(&self.mesh, a, b, Direction { u: x, v: y, w: z })
            }
            None => self.mesh.bins_crossed(a, b),
        }
    }
}

impl Filter for TransformedMeshFilter {
    fn n_bins(&self) -> usize {
        self.mesh.n_bins()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        self.mesh.bin(self.point(ev.position))
    }
    fn track_length_bins(&self, r0: Position, r1: Position) -> Option<Vec<(usize, f64)>> {
        self.split(r0, r1, None)
    }
}

/// Axis along which a [`SpatialLegendreFilter`] expands the flux.
///
/// Maps to `openmc::LegendreAxis` (`include/openmc/tallies/filter_sptl_legendre.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegendreAxis {
    /// Expand along the x coordinate.
    X,
    /// Expand along the y coordinate.
    Y,
    /// Expand along the z coordinate.
    Z,
}
#[derive(Debug, Clone, PartialEq)]

/// Functional-expansion (Legendre) filter along one Cartesian axis.
///
/// Maps to `openmc::SpatialLegendreFilter` (`src/tallies/filter_sptl_legendre.cpp`).
/// Instead of binning an event into one spatial cell, this expands the flux into
/// Legendre moments along `axis` over the interval `[min, max]` \[cm\]: the axis
/// coordinate `x` is normalized to `ξ = 2·(x − min)/(max − min) − 1 ∈ [−1, 1]`
/// and each moment bin `n ∈ 0..=order` receives weight `P_n(ξ)` (the Legendre
/// polynomial, `src/tallies/filter_sptl_legendre.cpp:76-87` via
/// `calc_pn_c`, `src/math_functions.cpp:105`).
///
/// The moment stored in bin `n` is therefore the *raw* moment
/// `∫ φ(ξ) P_n(ξ) dξ` (track-length weighted). The reconstruction normalization
/// `(2n+1)/2` is applied at flux *reconstruction* time
/// (`evaluate_legendre`, `src/math_functions.cpp:118-128`), **not** stored in the
/// filter weight — this port mirrors that convention exactly.
///
/// # Bins and scoring path
/// `n_bins = order + 1`. Because the base [`Filter`] contract maps to a single
/// bin, the moment expansion is deposited via [`Filter::expansion_moments`] (the
/// faithful multi-`(bin, weight)` analogue of OpenMC's `get_all_bins`), which the
/// scoring path in [`super::scoring::score_track_length`] handles for a *lone*
/// expansion filter. Combining an expansion filter with other filters in one
/// tally is not yet supported (documented gap, bead op-6tz.14).
///
/// # Fields
/// - `order` — highest Legendre order retained (bins `P_0 … P_order`).
/// - `axis` — the Cartesian axis expanded ([`LegendreAxis`]).
/// - `min` / `max` — the axis interval \[cm\] mapped onto `ξ ∈ [−1, 1]`;
///   `max > min` required. Events outside `[min, max]` contribute nothing.
pub struct SpatialLegendreFilter {
    /// Highest Legendre order retained (⇒ `order + 1` moment bins).
    pub order: usize,
    /// Cartesian axis along which the flux is expanded.
    pub axis: LegendreAxis,
    /// Low end of the expansion interval \[cm\].
    pub min: f64,
    /// High end of the expansion interval \[cm\] (must exceed `min`).
    pub max: f64,
}

impl SpatialLegendreFilter {
    /// The axis coordinate \[cm\] of an event's position for this filter's axis.
    #[inline]
    fn axis_coord(&self, p: Position) -> f64 {
        match self.axis {
            LegendreAxis::X => p.x,
            LegendreAxis::Y => p.y,
            LegendreAxis::Z => p.z,
        }
    }
}

impl Filter for SpatialLegendreFilter {
    fn n_bins(&self) -> usize {
        self.order + 1
    }

    /// A single-bin fallback: bin 0 if the event lies in `[min, max]`, else `None`.
    /// The expansion path uses [`Filter::expansion_moments`]; this exists only so
    /// the filter still satisfies the [`Filter`] contract if misused as a plain
    /// single-bin filter.
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        let x = self.axis_coord(ev.position);
        if x >= self.min && x <= self.max {
            Some(0)
        } else {
            None
        }
    }

    /// Legendre moment weights `P_0(ξ) … P_order(ξ)`, or `None` if the event's
    /// axis coordinate is outside `[min, max]`. Mirrors
    /// `SpatialLegendreFilter::get_all_bins` (`src/tallies/filter_sptl_legendre.cpp:63`).
    fn expansion_moments(&self, ev: &FilterEvent) -> Option<Vec<f64>> {
        let x = self.axis_coord(ev.position);
        if x < self.min || x > self.max {
            return None;
        }
        let xi = 2.0 * (x - self.min) / (self.max - self.min) - 1.0;
        Some(legendre_pn(self.order, xi))
    }
}

/// Legendre polynomials `P_0(x) … P_order(x)` via the standard recurrence
/// `(n+1) P_{n+1}(x) = (2n+1) x P_n(x) − n P_{n-1}(x)`.
///
/// Ports `calc_pn_c` (`src/math_functions.cpp:105-116`). Valid for any real `x`;
/// the spatial Legendre filter calls it with `x = ξ ∈ [−1, 1]`, where every
/// `|P_n(ξ)| ≤ 1`.
///
/// **Public since 2026-11-03 (gh:#1184)**, so a caller reconstructing a
/// tallied expansion (`nee_soon::power_shape`) evaluates the very basis the
/// filter scored with rather than a re-derivation that could drift.
pub fn legendre_pn(order: usize, x: f64) -> Vec<f64> {
    let mut pnx = vec![0.0; order + 1];
    pnx[0] = 1.0;
    if order >= 1 {
        pnx[1] = x;
    }
    for l in 1..order {
        pnx[l + 1] = ((2 * l + 1) as f64 * x * pnx[l] - l as f64 * pnx[l - 1]) / (l + 1) as f64;
    }
    pnx
}

// ── Filters added 2026-09-16 ─────────────────────────────────────────────────
#[derive(Debug, Clone, PartialEq)]

/// Filter by the surface an event crossed. Maps to `openmc::SurfaceFilter`
/// (`src/tallies/filter_surface.cpp`).
///
/// **0-based indices into the geometry's surface array, not surface IDs** — the
/// same convention as [`CellFilter`], and the same trap: an ID passed here bins
/// silently and wrongly.
///
/// Only a surface-crossing event has a surface; every other event carries
/// [`FilterEvent::surface_idx`] `= usize::MAX` and is rejected, so attaching this
/// to a track-length or collision tally scores nothing rather than scoring
/// everything into bin 0.
pub struct SurfaceFilter {
    /// 0-based positions in the surface array. One tally bin per entry.
    pub surface_indices: Vec<usize>,
}

impl Filter for SurfaceFilter {
    fn n_bins(&self) -> usize {
        self.surface_indices.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        if ev.surface_idx == usize::MAX {
            return None;
        }
        self.surface_indices
            .iter()
            .position(|&s| s == ev.surface_idx)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by the **change-of-direction cosine** of a scatter. Maps to
/// `openmc::MuFilter` (`src/tallies/filter_mu.cpp`).
///
/// `bounds` is an ascending list of `mu` bin edges on `[-1, 1]`, so `n_bins` is
/// `bounds.len() - 1` and bin `i` covers `[bounds[i], bounds[i+1])`. The top
/// edge is inclusive, matching OpenMC's treatment of the last bin.
///
/// This bins [`FilterEvent::mu`], the **laboratory-frame** scattering cosine.
/// OpenMC's filter is documented against the same quantity; a CM cosine binned
/// here would be a different distribution entirely on a light nuclide.
pub struct MuFilter {
    /// Ascending `mu` bin edges on `[-1, 1]`; `n_bins = len() - 1`.
    pub bounds: Vec<f64>,
}

impl Filter for MuFilter {
    fn n_bins(&self) -> usize {
        self.bounds.len().saturating_sub(1)
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        bin_in_edges(&self.bounds, ev.mu)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by the particle's **polar and azimuthal angles of travel**.
///
/// ~~Maps to `openmc::PolarAzimuthalFilter`, which OpenMC exposes as one
/// filter.~~ **CORRECTED 2026-11-19** (gh:#691): OpenMC has no such filter. It
/// has two, `PolarFilter` (`src/tallies/filter_polar.cpp`) and
/// `AzimuthalFilter` (`filter_azimuthal.cpp`), and `PolarFilter` bins the ANGLE
/// `theta = acos(u.z)`, whereas this filter's polar axis bins `cos(theta)`.
/// **Convert an OpenMC theta edge list `t` to `cos(t)` (descending in theta is
/// ascending in cosine) before use**; theta edges passed unconverted are not
/// rejected and mis-bin silently.
///
/// `polar` holds ascending edges in `cos(theta)` on `[-1, 1]` — **cosine, not
/// the angle** — where `theta` is measured from `+z`, so `cos(theta)` is the
/// direction's `w` component. `azimuthal` holds ascending edges in `phi` on
/// `[-pi, pi]`, with `phi = atan2(v, u)`.
///
/// Bins are row-major with **polar slowest-varying**:
/// `bin = i_polar * n_azimuthal + i_azimuthal`, so `n_bins` is the product.
pub struct PolarAzimuthalFilter {
    /// Ascending `cos(theta)` edges on `[-1, 1]`.
    pub polar: Vec<f64>,
    /// Ascending `phi` edges on `[-pi, pi]` \[rad\].
    pub azimuthal: Vec<f64>,
}

impl PolarAzimuthalFilter {
    /// Build the filter from OpenMC `PolarFilter` **theta** edges (ascending
    /// angle from +z, `[0, pi]`) and `AzimuthalFilter` phi edges (gh:#691). The
    /// polar edges are converted to `cos(theta)` (ascending), so polar bin `p`
    /// here is OpenMC's theta bin `n_polar - 1 - p`: **the polar bin order is
    /// reversed relative to OpenMC's**. Edges outside `[0, pi]` are rejected
    /// rather than mis-binned silently.
    ///
    /// # Errors
    ///
    /// A theta edge outside `[0, pi]`, or a non-ascending list.
    pub fn from_theta_edges(theta: &[f64], azimuthal: Vec<f64>) -> Result<Self, String> {
        if theta.len() < 2 || !theta.windows(2).all(|w| w[1] > w[0]) {
            return Err("theta edges must be ascending, at least two".into());
        }
        if theta.iter().any(|t| !(0.0..=core::f64::consts::PI).contains(t)) {
            return Err(format!("theta edges {theta:?} must lie in [0, pi] radians"));
        }
        let polar: Vec<f64> = theta.iter().rev().map(|t| t.r_cos()).collect();
        Ok(Self { polar, azimuthal })
    }
}

impl Filter for PolarAzimuthalFilter {
    fn n_bins(&self) -> usize {
        self.polar.len().saturating_sub(1) * self.azimuthal.len().saturating_sub(1)
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        let i_p = bin_in_edges(&self.polar, ev.direction.w)?;
        let phi = ev.direction.v.r_atan2(ev.direction.u);
        let i_a = bin_in_edges(&self.azimuthal, phi)?;
        Some(i_p * self.azimuthal.len().saturating_sub(1) + i_a)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by the particle's **polar angle** `theta = acos(u.z)` \[rad\], as
/// OpenMC's `PolarFilter` (`src/tallies/filter_polar.cpp`, gh:#691).
///
/// `edges` are ascending angles in `[0, pi]`, so bin `i` is OpenMC's bin `i`
/// (unlike [`PolarAzimuthalFilter`], whose polar axis is `cos(theta)` and runs
/// the other way). Edges outside `[0, pi]` are rejected by
/// [`PolarFilter::new`]. The direction binned is [`FilterEvent::direction`];
/// upstream uses the pre-collision direction `u_last` for non-track-length
/// estimators, so a collision-estimator caller must put that direction in the
/// event.
pub struct PolarFilter {
    /// Ascending `theta` edges \[rad\] on `[0, pi]`; `n_bins = len() - 1`.
    pub edges: Vec<f64>,
}

impl PolarFilter {
    /// Build the filter from `theta` edges.
    ///
    /// # Errors
    ///
    /// Fewer than two edges, not ascending, or outside `[0, pi]`.
    pub fn new(edges: Vec<f64>) -> Result<Self, String> {
        if edges.len() < 2 || !edges.windows(2).all(|w| w[1] > w[0]) {
            return Err("polar edges must be ascending, at least two".into());
        }
        if edges.iter().any(|t| !(0.0..=core::f64::consts::PI).contains(t)) {
            return Err(format!("polar edges {edges:?} must lie in [0, pi] radians"));
        }
        Ok(Self { edges })
    }
}

impl Filter for PolarFilter {
    fn n_bins(&self) -> usize {
        self.edges.len().saturating_sub(1)
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        let theta = ev.direction.w.clamp(-1.0, 1.0).r_acos();
        bin_in_edges(&self.edges, theta)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by the particle's **azimuthal angle** `phi = atan2(u.y, u.x)` \[rad\],
/// as OpenMC's `AzimuthalFilter` (`src/tallies/filter_azimuthal.cpp`, gh:#691).
///
/// `edges` are ascending angles in `[-pi, pi]`; bin `i` is OpenMC's bin `i`.
/// Direction convention as [`PolarFilter`].
pub struct AzimuthalFilter {
    /// Ascending `phi` edges \[rad\] on `[-pi, pi]`; `n_bins = len() - 1`.
    pub edges: Vec<f64>,
}

impl AzimuthalFilter {
    /// Build the filter from `phi` edges.
    ///
    /// # Errors
    ///
    /// Fewer than two edges, not ascending, or outside `[-pi, pi]`.
    pub fn new(edges: Vec<f64>) -> Result<Self, String> {
        if edges.len() < 2 || !edges.windows(2).all(|w| w[1] > w[0]) {
            return Err("azimuthal edges must be ascending, at least two".into());
        }
        let pi = core::f64::consts::PI;
        if edges.iter().any(|p| !(-pi..=pi).contains(p)) {
            return Err(format!("azimuthal edges {edges:?} must lie in [-pi, pi] radians"));
        }
        Ok(Self { edges })
    }
}

impl Filter for AzimuthalFilter {
    fn n_bins(&self) -> usize {
        self.edges.len().saturating_sub(1)
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        bin_in_edges(&self.edges, ev.direction.v.r_atan2(ev.direction.u))
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by time since the particle was born. Maps to `openmc::TimeFilter`
/// (`src/tallies/filter_time.cpp`).
///
/// `bounds` is an ascending list of edges in **seconds**. A time-dependent tally
/// is only as good as the time the transport threads through
/// [`FilterEvent::time`]; the eigenvalue drivers in this crate do not track a
/// clock, so on those this bins every event into whichever bin contains `0.0`.
/// That is visible rather than hidden: see [`FilterEvent::default`].
pub struct TimeFilter {
    /// Ascending time bin edges \[s\]; `n_bins = len() - 1`.
    pub bounds: Vec<f64>,
}

impl Filter for TimeFilter {
    fn n_bins(&self) -> usize {
        self.bounds.len().saturating_sub(1)
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        bin_in_edges(&self.bounds, ev.time)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by particle type. Maps to `openmc::ParticleFilter`
/// (`src/tallies/filter_particle.cpp`).
///
/// This crate transports neutrons only (photon/electron transport is explicitly
/// out of scope, see the crate `CLAUDE.md`), so a tally filtering on
/// [`ParticleType::Photon`] scores nothing today. It is implemented because the
/// filter is cheap and because scoring zero for an absent particle is the
/// correct answer, where omitting the filter would have forced a caller to drop
/// the distinction.
pub struct ParticleFilter {
    /// Particle types to score. One bin per entry, in this order.
    pub particles: Vec<ParticleType>,
}

impl Filter for ParticleFilter {
    fn n_bins(&self) -> usize {
        self.particles.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        self.particles.iter().position(|&p| p == ev.particle)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Filter by delayed-neutron precursor group. Maps to
/// `openmc::DelayedGroupFilter` (`src/tallies/filter_delayedgroup.cpp`).
///
/// `groups` holds **0-based** precursor group indices. ENDF and most of the
/// literature number these 1..=6; this crate indexes them from zero throughout
/// (see `teh-o-prke`), and the two conventions differing by one is exactly the
/// sort of thing that produces a plausible wrong answer, so it is stated here
/// rather than left to the reader.
///
/// A prompt neutron or a non-fission event carries
/// [`FilterEvent::delayed_group`] `= None` and is rejected by [`Filter::get_bin`].
///
/// **On a tally, `delayed-nu-fission` and `decay-rate` do not go through
/// `get_bin`** (gh:#262): as upstream's, the scoring code deposits into every
/// group bin analytically (`MacroXs::nu_fission_delayed_group`). Only those two
/// scores are allowed with this filter; [`super::tally::Tally::validate`]
/// refuses the rest.
pub struct DelayedGroupFilter {
    /// 0-based precursor group indices. One bin per entry.
    pub groups: Vec<usize>,
}

impl DelayedGroupFilter {
    /// Build a delayed-group filter over the **0-based** groups `groups`.
    ///
    /// ~~**This filter cannot currently tally anything**: nothing set
    /// `FilterEvent::delayed_group`, so it was refused (audit 2026-09-22,
    /// `verification_and_validation/delayed_neutrons/audit_2026_09_22.md`).~~
    /// **CORRECTED 2026-11-14 (gh:#262):** `delayed-nu-fission` and
    /// `decay-rate` tallies carrying this filter are resolved by group
    /// analytically, as upstream does (`tally_scoring.cpp:705`, `:773`;
    /// `MacroXs::{nu_fission_delayed_group, decay_rate_group}`), so the filter
    /// measures something real. Mirroring `filter_delayedgroup.cpp`, an empty
    /// list, a duplicate, or a group at or beyond
    /// [`crate::material::material::MAX_DELAYED_GROUPS`] is an error.
    pub fn new(groups: Vec<usize>) -> Result<Self, String> {
        use crate::material::material::MAX_DELAYED_GROUPS;
        if groups.is_empty() {
            return Err("a DelayedGroupFilter needs at least one group".into());
        }
        for (i, &g) in groups.iter().enumerate() {
            if g >= MAX_DELAYED_GROUPS {
                return Err(format!(
                    "delayed group {g} (0-based) is not below MAX_DELAYED_GROUPS = {MAX_DELAYED_GROUPS}"
                ));
            }
            if groups[..i].contains(&g) {
                return Err(format!("delayed group {g} listed twice"));
            }
        }
        Ok(Self { groups })
    }
}

impl Filter for DelayedGroupFilter {
    fn n_bins(&self) -> usize {
        self.groups.len()
    }
    /// Correct as written, and deliberately left alone: the moment
    /// `delayed_group` is populated by the transport loop this bins properly
    /// with no change here. What is refused is *constructing* the filter while
    /// that field is always `None` — see [`Self::new`].
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        let g = ev.delayed_group?;
        self.groups.iter().position(|&x| x == g)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Functional-expansion filter in **Zernike polynomials** over a disc in the
/// `x`-`y` plane. Maps to `openmc::ZernikeFilter`
/// (`src/tallies/filter_zernike.cpp`).
///
/// The flux is expanded on the unit disc obtained by mapping
/// `rho = sqrt((x-x0)^2 + (y-y0)^2) / r`, `theta = atan2(y-y0, x-x0)`. Moments
/// run over the standard Zernike ordering
///
/// ```text
/// n = 0, 1, 2, ... order;   m = -n, -n+2, ... , n
/// ```
///
/// which gives `(order+1)(order+2)/2` moments, with
/// `Z_n^m = R_n^|m|(rho) * cos(m theta)` for `m >= 0` and
/// `R_n^|m|(rho) * sin(|m| theta)` for `m < 0` — the real-valued convention
/// OpenMC uses (`calc_zn`, `src/math_functions.cpp`).
///
/// As with [`SpatialLegendreFilter`], the reconstruction normalisation is
/// **not** folded into the stored weight; the raw moment is what is tallied.
/// Events with `rho > 1` contribute nothing.
pub struct ZernikeFilter {
    /// Highest radial order `n` retained.
    pub order: usize,
    /// Disc centre `x` \[cm\].
    pub x0: f64,
    /// Disc centre `y` \[cm\].
    pub y0: f64,
    /// Disc radius \[cm\]; must be positive.
    pub r: f64,
}

impl Filter for ZernikeFilter {
    fn n_bins(&self) -> usize {
        (self.order + 1) * (self.order + 2) / 2
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        let (dx, dy) = (ev.position.x - self.x0, ev.position.y - self.y0);
        if self.r <= 0.0 || (dx * dx + dy * dy).sqrt() / self.r > 1.0 {
            return None;
        }
        Some(0)
    }
    fn expansion_moments(&self, ev: &FilterEvent) -> Option<Vec<f64>> {
        let (dx, dy) = (ev.position.x - self.x0, ev.position.y - self.y0);
        if self.r <= 0.0 {
            return None;
        }
        let rho = (dx * dx + dy * dy).sqrt() / self.r;
        if rho > 1.0 {
            return None;
        }
        Some(zernike_zn(self.order, rho, dy.r_atan2(dx)))
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Functional-expansion filter in **real spherical harmonics** of the particle's
/// direction. Maps to `openmc::SphericalHarmonicsFilter`
/// (`src/tallies/filter_sph_harm.cpp`).
///
/// Moments run `l = 0 ..= order`, `m = -l ..= l`, in that order, giving
/// `(order+1)^2` bins. The weight deposited in moment `(l, m)` is the real
/// spherical harmonic `Y_l^m(theta, phi)` evaluated on the direction of travel,
/// with `cos(theta) = w` and `phi = atan2(v, u)`.
///
/// Like the other expansions here, the stored moment is raw — the `(2l+1)/(4pi)`
/// reconstruction factor is applied when the flux is rebuilt, not when it is
/// scored.
pub struct SphericalHarmonicsFilter {
    /// Highest harmonic order `l` retained (⇒ `(order+1)^2` bins).
    pub order: usize,
}

impl Filter for SphericalHarmonicsFilter {
    fn n_bins(&self) -> usize {
        (self.order + 1) * (self.order + 1)
    }
    fn get_bin(&self, _ev: &FilterEvent) -> Option<usize> {
        Some(0)
    }
    fn expansion_moments(&self, ev: &FilterEvent) -> Option<Vec<f64>> {
        Some(real_spherical_harmonics(
            self.order,
            ev.direction.w,
            ev.direction.v.r_atan2(ev.direction.u),
        ))
    }
}

/// `openmc.SphericalHarmonicsFilter` with `cosine="particle"`
/// (`src/tallies/filter_sph_harm.cpp`): the moments are OpenMC's `R_n^m` of the
/// flight direction ([`super::openmc_rn`]), scored bit for bit as OpenMC does.
/// [`SphericalHarmonicsFilter`] keeps the orthonormal `Y_l^m`.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenMcSphericalHarmonicsFilter {
    /// Highest order (⇒ `(order+1)^2` bins), at most 10.
    pub order: usize,
}

impl Filter for OpenMcSphericalHarmonicsFilter {
    fn n_bins(&self) -> usize {
        (self.order + 1) * (self.order + 1)
    }
    fn get_bin(&self, _ev: &FilterEvent) -> Option<usize> {
        Some(0)
    }
    fn expansion_moments(&self, ev: &FilterEvent) -> Option<Vec<f64>> {
        let u = [ev.direction.u, ev.direction.v, ev.direction.w];
        Some(super::openmc_rn::openmc_calc_rn(self.order, u))
    }
}

/// Locate `x` in an ascending edge list, returning the 0-based bin index.
///
/// Bin `i` is `[edges[i], edges[i+1])`, with the **final** edge inclusive so a
/// value exactly on the top of the range scores in the last bin rather than
/// falling out. Returns `None` outside the range, or when there are fewer than
/// two edges (no bins to score into).
fn bin_in_edges(edges: &[f64], x: f64) -> Option<usize> {
    let n = edges.len();
    if n < 2 || x < edges[0] || x > edges[n - 1] {
        return None;
    }
    // `lower_bound_index` (gh:#687): an interior edge belongs to the LOWER bin,
    // the top edge to the last. ~~An interior edge went to the upper bin.~~
    // **CORRECTED 2026-11-19.**
    Some(lower_bound_index(edges, x))
}

/// Zernike moments `Z_n^m(rho, theta)` in OpenMC's ordering, for
/// `n = 0..=order` and `m = -n, -n+2, ..., n`.
///
/// Ports `calc_zn` (`src/math_functions.cpp`). The radial polynomial is built
/// from its defining sum
///
/// ```text
/// R_n^m(rho) = sum_{k=0}^{(n-m)/2} (-1)^k (n-k)! /
///              [ k! ((n+m)/2 - k)! ((n-m)/2 - k)! ] rho^(n-2k)
/// ```
///
/// which is exact in `f64` for the orders a tally uses (factorials stay well
/// inside the integer range until `n` is far larger than any expansion anyone
/// reconstructs from).
///
/// **Public since 2026-11-03 (gh:#1184)**, so a caller reconstructing a
/// tallied expansion (`nee_soon::power_shape`) evaluates the very basis the
/// filter scored with rather than a re-derivation that could drift.
pub fn zernike_zn(order: usize, rho: f64, theta: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity((order + 1) * (order + 2) / 2);
    for n in 0..=order {
        let mut m = -(n as i32);
        while m <= n as i32 {
            let am = m.unsigned_abs() as usize;
            let r = zernike_radial(n, am, rho);
            let v = if m < 0 {
                r * (am as f64 * theta).r_sin()
            } else {
                r * (am as f64 * theta).r_cos()
            };
            out.push(v);
            m += 2;
        }
    }
    out
}

/// The Zernike radial polynomial `R_n^m(rho)`; `0` when `n - m` is odd, which is
/// the convention that makes the moment list above well defined.
fn zernike_radial(n: usize, m: usize, rho: f64) -> f64 {
    if n < m || (n - m) % 2 != 0 {
        return 0.0;
    }
    let half_minus = (n - m) / 2;
    let half_plus = (n + m) / 2;
    let mut acc = 0.0;
    for k in 0..=half_minus {
        let num = factorial(n - k);
        let den = factorial(k) * factorial(half_plus - k) * factorial(half_minus - k);
        let term = num / den * rho.r_powi((n - 2 * k) as i32);
        acc += if k % 2 == 0 { term } else { -term };
    }
    acc
}

/// `k!` as an `f64`. Exact for every `k` a tally expansion reaches (`f64`
/// represents factorials exactly to `22!`).
fn factorial(k: usize) -> f64 {
    (1..=k).map(|i| i as f64).product::<f64>().max(1.0)
}

/// Real spherical harmonics `Y_l^m(theta, phi)` for `l = 0..=order`,
/// `m = -l..=l`, in that order.
///
/// Ports `calc_rn` (`src/math_functions.cpp`). Uses the orthonormal real
/// convention
///
/// ```text
/// Y_l^0  = N_l^0 P_l(cos theta)
/// Y_l^m  = sqrt(2) N_l^m P_l^m(cos theta) cos(m phi)      m > 0
/// Y_l^-m = sqrt(2) N_l^m P_l^m(cos theta) sin(m phi)      m > 0
/// N_l^m  = sqrt( (2l+1)/(4 pi) * (l-m)!/(l+m)! )
/// ```
///
/// **Public since 2026-11-03 (gh:#1184)**, so a caller reconstructing a
/// tallied expansion (`nee_soon::power_shape`) evaluates the very basis the
/// filter scored with rather than a re-derivation that could drift.
pub fn real_spherical_harmonics(order: usize, cos_theta: f64, phi: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity((order + 1) * (order + 1));
    let four_pi = 4.0 * core::f64::consts::PI;
    for l in 0..=order {
        for m in -(l as i32)..=(l as i32) {
            let am = m.unsigned_abs() as usize;
            let p = assoc_legendre(l, am, cos_theta);
            let norm =
                ((2.0 * l as f64 + 1.0) / four_pi * factorial(l - am) / factorial(l + am)).sqrt();
            let v = if m == 0 {
                norm * p
            } else if m > 0 {
                core::f64::consts::SQRT_2 * norm * p * (am as f64 * phi).r_cos()
            } else {
                core::f64::consts::SQRT_2 * norm * p * (am as f64 * phi).r_sin()
            };
            out.push(v);
        }
    }
    out
}

/// Associated Legendre function `P_l^m(x)` for `m >= 0`, by the standard
/// recurrences (Condon-Shortley phase included, as OpenMC's `calc_rn` assumes).
fn assoc_legendre(l: usize, m: usize, x: f64) -> f64 {
    if m > l {
        return 0.0;
    }
    // P_m^m = (-1)^m (2m-1)!! (1-x^2)^(m/2)
    let mut pmm = 1.0f64;
    if m > 0 {
        let somx2 = ((1.0 - x) * (1.0 + x)).max(0.0).sqrt();
        let mut fact = 1.0f64;
        for _ in 0..m {
            pmm *= -fact * somx2;
            fact += 2.0;
        }
    }
    if l == m {
        return pmm;
    }
    let mut pmmp1 = x * (2.0 * m as f64 + 1.0) * pmm;
    if l == m + 1 {
        return pmmp1;
    }
    let mut pll = 0.0;
    for ll in (m + 2)..=l {
        pll = ((2.0 * ll as f64 - 1.0) * x * pmmp1 - (ll + m - 1) as f64 * pmm) / (ll - m) as f64;
        pmm = pmmp1;
        pmmp1 = pll;
    }
    pll
}

/// Every filter this crate provides, as a closed enum.
///
/// This is what a [`super::tally::Tally`] stores. Dispatch is by `match`, so
/// adding a filter is a compile error at every site that must handle it — the
/// property `Box<dyn Filter>` cost, and the reason the workspace's design rules
/// ask for enums here. The [`Filter`] trait stays as the per-struct contract.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterKind {
    /// [`CellFilter`].
    Cell(CellFilter),
    /// [`MaterialFilter`].
    Material(MaterialFilter),
    /// [`EnergyFilter`] — incoming energy.
    Energy(EnergyFilter),
    /// [`EnergyOutFilter`] — outgoing (post-collision) energy.
    EnergyOut(EnergyOutFilter),
    /// [`UniverseFilter`].
    Universe(UniverseFilter),
    /// [`MeshFilter`].
    Mesh(MeshFilter),
    /// A mesh with OpenMC's filter translation and rotation (gh:#2201).
    TransformedMesh(TransformedMeshFilter),
    /// [`SurfaceFilter`].
    Surface(SurfaceFilter),
    /// [`MuFilter`].
    Mu(MuFilter),
    /// [`PolarAzimuthalFilter`].
    PolarAzimuthal(PolarAzimuthalFilter),
    /// [`PolarFilter`] — OpenMC's polar-angle filter (gh:#691).
    Polar(PolarFilter),
    /// [`AzimuthalFilter`] — OpenMC's azimuthal-angle filter (gh:#691).
    Azimuthal(AzimuthalFilter),
    /// [`TimeFilter`].
    Time(TimeFilter),
    /// [`ParticleFilter`].
    Particle(ParticleFilter),
    /// [`DelayedGroupFilter`].
    DelayedGroup(DelayedGroupFilter),
    /// [`SpatialLegendreFilter`] — a functional expansion.
    SpatialLegendre(SpatialLegendreFilter),
    /// [`ZernikeFilter`] — a functional expansion.
    Zernike(ZernikeFilter),
    /// [`SphericalHarmonicsFilter`] — a functional expansion.
    SphericalHarmonics(SphericalHarmonicsFilter),
    /// [`OpenMcSphericalHarmonicsFilter`]: OpenMC's normalisation, `R_0^0 = 1`.
    OpenMcSphericalHarmonics(OpenMcSphericalHarmonicsFilter),
    // ── GitHub #261, second batch ──────────────────────────────────────────
    //
    // These eight were written into `super::filter_extra` in an earlier
    // increment and **were not reachable**: they implemented `Filter` but had
    // no `FilterKind` variant, so no `Tally` could hold one. A filter that
    // cannot be put on a tally is not a ported filter, whatever its test
    // coverage says — `every_filter_kind_is_constructible_on_a_tally` now
    // fails if a variant is ever added without being dispatched here.
    /// [`super::filter_extra::ReactionFilter`] — by MT, with ENDF summation.
    Reaction(super::filter_extra::ReactionFilter),
    /// [`super::filter_extra::CollisionFilter`] — by collision number.
    Collision(super::filter_extra::CollisionFilter),
    /// [`super::filter_extra::CellFromFilter`] — the cell the particle left.
    CellFrom(super::filter_extra::CellFromFilter),
    /// [`super::filter_extra::CellBornFilter`] — the cell it was born in.
    CellBorn(super::filter_extra::CellBornFilter),
    /// [`super::filter_extra::MaterialFromFilter`] — the material it left.
    MaterialFrom(super::filter_extra::MaterialFromFilter),
    /// [`super::filter_extra::WeightFilter`] — by statistical weight.
    Weight(super::filter_extra::WeightFilter),
    /// [`super::filter_extra::MuSurfaceFilter`] — cosine to a surface normal.
    MuSurface(super::filter_extra::MuSurfaceFilter),
    /// [`super::filter_extra::EnergyFunctionFilter`] — a continuous weight in
    /// energy rather than a binning.
    EnergyFunction(super::filter_extra::EnergyFunctionFilter),
    /// [`super::filter_extra::LegendreFilter`] — a functional expansion in the
    /// scattering cosine; the quantity MGXS generation is built on.
    Legendre(super::filter_extra::LegendreFilter),
    /// [`super::filter_extra::MeshBornFilter`].
    MeshBorn(super::filter_extra::MeshBornFilter),
    /// [`super::filter_extra::ParentNuclideFilter`].
    ParentNuclide(super::filter_extra::ParentNuclideFilter),
    /// [`super::filter_extra::CellInstanceFilter`].
    CellInstance(super::filter_extra::CellInstanceFilter),
    /// [`super::filter_extra::MeshMaterialFilter`].
    MeshMaterial(super::filter_extra::MeshMaterialFilter),
    /// [`super::filter_extra::ParticleProductionFilter`] — can match one event
    /// in several bins at once; see its `matches`.
    ParticleProduction(super::filter_extra::ParticleProductionFilter),
    /// [`super::filter_extra::MeshSurfaceFilter`] — mesh-face currents; also
    /// matches one event in several bins.
    MeshSurface(super::filter_extra::MeshSurfaceFilter),
    /// [`super::filter_extra::DistribcellFilter`] — one bin per instance of a
    /// repeated cell. The sixteenth and last of #261's list.
    Distribcell(super::filter_extra::DistribcellFilter),
    /// OpenMC's `tally.nuclides` (gh:#2201). It must be the last filter, so
    /// the bins are laid out as OpenMC's `[filter][nuclide][score]`.
    Nuclide(NuclideFilter),
}

/// The nuclides a tally is split by: an index into the run's nuclide list, or
/// `None` for OpenMC's `total`. Only the surface-tracking track-length
/// estimator scores it.
#[derive(Debug, Clone, PartialEq)]
pub struct NuclideFilter {
    /// One entry per bin.
    pub nuclides: Vec<Option<usize>>,
    /// OpenMC's `Tally::multiply_density` (`tally_scoring.cpp:2564-2584`):
    /// `false` scores each nuclide at unit atom density, so a rate over the
    /// flux is a microscopic cross section, and a nuclide the material does
    /// not hold is still evaluated.
    pub multiply_density: bool,
}

impl Filter for NuclideFilter {
    fn n_bins(&self) -> usize {
        self.nuclides.len()
    }

    fn get_bin(&self, event: &FilterEvent) -> Option<usize> {
        event.nuclide_bin.filter(|&b| b < self.nuclides.len())
    }
}

impl FilterKind {
    /// [`CellFilter`] over `cell_indices`.
    #[must_use]
    pub fn cell(cell_indices: Vec<usize>) -> Self {
        FilterKind::Cell(CellFilter { cell_indices })
    }

    /// [`MaterialFilter`] over `material_indices`.
    #[must_use]
    pub fn material(material_indices: Vec<usize>) -> Self {
        FilterKind::Material(MaterialFilter { material_indices })
    }

    /// [`EnergyFilter`] over `bins`.
    #[must_use]
    pub fn energy(bins: Vec<f64>) -> Self {
        FilterKind::Energy(EnergyFilter { bins })
    }

    /// [`EnergyOutFilter`] over `bins`.
    #[must_use]
    pub fn energy_out(bins: Vec<f64>) -> Self {
        FilterKind::EnergyOut(EnergyOutFilter { bins })
    }

    /// [`UniverseFilter`] over `universe_indices`.
    #[must_use]
    pub fn universe(universe_indices: Vec<usize>) -> Self {
        FilterKind::Universe(UniverseFilter { universe_indices })
    }

    /// [`MeshFilter`] over `mesh`.
    #[must_use]
    pub fn mesh(mesh: MeshKind) -> Self {
        FilterKind::Mesh(MeshFilter { mesh })
    }

    /// [`SurfaceFilter`] over `surface_indices`.
    #[must_use]
    pub fn surface(surface_indices: Vec<usize>) -> Self {
        FilterKind::Surface(SurfaceFilter { surface_indices })
    }

    /// [`MuFilter`] over `bounds`.
    #[must_use]
    pub fn mu(bounds: Vec<f64>) -> Self {
        FilterKind::Mu(MuFilter { bounds })
    }

    /// [`TimeFilter`] over `bounds`.
    #[must_use]
    pub fn time(bounds: Vec<f64>) -> Self {
        FilterKind::Time(TimeFilter { bounds })
    }

    /// [`ParticleFilter`] over `particles`.
    #[must_use]
    pub fn particle(particles: Vec<ParticleType>) -> Self {
        FilterKind::Particle(ParticleFilter { particles })
    }

    /// Number of tally bins this filter produces.
    pub fn n_bins(&self) -> usize {
        self.as_filter().n_bins()
    }

    /// Bin index for `event`, or `None` if the event does not pass.
    pub fn get_bin(&self, event: &FilterEvent) -> Option<usize> {
        self.as_filter().get_bin(event)
    }

    /// Functional-expansion weights, or `None` for a non-expansion filter.
    pub fn expansion_moments(&self, event: &FilterEvent) -> Option<Vec<f64>> {
        self.as_filter().expansion_moments(event)
    }

    /// Whether this filter splits a track-length segment across several
    /// bins ([`Filter::track_length_bins`]) — known before any event, so the
    /// scoring path can choose its branch once per segment.
    pub fn splits_track_length(&self) -> bool {
        match self {
            FilterKind::Mesh(f) => f.mesh.splits_track_length(),
            FilterKind::TransformedMesh(f) => f.mesh.splits_track_length(),
            _ => false,
        }
    }

    /// `(bin, length fraction)` pairs for the segment `r0 -> r1` \[cm\], or
    /// `None` for a filter that bins the segment at its midpoint.
    pub fn track_length_bins(&self, r0: Position, r1: Position) -> Option<Vec<(usize, f64)>> {
        self.as_filter().track_length_bins(r0, r1)
    }

    /// Whether this filter deposits into every moment bin at once rather than
    /// into a single bin — true for the three functional expansions.
    ///
    /// Worth its own method because the scoring path needs the distinction
    /// *before* it has an event to test, and `expansion_moments` returning
    /// `None` is ambiguous between "not an expansion" and "this event is outside
    /// the expansion's domain".
    pub fn is_expansion(&self) -> bool {
        matches!(
            self,
            FilterKind::SpatialLegendre(_)
                | FilterKind::Zernike(_)
                | FilterKind::SphericalHarmonics(_)
                // GitHub #261: the scattering-cosine expansion. Leaving it out
                // here would make it silently score nothing — `get_bin`
                // returns `None` for every expansion filter by design, so the
                // scoring path would drop every event.
                | FilterKind::Legendre(_)
        )
    }

    /// A short, stable name for each variant.
    ///
    /// # Why this exists
    ///
    /// It is an **exhaustive match with no wildcard**, so adding a variant to
    /// [`FilterKind`] without touching this function is a compile error. That
    /// is deliberate: GitHub #261's first increment wrote eight filters into
    /// `filter_extra` that implemented [`Filter`] and had **no variant here**,
    /// so no `Tally` could hold one. They had tests, they passed, and they
    /// were unreachable. This function plus
    /// `every_filter_kind_is_reachable_and_binnable` is what makes that
    /// failure mode loud instead of silent.
    pub fn name(&self) -> &'static str {
        match self {
            FilterKind::Cell(_) => "cell",
            FilterKind::Material(_) => "material",
            FilterKind::Energy(_) => "energy",
            FilterKind::EnergyOut(_) => "energyout",
            FilterKind::Universe(_) => "universe",
            FilterKind::Mesh(_) => "mesh",
            FilterKind::TransformedMesh(_) => "transformedmesh",
            FilterKind::Surface(_) => "surface",
            FilterKind::Mu(_) => "mu",
            FilterKind::PolarAzimuthal(_) => "polar-azimuthal",
            FilterKind::Polar(_) => "polar",
            FilterKind::Azimuthal(_) => "azimuthal",
            FilterKind::Time(_) => "time",
            FilterKind::Particle(_) => "particle",
            FilterKind::DelayedGroup(_) => "delayedgroup",
            FilterKind::SpatialLegendre(_) => "spatiallegendre",
            FilterKind::Zernike(_) => "zernike",
            FilterKind::SphericalHarmonics(_) => "sphericalharmonics",
            FilterKind::OpenMcSphericalHarmonics(_) => "openmcsphericalharmonics",
            FilterKind::Reaction(_) => "reaction",
            FilterKind::Collision(_) => "collision",
            FilterKind::CellFrom(_) => "cellfrom",
            FilterKind::CellBorn(_) => "cellborn",
            FilterKind::MaterialFrom(_) => "materialfrom",
            FilterKind::Weight(_) => "weight",
            FilterKind::MuSurface(_) => "musurface",
            FilterKind::EnergyFunction(_) => "energyfunction",
            FilterKind::Legendre(_) => "legendre",
            FilterKind::MeshBorn(_) => "meshborn",
            FilterKind::ParentNuclide(_) => "parentnuclide",
            FilterKind::CellInstance(_) => "cellinstance",
            FilterKind::MeshMaterial(_) => "meshmaterial",
            FilterKind::ParticleProduction(_) => "particleproduction",
            FilterKind::MeshSurface(_) => "meshsurface",
            FilterKind::Distribcell(_) => "distribcell",
            FilterKind::Nuclide(_) => "nuclide",
        }
    }

    /// The concrete filter behind this variant, as its trait contract.
    ///
    /// Returning `&dyn Filter` here is *not* dynamic dispatch for the tally: the
    /// enum is still what is stored and matched, and this is a one-line internal
    /// adaptor so each variant's `impl Filter` is used rather than duplicated
    /// into three `match` arms per method.
    fn as_filter(&self) -> &dyn Filter {
        match self {
            FilterKind::Cell(f) => f,
            FilterKind::Material(f) => f,
            FilterKind::Energy(f) => f,
            FilterKind::EnergyOut(f) => f,
            FilterKind::Universe(f) => f,
            FilterKind::Mesh(f) => f,
            FilterKind::TransformedMesh(f) => f,
            FilterKind::Surface(f) => f,
            FilterKind::Mu(f) => f,
            FilterKind::PolarAzimuthal(f) => f,
            FilterKind::Polar(f) => f,
            FilterKind::Azimuthal(f) => f,
            FilterKind::Time(f) => f,
            FilterKind::Particle(f) => f,
            FilterKind::DelayedGroup(f) => f,
            FilterKind::SpatialLegendre(f) => f,
            FilterKind::Zernike(f) => f,
            FilterKind::SphericalHarmonics(f) => f,
            FilterKind::OpenMcSphericalHarmonics(f) => f,
            FilterKind::Reaction(f) => f,
            FilterKind::Collision(f) => f,
            FilterKind::CellFrom(f) => f,
            FilterKind::CellBorn(f) => f,
            FilterKind::MaterialFrom(f) => f,
            FilterKind::Weight(f) => f,
            FilterKind::MuSurface(f) => f,
            FilterKind::EnergyFunction(f) => f,
            FilterKind::Legendre(f) => f,
            FilterKind::MeshBorn(f) => f,
            FilterKind::ParentNuclide(f) => f,
            FilterKind::CellInstance(f) => f,
            FilterKind::MeshMaterial(f) => f,
            FilterKind::ParticleProduction(f) => f,
            FilterKind::MeshSurface(f) => f,
            FilterKind::Distribcell(f) => f,
            FilterKind::Nuclide(f) => f,
        }
    }
}

#[cfg(test)]
mod tests {
    /// gh:#691: theta edges `[0, pi/2, pi]` become cosine edges `[-1, 0, 1]`; a
    /// downward direction (theta > pi/2) lands in OpenMC theta-bin 1 = polar bin
    /// 0 here (reversed order), an upward one in theta-bin 0 = polar bin 1, and
    /// edges passed in cosine space by mistake (`[0, 1.57, 3.14]`) are rejected.
    #[test]
    fn theta_edges_are_converted_to_cosine_edges() {
        let pi = core::f64::consts::PI;
        let f = PolarAzimuthalFilter::from_theta_edges(&[0.0, 0.5 * pi, pi], vec![-pi, pi]).unwrap();
        assert!((f.polar[0] + 1.0).abs() < 1e-12 && f.polar[1].abs() < 1e-12 && (f.polar[2] - 1.0).abs() < 1e-12);
        let ev = |w: f64| FilterEvent { direction: Direction::new((1.0 - w * w).sqrt(), 0.0, w), ..Default::default() };
        assert_eq!(f.get_bin(&ev(-0.5)), Some(0), "downward = theta bin 1");
        assert_eq!(f.get_bin(&ev(0.5)), Some(1), "upward = theta bin 0");
        assert!(PolarAzimuthalFilter::from_theta_edges(&[0.0, 1.57, 3.5], vec![-pi, pi]).is_err());
        assert!(PolarAzimuthalFilter::from_theta_edges(&[1.0, 0.5], vec![-pi, pi]).is_err());
    }

    /// gh:#691: OpenMC's own `PolarFilter` (theta = acos(u.z), same bin order as
    /// upstream) and `AzimuthalFilter` (phi = atan2(u.y, u.x)) beside the
    /// cosine-binned combined filter. Upward = theta bin 0, downward = bin 1;
    /// theta edges outside [0, pi] and phi edges outside [-pi, pi] are rejected.
    #[test]
    fn upstream_polar_and_azimuthal_filters_bin_the_angles() {
        let pi = core::f64::consts::PI;
        let p = PolarFilter::new(vec![0.0, 0.5 * pi, pi]).unwrap();
        let ev = |u: f64, v: f64, w: f64| FilterEvent { direction: Direction::new(u, v, w), ..Default::default() };
        assert_eq!(p.get_bin(&ev(0.6, 0.0, 0.8)), Some(0));
        assert_eq!(p.get_bin(&ev(0.6, 0.0, -0.8)), Some(1));
        assert!(PolarFilter::new(vec![0.0, 1.57, 3.5]).is_err());
        assert!(PolarFilter::new(vec![1.0]).is_err());
        let a = AzimuthalFilter::new(vec![-pi, 0.0, pi]).unwrap();
        assert_eq!(a.get_bin(&ev(1.0, -0.5, 0.0)), Some(0), "phi < 0");
        assert_eq!(a.get_bin(&ev(-1.0, 0.5, 0.0)), Some(1), "phi > 0");
        assert!(AzimuthalFilter::new(vec![-4.0, 0.0]).is_err());
        assert_eq!((p.n_bins(), a.n_bins()), (2, 2));
    }

    /// gh:#687: OpenMC `lower_bound_index` edge convention. `[0,1,2]`: E = 1.0 is
    /// bin 0 (upstream lower; was 1), E = 2.0 is bin 1 (upstream kept; was
    /// dropped), E = 0.0 is bin 0, outside is `None`; empty edges do not panic.
    #[test]
    fn energy_edges_follow_lower_bound_index() {
        let f = EnergyFilter { bins: vec![0.0, 1.0, 2.0] };
        let at = |e: f64| f.get_bin(&FilterEvent { energy: e, ..Default::default() });
        assert_eq!(at(0.0), Some(0));
        assert_eq!(at(0.5), Some(0));
        assert_eq!(at(1.0), Some(0));
        assert_eq!(at(1.0 + 1e-12), Some(1));
        assert_eq!(at(2.0), Some(1));
        assert_eq!(at(2.0 + 1e-12), None);
        assert_eq!(at(-1e-12), None);
        assert_eq!(EnergyFilter { bins: vec![] }.get_bin(&FilterEvent::default()), None);
        let g = EnergyOutFilter { bins: vec![0.0, 1.0, 2.0] };
        let out = |e: f64| g.get_bin(&FilterEvent { energy_out: Some(e), ..Default::default() });
        assert_eq!((out(1.0), out(2.0)), (Some(0), Some(1)));
    }

    use super::*;

    /// `legendre_pn` matches the closed forms P_0..P_3 at a sample point.
    #[test]
    fn legendre_recurrence_matches_closed_form() {
        let x = 0.3_f64;
        let p = legendre_pn(3, x);
        assert!((p[0] - 1.0).abs() < 1e-14);
        assert!((p[1] - x).abs() < 1e-14);
        assert!((p[2] - 0.5 * (3.0 * x * x - 1.0)).abs() < 1e-14);
        assert!((p[3] - 0.5 * (5.0 * x.r_powi(3) - 3.0 * x)).abs() < 1e-14);
    }

    /// The Legendre filter maps min→ξ=−1, max→ξ=+1, midpoint→ξ=0 and returns the
    /// expected moment weights (P_0=1 everywhere; P_1=ξ).
    #[test]
    fn legendre_filter_normalizes_axis() {
        let f = SpatialLegendreFilter {
            order: 2,
            axis: LegendreAxis::Z,
            min: -10.0,
            max: 10.0,
        };
        let ev = |z: f64| FilterEvent {
            cell_idx: 0,
            material_idx: 0,
            universe_idx: 0,
            energy: 1.0,
            surface_idx: usize::MAX,
            position: Position::new(0.0, 0.0, z),
            ..Default::default()
        };
        let mid = f.expansion_moments(&ev(0.0)).unwrap();
        assert!((mid[0] - 1.0).abs() < 1e-14 && mid[1].abs() < 1e-14);
        let top = f.expansion_moments(&ev(10.0)).unwrap();
        assert!(
            (top[1] - 1.0).abs() < 1e-14,
            "max → ξ=+1 ⇒ P_1=1, got {}",
            top[1]
        );
        let bot = f.expansion_moments(&ev(-10.0)).unwrap();
        assert!(
            (bot[1] + 1.0).abs() < 1e-14,
            "min → ξ=−1 ⇒ P_1=−1, got {}",
            bot[1]
        );
        assert!(
            f.expansion_moments(&ev(11.0)).is_none(),
            "outside [min,max] → None"
        );
    }

    // ── EnergyOutFilter ───────────────────────────────────────────────────

    /// A 3-bin outgoing-energy structure over [1, 10, 100, 1000] eV.
    fn eout_filter() -> EnergyOutFilter {
        EnergyOutFilter {
            bins: vec![1.0, 10.0, 100.0, 1000.0],
        }
    }

    /// `n + 1` edges produce `n` bins, and a degenerate edge list produces none.
    #[test]
    fn energy_out_filter_bin_count() {
        assert_eq!(eout_filter().n_bins(), 3);
        assert_eq!(EnergyOutFilter { bins: vec![1.0] }.n_bins(), 0);
        assert_eq!(EnergyOutFilter { bins: Vec::new() }.n_bins(), 0);
    }

    /// The filter bins the OUTGOING energy and ignores the incoming one.
    ///
    /// This is the property that makes a scattering matrix possible: the same
    /// event carries both energies, and this filter must key on `energy_out`.
    /// The incoming energies below are chosen to fall in a *different* bin from
    /// their outgoing partner, so a filter that mistakenly read `energy` would
    /// fail rather than coincidentally agree.
    #[test]
    fn energy_out_filter_bins_outgoing_not_incoming() {
        let f = eout_filter();
        let ev = |e_in: f64, e_out: f64| FilterEvent {
            energy: e_in,
            energy_out: Some(e_out),
            ..Default::default()
        };
        // incoming in bin 2, outgoing in bin 0
        assert_eq!(f.get_bin(&ev(500.0, 5.0)), Some(0));
        // incoming in bin 0, outgoing in bin 1
        assert_eq!(f.get_bin(&ev(2.0, 50.0)), Some(1));
        // incoming in bin 0, outgoing in bin 2
        assert_eq!(f.get_bin(&ev(2.0, 500.0)), Some(2));
    }

    /// An event with no secondary does not pass at all.
    ///
    /// Absorptions, surface crossings and pure track-length segments carry
    /// `energy_out == None`. They must contribute to NO outgoing-energy bin --
    /// binning them anywhere would put absorptions into the scattering matrix
    /// and silently inflate every scatter cross section.
    #[test]
    fn energy_out_filter_rejects_events_with_no_secondary() {
        let f = eout_filter();
        let absorption = FilterEvent {
            energy: 50.0,
            energy_out: None,
            ..Default::default()
        };
        assert_eq!(
            f.get_bin(&absorption),
            None,
            "an event with no secondary must bin nowhere"
        );
        // Default is the same case, and is what the track-length estimator builds.
        assert_eq!(f.get_bin(&FilterEvent::default()), None);
    }

    /// Bin edges are half-open [lo, hi): the lower edge is in, the upper is out.
    ///
    /// Matches `EnergyFilter`'s own convention, so an incoming/outgoing pair on
    /// one tally cannot disagree about which group a boundary energy lands in.
    #[test]
    fn energy_out_filter_edges_are_half_open() {
        let f = eout_filter();
        let at = |e_out: f64| FilterEvent {
            energy_out: Some(e_out),
            ..Default::default()
        };
        assert_eq!(f.get_bin(&at(1.0)), Some(0), "lower edge is included");
        // ~~interior edge -> upper bin; top edge excluded~~ **CORRECTED
        // 2026-11-19** (gh:#687): OpenMC `lower_bound_index`, interior edge ->
        // LOWER bin, top edge kept (it is the same convention as `EnergyFilter`).
        assert_eq!(f.get_bin(&at(10.0)), Some(0), "interior edge -> lower bin");
        assert_eq!(f.get_bin(&at(1000.0)), Some(2), "top edge is kept, in the last bin");
        assert_eq!(f.get_bin(&at(0.5)), None, "below range");
        assert_eq!(f.get_bin(&at(5000.0)), None, "above range");
    }

    /// Reached through `FilterKind`, the enum the tally actually stores.
    #[test]
    fn energy_out_filter_dispatches_through_filter_kind() {
        let k = FilterKind::EnergyOut(eout_filter());
        assert_eq!(k.n_bins(), 3);
        let ev = FilterEvent {
            energy: 900.0,
            energy_out: Some(50.0),
            ..Default::default()
        };
        assert_eq!(k.get_bin(&ev), Some(1));
        assert!(
            !k.is_expansion(),
            "outgoing energy is a single-bin filter, not a functional expansion"
        );
        assert!(k.expansion_moments(&ev).is_none());
    }

    /// An incoming and an outgoing filter on the same event pick the (g_in,
    /// g_out) pair a scattering matrix is built from -- including up-scatter,
    /// where the outgoing group is higher in energy than the incoming one.
    #[test]
    fn incoming_and_outgoing_filters_together_give_a_matrix_element() {
        let f_in = EnergyFilter {
            bins: vec![1.0, 10.0, 100.0, 1000.0],
        };
        let f_out = eout_filter();

        // Down-scatter: 500 eV -> 5 eV is (g_in = 2, g_out = 0).
        let down = FilterEvent {
            energy: 500.0,
            energy_out: Some(5.0),
            ..Default::default()
        };
        assert_eq!(
            (f_in.get_bin(&down), f_out.get_bin(&down)),
            (Some(2), Some(0))
        );

        // Up-scatter: 5 eV -> 50 eV is (0, 1). Thermal up-scatter is real
        // physics (the free-gas and S(alpha,beta) paths both produce it), so
        // the pair must be representable rather than clamped to the diagonal.
        let up = FilterEvent {
            energy: 5.0,
            energy_out: Some(50.0),
            ..Default::default()
        };
        assert_eq!((f_in.get_bin(&up), f_out.get_bin(&up)), (Some(0), Some(1)));
    }
}
