// SPDX-License-Identifier: AGPL-3.0-only

//! **Tally filters added for GitHub #261**, ported from `src/tallies/` at
//! OpenMC `afa7a14`. (The commit the issue cites, `608a1c33`, is unavailable
//! here and not fetchable; see
//! `outram-mc-libs/verification_and_validation/white_boundary/`.)
//!
//! Covers, of the sixteen the issue lists:
//!
//! | filter | upstream | status |
//! |---|---|---|
//! | `ENERGY_FUNCTION` | `filter_energyfunc.cpp` | here |
//! | `REACTION` | `filter_reaction.cpp` | here, with full MT summation |
//! | `COLLISION` | `filter_collision.cpp` | here |
//! | `CELLFROM` | `filter_cellfrom.cpp` | here |
//! | `CELLBORN` | `filter_cellborn.cpp` | here |
//! | `MATERIALFROM` | `filter_materialfrom.cpp` | here |
//! | `WEIGHT` | `filter_weight.cpp` | here |
//! | `MUSURFACE` | `filter_musurface.cpp` | here |
//!
//! **Not here**, and still open on #261: `DISTRIBCELL`, `CELL_INSTANCE`,
//! `MESH_SURFACE`, `MESHBORN`, `MESH_MATERIAL`, `LEGENDRE`, `PARENT_NUCLIDE`
//! and `PARTICLE_PRODUCTION`. `DISTRIBCELL` is the expensive one — it needs the
//! distribcell offset tables upstream builds in `src/geometry_aux.cpp`.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use crate::mathf::RealMath;
use super::filter::{Filter, FilterEvent};
use crate::tally::mesh::MeshKindExt;

// ── MT summation rules (src/endf.cpp) ───────────────────────────────────────

/// `is_fission` (`src/endf.cpp:53`).
pub fn is_fission(mt: i32) -> bool {
    // N_FISSION, N_F, N_NF, N_2NF, N_3NF
    matches!(mt, 18 | 19 | 20 | 21 | 38)
}

/// `is_disappearance` (`src/endf.cpp:59`).
pub fn is_disappearance(mt: i32) -> bool {
    // N_DISAPPEAR..=N_DA, then the discrete charged-particle levels, then the
    // named multi-particle channels.
    (101..=117).contains(&mt)
        || (600..=849).contains(&mt)
        // N_TA, N_DT, N_P3HE, N_D3HE, N_3HEA, N_3P
        || matches!(mt, 155 | 182 | 191 | 192 | 193 | 197)
}

/// `mt_matches(event_mt, target_mt)` (`src/endf.cpp:90`) — does an event's MT
/// fall under a (possibly **summation**) target MT?
///
/// # Why this is ported in full rather than reduced to equality
///
/// A reaction filter asking for MT=4 means *every* inelastic level, 51 through
/// 91 — not a reaction literally labelled 4, which no event ever carries.
/// Likewise MT=1 is total, MT=18 covers the first-, second- and third-chance
/// fission channels, and MT=103 covers the 600–649 discrete `(n,p)` levels.
///
/// Reducing this to `event_mt == target_mt` would compile, run, and tally
/// **zero** for every summation MT anyone actually asks for. A silent zero in a
/// reaction-rate tally is the same failure shape as the aliased boundary
/// condition in #259: plausible output, different question.
pub fn mt_matches(event_mt: i32, target_mt: i32) -> bool {
    if event_mt == target_mt {
        return true;
    }
    match target_mt {
        // TOTAL_XS
        1 => event_mt == 2 || mt_matches(event_mt, 3),
        // N_NONELASTIC
        3 => {
            const COMPONENTS: [i32; 66] = [
                4, 5, 11, 16, 17, 22, 23, 24, 25, 27, 28, 29, 30, 32, 33, 34, 35, 36, 37, 41,
                42, 44, 45, 152, 153, 154, 156, 157, 158, 159, 160, 161, 162, 163, 164, 165,
                166, 167, 168, 169, 170, 171, 172, 173, 174, 175, 176, 177, 178, 179, 180,
                181, 183, 184, 185, 186, 187, 188, 189, 190, 194, 195, 196, 198, 199, 200,
            ];
            COMPONENTS.iter().any(|&mt| mt_matches(event_mt, mt))
        }
        // N_LEVEL: inelastic scattering levels, 50..=N_NC
        4 => (50..=91).contains(&event_mt),
        // N_2N to excited states
        16 => (875..=891).contains(&event_mt),
        // N_FISSION
        18 => is_fission(event_mt),
        27 => is_fission(event_mt) || is_disappearance(event_mt),
        // N_DISAPPEAR
        101 => is_disappearance(event_mt),
        // Discrete charged-particle level bands.
        103 => (600..=649).contains(&event_mt),
        104 => (650..=699).contains(&event_mt),
        105 => (700..=749).contains(&event_mt),
        106 => (750..=799).contains(&event_mt),
        107 => (800..=849).contains(&event_mt),
        // Photon: total = coherent + incoherent + pair + photoelectric.
        501 => {
            event_mt == 502
                || event_mt == 504
                || mt_matches(event_mt, 516)
                || mt_matches(event_mt, 522)
        }
        // PAIR_PROD = electron-field + nuclear-field
        516 => event_mt == 515 || event_mt == 517,
        // PHOTOELECTRIC: subshells
        522 => (534..573).contains(&event_mt),
        _ => false,
    }
}

// ── Filters ─────────────────────────────────────────────────────────────────
#[derive(Debug, Clone, PartialEq)]

/// Bin by the **MT number** of the event. `openmc::ReactionFilter`.
///
/// An event may match **several** bins at once when the requested MTs overlap
/// (asking for both 1 and 2, say), which is why upstream scans every bin rather
/// than looking one up. Ported as such: see [`ReactionFilter::matching_bins`].
pub struct ReactionFilter {
    /// Requested MT numbers, one bin each, in order.
    pub bins: Vec<i32>,
}

impl ReactionFilter {
    /// Every bin this event falls into. Upstream pushes one match per bin
    /// (`filter_reaction.cpp:53`), so overlapping MTs each score.
    pub fn matching_bins(&self, event_mt: i32) -> Vec<usize> {
        self.bins
            .iter()
            .enumerate()
            .filter(|(_, &mt)| mt_matches(event_mt, mt))
            .map(|(i, _)| i)
            .collect()
    }
}

impl Filter for ReactionFilter {
    fn n_bins(&self) -> usize {
        self.bins.len()
    }
    /// The single-bin contract returns the **first** matching bin. A tally that
    /// needs the overlapping case must use [`Self::matching_bins`]; this is the
    /// same accommodation the expansion filters already make in this crate.
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        self.matching_bins(ev.event_mt).into_iter().next()
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Bin by the particle's **collision number**. `openmc::CollisionFilter`.
///
/// Upstream requires an **exact** match against the requested numbers
/// (`filter_collision.cpp:45`): a filter asking for `[1, 2, 5]` bins the first,
/// second and fifth collisions and drops every other. It is not a range.
pub struct CollisionFilter {
    pub bins: Vec<u32>,
}

impl Filter for CollisionFilter {
    fn n_bins(&self) -> usize {
        self.bins.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        self.bins.iter().position(|&n| n == ev.n_collision)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Bin by the cell the particle came **from**. `openmc::CellFromFilter`.
pub struct CellFromFilter {
    pub cells: Vec<usize>,
}

impl Filter for CellFromFilter {
    fn n_bins(&self) -> usize {
        self.cells.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        let find = |c: usize| self.cells.iter().position(|&x| x == c);
        // `CellFromFilter::get_all_bins`: any level of `cell_last`. A filter
        // naming two levels of one path scores the deepest only (upstream
        // scores both).
        if ev.n_levels_last > 0 {
            return ev.levels_last[..ev.n_levels_last].iter().rev().find_map(|&c| find(c));
        }
        ev.cell_from.and_then(find)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Bin by the cell the particle was **born** in. `openmc::CellBornFilter`.
pub struct CellBornFilter {
    pub cells: Vec<usize>,
}

impl Filter for CellBornFilter {
    fn n_bins(&self) -> usize {
        self.cells.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        ev.cell_born
            .and_then(|c| self.cells.iter().position(|&x| x == c))
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Bin by the material the particle came **from**.
/// `openmc::MaterialFromFilter`.
pub struct MaterialFromFilter {
    pub materials: Vec<usize>,
}

impl Filter for MaterialFromFilter {
    fn n_bins(&self) -> usize {
        self.materials.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        ev.material_from
            .and_then(|m| self.materials.iter().position(|&x| x == m))
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Bin by the particle's **weight**. `openmc::WeightFilter`.
///
/// Only meaningful once variance reduction exists (#258) — in analog transport
/// every weight is exactly 1 and every event lands in whichever bin contains 1.
/// Ported now so the filter is not the thing blocking that work.
///
/// `bins` are ascending edges; a weight outside `[first, last]` is unbinned.
pub struct WeightFilter {
    pub bins: Vec<f64>,
}

impl Filter for WeightFilter {
    fn n_bins(&self) -> usize {
        self.bins.len().saturating_sub(1)
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        let w = ev.weight;
        if self.bins.len() < 2 || w < self.bins[0] || w > self.bins[self.bins.len() - 1] {
            return None;
        }
        let mut lo = 0usize;
        let mut hi = self.bins.len() - 1;
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if self.bins[mid] <= w {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some(lo)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// Bin by the cosine between the particle direction and the **surface normal**
/// at a surface crossing. `openmc::MuSurfaceFilter`.
///
/// # How this differs from `MuFilter`, which this crate already has
///
/// `MuFilter` bins a **scattering** cosine — the change of direction at a
/// collision. This bins the angle of incidence **on a surface**, which is a
/// different quantity measured at a different event. Conflating them would
/// silently tally scattering angles into a surface-current tally.
///
/// Upstream flips the normal when the particle crosses the surface from the
/// negative side (`p.surface() < 0`, `filter_musurface.cpp:20`) so `mu` is
/// always measured against the normal the particle actually sees, and clamps
/// `|mu| > 1` to `+/-1` against round-off.
pub struct MuSurfaceFilter {
    /// Ascending cosine edges, normally spanning `[-1, 1]`.
    pub bins: Vec<f64>,
}

impl Filter for MuSurfaceFilter {
    fn n_bins(&self) -> usize {
        self.bins.len().saturating_sub(1)
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        if ev.surface_idx == usize::MAX {
            return None; // not a surface-crossing event
        }
        let mu = ev.surface_mu.clamp(-1.0, 1.0);
        if self.bins.len() < 2 || mu < self.bins[0] || mu > self.bins[self.bins.len() - 1] {
            return None;
        }
        let mut lo = 0usize;
        let mut hi = self.bins.len() - 1;
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if self.bins[mid] <= mu {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some(lo)
    }
}
#[derive(Debug, Clone, PartialEq)]

/// **Arbitrary response function of energy** — the ICRP flux-to-dose filter.
/// `openmc::EnergyFunctionFilter`.
///
/// One bin, whose **weight** is `y(E)` interpolated at the event's incoming
/// energy. Events outside `[energy.first(), energy.last()]` are dropped
/// entirely rather than clamped (`filter_energyfunc.cpp:96`) — extrapolating a
/// dose-response curve past its tabulated range is not a thing upstream will
/// do, and neither does this.
///
/// This is the filter the dose end of the #226 source-term chain needs.
///
/// Upstream's interpolation laws ([`Interpolation`]), lin-lin by default.
pub struct EnergyFunctionFilter {
    energy: Vec<f64>,
    y: Vec<f64>,
    interpolation: Interpolation,
}

/// `openmc::Interpolation` as an energy-function filter takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Interpolation {
    /// `"histogram"`.
    Histogram,
    /// `"linear-linear"`.
    #[default]
    LinLin,
    /// `"linear-log"`: linear in y, logarithmic in energy.
    LinLog,
    /// `"log-linear"`.
    LogLin,
    /// `"log-log"`.
    LogLog,
    /// `"quadratic"` (three-point Lagrange).
    Quadratic,
    /// `"cubic"` (four-point Lagrange).
    Cubic,
}

impl EnergyFunctionFilter {
    /// Build from an ascending energy grid and its response values.
    ///
    /// # Errors
    ///
    /// Grids of different lengths, fewer than two points, or a non-ascending
    /// energy grid.
    pub fn new(energy: Vec<f64>, y: Vec<f64>) -> Result<Self, String> {
        if energy.len() != y.len() {
            return Err(format!(
                "energy has {} points and y has {}",
                energy.len(),
                y.len()
            ));
        }
        if energy.len() < 2 {
            return Err("an energy-function filter needs at least two points".to_string());
        }
        if energy.windows(2).any(|w| w[1] <= w[0]) {
            return Err("the energy grid must be strictly ascending".to_string());
        }
        Ok(Self { energy, y, interpolation: Interpolation::LinLin })
    }

    /// The same filter with another interpolation law
    /// (`set_interpolation`).
    ///
    /// # Errors
    /// Too few points for a quadratic or cubic law.
    pub fn with_interpolation(mut self, interpolation: Interpolation) -> Result<Self, String> {
        let needed = match interpolation {
            Interpolation::Quadratic => 3,
            Interpolation::Cubic => 4,
            _ => 2,
        };
        if self.energy.len() < needed {
            return Err(format!("this interpolation needs at least {needed} points"));
        }
        self.interpolation = interpolation;
        Ok(self)
    }

    /// The interpolated response at `e`, or `None` outside the grid
    /// (`interpolate`, `include/openmc/interpolate.h`).
    pub fn response(&self, e: f64) -> Option<f64> {
        let (xs, ys) = (&self.energy, &self.y);
        let n = xs.len();
        if e < xs[0] || e > xs[n - 1] {
            return None;
        }
        // `lower_bound_index`: one before the first point not below `e`.
        let mut idx = xs.partition_point(|x| *x < e).saturating_sub(1).min(n - 2);
        let line = |i: usize, f: f64| ys[i] + f * (ys[i + 1] - ys[i]);
        let logs = |i: usize| (e / xs[i]).r_ln() / (xs[i + 1] / xs[i]).r_ln();
        let lagrange = |first: usize, order: usize| {
            (0..=order).fold(0.0, |sum, i| {
                let (mut numerator, mut denominator) = (1.0, 1.0);
                for j in (0..=order).filter(|&j| j != i) {
                    numerator *= e - xs[first + j];
                    denominator *= xs[first + i] - xs[first + j];
                }
                sum + (numerator / denominator) * ys[first + i]
            })
        };
        Some(match self.interpolation {
            Interpolation::Histogram => ys[idx],
            Interpolation::LinLin => ys[idx] + (e - xs[idx]) / (xs[idx + 1] - xs[idx]) * (ys[idx + 1] - ys[idx]),
            Interpolation::LinLog => line(idx, logs(idx)),
            Interpolation::LogLin => {
                ys[idx] * ((e - xs[idx]) / (xs[idx + 1] - xs[idx]) * (ys[idx + 1] / ys[idx]).r_ln()).r_exp()
            }
            Interpolation::LogLog => ys[idx] * (logs(idx) * (ys[idx + 1] / ys[idx]).r_ln()).r_exp(),
            Interpolation::Quadratic => {
                if idx == n - 2 && idx > 0 {
                    idx -= 1;
                }
                lagrange(idx, 2)
            }
            Interpolation::Cubic => {
                idx = idx.saturating_sub(1);
                if idx + 3 == n {
                    idx -= 1;
                }
                lagrange(idx, 3)
            }
        })
    }
}

impl Filter for EnergyFunctionFilter {
    fn n_bins(&self) -> usize {
        1
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        self.response(ev.energy).map(|_| 0)
    }
    /// One bin carrying the interpolated response as its weight. The crate's
    /// `expansion_moments` contract is a weight per bin, so a single-bin filter
    /// returns a one-element vector.
    fn expansion_moments(&self, ev: &FilterEvent) -> Option<Vec<f64>> {
        self.response(ev.energy).map(|w| vec![w])
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// GitHub #261, second batch
// ═══════════════════════════════════════════════════════════════════════════

use crate::particle::particle::ParticleType;
use crate::tally::mesh::MeshKind;

/// **Legendre moment filter** — `LegendreFilter`
/// (`src/tallies/filter_legendre.cpp`) at OpenMC `afa7a14`.
///
/// Deposits into **every** moment bin at once with weight `P_n(mu)`, where
/// `mu` is the scattering cosine. It is a functional expansion, not a binning:
/// see [`crate::tally::filter::FilterKind::is_expansion`].
///
/// # What it is for
///
/// This is the tally that MGXS generation is built on. `Sigma_s,l,g->g'` is
/// the `l`-th Legendre moment of the scattering kernel, and this filter
/// crossed with an [`crate::tally::filter::EnergyFilter`] and an
/// [`crate::tally::filter::EnergyOutFilter`] is ~~exactly how it is measured~~
/// **CORRECTED 2026-11-19** (gh:#676): how it WILL be measured. ~~Today that
/// combination scores exactly zero~~ **CORRECTED 2026-11-20** (gh:#676): the
/// scatter matrix (`score_scatter_matrix_mu`) sets `FilterEvent::mu` and deposits
/// `w * P_l(mu)` into every moment bin, so `[Energy, EnergyOut, Legendre]` on a
/// `NuScatter` score measures the P_l matrix (test
/// `the_scatter_matrix_expands_in_legendre_moments_of_the_lab_cosine`). On any
/// other tally the filter has no scoring path and `Tally::validate` refuses it. Without it a generated library can only ever be P0 — which is the defect
/// GitHub #265 priced at **−4371 pcm** on a leakage-dominated case.
///
/// # Why the weights are NOT `(l + 1/2) P_l`
///
/// `calc_pn_c` (`src/math_functions.cpp`) returns the bare `P_l(mu)`; the
/// `(l + 1/2)` normalisation belongs to *evaluating* an expansion, not to
/// accumulating its moments (see
/// [`crate::physics::scattdata::evaluate_legendre`], which applies it on the
/// way out). Folding it in here would double-apply it and silently rescale
/// every moment above P0 — a mistake that leaves the P0 term looking correct,
/// so a smoke test would not catch it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendreFilter {
    /// Highest moment; produces `order + 1` bins.
    pub order: usize,
}

impl Filter for LegendreFilter {
    fn n_bins(&self) -> usize {
        self.order + 1
    }
    fn get_bin(&self, _ev: &FilterEvent) -> Option<usize> {
        // An expansion filter has no single bin; the scoring path uses
        // `expansion_moments`.
        None
    }
    fn expansion_moments(&self, ev: &FilterEvent) -> Option<Vec<f64>> {
        // `calc_pn_c`: P_0 = 1, P_1 = mu, Bonnet recursion above.
        let mut p = vec![0.0; self.order + 1];
        p[0] = 1.0;
        if self.order >= 1 {
            p[1] = ev.mu;
        }
        for l in 1..self.order {
            let lf = l as f64;
            p[l + 1] = ((2.0 * lf + 1.0) * ev.mu * p[l] - lf * p[l - 1]) / (lf + 1.0);
        }
        Some(p)
    }
}

/// **Born-position mesh filter** — `MeshBornFilter`
/// (`src/tallies/filter_meshborn.cpp`).
///
/// Bins by the mesh element the particle was **born** in, not the one it is
/// in now. That is what separates "flux here" from "flux here *due to a source
/// there*", which is the quantity a source-importance or adjoint-like study
/// needs.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshBornFilter {
    /// The mesh; `n_bins` is its element count.
    pub mesh: MeshKind,
}

impl Filter for MeshBornFilter {
    fn n_bins(&self) -> usize {
        self.mesh.n_bins()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        self.mesh.bin(ev.position_born)
    }
}

/// **Parent-nuclide filter** — `ParentNuclideFilter`
/// (`src/tallies/filter_parent_nuclide.cpp`).
///
/// Bins by which nuclide the particle descends from. An event whose parent is
/// unknown, or is not in the list, matches nothing — it is **not** folded into
/// a catch-all bin, because a decay-source study that silently attributed
/// unknown parents to one nuclide would be reporting a fabricated spectrum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentNuclideFilter {
    /// Nuclide indices, in bin order.
    pub nuclides: Vec<usize>,
}

impl Filter for ParentNuclideFilter {
    fn n_bins(&self) -> usize {
        self.nuclides.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        let parent = ev.parent_nuclide?;
        self.nuclides.iter().position(|&n| n == parent)
    }
}

/// **Cell-instance filter** — `CellInstanceFilter`
/// (`src/tallies/filter_cell_instance.cpp`).
///
/// Bins explicit `(cell, instance)` pairs — the targeted form of a distribcell
/// tally. This is what gives a per-pebble or per-pin result out of a repeated
/// universe.
///
/// Every coordinate level can match, leaf first then root downwards, as
/// `get_all_bins` with `material_cells_only_` off. The per-level instances
/// come from [`Self::tables`]; without them only the leaf matches, on
/// [`FilterEvent::cell_instance`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellInstanceFilter {
    /// `(cell index, instance)` pairs, in bin order.
    pub pairs: Vec<(usize, usize)>,
    /// One offset table per distinct cell in `pairs`, for the transport.
    pub tables: Vec<crate::geometry::distribcell::DistribcellOffsets>,
}

impl CellInstanceFilter {
    /// Every bin the event is in.
    pub fn matching_bins<'a>(&'a self, ev: &'a FilterEvent) -> impl Iterator<Item = usize> + 'a {
        let bin = move |cell: usize, instance: Option<usize>| {
            let i = instance?;
            self.pairs.iter().position(|&(c, n)| c == cell && n == i)
        };
        let at = |l: usize| (ev.level_instances[l] != usize::MAX).then_some(ev.level_instances[l]);
        let leaf_level = (0..ev.n_levels).find(|&l| ev.cell_levels[l] == ev.cell_idx);
        let leaf = bin(ev.cell_idx, leaf_level.and_then(at).or(ev.cell_instance));
        let above = (0..ev.n_levels).filter_map(move |l| {
            let cell = ev.cell_levels[l];
            if cell == ev.cell_idx {
                return None;
            }
            bin(cell, at(l))
        });
        leaf.into_iter().chain(above)
    }
}

impl Filter for CellInstanceFilter {
    fn n_bins(&self) -> usize {
        self.pairs.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        self.matching_bins(ev).next()
    }
}

/// **Mesh-and-material filter** — `MeshMaterialFilter`
/// (`src/tallies/filter_meshmaterial.cpp`).
///
/// Bins `(mesh element, material)` pairs, for a homogenised-region tally where
/// one mesh cell contains more than one material and the split matters.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshMaterialFilter {
    /// The mesh.
    pub mesh: MeshKind,
    /// `(element, material)` pairs, in bin order.
    pub pairs: Vec<(usize, usize)>,
}

impl Filter for MeshMaterialFilter {
    fn n_bins(&self) -> usize {
        self.pairs.len()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        let element = self.mesh.bin(ev.position)?;
        self.pairs
            .iter()
            .position(|&(e, m)| e == element && m == ev.material_idx)
    }
}

/// **Particle-production filter** — `ParticleProductionFilter`
/// (`src/tallies/filter_particle_production.cpp`).
///
/// Scores the **secondaries a collision produced**, by particle type and
/// optionally by their birth energy, each at its own weight. So unlike every
/// other filter here it can match an event **more than once**, which is why it
/// reports [`Self::matches`] rather than a single bin.
///
/// With `energy_bins` empty there is one bin per particle type; otherwise
/// `particle_index * n_energy + energy_index`, matching upstream's layout.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleProductionFilter {
    /// Particle types, in bin order.
    pub particles: Vec<ParticleType>,
    /// Ascending energy bounds \[eV\], or empty for no energy resolution.
    pub energy_bins: Vec<f64>,
}

impl ParticleProductionFilter {
    /// Number of energy bins (1 when unresolved).
    fn n_energy(&self) -> usize {
        if self.energy_bins.len() < 2 {
            1
        } else {
            self.energy_bins.len() - 1
        }
    }

    /// Every `(bin, weight)` this event produces — possibly none, possibly
    /// several.
    pub fn matches(&self, ev: &FilterEvent) -> Vec<(usize, f64)> {
        let mut out = Vec::new();
        for s in &ev.secondaries {
            let Some(pi) = self.particles.iter().position(|&p| p == s.particle) else {
                continue;
            };
            if self.energy_bins.len() < 2 {
                out.push((pi, s.weight));
                continue;
            }
            if s.energy < self.energy_bins[0] || s.energy > *self.energy_bins.last().unwrap() {
                continue;
            }
            // `lower_bound_index` (gh:#687): an edge belongs to the lower bin.
            let ei = crate::tally::filter::lower_bound_index(&self.energy_bins, s.energy)
                .min(self.n_energy() - 1);
            out.push((pi * self.n_energy() + ei, s.weight));
        }
        out
    }
}

impl Filter for ParticleProductionFilter {
    fn n_bins(&self) -> usize {
        self.particles.len() * self.n_energy()
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        // A single-bin answer is genuinely wrong for this filter when a
        // collision produced several secondaries. The first match is returned
        // so a caller using the common `get_bin` path is not silently given
        // nothing, but `matches` is the correct entry point and the doc says
        // so rather than leaving the partial answer to be discovered.
        self.matches(ev).first().map(|&(b, _)| b)
    }
}

/// **Mesh-surface (current) filter** — `MeshSurfaceFilter`
/// (`src/tallies/filter_meshsurface.cpp`).
///
/// Bins the **faces** a track crosses rather than the elements it passes
/// through, giving a current rather than a flux. That is the quantity a
/// CMFD-style acceleration or a nodal coupling needs, and it is not
/// recoverable from a flux tally.
///
/// One event can cross many faces, so like
/// [`ParticleProductionFilter`] this filter reports [`Self::matches`] rather
/// than a single bin; `get_bin` returns only the first crossing and its doc
/// says so instead of leaving the partial answer to be found later.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshSurfaceFilter {
    /// The mesh whose faces are binned: any of the four structured kinds.
    /// ~~Only [`MeshKind::Regular`] is supported~~ **CHANGED 2026-11-22
    /// (gh:#1712):** rectilinear, cylindrical and spherical meshes are walked
    /// by the same port of `raytrace_mesh`
    /// ([`MeshKindExt::surface_bins_crossed_openmc`]). [`Self::new`] still
    /// refuses an unstructured mesh, as upstream does, rather than returning an
    /// empty bin list that reads as "this track crossed nothing". The field
    /// was a `RegularMesh` before gh:#1712.
    ///
    /// [`MeshKindExt::surface_bins_crossed_openmc`]: crate::tally::mesh::MeshKindExt::surface_bins_crossed_openmc
    pub mesh: MeshKind,
    /// Which raytrace bins the faces (gh:#1715). The default,
    /// [`MeshSurfaceRaytrace::Corrected`], fixes three upstream defects on
    /// curvilinear meshes; [`Self::with_openmc_raytrace`] selects the port, for
    /// code-to-code comparison with OpenMC. The two are identical on regular
    /// and rectilinear meshes.
    ///
    /// [`MeshSurfaceRaytrace::Corrected`]: crate::tally::mesh::MeshSurfaceRaytrace::Corrected
    pub raytrace: crate::tally::mesh::MeshSurfaceRaytrace,
    /// OpenMC's `n_dimension_`: the axes that have faces (3 unless
    /// [`Self::with_dimensions`]). A 1-D or 2-D mesh has `4 n_dim` surface
    /// bins per element; its other axes must reach past the geometry.
    pub dimensions: usize,
}

impl MeshSurfaceFilter {
    /// Build from a mesh.
    ///
    /// # Errors
    ///
    /// An unstructured mesh (upstream `fatal_error`s: "Unstructured mesh
    /// surface tallies are not implemented", `src/mesh.cpp:1087`), or a
    /// rectilinear / cylindrical / spherical mesh with an axis of fewer than two
    /// grid points (upstream `set_grid` refuses those).
    pub fn new(mesh: MeshKind) -> Result<Self, String> {
        let axes_ok = |g: [usize; 3]| g.iter().all(|&n| n >= 1);
        match &mesh {
            MeshKind::Regular(_) => Ok(Self { mesh, raytrace: Default::default(), dimensions: 3 }),
            MeshKind::Rectilinear(m) if axes_ok(m.dimension()) => Ok(Self { mesh, raytrace: Default::default(), dimensions: 3 }),
            MeshKind::Cylindrical(m) if axes_ok(m.dimension()) => Ok(Self { mesh, raytrace: Default::default(), dimensions: 3 }),
            MeshKind::Spherical(m) if axes_ok(m.dimension()) => Ok(Self { mesh, raytrace: Default::default(), dimensions: 3 }),
            MeshKind::Unstructured(_) => Err("mesh-surface currents are not implemented on an \
                 unstructured mesh (upstream fatal_errors too); returning no crossings \
                 would read as a track that crossed nothing"
                .into()),
            _ => Err("mesh-surface currents need at least two grid points on every axis".into()),
        }
    }

    /// Every surface bin the track `ev.position_last -> ev.position` (direction
    /// `ev.direction`) crosses, in order of travel, by the port of upstream's
    /// `raytrace_mesh` ([`MeshKindExt::surface_bins_crossed_openmc`]).
    /// ~~By the re-derivation `surface_bins_crossed`~~ **CHANGED 2026-11-22
    /// (gh:#1709):** that counted crossings on the open interval and broke
    /// ties at a track end differently from upstream.
    ///
    /// [`MeshKindExt::surface_bins_crossed_openmc`]: crate::tally::mesh::MeshKindExt::surface_bins_crossed_openmc
    ///
    /// **CHANGED 2026-11-23 (gh:#1715):** by [`Self::raytrace`], the corrected
    /// route by default; the port is [`Self::with_openmc_raytrace`].
    pub fn matches(&self, ev: &FilterEvent) -> Vec<usize> {
        crate::tally::mesh::mesh_surface_bins_crossed(
            &self.mesh,
            ev.position_last,
            ev.position,
            ev.direction,
            self.raytrace,
        )
        .unwrap_or_default()
        .into_iter()
        // 12 faces an element from the 3-D walk; a padded axis is never
        // crossed, so only the stride differs.
        .map(|b| b / 12 * 4 * self.dimensions + b % 12)
        .collect()
    }

    /// The first `n` axes (1 to 3) are the mesh's own.
    #[must_use]
    pub fn with_dimensions(mut self, n: usize) -> Self {
        self.dimensions = n.clamp(1, 3);
        self
    }

    /// The same filter binned by the port of upstream's `raytrace_mesh`,
    /// defects included (gh:#1712 findings A, B, C): for code-to-code
    /// comparison with OpenMC (gh:#1715).
    #[must_use]
    #[deprecated(note = "deprecated 2026-11-23 (gh:#1715, maintainer): the port of OpenMC's raytrace_mesh carries three upstream defects; use the corrected route (MeshSurfaceFilter::new, or mesh_surface_bins_crossed with MeshSurfaceRaytrace::Corrected). Kept only as the OpenMC code-to-code oracle.")]
    pub fn with_openmc_raytrace(mut self) -> Self {
        // The oracle route, kept by name.
        #[allow(deprecated)]
        let port = crate::tally::mesh::MeshSurfaceRaytrace::OpenMc;
        self.raytrace = port;
        self
    }
}

impl Filter for MeshSurfaceFilter {
    fn n_bins(&self) -> usize {
        self.mesh.n_surface_bins().unwrap_or(0) / 12 * 4 * self.dimensions
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        // Genuinely partial when a track crosses several faces. `matches` is
        // the correct entry point.
        self.matches(ev).first().copied()
    }
}

/// **Distribcell filter** — one bin per instance of a repeated cell.
/// `DistribcellFilter` (`src/tallies/filter_distribcell.cpp`).
///
/// A cell defined once inside a universe that a lattice repeats 400 times is
/// one cell and 400 instances; a [`CellFilter`] bins all 400 together and this
/// gives 400 bins. See [`crate::geometry::distribcell`] for how the instance
/// index is formed.
///
/// # The instance must be supplied by the transport
///
/// This filter reads [`FilterEvent::cell_instance`], which the transport sets
/// from [`crate::geometry::distribcell::DistribcellOffsets::instance_of`]. An
/// event with no instance matches **nothing** rather than bin 0 — binning an
/// unknown instance into the first bin would put every un-instanced event on
/// one pebble.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DistribcellFilter {
    /// The repeated cell.
    pub cell_idx: usize,
    /// How many instances it has — from `DistribcellOffsets::n_instances`.
    pub n_instances: usize,
}

impl Filter for DistribcellFilter {
    fn n_bins(&self) -> usize {
        self.n_instances
    }
    fn get_bin(&self, ev: &FilterEvent) -> Option<usize> {
        // The target may be any level of the path, as OpenMC's
        // `DistribcellFilter` walks them all (gh:#2201).
        if ev.cell_idx != self.cell_idx && !(0..ev.n_levels).any(|l| ev.cell_levels[l] == self.cell_idx) {
            return None;
        }
        let i = ev.cell_instance?;
        (i < self.n_instances).then_some(i)
    }
}
