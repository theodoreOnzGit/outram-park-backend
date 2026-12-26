//! k-eigenvalue power iteration over **general CSG geometry** with surface
//! tracking and boundary conditions.
//!
//! This generalises [`crate::physics::keff::run_keff`] (which hard-codes a single
//! bare sphere) to any [`Geometry`]: an arbitrary set of CSG cells, nested
//! universes and rectangular lattices, with per-surface vacuum / reflective
//! boundary conditions. It is the assembly point for the `pincell` and
//! `rectangular-lattice` verification cases (beads op-6tz.8 / op-6tz.10), built
//! on the geometry navigation of [`Geometry::locate`] and
//! [`Geometry::distance_to_boundary`] (op-6tz.7).
//!
//! # Transport algorithm (surface tracking)
//!
//! Ported in structure from OpenMC `transport_history_based` /
//! `distance_to_boundary` (`src/physics.cpp`, `src/geometry.cpp`). For each
//! history the loop is:
//!
//! 1. [`Geometry::locate`] the particle → leaf material and coordinate chain.
//! 2. Sample distance to collision `d_col = −ln ξ / Σ_t(E)` (∞ in void).
//! 3. [`Geometry::distance_to_boundary`] → nearest surface/lattice crossing `d_b`.
//! 4. If a tally is attached, deposit the **track-length** flux/reaction-rate
//!    contribution for the segment just streamed (`w·d` per bin, at the segment's
//!    cell + energy) into the current batch's accumulator.
//! 5. If `d_col < d_b`: stream to the collision, sample the reaction (the same
//!    analog reaction partition as `keff.rs`), and bank fission neutrons.
//! 6. Else: stream to the boundary and apply the crossing
//!    ([`Geometry::cross_surface`]): reflect off a reflective surface, die at a
//!    vacuum surface, otherwise pass through and re-locate.
//!
//! Fission neutrons feed the next generation's source bank; the generation
//! eigenvalue is `k = (Σ ν̄ over fissions) / n_particles`, averaged over the
//! active generations exactly as in `keff.rs`.
//!
//! # Fidelity
//!
//! ~~Analog transport (weight 1, no implicit capture or variance reduction)~~
//! **CORRECTED 2026-09-22 (gh:#258)** — analog is the DEFAULT, not the only
//! option: `KeffSettings::variance_reduction` enables survival biasing,
//! Russian roulette and mesh weight windows. Left alone it is analog and
//! **bit-identical** to the pre-#258 build, pinned by
//! `tests/variance_reduction_is_bit_identical_when_analog.rs`. Same
//! collision physics and data tiers as [`crate::physics::keff`]. Tallies use the
//! **track-length estimator**: each streamed segment of length `d` deposits `w·d`
//! (flux) and `w·d·Σ_x` (reaction rates) into its cell × energy bin, accumulated
//! per generation and flushed as one realization per active batch (see
//! [`crate::tally::scoring::score_track_length`] / `flush_batch`). ~~The
//! collision estimator ([`crate::tally::scoring::score_collision`]) remains
//! available as an alternative.~~ **CORRECTED 2026-11-19** (gh:#693, #679):
//! `score_collision` has no caller here and accumulates one realization per
//! collision, so it is not a batch-statistics alternative. **Inside a delta-tracked region** there is no
//! track length; the tally is scored at points by
//! [`crate::tally::scoring::score_collision_point`], by default at every
//! tentative collision with `w/Σ_maj` ([`DeltaTallyEstimator`], gh:#598).
//!
//! **S(α,β) thermal scattering (bead op-6tz.12).** A moderator nuclide carrying a
//! [`crate::material::thermal::ThermalScattering`] table (attached via
//! [`Nuclide::with_thermal_scattering`]) now thermalizes correctly: below the
//! table's cutoff (~~4 eV~~ **CORRECTED 2026-10-18:** the table's own last
//! energy, 10 eV for ENDF/B-VIII.0 H-in-H₂O since gh:#459; checked on the
//! ACE tables our port writes, 10 eV for water and 4.9 eV for graphite) the scatter branch samples the bound-atom S(α,β) law
//! ([`Nuclide::sample_thermal`]) — lab-frame outgoing energy and cosine, with the
//! up-scatter that builds a Maxwellian — instead of the free-gas elastic kernel.
//! Nuclides without a table (fuel, O, clad) stay free-gas/CE. This makes a
//! *thermal* LWR pin-cell tractable; see the `pincell` verification test.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::tally::differential::FluxDerivs;
use crate::tally::scoring::score_collision_point_hist;
use crate::tally::tally::TallyEstimator;
use crate::tally::scoring::{ScorePoint, SegmentPoint};
use crate::geometry::cell::{SurfaceToken, TrackingMethod};
use crate::physics::delta_tracking::handoff::{
    fly_delta_region, score_real_collision, FlightStart, RegionFlightEnd,
};
use crate::physics::delta_tracking::Majorant;
/// Re-exported from [`crate::physics::delta_tracking`], where it now lives
/// (gh:#599); this path is kept for every existing caller.
pub use crate::physics::delta_tracking::DeltaTallyEstimator;
use crate::geometry::crossing::GeometryExt;
use crate::tally::mesh::RegularMeshExt;

use crate::geometry::geometry::{Crossing, Geometry, GeometryPath};
use crate::geometry::position::{stream, Direction, Position};
use crate::material::material::Material;
use crate::material::nuclide::library_energy_max_ev;
use crate::material::nuclide::{Inelastic, Nuclide, YieldOutcome};
use crate::physics::compute::ThreadCount;
use crate::physics::keff::{KeffResult, KeffSettings};
use crate::geometry::distribcell::DistribcellOffsets;
use crate::geometry::surface::BoundaryType;
use crate::physics::track_output::{TrackEvent, TrackRecorder, TrackState};
use crate::physics::tracking_trace::{no_trace, TraceEvent};
use crate::source::extra::{SurfaceCrossing, SurfaceSource};
use crate::physics::weight_windows::{apply as apply_window, WindowOutcome, WindowState};
use crate::physics::variance_reduction::{
    russian_roulette, survival_bias_absorption, VarianceReduction,
};
use crate::rng::lcg::{future_seed, prn};
use crate::rng::openmc_seeding::{comb_resample_openmc, OpenMcRunLayout};
use crate::tally::history_events::{score_crossing, score_mesh_surface_segment, EventHistory, SurfaceEvent};
use crate::tally::scoring::{
    flush_batch, flush_bins, score_fission_birth_hist, score_scatter_matrix_full, ScatterEmission,
    nuclide_bins, score_track_length_hist,
};
use crate::tally::tally::{Tally, TallyBin};
use crate::mathf::RealMath;

/// How the initial fission source is seeded spatially — a box the sampler
/// rejects into the fissile region of the geometry.
///
/// The transport itself needs no source region (fission sites regenerate it);
/// this only bootstraps generation 0. Points are drawn uniformly in the box and
/// kept only if they land in a cell whose material can fission.
#[derive(Debug, Clone, Copy)]
pub struct SourceBox {
    /// Lower corner \[cm\].
    pub lower: Position,
    /// Upper corner \[cm\].
    pub upper: Position,
}

/// A fission-source neutron awaiting transport in the next generation. Also the
/// unit of work for [`crate::physics::fixed_source`], which reuses
/// [`transport_history_vr`].
#[derive(Clone, Copy)]
pub(crate) struct Site {
    pub(crate) r: Position,
    pub(crate) u: Direction,
    pub(crate) e: f64,
    /// **Delayed-neutron precursor group this neutron was born from** (gh:#262),
    /// 0-based, or `None` for a prompt neutron.
    ///
    /// Carried on the site rather than recomputed because it is a property of
    /// the *birth*, and the thing that needs it — a `DelayedGroupFilter` tally,
    /// or IFP's lineage — reads it a generation later when the sampling context
    /// is long gone.
    ///
    /// A secondary that is not a fission neutron (a scatter product, an (n,2n)
    /// partner, a weight-window split daughter) **inherits** its parent's value:
    /// it is the same chain of descent, and the quantity is "which precursor did
    /// this lineage come from", not "was this particular emission delayed".
    pub(crate) delayed_group: Option<usize>,
    /// **The parent's lifetime at the fission that banked this site** \[s\]:
    /// the particle clock of the neutron that fissioned, read at the
    /// fission (gh #940). `0.0` for a source neutron, which has no parent.
    ///
    /// Only IFP's generation time reads it (OpenMC's `p.lifetime()` pushed
    /// onto the lineage by `ifp()`, `src/ifp.cpp:24`). Recording it draws no
    /// random number, so every eigenvalue is unchanged.
    pub(crate) parent_lifetime_s: f64,
    /// Time the neutron is born \[s\]: the fissioning particle's time, plus
    /// the precursor's decay time for a delayed neutron, as OpenMC's
    /// `SourceSite::time` (gh:#2201). `0.0` for a source neutron. Secondaries
    /// carry their clock on the history stack instead.
    pub(crate) time: f64,
    /// Statistical weight the neutron is born with: `1.0`, or `1 / ufs_weight` for a
    /// fission site banked under uniform fission site weighting (gh:#692;
    /// OpenMC `create_fission_sites`, `site.wgt = 1. / weight`).
    pub(crate) wgt: f64,
    /// The IFP ancestor this neutron's fissions score against: delayed group
    /// (0 prompt) and lifetime \[s\] of the oldest entry of a full lineage
    /// (gh:#2201). Set on a source site by the driver; `None` otherwise.
    pub(crate) ifp_ancestor: Option<(usize, f64)>,
    /// Weight-window anchors a banked secondary inherits from its parent
    /// (`SourceSite::wgt_born`, `wgt_ww_born`, `n_split`); `None` for a source
    /// or fission site, which starts from its own weight.
    pub(crate) born: Option<WindowState>,
}

/// Flight time over `d` cm at energy `e` eV \[s\].
///
/// `d / v(E)` with `v` from [`crate::tally::scoring::neutron_speed_cm_per_s`] —
/// the same helper the `InverseVelocity` score uses, so a time filter and a
/// `1/v` tally cannot disagree about the speed. Relativistic, as OpenMC
/// (~~non-relativistic~~ until 2026-12-24, gh:#2201).
///
/// Returns `0.0` at zero or negative energy rather than dividing by zero. A
/// particle at `E = 0` has no speed, so no time can elapse for it; the
/// alternative is an infinity that propagates into every downstream bin.
#[inline]
pub(crate) fn flight_time(d: f64, e: f64) -> f64 {
    let v = crate::tally::scoring::neutron_speed_cm_per_s(e);
    if v > 0.0 {
        d / v
    } else {
        0.0
    }
}

/// The UFS weight at `r` for this generation (`ufs_get_weight`), `1.0` when UFS is
/// off, or when `r` is outside the mesh (no biasing there; upstream raises).
#[inline]
pub(crate) fn ufs_weight(vr: &VarianceReduction, r: Position) -> f64 {
    match &vr.ufs_weights {
        Some(u) => u.weight_at(r).unwrap_or(1.0),
        None => 1.0,
    }
}

/// How far the URR stream advances when a particle's energy has changed. Under
/// OpenMC seeding, the S(a,b) bound copies appended by `assign_material_sab`
/// are left out, so it equals OpenMC's `data::nuclides.size()`.
fn urr_advance_count(nuclides: &[Nuclide], openmc: bool) -> u64 {
    if openmc {
        nuclides.iter().filter(|n| !n.is_bound_copy()).count().max(1) as u64
    } else {
        nuclides.len() as u64
    }
}

/// The run's variance reduction **for one generation**: OpenMC's
/// `ufs_count_sites` (`src/eigenvalue.cpp`), called at the start of each
/// generation when [`VarianceReduction::ufs_mesh`] is set (gh:#692). Without
/// UFS it is a plain clone and `source` is untouched.
///
/// As upstream (gh:#2201): the run's first generation takes the source as
/// already even, so nothing is biased; later ones count the source into the
/// mesh and rescale its weights to total `n_particles`. ~~Every generation was
/// counted, the first included, and no weight rescaled~~ until 2026-12-24.
pub(crate) fn vr_for_generation(
    vr: &VarianceReduction,
    source: &mut [Site],
    n_particles: usize,
    first: bool,
) -> VarianceReduction {
    let mut out = vr.clone();
    if let Some(mesh) = &vr.ufs_mesh {
        out.ufs_weights = if first {
            Some(alloc::sync::Arc::new(crate::physics::ufs::UfsWeights::uniform(mesh.clone())))
        } else {
            let sites: Vec<(Position, f64)> = source.iter().map(|s| (s.r, s.wgt)).collect();
            match crate::physics::ufs::UfsWeights::from_bank_with_total(mesh.clone(), &sites) {
                Ok((weights, total)) => {
                    let scale = n_particles as f64 / total;
                    for site in source.iter_mut() {
                        site.wgt *= scale;
                    }
                    Some(alloc::sync::Arc::new(weights))
                }
                Err(_) => None,
            }
        };
    }
    out
}

impl Site {
    /// A source/fission neutron at position `r`, direction `u`, energy `e` \[eV\].
    pub(crate) fn new(r: Position, u: Direction, e: f64) -> Site {
        Site {
            r,
            u,
            e,
            delayed_group: None,
            parent_lifetime_s: 0.0,
            time: 0.0,
            wgt: 1.0,
            ifp_ancestor: None,
            born: None,
        }
    }

    /// A fission neutron born from precursor group `g` (`None` = prompt).
    pub(crate) fn new_from_fission(
        r: Position,
        u: Direction,
        e: f64,
        delayed_group: Option<usize>,
    ) -> Site {
        Site {
            r,
            u,
            e,
            delayed_group,
            parent_lifetime_s: 0.0,
            time: 0.0,
            wgt: 1.0,
            ifp_ancestor: None,
            born: None,
        }
    }
}

/// Per-history stride \[RNG draws\] reserved for each history's independent
/// sub-stream in the multi-thread backend — [`crate::rng::lcg::DEFAULT_STRIDE`]
/// (152 917), the same per-particle stride OpenMC reserves (`src/random_lcg.cpp`
/// `init_seed`). Far more draws than any single history consumes, so adjacent
/// histories' streams never overlap.
const HIST_STRIDE: u64 = crate::rng::lcg::DEFAULT_STRIDE;

/// Per-generation stride \[RNG draws\] reserved for each generation in the
/// multi-thread backend — `2^40`, chosen far larger than
/// `n_particles * HIST_STRIDE` for any realistic `n_particles`, so no
/// generation's sub-streams overlap the next generation's.
const GEN_STRIDE: u64 = 1 << 40;

/// The fission bank was empty before the requested generations completed
/// (GitHub #467): OpenMC's `fatal_error("No fission sites banked ...")` in
/// `synchronize_bank` (`src/eigenvalue.cpp:122`).
#[derive(Debug, Clone)]
pub struct EmptyFissionBank {
    /// Generations that completed before the bank (or the initial source)
    /// was empty.
    pub generations_completed: usize,
    /// Generations asked for, `n_inactive + n_active`.
    pub generations_requested: usize,
    /// The run as far as it got, for diagnosis. Its `k_mean` is NOT an
    /// eigenvalue: it averages the active generations that ran, or is 0 when
    /// none did.
    pub partial: KeffResult,
    /// `Some((lost, simulated))` when the run was refused for exceeding the
    /// lost-particle limit (gh:#699) rather than for an empty bank; `None` for
    /// an empty bank. One error type so the `outrammc::Model::run*` signatures and
    /// their callers are unchanged.
    pub lost_particles: Option<(u64, u64)>,
}

impl core::fmt::Display for EmptyFissionBank {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if let Some((lost, simulated)) = self.lost_particles {
            return write!(
                f,
                "Maximum number of lost particles has been reached: {lost} of {simulated} \
                 histories were lost (OpenMC aborts here, Particle::mark_as_lost, \
                 src/particle.cpp:866-889; GitHub #699). A geometry defect (overlap, gap, \
                 coincident surfaces) loses histories and biases k low; fix the model, or \
                 raise KeffSettings::max_lost_particles to tolerate it explicitly."
            );
        }
        write!(
            f,
            "No fission sites banked: the fission bank was empty after {} of {} \
             generations (OpenMC aborts here, src/eigenvalue.cpp:122; GitHub #467). \
             The system is too subcritical, or too few histories were run, for a \
             power iteration; run more particles per generation.",
            self.generations_completed, self.generations_requested
        )
    }
}

impl core::error::Error for EmptyFissionBank {}

/// The check behind `outrammc::Model::run` and its `_seq` / `_par` / `_hybrid`
/// siblings, on a finished run's result; use it directly on the result of a
/// `_progress` driver.
///
/// A run is an empty-bank failure when
///
/// * it stopped before `n_inactive + n_active` generations without its `k`
///   trigger being met (the drivers `break` on an empty bank), or
/// * it ran all generations but the LAST banked nothing. That generation's
///   `k` is then ~~exactly `0.0` (`production / n_particles` with no site
///   banked)~~ exactly `0.0`, recorded so for a generation that banked
///   nothing even though `k` is a track-length estimate since gh:#2150, where upstream still aborts in that generation's
///   `synchronize_bank`. ~~Not detected~~ **CORRECTED 2026-11-14:** detected
///   here, with `generations_completed` one short of the requested count.
///
/// # Errors
///
/// [`EmptyFissionBank`] as described.
pub fn check_fission_bank_survived(
    settings: &KeffSettings,
    result: KeffResult,
) -> Result<KeffResult, EmptyFissionBank> {
    let requested = settings.n_inactive + settings.n_active;
    let completed = result.k_by_generation.len();
    if completed >= requested {
        if requested > 0 && result.k_by_generation[requested - 1] == 0.0 {
            return Err(EmptyFissionBank {
                generations_completed: requested - 1,
                generations_requested: requested,
                partial: result,
                lost_particles: None,
            });
        }
        return check_lost_particle_limit(settings, result);
    }
    let active_k: Vec<f64> = result
        .k_by_generation
        .iter()
        .skip(settings.n_inactive)
        .copied()
        .collect();
    if keff_trigger_stops(settings, !active_k.is_empty(), &active_k, result.k_combined) {
        return check_lost_particle_limit(settings, result);
    }
    // Stopped early by the lost-particle limit (gh:#699), not by an empty bank.
    if lost_limit_hit(settings, result.lost_locate, (settings.n_particles as u64) * (completed as u64)) {
        return check_lost_particle_limit(settings, result);
    }
    Err(EmptyFissionBank {
        generations_completed: completed,
        generations_requested: requested,
        partial: result,
        lost_particles: None,
    })
}

/// **Refuse a run that lost too many histories** (gh:#699): OpenMC's
/// `Particle::mark_as_lost` aborts once `n_lost >= max_lost_particles` **and**
/// `n_lost >= rel_max_lost_particles * n_simulated`
/// (`src/particle.cpp:866-889`, defaults 10 and 1e-6, `settings.cpp:105-106`).
/// "Lost" is [`KeffResult::lost_locate`] (a failed `locate` after the `TINY_BIT`
/// retry, or a negative boundary distance). Checked here after the run rather
/// than mid-run, which refuses the same runs without touching the reviewed
/// drivers; `n_simulated` is `n_particles` times the generations that ran.
///
/// # Errors
///
/// [`EmptyFissionBank`] with `lost_particles` set when both limits are met.
pub fn check_lost_particle_limit(
    settings: &KeffSettings,
    result: KeffResult,
) -> Result<KeffResult, EmptyFissionBank> {
    let lost = result.lost_locate;
    let simulated = (settings.n_particles as u64) * (result.k_by_generation.len() as u64);
    if lost_limit_hit(settings, lost, simulated) {
        return Err(EmptyFissionBank {
            generations_completed: result.k_by_generation.len(),
            generations_requested: settings.n_inactive + settings.n_active,
            partial: result,
            lost_particles: Some((lost, simulated)),
        });
    }
    Ok(result)
}

/// OpenMC's lost-particle abort condition (`Particle::mark_as_lost`,
/// `src/particle.cpp:866-889`): `lost >= max_lost_particles` **and**
/// `lost >= rel_max_lost_particles * simulated`. Shared by the post-run check
/// ([`check_lost_particle_limit`]) and the drivers, which stop their generation
/// loop as soon as it holds (gh:#699).
fn lost_limit_hit(settings: &KeffSettings, lost: u64, simulated: u64) -> bool {
    lost >= settings.max_lost_particles
        && (lost as f64) >= settings.rel_max_lost_particles * (simulated as f64)
}

/// **One surface-tracked history, step by step** (gh:#784): the neutron at
/// `r`, `u`, `e` is transported by the same kernel a `outrammc::Model::run`
/// generation uses (analog, at `k = 1`, no tally), and every step is
/// reported to `observe`: each [`Geometry::locate`], each
/// distance-to-boundary query with the collision distance it was compared
/// with and the variate behind it, each surface crossing (reflections
/// included), each collision and what it did. Returns the history's fission
/// production `Σ ν̄`; the fission sites it banks are dropped, since one
/// history has no next generation.
///
/// Built for the rung-5 tutorial demo, which runs the same neutron through
/// [`crate::pebble_beds::keff_delta::trace_delta_history`] beside it. A
/// region of `geom` declaring delta tracking is flown by the hybrid
/// hand-off, whose flights are not reported step by step.
#[allow(clippy::too_many_arguments)]
pub fn trace_csg_history<O: FnMut(TraceEvent)>(
    r: Position,
    u: Direction,
    e: f64,
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    seed: &mut u64,
    mut observe: O,
) -> f64 {
    // Cell temperatures are the default (GitHub #313): see `run_keff_csg_par_progress`.
    let bound = crate::material::cell_temperature::with_cell_temperatures(geom, materials);
    let (geom, materials): (&Geometry, &[Material]) = match &bound {
        Some((g, m)) => (g, m.as_slice()),
        None => (geom, materials),
    };
    let (mut bank, mut batch, mut leak_batch) = (Vec::new(), Vec::new(), Vec::new());
    transport_history_vr(
        Site::new(r, u, e),
        geom,
        materials,
        nuclides,
        &[],
        1.0,
        &mut bank,
        seed,
        None,
        &mut batch,
        &[],
        &mut leak_batch,
        None,
        &VarianceReduction::default(),
        DeltaTallyEstimator::default(),
        None,
        None,
        None,
        1.0,
        &mut observe, false)
    .production
}

/// The power iteration with each generation's histories handed out in
/// chunks to workers that share only messages (gh:#786); bit for bit
/// `outrammc::Model::run` whatever the chunking.
#[path = "transport_csg_distributed.rs"]
pub mod distributed;

/// One finished generation, reported to the `on_generation` callback of
/// `outrammc::Model::run` as the run goes, so a UI can print
/// an `openmc.run()`-style console line while transport continues, as
/// upstream OpenMC prints one per generation (dhoby-ghaut workbench,
/// gh:#579). Purely an observer: the run, its RNG streams and its result are
/// exactly those of the call without a callback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GenerationProgress {
    /// 0-based generation index (inactive generations included).
    pub index: usize,
    /// This generation's k.
    pub k: f64,
    /// Shannon entropy of this generation's source \[bits\], when an entropy
    /// mesh is given.
    pub entropy: Option<f64>,
    /// Whether this generation is an active (tallied) one.
    pub active: bool,
}

/// Scalar, single-thread CSG power iteration — the **trusted, deterministic,
/// bit-reproducible reference** backend ([`ComputeType::CpuSingleThread`]).
///
/// One `f64` RNG stream is threaded sequentially through the whole run (initial
/// source rejection-sampling, every history's transport, every resample), so a
/// fixed [`KeffSettings::seed`] yields the same eigenvalue — and the same tally
/// realizations — bit-for-bit on every machine. `outrammc::Model::run` is
/// acceleration only and is validated against this reference.
///
/// `leak_edges` / `leak_bins`: optional per-energy leakage spectrum. When
/// `leak_bins` is `Some`, every history that escapes the geometry on an active
/// generation deposits its weight into the bin of `leak_edges` matching its
/// escape energy, flushed once per active generation exactly like the tally
/// (one realization per bin). Pass `&[]` / `None` to disable it — the path
/// `outrammc::Model::run` takes.
#[allow(clippy::too_many_arguments)]
/// The source sites of a state point.
fn sites_of(state: &crate::physics::state_point::StatePoint) -> Vec<Site> {
    state
        .source_bank
        .iter()
        .zip(&state.source_weight)
        .zip(&state.source_time)
        .zip(&state.source_delayed_group)
        .map(|(((v, &wgt), &time), &group)| {
            let mut site = Site::new(Position::new(v[0], v[1], v[2]), Direction { u: v[3], v: v[4], w: v[5] }, v[6]);
            site.wgt = wgt;
            site.time = time;
            site.delayed_group = usize::try_from(group - 1).ok();
            site
        })
        .collect()
}

/// The state of a run after `k_by_generation.len()` generations, with `source`
/// already resampled for the next one.
fn state_of(
    settings: &KeffSettings,
    source: &[Site],
    k_by_generation: &[f64],
    openmc_keff: OpenMcKeff,
    tally: Option<&Tally>,
) -> crate::physics::state_point::StatePoint {
    crate::physics::state_point::StatePoint {
        generations_done: k_by_generation.len(),
        n_inactive: settings.n_inactive,
        n_particles: settings.n_particles,
        rng_master_seed: settings.seed,
        k_by_generation: k_by_generation.to_vec(),
        source_bank: source.iter().map(|s| [s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.e]).collect(),
        tallies: tally.into_iter().cloned().collect(),
        source_weight: source.iter().map(|s| s.wgt).collect(),
        source_time: source.iter().map(|s| s.time).collect(),
        source_delayed_group: source.iter().map(|s| s.delayed_group.map_or(0, |g| g as i32 + 1)).collect(),
        keff_sums: crate::physics::state_point::KeffSums(openmc_keff),
    }
}

pub(crate) fn run_keff_csg_seq_progress<G: FnMut(GenerationProgress) + Send>(
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    // Majorants indexed by `TrackingMethod::Delta`; `&[]` for a purely
    // surface-tracked model, which is every model predating bn:op-867c.
    majorants: &[Majorant],
    // Optional mesh for the per-generation Shannon-entropy diagnostic
    // (bn:op-867c.13). `None` skips it at zero cost.
    entropy_mesh: Option<&crate::tally::mesh::RegularMesh>,
    source_box: SourceBox,
    settings: &KeffSettings,
    mut tally: Option<&mut Tally>,
    leak_edges: &[f64],
    mut leak_bins: Option<&mut Vec<TallyBin>>,
    // Further tallies scored on the same events (`Model::run_tallies`).
    mut extra: Option<&mut ExtraScoring>,
    on_generation: &mut G,
) -> KeffResult {
    // Cell temperatures are the default (GitHub #313, 2026-11-14): a material
    // cell whose declared temperature differs from its material's is pointed at
    // a copy of that material at the cell's temperature, as OpenMC's per-cell
    // `sqrtkT`. `Geometry::without_cell_temperatures` is the ablation.
    // The majorants are widened over the rebound copies, so they bound what
    // transport reads (GitHub #1577).
    let bound = crate::material::cell_temperature::with_cell_temperatures_and_majorants(
        geom, materials, nuclides, majorants,
    );
    let (geom, materials, majorants): (&Geometry, &[Material], &[Majorant]) = match &bound {
        Some((g, m, j)) => (g, m.as_slice(), j.as_slice()),
        None => (geom, materials, majorants),
    };
    let mut seed = settings.seed;

    let mut source = initial_source(
        geom, materials, nuclides, source_box, settings, &mut seed,
    );

    // IFP lineage of each source site, when the tally has an IFP score.
    let ifp = tally.as_deref().filter(|t| t.has_ifp_score()).map(|_| crate::physics::ifp::IfpSettings {
        n_generation: settings.ifp_n_generation,
        ..Default::default()
    });
    let mut lineage: Vec<crate::physics::ifp::IfpLineage> = Vec::new();
    let mut next_lineage: Vec<crate::physics::ifp::IfpLineage> = Vec::new();

    let n_gen = settings.n_inactive + settings.n_active;
    let mut k_by_generation = Vec::with_capacity(n_gen);
    let mut k_running = settings.initial_k;
    let mut openmc_keff = OpenMcKeff::default();
    let mut active_k = Vec::with_capacity(settings.n_active);

    // Per-batch (per-generation) track-length accumulator, one slot per tally bin.
    // Track-length scores land here during a generation and are flushed into the
    // tally's persistent bins once per active generation (one MC realization per
    // batch — see `tally::scoring::flush_batch`). Empty when no tally is attached.
    let mut batch: Vec<f64> = match tally.as_deref() {
        Some(t) => vec![0.0; t.n_bins()],
        None => Vec::new(),
    };
    // Per-generation leakage accumulator, one slot per `leak_edges` bin — same
    // batch/flush contract as `batch` above. Empty when leakage is disabled.
    let n_leak = leak_edges.len().saturating_sub(1);
    let mut leak_batch: Vec<f64> = if leak_bins.is_some() {
        vec![0.0; n_leak]
    } else {
        Vec::new()
    };

    // Run-level diagnostics, folded in history by history.
    let mut totals = RunTotals::default();
    let mut entropy: Vec<f64> = Vec::new();

    // Particle tracks (gh:#2201): one writer, this thread.
    let mut track_guard = settings
        .track_log
        .as_ref()
        .map(|log| log.0.write().unwrap_or_else(crate::sync::PoisonError::into_inner));
    let distribcell = crate::geometry::distribcell::offsets_for_tally(geom, tally.as_deref());
    let mut first_gen = 0;
    if let Some(state) = settings.restart.as_deref() {
        first_gen = state.generations_done;
        source = sites_of(state);
        k_by_generation = state.k_by_generation.clone();
        openmc_keff = state.keff_sums.0;
        active_k = k_by_generation.iter().skip(settings.n_inactive).copied().collect();
        k_running = match k_by_generation.last() {
            Some(&last) => openmc_keff.banking_keff(last, first_gen > settings.n_inactive),
            None => settings.initial_k,
        };
        if let (Some(t), Some(saved)) = (tally.as_deref_mut(), state.tallies.first()) {
            t.bins = saved.bins.clone();
        }
    }
    for gen in first_gen..n_gen {
        let mut next_bank: Vec<Site> = Vec::with_capacity(settings.n_particles);
        let mut production = 0.0_f64;
        // gh:#2150: OpenMC's track-length k, summed history by history.
        // [collision, absorption, track length], OpenMC's `keff_tally_*`.
        let mut est = [0.0_f64; 3];
        let mut any_delta = false;
        let active = gen >= settings.n_inactive;

        // Only score the tally on active generations. `tally_def` is an immutable
        // view of the filter/score definitions used to route each streamed segment
        // into `batch`; the persistent bins are only touched at the flush below.
        // Leakage is scored on the same active-only basis (empty `edges` ⇒ off).
        {
            let tally_def: Option<&Tally> = if active { tally.as_deref() } else { None };
            let leak_edges_gen: &[f64] = if active && leak_bins.is_some() {
                leak_edges
            } else {
                &[]
            };
            let vr_gen =
                vr_for_generation(&settings.variance_reduction, &mut source, settings.n_particles, gen == 0);
            if ifp.is_some() {
                lineage.resize(source.len(), Default::default());
            }
            next_lineage.clear();
            for (hist_idx, site) in source.iter().enumerate() {
                // OpenMC seeding: each history on OpenMC's own tracking and
                // URR seeds (gh:#1386); the default keeps one stream for the
                // whole generation, copied in and out so it is bit-identical.
                let openmc = settings.seeding.openmc_history_seeds(
                    settings.seed,
                    source.len(),
                    gen,
                    hist_idx,
                );
                let mut hseed = match openmc {
                    Some((trk, _)) => trk,
                    None => seed,
                };
                let urr_start = openmc.map(|(_, urr)| urr);
                let mut site = *site;
                if let Some(ifp) = &ifp {
                    let parent: &crate::physics::ifp::IfpLineage = &lineage[hist_idx];
                    site.ifp_ancestor = parent.oldest_delayed_group(ifp).zip(parent.oldest_lifetime(ifp));
                }
                let banked_before = next_bank.len();
                let outcome = transport_history_vr_urr(
                    site,
                    geom,
                    materials,
                    nuclides,
                    majorants,
                    k_running,
                    &mut next_bank,
                    &mut hseed,
                    tally_def,
                    &mut batch,
                    leak_edges_gen,
                    &mut leak_batch,
                    if active { extra.as_deref_mut() } else { None },
                    &vr_gen,
                    settings.delta_tally_estimator,
                    track_guard.as_deref_mut(),
                    None,
                    distribcell.as_ref(),
                    // Eigenvalue path: a fission source particle is born at the
                    // weight it was banked with: 1, or `1 / ufs_weight` (gh:#692).
                    site.wgt,
                    urr_start,
                    None,
                    &mut no_trace, settings.two_body_cap,
                    openmc_bank_capacity(settings.n_particles));
                if openmc.is_none() {
                    seed = hseed;
                }
                production += outcome.production;
                est[0] += outcome.k_collision;
                est[1] += outcome.k_absorption;
                est[2] += outcome.k_tracklength;
                any_delta |= outcome.delta_flight;
                totals.absorb(&outcome);
                if let Some(ifp) = &ifp {
                    // `ifp()` records the fissioning neutron's own birth
                    // group (`p.delayed_group()`), not the new site's.
                    let group = site.delayed_group.map_or(0, |g| g + 1);
                    for born in &next_bank[banked_before..] {
                        next_lineage.push(lineage[hist_idx].push(ifp, group, born.parent_lifetime_s));
                    }
                }
            }
        }
        // Close the batch: flush this generation's track-length totals into the
        // tally as one realization (mean/variance are over active generations).
        if settings.closes_batch(gen) {
            if let Some(x) = extra.as_deref_mut().filter(|_| active) {
                if settings.normalise_tallies {
                    x.scale(1.0 / (settings.n_particles * settings.batch_generations()) as f64);
                }
                x.flush();
            }
            if let Some(t) = tally.as_deref_mut() {
                // Report-only per-batch log (GitHub #506): reads, draws nothing.
                if let Some(log) = &settings.tally_batch_log {
                    log.push(&batch);
                }
                // gh:#675: per source particle, as upstream's `Tally::accumulate`
                // (opt-in, so recorded tallies are unchanged).
                if settings.normalise_tallies {
                    // `Tally::accumulate`: value * (1 / n_particles), in that order
                    // of operations (gh:#2201). ~~value / source weight~~ until
                    // 2026-12-24.
                    let norm = 1.0 / (settings.n_particles * settings.batch_generations()) as f64;
                    batch.iter_mut().for_each(|v| *v *= norm);
                }
                flush_batch(t, &mut batch);
            }
            if let Some(lb) = leak_bins.as_deref_mut() {
                flush_bins(lb, &mut leak_batch);
            }
        }

        // gh:#692: the source WEIGHT (`n` unless UFS births sites at
        // `1 / weight`, or the box source gave up on sites and the first
        // generation is short).
        // gh:#2150: OpenMC's generation k (track length over n_particles)
        // and its banking keff; the collision production over the source
        // weight (gh:#692) only when a flight was delta-tracked.
        let source_weight = source.iter().map(|s| s.wgt).sum::<f64>();
        let (running, tracklength) = openmc_keff.accumulate_generation(est);
        let k_gen = OpenMcKeff::generation_k(
            tracklength,
            production,
            source_weight,
            settings.n_particles,
            any_delta,
            !next_bank.is_empty(),
            settings.k_normalisation,
        );
        // Shannon entropy of THIS generation's fission source, before the
        // bank is resampled. Ported from OpenMC `src/eigenvalue.cpp:587` --
        // the bank must be the pre-synchronisation one, which is why this sits
        // here and not after `resample`.
        if let Some(h) = entropy_mesh.and_then(|mesh| bank_entropy(mesh, &next_bank)) {
            entropy.push(h);
        }
        k_by_generation.push(k_gen);
        openmc_keff.add_estimators(running, source_weight, any_delta, active, settings.ends_batch(gen));
        k_running = openmc_keff.after_generation(k_gen, active);
        if active {
            active_k.push(k_gen);
        }
        on_generation(GenerationProgress {
            index: gen,
            k: k_gen,
            entropy: (entropy.len() == gen + 1).then(|| entropy[gen]),
            active,
        });

        if next_bank.is_empty() {
            break;
        }

        if triggers_stop(settings, active, &active_k, openmc_keff.combined(), tally.as_deref()) {
            break;
        }
        // gh:#699: stop as soon as the lost-particle limit is hit, as upstream
        // aborts mid-run; the `outrammc::Model::run*` entry points then report it.
        if lost_limit_hit(settings, totals.lost_locate, (gen as u64 + 1) * settings.n_particles as u64) {
            break;
        }

        if ifp.is_some() {
            // The comb draws the same whatever it combs, so the lineage
            // follows the sites by index.
            let layout = settings.seeding.layout(settings.seed, settings.n_particles);
            let mut comb_seed = layout.bank_comb_seed(gen as i64 + 1, 1);
            let index: Vec<usize> = (0..next_bank.len()).collect();
            let picked = comb_resample_openmc(&index, settings.n_particles, &mut comb_seed);
            lineage = picked.iter().map(|&i| next_lineage[i].clone()).collect();
        }
        source = resample_for_generation(settings, gen, &next_bank, settings.n_particles, &mut seed);
        if let Some(slot) = settings.state_point.as_ref().filter(|s| s.at == gen + 1) {
            slot.set(state_of(settings, &source, &k_by_generation, openmc_keff, tally.as_deref()));
        }
    }

    // gh:#2150: OpenMC's mean and standard deviation of the active k.
    let (k_mean, k_std) = openmc_keff.mean_std();
    totals.into_result(k_mean, k_std, openmc_keff.combined(), k_by_generation, entropy)
}

/// One generation of a [`CsgPowerIteration`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CsgGenerationReport {
    /// Generation index, from 0.
    pub index: usize,
    /// Counted in the mean (past the inactive generations)?
    pub active: bool,
    /// This generation's `k`: ~~fission production per source neutron~~
    /// **CHANGED 2026-12-19 (gh:#2150):** OpenMC's track-length estimate over
    /// `n_particles` (production per source weight only when a flight was
    /// delta-tracked); see `OpenMcKeff`.
    pub k: f64,
    /// Mean and standard error over the active generations so far; `None`
    /// before the first active one.
    pub k_mean: Option<(f64, f64)>,
    /// Fission sites banked this generation, before resampling.
    pub bank_size: usize,
}

/// The single-thread CSG power iteration of `outrammc::Model::run`, **one
/// generation at a time** (gh:#549), for callers that must stream a run as it
/// happens and stop it between generations: the `dhoby-ghaut` Monte Carlo web
/// demo runs its pitch slider's pin-cell `k_inf` this way, in a browser worker.
///
/// It draws the same random numbers in the same order as
/// `outrammc::Model::run` with no majorants, no entropy mesh, no tally and no
/// leakage spectrum (the `outrammc::Model::run` path with
/// [`ComputeType::CpuSingleThread`]), so its `k` is bit-for-bit that
/// function's; `stepping_matches_run_keff_csg_seq_bit_for_bit` pins it. The
/// `k_eff` trigger is not supported (a run always goes to its last
/// generation unless the population dies out or the caller stops asking).
///
/// Like [`crate::physics::keff::PowerIteration`] it holds no reference to
/// the geometry, materials or nuclides (no lifetime parameters): pass the same
/// ones to [`Self::new`] and every [`Self::step`].
#[derive(Clone)]
pub struct CsgPowerIteration {
    settings: KeffSettings,
    seed: u64,
    source: Vec<Site>,
    k_running: f64,
    active_k: Vec<f64>,
    /// OpenMC's keff bookkeeping (gh:#2150).
    openmc_keff: OpenMcKeff,
    generation: usize,
    finished: bool,
    /// IFP lineage of each source site, aligned with `source` (gh #940);
    /// `None` unless [`Self::enable_ifp`] was called.
    ifp: Option<(crate::physics::ifp::IfpSettings, Vec<crate::physics::ifp::IfpLineage>)>,
    /// Majorants indexed by the cells' `TrackingMethod::Delta`, as
    /// `outrammc::Model::run` takes them. Empty unless
    /// [`Self::with_majorants`] was called, which is every run before
    /// gh #926 and keeps them bit for bit.
    majorants: Vec<Majorant>,
    /// The last generation's fission bank, kept only after
    /// [`Self::with_bank_capture`] (gh:#2150); `None` otherwise, so a run
    /// that does not ask keeps nothing and draws exactly what it drew.
    captured_bank: Option<Vec<BankedSite>>,
    /// The histories lost so far ([`Self::lost_particles`]).
    lost: Vec<crate::physics::lost::LostParticle>,
}

impl CsgPowerIteration {
    /// Sample the initial source as `outrammc::Model::run` does: points
    /// uniform in `source_box`, kept where the cell's material can fission.
    pub fn new(
        geom: &Geometry,
        materials: &[Material],
        nuclides: &[Nuclide],
        source_box: SourceBox,
        settings: &KeffSettings,
    ) -> Self {
        let mut seed = settings.seed;
        let source = initial_source(
            geom, materials, nuclides, source_box, settings, &mut seed,
        );
        let n_gen = settings.n_inactive + settings.n_active;
        Self {
            settings: settings.clone(),
            seed,
            finished: n_gen == 0 || source.is_empty(),
            source,
            k_running: settings.initial_k,
            active_k: Vec::with_capacity(settings.n_active),
            openmc_keff: OpenMcKeff::default(),
            generation: 0,
            lost: Vec::new(),
            ifp: None,
            majorants: Vec::new(),
            captured_bank: None,
        }
    }

    /// **Delta-track the regions that ask for it** (gh #926, the beginner
    /// `DhRegion`): `majorants[i]` bounds `Σ_t` over every material a cell
    /// declaring `TrackingMethod::Delta { majorant: i }` can present, as in
    /// `outrammc::Model::run`. An empty list changes nothing: with no delta
    /// region declared the history draws exactly what it drew before. Extra
    /// tallies ([`Self::step_scored`]) are not scored inside a delta region.
    pub fn with_majorants(mut self, majorants: Vec<Majorant>) -> Self {
        self.majorants = majorants;
        self
    }

    /// Transport one generation and resample its fission bank into the next
    /// source. `None` once every generation has run or the population died.
    pub fn step(&mut self, geom: &Geometry, materials: &[Material], nuclides: &[Nuclide]) -> Option<CsgGenerationReport> {
        self.step_traced(geom, materials, nuclides, no_trace)
    }

    /// [`Self::step`], reporting every step of every history to `observe`
    /// ([`TraceEvent`], gh:#784): each `locate`, each distance-to-boundary
    /// query with the collision distance it was compared with, each surface
    /// crossing, each collision. The counters of the rung-5 demo's "Run
    /// many". Observing draws no random number, so the generation is the
    /// one [`Self::step`] runs, bit for bit (`tests/tracking_trace.rs`).
    pub fn step_traced<O: FnMut(TraceEvent)>(
        &mut self,
        geom: &Geometry,
        materials: &[Material],
        nuclides: &[Nuclide],
        mut observe: O,
    ) -> Option<CsgGenerationReport> {
        self.step_inner(geom, materials, nuclides, &mut observe, None)
            .map(|(report, _)| report)
    }

    /// Whether every generation has run (or the population died out).
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// Generations run so far.
    pub fn generations_done(&self) -> usize {
        self.generation
    }

    /// The settings the run was started with.
    pub fn settings(&self) -> &KeffSettings {
        &self.settings
    }
}

/// Rayon-parallel CSG power iteration ([`ComputeType::CpuMultiThread`]).
///
/// Same physics and power-iteration structure as `outrammc::Model::run`, but the
/// histories **within each generation** are transported in parallel with
/// [`rayon`] in a dedicated pool sized to `thread_count` (never the implicit
/// global pool). The generation loop stays sequential — generation `g+1`'s source
/// is `g`'s resampled fission bank, a hard data dependency.
///
/// # Reproducibility (independent of thread count)
///
/// Each history is given a **completely independent, deterministic** RNG stream
/// derived only from `(settings.seed, generation, history index)` via the LCG
/// jump-ahead ([`crate::rng::lcg::future_seed`]) — never a shared mutable seed —
/// so the result never races and is identical regardless of how rayon schedules
/// the work. This mirrors `crate::physics::keff::run_keff_cpu_multi`; see its
/// docs for the `HIST_STRIDE` / `GEN_STRIDE` non-overlap argument. The initial
/// source sampling and each resample run on a separate sequential `src_seed`
/// stream, kept off the parallel path. Because the per-history stream structure
/// differs from the single sequential stream, this backend does **not** bit-match
/// `outrammc::Model::run` — it is a statistically independent estimate of the same
/// eigenvalue and tally, agreeing within combined uncertainty.
///
/// # Tally
///
/// When a `tally` is attached, each history accumulates its track-length scores
/// into a **private per-history batch**; the batches are summed in history-index
/// order into the generation batch (a deterministic reduction) and flushed as one
/// realization per active generation — the same batch/flush contract as
/// `outrammc::Model::run`, just reduced in parallel.
///
/// `leak_edges` / `leak_bins`: the per-energy leakage spectrum, identical
/// contract to `outrammc::Model::run` — each history's escape (if any) accumulates
/// into a private `local_leak`, the per-history vectors are summed in
/// history-index order (a deterministic reduction) into the generation leak
/// batch, and flushed once per active generation. `&[]` / `None` disables it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_keff_csg_par_progress<G: FnMut(GenerationProgress) + Send>(
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    // Majorants indexed by `TrackingMethod::Delta`; `&[]` for a purely
    // surface-tracked model, which is every model predating bn:op-867c.
    majorants: &[Majorant],
    // Optional mesh for the per-generation Shannon-entropy diagnostic
    // (bn:op-867c.13). `None` skips it at zero cost.
    entropy_mesh: Option<&crate::tally::mesh::RegularMesh>,
    source_box: SourceBox,
    settings: &KeffSettings,
    mut tally: Option<&mut Tally>,
    leak_edges: &[f64],
    mut leak_bins: Option<&mut Vec<TallyBin>>,
    mut extra: Option<&mut ExtraScoring>,
    thread_count: ThreadCount,
    on_generation: &mut G,
) -> KeffResult {
    // IFP needs each history's lineage in bank order; the sequential driver
    // carries it, and the two give the same bits (gh:#2201).
    if tally.as_deref().is_some_and(Tally::has_ifp_score) {
        return run_keff_csg_seq_progress(geom, materials, nuclides, majorants, entropy_mesh, source_box, settings, tally, leak_edges, leak_bins, extra, on_generation);
    }
    // Cell temperatures are the default (GitHub #313, 2026-11-14): a material
    // cell whose declared temperature differs from its material's is pointed at
    // a copy of that material at the cell's temperature, as OpenMC's per-cell
    // `sqrtkT`. `Geometry::without_cell_temperatures` is the ablation.
    // The majorants are widened over the rebound copies, so they bound what
    // transport reads (GitHub #1577).
    let bound = crate::material::cell_temperature::with_cell_temperatures_and_majorants(
        geom, materials, nuclides, majorants,
    );
    let (geom, materials, majorants): (&Geometry, &[Material], &[Majorant]) = match &bound {
        Some((g, m, j)) => (g, m.as_slice(), j.as_slice()),
        None => (geom, materials, majorants),
    };
    #[cfg(any(target_arch = "wasm32", not(feature = "std")))]
    use crate::wasm_par as rayon;

    let n_bins = tally.as_deref().map(|t| t.n_bins()).unwrap_or(0);
    let leak_enabled = leak_bins.is_some() && leak_edges.len() >= 2;
    let n_leak = leak_edges.len().saturating_sub(1);

    // Dedicated, explicitly sized rayon pool. `resolve()` maps the ThreadCount to
    // a concrete worker count (>= 1); the per-history seeding below is
    // thread-count-independent, so the eigenvalue is identical regardless.
    let n_threads = thread_count.resolve();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(n_threads)
        .build()
        .expect("rayon thread pool");

    // Dedicated sequential stream for source sampling + resampling only — kept
    // separate from the per-history transport streams so both stay deterministic.
    let mut src_seed = settings.seed;

    // Initial source, as the single-thread path, on the sequential src stream.
    let mut source = initial_source(
        geom, materials, nuclides, source_box, settings, &mut src_seed,
    );

    let n_gen = settings.n_inactive + settings.n_active;
    let mut k_by_generation = Vec::with_capacity(n_gen);
    let mut k_running = settings.initial_k;
    let mut openmc_keff = OpenMcKeff::default();
    let mut active_k = Vec::with_capacity(settings.n_active);

    // Run the whole generation loop inside the dedicated pool so every
    // `into_par_iter()` dispatches onto exactly `n_threads` workers.
    // Run-level diagnostics. Declared OUTSIDE pool.install so the result built
    // after it can read them; rayon's closure borrows them mutably.
    let mut totals = RunTotals::default();
    let mut entropy: Vec<f64> = Vec::new();
    pool.install(|| {
        // One realisation per batch: summed over its generations, zeroed by
        // the flush, as the sequential driver.
        let mut batch: Vec<f64> = vec![0.0; n_bins];
        for gen in 0..n_gen {
            let active = gen >= settings.n_inactive;
            // Transport every history in parallel (`transport_generation_par`,
            // shared with `CsgPowerIteration::step_par` since 2026-10-18,
            // gh #955). It returns the histories in index order, so the
            // reduction below is deterministic regardless of thread count.
            // `tally_def` is an immutable view scoped to this block so the
            // mutable flush below is free to borrow `tally` again.
            let leak_this_gen = active && leak_enabled;
            let vr_gen =
                vr_for_generation(&settings.variance_reduction, &mut source, settings.n_particles, gen == 0);
            let chunks: Vec<ParChunk> = {
                let tally_def: Option<&Tally> = if active { tally.as_deref() } else { None };
                let leak_edges_gen: &[f64] = if leak_this_gen { leak_edges } else { &[] };
                transport_generation_par(
                    &source,
                    geom,
                    materials,
                    nuclides,
                    majorants,
                    k_running,
                    settings.seed,
                    gen,
                    settings,
                    tally_def,
                    leak_edges_gen,
                    if active { extra.as_deref() } else { None },
                    &vr_gen,
                )
            };

            // Deterministic sequential reduction: sum productions, concatenate
            // banks and sum per-history tally / leakage batches in history-index
            // order.
            let mut production = 0.0_f64;
            let mut est = [0.0_f64; 3];
            let mut any_delta = false;
            let mut next_bank: Vec<Site> = Vec::with_capacity(settings.n_particles);
            let mut leak_batch: Vec<f64> = if leak_this_gen {
                vec![0.0; n_leak]
            } else {
                Vec::new()
            };
            for chunk in chunks {
                if let (Some(x), Some(c)) = (extra.as_deref_mut(), chunk.extra.as_ref()) {
                    x.absorb(c);
                }
                // Chunk batches in chunk (= history-index) order (gh:#686).
                if !chunk.batch.is_empty() {
                    for (b, v) in batch.iter_mut().zip(chunk.batch) {
                        *b += v;
                    }
                }
                if !chunk.leak.is_empty() {
                    for (b, v) in leak_batch.iter_mut().zip(chunk.leak) {
                        *b += v;
                    }
                }
                for ParHistory { outcome, bank, .. } in chunk.histories {
                    production += outcome.production;
                    est[0] += outcome.k_collision;
                    est[1] += outcome.k_absorption;
                    est[2] += outcome.k_tracklength;
                    any_delta |= outcome.delta_flight;
                    totals.absorb(&outcome);
                    next_bank.extend(bank);
                }
            }

            // Close the batch: flush this generation's track-length totals into the
            // tally as one realization (mean/variance over active generations).
            if settings.closes_batch(gen) {
                if let Some(x) = extra.as_deref_mut().filter(|_| active) {
                    if settings.normalise_tallies {
                        x.scale(1.0 / (settings.n_particles * settings.batch_generations()) as f64);
                    }
                    x.flush();
                }
                if let Some(t) = tally.as_deref_mut() {
                    // Report-only per-batch log (GitHub #506): reads, draws nothing.
                    if let Some(log) = &settings.tally_batch_log {
                        log.push(&batch);
                    }
                    // gh:#675: per source particle (opt-in), as the sequential driver.
                    if settings.normalise_tallies {
                        // `Tally::accumulate`: value * (1 / n_particles), in that order
                        // of operations (gh:#2201). ~~value / source weight~~ until
                        // 2026-12-24.
                        let norm = 1.0 / (settings.n_particles * settings.batch_generations()) as f64;
                        batch.iter_mut().for_each(|v| *v *= norm);
                    }
                    flush_batch(t, &mut batch);
                }
                if leak_this_gen {
                    if let Some(lb) = leak_bins.as_deref_mut() {
                        flush_bins(lb, &mut leak_batch);
                    }
                }
            }

            let source_weight = source.iter().map(|s| s.wgt).sum::<f64>();
            let (running, tracklength) = openmc_keff.accumulate_generation(est);
            let k_gen = OpenMcKeff::generation_k(
                tracklength,
                production,
                source_weight, // gh:#692
                settings.n_particles,
                any_delta,
                !next_bank.is_empty(),
                settings.k_normalisation,
            ); // gh:#2150, see the sequential driver
            // Shannon entropy of THIS generation's fission source, before the
            // bank is resampled. Ported from OpenMC `src/eigenvalue.cpp:587` --
            // the bank must be the pre-synchronisation one, which is why this sits
            // here and not after `resample`.
            if let Some(h) = entropy_mesh.and_then(|mesh| bank_entropy(mesh, &next_bank)) {
                entropy.push(h);
            }
            k_by_generation.push(k_gen);
            openmc_keff.add_estimators(running, source_weight, any_delta, active, settings.ends_batch(gen));
            k_running = openmc_keff.after_generation(k_gen, active);
            if active {
                active_k.push(k_gen);
            }
            on_generation(GenerationProgress {
                index: gen,
                k: k_gen,
                entropy: (entropy.len() == gen + 1).then(|| entropy[gen]),
                active,
            });

            if next_bank.is_empty() {
                break;
            }
            // The `k` trigger, as the sequential path (GitHub #461).
            // ~~Checked only on the sequential path~~ until 2026-09-30.
            if triggers_stop(settings, active, &active_k, openmc_keff.combined(), tally.as_deref()) {
                break;
            }
            // gh:#699: as the sequential path.
            if lost_limit_hit(settings, totals.lost_locate, (gen as u64 + 1) * settings.n_particles as u64) {
                break;
            }
            source = resample_for_generation(settings, gen, &next_bank, settings.n_particles, &mut src_seed);
        }
    });

    // gh:#2150: OpenMC's mean and standard deviation of the active k.
    let (k_mean, k_std) = openmc_keff.mean_std();
    totals.into_result(k_mean, k_std, openmc_keff.combined(), k_by_generation, entropy)
}

/// Histories per task of [`transport_generation_par`]: a **fixed** number,
/// never derived from the thread count, so the per-chunk sums of
/// [`ExtraScoring`] batches are added in the same grouping and order on any
/// number of threads (gh #955). 32 histories keeps a 1000-neutron
/// generation at 32 tasks, enough to balance 8 threads.
pub(crate) const PAR_CHUNK: usize = 32;

/// One history of [`transport_generation_par`]: what it did, the sites it
/// banked, and its private tally and leakage batches (empty when not scored).
pub(crate) struct ParHistory {
    pub(crate) outcome: HistoryOutcome,
    pub(crate) bank: Vec<Site>,
    pub(crate) batch: Vec<f64>,
    pub(crate) leak: Vec<f64>,
}

/// [`PAR_CHUNK`] consecutive histories of [`transport_generation_par`], with
/// the chunk's own [`ExtraScoring`] scratch when extras were asked for.
pub(crate) struct ParChunk {
    pub(crate) histories: Vec<ParHistory>,
    pub(crate) extra: Option<ExtraScoring>,
    /// The chunk's tally batch: its histories' batches summed in history order,
    /// the histories' own `batch` left EMPTY (gh:#686). Empty when not scored.
    pub(crate) batch: Vec<f64>,
    /// The chunk's leakage batch, likewise.
    pub(crate) leak: Vec<f64>,
}

/// **The parallel history loop of one generation**, shared by
/// [`run_keff_csg_par_progress`] and [`CsgPowerIteration::step_par`]
/// (factored out of the former on 2026-10-18, gh #955, so there is one
/// parallel loop, not two).
///
/// History `i` of generation `generation` runs on its own stream,
/// `future_seed(i * HIST_STRIDE, future_seed(generation * GEN_STRIDE,
/// run_seed))`, exactly as before the factoring, so `outrammc::Model::run` is
/// unchanged bit for bit. Histories go to rayon's **current** pool (the
/// caller's `install`, or the global pool) in fixed chunks of
/// [`PAR_CHUNK`]; the chunks come back in history order. Nothing here
/// depends on the number of threads.
///
/// `extra`, when given, is the run's [`ExtraScoring`]: each chunk scores
/// into a zeroed scratch copy of it ([`ExtraScoring::scratch`]), which the
/// caller adds back in chunk order ([`ExtraScoring::absorb`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn transport_generation_par(
    source: &[Site],
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    majorants: &[Majorant],
    k_running: f64,
    run_seed: u64,
    generation: usize,
    settings: &KeffSettings,
    tally_def: Option<&Tally>,
    leak_edges_gen: &[f64],
    extra: Option<&ExtraScoring>,
    vr_gen: &VarianceReduction,
) -> Vec<ParChunk> {
    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    use rayon::prelude::*;
    #[cfg(any(target_arch = "wasm32", not(feature = "std")))]
    use crate::wasm_par::prelude::*;

    let distribcell = crate::geometry::distribcell::offsets_for_tally(geom, tally_def);
    let gen_base_seed = future_seed((generation as u64).wrapping_mul(GEN_STRIDE), run_seed);
    let n_bins = tally_def.map_or(0, Tally::n_bins);
    let n_leak = leak_edges_gen.len().saturating_sub(1);
    let n_chunks = source.len().div_ceil(PAR_CHUNK);
    let capacity = openmc_bank_capacity(settings.n_particles);
    // Histories `lo..hi` in order, sharing the room left in the fission bank.
    let run_chunk = |lo: usize, hi: usize| {
            let mut banked = 0_usize;
            let mut scratch = extra.map(ExtraScoring::scratch);
            let histories: Vec<ParHistory> = (lo..hi)
                .map(|hist_idx| {
                    // Independent, deterministic sub-stream for this history;
                    // owned locally — never shared across threads.
                    let mut seed =
                        future_seed((hist_idx as u64).wrapping_mul(HIST_STRIDE), gen_base_seed);
                    // OpenMC-compatible layout (gh:#1386): stream 0 and the URR
                    // stream from `init_particle_seeds`; `None` for the default.
                    let mut urr_start: Option<u64> = None;
                    if let Some((trk, urr)) = settings.seeding.openmc_history_seeds(
                        run_seed,
                        source.len(),
                        generation,
                        hist_idx,
                    ) {
                        seed = trk;
                        urr_start = Some(urr);
                    }
                    let mut bank: Vec<Site> = Vec::new();
                    let mut batch: Vec<f64> = if tally_def.is_some() {
                        vec![0.0; n_bins]
                    } else {
                        Vec::new()
                    };
                    let mut leak: Vec<f64> = if leak_edges_gen.is_empty() {
                        Vec::new()
                    } else {
                        vec![0.0; n_leak]
                    };
                    // The run's own variance reduction, as the sequential
                    // path (GitHub #461). ~~`transport_history`, which
                    // hard-coded analog~~ until 2026-09-30: survival
                    // biasing and weight windows were silently dropped
                    // under `CpuMultiThread`.
                    let mut own = scratch.as_ref().filter(|x| x.per_history).map(ExtraScoring::scratch);
                    if let Some(x) = own.as_mut().or(scratch.as_mut()) {
                        // Collision tracks (gh:#1392): OpenMC's particle id on one rank.
                        x.begin_history(hist_idx as i64 + 1);
                    }
                    let outcome = transport_history_vr_urr(
                        source[hist_idx],
                        geom,
                        materials,
                        nuclides,
                        majorants,
                        k_running,
                        &mut bank,
                        &mut seed,
                        tally_def,
                        &mut batch,
                        leak_edges_gen,
                        &mut leak,
                        own.as_mut().or(scratch.as_mut()),
                        vr_gen,
                        settings.delta_tally_estimator,
                        None,
                        None,
                        distribcell.as_ref(),
                        source[hist_idx].wgt,
                        urr_start,
                        None,
                        &mut no_trace, settings.two_body_cap,
                        capacity.saturating_sub(banked));
                    banked += bank.len();
                    if let (Some(x), Some(h)) = (scratch.as_mut(), own.as_ref()) {
                        x.absorb(h);
                    }
                    ParHistory {
                        outcome,
                        bank,
                        batch,
                        leak,
                    }
                })
                .collect();
            // gh:#686: fold the histories' private batches into ONE vector per
            // chunk, in history order, and drop them. Memory is then
            // `PAR_CHUNK x n_bins` per chunk in flight, not `n_particles x
            // n_bins` per generation. ~~Every history's `n_bins` vector stayed
            // alive until the generation's reduction.~~ **CORRECTED
            // 2026-11-19.** This changes the floating-point association of the
            // tally sums (chunk subtotals, then chunks in order), thread-count
            // independent but not bit-identical to the old per-history sum.
            let mut histories: Vec<ParHistory> = histories;
            let mut chunk_batch: Vec<f64> = Vec::new();
            let mut chunk_leak: Vec<f64> = Vec::new();
            for h in histories.iter_mut() {
                let hb = core::mem::take(&mut h.batch);
                if !hb.is_empty() {
                    if chunk_batch.is_empty() {
                        chunk_batch = vec![0.0; hb.len()];
                    }
                    for (b, v) in chunk_batch.iter_mut().zip(hb) {
                        *b += v;
                    }
                }
                let hl = core::mem::take(&mut h.leak);
                if !hl.is_empty() {
                    if chunk_leak.is_empty() {
                        chunk_leak = vec![0.0; hl.len()];
                    }
                    for (b, v) in chunk_leak.iter_mut().zip(hl) {
                        *b += v;
                    }
                }
            }
            ParChunk {
                histories,
                extra: scratch,
                batch: chunk_batch,
                leak: chunk_leak,
            }
    };
    let chunks: Vec<ParChunk> = (0..n_chunks)
        .into_par_iter()
        .map(|c| run_chunk(c * PAR_CHUNK, ((c + 1) * PAR_CHUNK).min(source.len())))
        .collect();
    let sites: usize = chunks.iter().flat_map(|c| &c.histories).map(|h| h.bank.len()).sum();
    if sites <= capacity {
        return chunks;
    }
    // The bank filled: which history stops sampling depends on every history
    // before it, so the generation is run again in order.
    vec![run_chunk(0, source.len())]
}

/// Bin one leaked neutron of weight `w` into the per-generation leakage
/// spectrum `leak` at energy `e` \[eV\], on the ascending fine energy grid
/// `edges` (`edges.len() - 1 == leak.len()`).
///
/// A **leaked** neutron is one whose history ends by escaping the geometry —
/// crossing a vacuum surface, streaming to infinity, or (rarely) a lost/stuck
/// history. This is the analog of a surface-current tally on the outer
/// boundary, resolved by energy; the CSG eigenvalue driver accumulates it so
/// [`crate::physics::reactor_physics`] can build the fast / thermal
/// non-leakage factors from real tallied leakage rather than an assumption.
///
/// No-op when leakage accounting is disabled (`edges` empty) or the escape
/// energy is off-grid (`e < edges[0]` or `e >= edges[last]`) — the same
/// tail-drop convention as [`crate::tally::filter::EnergyFilter`].
#[inline]
fn score_leak(leak: &mut [f64], edges: &[f64], e: f64, w: f64) {
    if edges.len() < 2 {
        return;
    }
    if e < edges[0] || e >= edges[edges.len() - 1] {
        return;
    }
    let i = edges.partition_point(|&x| x <= e).saturating_sub(1);
    leak[i] += w;
}

/// What one history produced.
///
/// `production` is the fission neutron yield, as before. `virtual_collisions`
/// is the count rejected inside delta-tracked regions -- the **price of the
/// majorant**, which `keff_delta.rs`'s `delta_flight` discards entirely
/// (`bn:op-867c.5`). Returning it rather than accumulating through a `&mut`
/// is what lets the rayon driver reduce it: a shared mutable cannot be
/// captured by the `Fn` closure that path uses.
///
/// Zero on a purely surface-tracked model.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HistoryOutcome {
    /// How each neutron of the history ended: leaked (every end scored as
    /// a leak), captured, or fissioned by incident energy (gh:#908, the
    /// lesson tables). Analog ends only: a survival-biased run's roulette
    /// kills are not counted.
    pub ends: super::keff::HistoryCounts,
    /// Fission neutron production from this history.
    pub production: f64,
    /// OpenMC's per-particle k estimators summed over this history
    /// (`keff_tally_collision`, `_absorption`, `_tracklength`;
    /// `src/particle.cpp:314,399`, `src/physics.cpp:651-672`; gh:#2150).
    /// The track-length sum covers surface-tracked flights only.
    pub k_collision: f64,
    /// See [`Self::k_collision`].
    pub k_absorption: f64,
    /// See [`Self::k_collision`].
    pub k_tracklength: f64,
    /// Whether any flight of this history was delta-tracked, so
    /// [`Self::k_tracklength`] misses it and a driver must not use it.
    pub delta_flight: bool,
    /// Virtual collisions rejected inside delta regions.
    pub virtual_collisions: u64,
    /// Tentative sites inside delta regions where `Σ_t > Σ_maj` (gh:#721).
    pub majorant_violations: u64,
    /// Histories lost inside a delta region (gh:#721), scored as leaks.
    pub delta_lost: u64,
    /// **Real** collisions this history underwent. A model where this is near
    /// zero is not absorbing neutrons, it is losing them before they interact.
    pub collisions: u64,
    /// Histories ended LOST: `Geometry::locate` returned `None` after the
    /// `TINY_BIT` retry, or a negative boundary distance (gh:#699). ~~Scored as
    /// leaks so the balance closes~~ **CORRECTED 2026-11-19:** weight 0, no leak
    /// score, counted in `HistoryCounts::lost`; they feed
    /// `KeffSettings::max_lost_particles`.
    pub lost_locate: u64,
    /// Histories cut off at `VarianceReduction::max_particle_events` (weight 0,
    /// counted in `HistoryCounts::lost`, not in the lost-particle limit).
    pub stuck_events: u64,
    /// The URR probability-table stream as the history left it, for a driver
    /// that revives the banked secondaries itself.
    pub urr_seed: u64,
    /// Total path length \[cm\] travelled by those stuck histories.
    pub stuck_path_cm: f64,
    /// Last-known energy \[eV\] of the most recent stuck history.
    pub stuck_last_e: f64,
    /// Times `distance_to_boundary` returned a NEGATIVE distance.
    pub neg_dist: u64,
    /// Coordinate level of the most recent negative distance.
    pub neg_level: u64,
    /// Most negative distance \[cm\] seen.
    pub neg_worst: f64,
    /// Negative distances whose winning candidate was a LATTICE tile crossing.
    pub neg_from_lattice: u64,
    /// Negative distances whose winning candidate was a CSG surface.
    pub neg_from_surface: u64,
    /// Histories that crossed a surface carrying a vacuum boundary condition —
    /// the only GENUINE leak of the five ends recorded here.
    pub leak_vacuum: u64,
    /// Histories where `distance_to_boundary` found no surface ahead and the
    /// neutron streamed to infinity. In a closed model this should be zero.
    pub leak_infinity: u64,
}

/// **OpenMC's eigenvalue bookkeeping** (gh:#2150), ported from
/// `calculate_generation_keff` and `calculate_average_keff`
/// (OpenMC v0.16.0 `src/eigenvalue.cpp:47-80, 375-425`):
///
/// - a generation's `k` is its **track-length** estimate summed over its
///   histories and divided by `n_particles` as OpenMC does, or by the source
///   weight under [`crate::physics::keff::KNormalisation::SourceWeight`]
///   (OpenMC's TODO). The two differ under uniform fission-site weighting,
///   where `n_particles` biases k by -10 sigma on Godiva, and when the first
///   generation's source is short;
/// - the `keff` fission sites are banked with (`simulation::keff`) is that
///   generation's `k` while inactive, and the running mean of the active
///   generations' `k` once active;
/// - the mean and its standard deviation are `k_sum[0] / n` and
///   `sqrt((k_sum[1]/n - mean^2) / (n - 1))`, `t_value = 1` (OpenMC's
///   default `confidence_intervals = false`), 0 when the radicand is
///   negative or NaN, as upstream.
///
/// A generation that banked nothing records `k = 0` (OpenMC aborts there).
/// A generation with a delta-tracked flight has no complete track length
/// (OpenMC has no delta tracking), so its `k` falls back to the collision
/// production over the source weight, the estimate used before gh:#2150.
/// `max(1e-6)` on the banking `keff` is ours, not upstream's: it only stops a
/// generation with no fission at all from dividing by zero.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OpenMcKeff {
    k_sum: [f64; 2],
    n_active: usize,
    /// Active generations' `SUM` / `SUM_SQ` of the collision, absorption and
    /// track-length estimators, each over the source weight
    /// (`accumulate_tallies`, `src/tallies/tally.cpp:1113-1134`).
    est_sum: [f64; 3],
    est_sum_sq: [f64; 3],
    /// `k_col_abs`, `k_col_tra`, `k_abs_tra`.
    cross: [f64; 3],
    /// Whether every active generation had all three estimators (no
    /// delta-tracked flight, so the track length is complete).
    combinable: bool,
    /// Realizations (batches) in `est_sum`, `est_sum_sq` and `cross`.
    n_batches: usize,
    /// The open batch's running estimator sums, source weight and
    /// delta-flight flag.
    pending: ([f64; 3], f64, bool),
}

/// OpenMC's combined `k` (`openmc_get_keff`, `src/eigenvalue.cpp:427-584`):
/// `(k, std)`.
pub(crate) type KCombined = (f64, f64);

impl OpenMcKeff {
    /// One generation's `k` from its sums (see the type).
    pub(crate) fn generation_k(
        tracklength: f64,
        production: f64,
        source_weight: f64,
        n_particles: usize,
        any_delta: bool,
        banked: bool,
        normalisation: crate::physics::keff::KNormalisation,
    ) -> f64 {
        if !banked {
            // Nothing banked: OpenMC aborts in `synchronize_bank`; we record
            // 0, as before gh:#2150, so `check_fission_bank_survived` sees it.
            0.0
        } else if any_delta {
            production / source_weight
        } else {
            use crate::physics::keff::KNormalisation;
            match normalisation {
                KNormalisation::OpenMc => tracklength / n_particles as f64,
                KNormalisation::SourceWeight => tracklength / source_weight,
            }
        }
    }

    /// The open batch's running estimator sums (collision, absorption, track
    /// length), zero at a batch's start. OpenMC's global tallies keep these
    /// across a batch's generations, and `calculate_generation_keff` takes a
    /// generation's `k` as the difference across it (gh:#2201).
    pub(crate) fn batch_sums(&self) -> [f64; 3] {
        self.pending.0
    }

    /// Add a generation's own sums to the open batch's: the new running sums,
    /// and the generation's track-length total as the difference across it.
    /// OpenMC's `finalize_generation` adds each generation to the global tally
    /// and `calculate_generation_keff` subtracts the value before it, so with
    /// several generations per batch the rounding is this, not the plain sum.
    pub(crate) fn accumulate_generation(&self, sums: [f64; 3]) -> ([f64; 3], f64) {
        let before = self.batch_sums();
        let running = [before[0] + sums[0], before[1] + sums[1], before[2] + sums[2]];
        (running, running[2] - before[2])
    }

    /// Record a generation: `sums` are [`Self::accumulate_generation`]'s running
    /// sums, before division, and `source_weight` its own. At the batch's last
    /// generation (`ends_batch`) the sums over the batch's weight make one
    /// realization, as `accumulate_tallies` does in an active batch. Call it
    /// before [`Self::after_generation`] for the same generation; inactive
    /// batches make none, as OpenMC zeroes them.
    pub(crate) fn add_estimators(&mut self, sums: [f64; 3], source_weight: f64, any_delta: bool, active: bool, ends_batch: bool) {
        self.pending.0 = sums;
        self.pending.1 += source_weight;
        self.pending.2 |= any_delta;
        if !ends_batch {
            return;
        }
        let (sums, source_weight, any_delta) = core::mem::take(&mut self.pending);
        if !active {
            return;
        }
        self.n_batches += 1;
        if self.n_batches == 1 {
            self.combinable = true;
        }
        self.combinable &= !any_delta;
        let k = [sums[0] / source_weight, sums[1] / source_weight, sums[2] / source_weight];
        self.cross[0] += k[0] * k[1];
        self.cross[1] += k[0] * k[2];
        self.cross[2] += k[1] * k[2];
        for i in 0..3 {
            self.est_sum[i] += k[i];
            self.est_sum_sq[i] += k[i] * k[i];
        }
    }

    /// OpenMC's combined estimate of `k` and its standard deviation
    /// (`openmc_get_keff`), operation for operation; `None` when a
    /// delta-tracked flight left the track length incomplete.
    pub(crate) fn combined(&self) -> Option<KCombined> {
        if !self.combinable && self.n_batches > 0 {
            return None;
        }
        let n_i = self.n_batches as i64;
        if n_i <= 3 {
            let (m, sd) = self.mean_std();
            return Some((m, if n_i <= 1 { f64::INFINITY } else { sd }));
        }
        let n = n_i as f64;
        let nm1 = (n_i - 1) as f64;
        let kv = [self.est_sum[0] / n, self.est_sum[1] / n, self.est_sum[2] / n];
        let mut cov = [[0.0_f64; 3]; 3];
        for i in 0..3 {
            cov[i][i] = (self.est_sum_sq[i] - n * kv[i] * kv[i]) / nm1;
        }
        cov[0][1] = (self.cross[0] - n * kv[0] * kv[1]) / nm1;
        cov[0][2] = (self.cross[1] - n * kv[0] * kv[2]) / nm1;
        cov[1][2] = (self.cross[2] - n * kv[1] * kv[2]) / nm1;
        cov[1][0] = cov[0][1];
        cov[2][0] = cov[0][2];
        cov[2][1] = cov[1][2];
        const FP_REL_PRECISION: f64 = 1e-5;
        let same = |a: usize, b: usize| {
            (kv[a] - kv[b]).abs() / kv[a] < FP_REL_PRECISION
                && (cov[a][a] - cov[b][b]).abs() / cov[a][a] < FP_REL_PRECISION
        };
        let pair = if same(0, 1) {
            Some((0, 2))
        } else if same(0, 2) || same(1, 2) {
            Some((0, 1))
        } else {
            None
        };
        match pair {
            None => {
                let mut k = 0.0_f64;
                let mut g = 0.0_f64;
                let mut s = [0.0_f64; 3];
                for l in 0..3 {
                    let (i, j, kk) = match l {
                        0 => (0, 1, 2),
                        1 => (1, 2, 0),
                        _ => (2, 0, 1),
                    };
                    let f = cov[j][j] * (cov[kk][kk] - cov[i][kk]) - cov[kk][kk] * cov[i][j]
                        + cov[j][kk] * (cov[i][j] + cov[i][kk] - cov[j][kk]);
                    s[0] += f * cov[0][l];
                    s[1] += (cov[j][j] + cov[kk][kk] - 2.0 * cov[j][kk]) * kv[l] * kv[l];
                    s[2] += (cov[kk][kk] + cov[i][j] - cov[j][kk] - cov[i][kk]) * kv[l] * kv[j];
                    k += f * kv[l];
                    g += f;
                }
                for x in s.iter_mut() {
                    *x *= nm1;
                }
                s[0] *= ((n_i - 1) * (n_i - 1)) as f64;
                k /= g;
                g *= ((n_i - 1) * (n_i - 1)) as f64;
                let sd = (s[0] / (g * n * (n_i - 3) as f64) * (1.0 + n * ((s[1] - 2.0 * s[2]) / g))).sqrt();
                Some((k, sd))
            }
            Some((i, j)) => {
                let f = kv[i] - kv[j];
                let g = cov[i][i] + cov[j][j] - 2.0 * cov[i][j];
                let k = kv[i] - (cov[i][i] - cov[i][j]) / g * f;
                let v = (cov[i][i] * cov[j][j] - cov[i][j] * cov[i][j]) * (g + n * f * f)
                    / ((n_i * (n_i - 2)) as f64 * g * g);
                Some((k, v.sqrt()))
            }
        }
    }

    /// Record generation `k_gen` and return the `keff` the next generation
    /// banks with.
    pub(crate) fn after_generation(&mut self, k_gen: f64, active: bool) -> f64 {
        let keff = if active {
            self.k_sum[0] += k_gen;
            self.k_sum[1] += k_gen * k_gen;
            self.n_active += 1;
            self.k_sum[0] / self.n_active as f64
        } else {
            k_gen
        };
        keff.max(1.0e-6)
    }

    /// The `keff` the generation after `last` banks with, without recording
    /// anything: what [`Self::after_generation`] returned for it.
    pub(crate) fn banking_keff(&self, last: f64, active: bool) -> f64 {
        let keff = if active { self.k_sum[0] / self.n_active as f64 } else { last };
        keff.max(1.0e-6)
    }

    /// `(mean, std)` over the active generations, OpenMC's formula; `(0, 0)`
    /// before any, std 0 with one.
    pub(crate) fn mean_std(&self) -> (f64, f64) {
        let n = self.n_active;
        if n == 0 {
            return (0.0, 0.0);
        }
        let mean = self.k_sum[0] / n as f64;
        if n < 2 {
            return (mean, 0.0);
        }
        let v = (self.k_sum[1] / n as f64 - mean * mean) / (n - 1) as f64;
        let std = v.sqrt();
        (mean, if std.is_finite() { std } else { 0.0 })
    }
}

/// Record one phase-space state on the current track, if capturing (GitHub
/// #271), and report it to the step observer (gh:#784).
///
/// `None` for `tracks` records nothing and costs a single `Option` check.
/// Neither recording nor observing draws a random number, so a run with them
/// on gives the same eigenvalue bit for bit as one without.
#[allow(clippy::too_many_arguments)]
fn record_track_state<O: FnMut(TraceEvent)>(
    tracks: &mut Option<&mut TrackRecorder>,
    observe: &mut O,
    r: Position,
    u: Direction,
    e: f64,
    time_s: f64,
    w: f64,
    event: TrackEvent,
    cell: usize,
    material: Option<usize>,
) {
    let state = TrackState {
        r,
        u,
        energy: e,
        time: time_s,
        weight: w,
        cell,
        material,
        event,
    };
    if let Some(t) = tracks.as_deref_mut() {
        t.record(state);
    }
    observe(TraceEvent::State(state));
}

/// Collision tracks (gh:#1392): hand one collision to the bank in `extra`,
/// in the identifiers OpenMC records (ids, not indices). Called only when a
/// bank is attached; reads state and draws no random number.
#[allow(clippy::too_many_arguments)]
fn record_collision_track(
    extra: &mut Option<&mut ExtraScoring>,
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    r: Position,
    u: Direction,
    e_last: f64,
    e: f64,
    time_s: f64,
    wgt: f64,
    event_mt: i32,
    delayed_group: Option<usize>,
    cell_idx: usize,
    universe: usize,
    m: usize,
    nuclide_idx: usize,
    n_collision: u64,
    progeny: u64,
) {
    if let Some(x) = extra.as_deref_mut() {
        x.record_collision(
            crate::physics::collision_track::CollisionRecord {
                r: [r.x, r.y, r.z],
                u: [u.u, u.v, u.w],
                e_last,
                e,
                time: time_s,
                wgt,
                event_mt,
                delayed_group,
                cell_id: geom.cells.get(cell_idx).map_or(0, |c| c.id),
                universe_id: geom.universes.get(universe).map_or(0, |v| v.id),
                material_id: materials.get(m).map_or(0, |v| v.id),
                nuclide_idx,
                n_collision,
                progeny,
            },
            nuclides,
        );
    }
}

/// `add_surf_source_to_bank`: offer one crossing to the recorder the caller
/// passed, or else to the one riding in `extra`. `sides` gives, for the cell
/// of a cell filter, the boundary condition and whether the particle left and
/// entered that cell; it is only called when a filter is set.
fn record_surface_crossing<F: Fn(usize) -> (BoundaryType, bool, bool)>(
    surface_source: Option<&mut SurfaceSource>,
    extra: Option<&mut ExtraScoring>,
    crossing: SurfaceCrossing,
    sides: F,
) {
    let Some(ss) = surface_source.or_else(|| extra.and_then(ExtraScoring::surface_source_mut)) else { return };
    if let Some((cell, _)) = ss.cell {
        let (boundary, exited, entered) = sides(cell);
        if !ss.cell_accepts(boundary, exited, entered) {
            return;
        }
    }
    ss.record(crossing);
}

/// The ENDF MT a collision-track record carries for a reaction group
/// (gh:#1392): OpenMC's `p.event_mt()` after `collision()`. A discrete
/// inelastic level and an "other" channel overwrite it with their own MT at
/// the collision site; 91 stands for the continuum.
fn collision_track_group_mt(group: crate::physics::scatter::ReactionGroup) -> i32 {
    use crate::physics::scatter::ReactionGroup as Rg;
    match group {
        Rg::Fission => 18,
        Rg::Capture => 101,
        Rg::Elastic => 2,
        Rg::Inelastic(_) => 91,
        Rg::N2n => 16,
        Rg::N3n => 17,
        Rg::Mt5 => 5,
        Rg::Other => 0,
    }
}

/// One weight-window checkpoint. Upstream has two,
/// `weight_window_checkpoint_surface` and `weight_window_checkpoint_collision`;
/// both call the same routine, so this is written once and called at both
/// places.
///
/// Returns `true` when the game kills the particle, so the caller can end the
/// history with the control flow its call site needs. A rouletted particle is
/// not a leak and not an absorption; it is an estimator decision, and scoring
/// it anywhere would double-count the weight the survivors already carry.
/// On `Survived` / `Split` the weight `w` is updated in place; a split pushes
/// `copies - 1` daughters onto `stack`.
///
/// `set_born_one` is true for the two call sites that go through upstream's
/// `apply_weight_windows` (surface checkpoint and birth), which sets
/// `wgt_ww_born = 1` when no valid window is found; the collision checkpoint
/// calls `apply_weight_window` directly and does not (`physics.cpp:67-76`).
/// Callers pass `VarianceReduction::weight_window_no_window_born_one` there
/// (gh:#1582).
#[allow(clippy::too_many_arguments)]
fn weight_window_checkpoint(
    vr: &VarianceReduction,
    r: Position,
    u: Direction,
    e: f64,
    w: &mut f64,
    ww_state: &mut WindowState,
    seed: &mut u64,
    my_group: Option<usize>,
    time_s: f64,
    stack: &mut Vec<(Site, f64, Option<u64>, WindowState, f64)>,
    mut bank: Option<&mut Vec<Site>>,
    set_born_one: bool,
) -> bool {
    if let Some(ww) = vr.weight_windows.as_ref() {
        let found = ww.look_up(r, e).filter(|w| w.is_valid());
        if found.is_none() && ww_state.ww_born == -1.0 && set_born_one {
            // `apply_weight_windows` (`weight_windows.cpp:965-967`): no valid
            // window sets `wgt_ww_born = 1` while it is still unset. Skipped
            // for a dead or zero-energy particle, as upstream (`:952`).
            if e > 0.0 && *w > 0.0 {
                ww_state.ww_born = 1.0;
            }
        }
        if let Some(window) = found {
            match apply_window(window, ww_state, *w, seed) {
                WindowOutcome::Unchanged => {}
                WindowOutcome::Killed => return true,
                WindowOutcome::Survived { weight } => *w = weight,
                WindowOutcome::Split { copies, weight } => {
                    // `copies - 1` new particles; this one carries the
                    // last share. Total weight is conserved exactly -
                    // pinned by `splitting_conserves_total_weight`.
                    // Each continues the parent's random stream when
                    // revived, as OpenMC's `Particle::split` daughters do
                    // (`particle.cpp:117-145`). ~~A jumped-ahead stream
                    // per daughter~~ until 2026-12-25 (gh:#2201).
                    // Upstream's `split` does not bank `ww_factor`
                    // (`particle.cpp:122-145`).
                    let inherited = WindowState {
                        ww_factor: if vr.weight_window_split_keeps_ww_factor { ww_state.ww_factor } else { 0.0 },
                        ..*ww_state
                    };
                    for _ in 1..copies {
                        // A split daughter is the SAME particle continuing, so
                        // its clock is the parent's reading, not zero.
                        let daughter = Site {
                            r,
                            u,
                            e,
                            delayed_group: my_group,
                            parent_lifetime_s: 0.0,
                            time: time_s,
                            wgt: weight,
                            ifp_ancestor: None,
                            born: Some(inherited),
                        };
                        // OpenMC has one local secondary bank for splits and
                        // the other secondaries, revived last in, first out.
                        match bank.as_deref_mut() {
                            Some(bank) => bank.push(daughter),
                            None => stack.push((daughter, weight, None, inherited, time_s)),
                        }
                    }
                    *w = weight;
                }
            }
        }
    }
    false
}

/// One history of the CSG k-eigenvalue kernel, with an explicit
/// variance-reduction configuration. (The analog-only `transport_history`
/// wrapper was removed 2026-09-30, GitHub #461: its one caller, the parallel
/// path, dropped the run's variance reduction through it.)
///
/// GitHub #258. With [`VarianceReduction::is_analog`] true this is the analog
/// kernel, unchanged and consuming the RNG stream in exactly the same order —
/// that is the property the whole crate's recorded V&V rests on, so it is
/// pinned by a test rather than asserted here.
///
/// With survival biasing on the structure follows
/// `sample_neutron_reaction` (`src/physics.cpp`) at OpenMC `afa7a14`:
/// fission sites are banked from `w/k · νΣ_f/Σ_t` **whether or not** the
/// collision "is" a fission, the weight is then reduced by `Σ_a/Σ_t` rather
/// than the particle being killed, the outgoing reaction is drawn from the
/// scattering channels alone, and Russian roulette is played last.
///
/// Transport one source neutron (plus its same-generation `(n,2n)` secondaries)
/// to death over the CSG geometry, banking fission neutrons and scoring the
/// optional **track-length** flux/reaction-rate tally. Returns a
/// [`HistoryOutcome`]: the fission production ν̄ summed over the history's fission
/// events, and the diagnostics counted on the way.
///
/// If `tally` is `Some`, every streamed free-flight segment deposits its
/// track-length contribution (`w·d` flux, `w·d·Σ_x` reaction rates) into `batch`
/// (the caller's per-generation accumulator); `batch` is flushed into the tally's
/// persistent bins once per active generation.
///
/// If `leak_edges` is non-empty, every history that ends by **escaping** the
/// geometry deposits its weight into `leak_batch` at its escape energy (see
/// [`score_leak`]); `leak_batch` has length `leak_edges.len() - 1` and is
/// flushed once per active generation by the caller. Pass an empty `leak_edges`
/// (and any `leak_batch`, e.g. `&mut []`) to disable leakage accounting.
#[allow(clippy::too_many_arguments)]
pub(crate) fn transport_history_vr<O: FnMut(TraceEvent)>(
    site: Site,
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    majorants: &[Majorant],
    k_running: f64,
    next_bank: &mut Vec<Site>,
    seed: &mut u64,
    tally: Option<&Tally>,
    batch: &mut [f64],
    leak_edges: &[f64],
    leak_batch: &mut [f64],
    extra: Option<&mut ExtraScoring>,
    vr: &VarianceReduction,
    delta_estimator: DeltaTallyEstimator,
    tracks: Option<&mut TrackRecorder>,
    surface_source: Option<&mut SurfaceSource>,
    distribcell: Option<&DistribcellOffsets>,
    birth_weight: f64,
    observe: &mut O,
    two_body_cap: bool,
) -> HistoryOutcome {
    transport_history_vr_urr(
        site, geom, materials, nuclides, majorants, k_running, next_bank, seed, tally, batch,
        leak_edges, leak_batch, extra, vr, delta_estimator, tracks, surface_source, distribcell,
        birth_weight, None, None, observe, two_body_cap, usize::MAX)
}

/// OpenMC's `TINY_BIT` (`include/openmc/constants.h:50`): the distance a
/// particle must move before it is no longer on the surface it crossed, and
/// the nudge of the last-resort cell search (`particle.cpp:328`, `:724`).
const OPENMC_TINY_BIT: f64 = 1.0e-8;

/// Whether a tally's track-length scores read the material's full
/// cross-section set (gh:#2154): every score but flux does
/// (`tally::scoring::track_length_value`).
fn score_flight(
    batch: &mut [f64],
    t: &Tally,
    point: &ScorePoint,
    distance: f64,
    macro_xs: Option<&crate::material::material::MacroXs>,
    hist: &EventHistory,
    material: Option<&Material>,
    nuclides: &[Nuclide],
    urr_seed: u64,
    cache: &mut crate::material::material::NuclideXsCache,
) {
    // A flight scores track-length tallies, a collision the collision ones.
    // Analog tallies are scored after the collision (`tally::analog`).
    if t.estimator == TallyEstimator::Analog || (t.estimator == TallyEstimator::Collision) != hist.collision_flux.is_some() {
        return;
    }
    // A collision tally that reads the outcome waits for it
    // (`score_reaction_tallies`).
    if hist.collision_flux.is_some() && hist.energy_after.is_none() && waits_for_outcome(t) {
        return;
    }
    let n_gamma = t.scores.iter().any(|s| matches!(s, crate::tally::tally::ScoreType::NGamma));
    // `apply_derivative_to_score`: each score of a differential tally, times
    // its factor. `bin` is the nuclide bin, `base` the cross sections it is
    // scored with, `sums` the scores already summed per nuclide.
    let differentiate = |sums: Vec<Option<f64>>, bin: Option<usize>, base: Option<&crate::material::material::MacroXs>, cache: &mut crate::material::material::NuclideXsCache| -> Vec<Option<f64>> {
        let (Some(d), Some(m)) = (t.derivative, material) else {
            // In a void only the flux derivative acts.
            return match t.derivative {
                Some(_) => t.scores.iter().map(|s| Some(crate::tally::scoring::track_length_value(s, hist.collision_flux.unwrap_or(distance), base, point.weight, point.energy) * hist.deriv_flux)).collect(),
                None => sums,
            };
        };
        let at = crate::tally::differential::At { material_idx: point.material_idx, material: m, nuclides, energy: point.energy, urr_seed };
        let flux = hist.collision_flux.unwrap_or(distance);
        t.scores
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let v = sums.get(i).copied().flatten().unwrap_or_else(|| crate::tally::scoring::track_length_value(s, flux, base, point.weight, point.energy));
                if v == 0.0 {
                    return Some(0.0);
                }
                Some(v * crate::tally::differential::collision_factor(&d, hist.deriv_flux, s, bin, &at, macro_xs, cache))
            })
            .collect()
    };
    let delayed = t.filters.iter().any(|f| matches!(f, crate::tally::filter::FilterKind::DelayedGroup(_)));
    let Some(bins) = nuclide_bins(t) else {
        if let (true, Some(m)) = (delayed, material) {
            if macro_xs.is_some_and(|x| x.fission > 0.0) {
                crate::tally::scoring::score_delayed_nuclides(batch, t, point, distance, hist, m, nuclides, None, urr_seed, cache);
            }
            return;
        }
        let mut xs = macro_xs.copied();
        if let (true, Some(x), Some(m)) = (n_gamma, xs.as_mut(), material) {
            x.n_gamma = m.n_gamma_macro_xs(None, point.energy, nuclides, urr_seed, cache);
        }
        if let (Some(m), false) = (material, delayed) {
            let flux = hist.collision_flux.unwrap_or(point.weight * distance);
            let no_fission = macro_xs.is_some_and(|x| x.fission == 0.0);
            let sums = crate::tally::scoring::nuclide_sums(t, point.energy, flux, m, nuclides, None, no_fission, urr_seed, cache, hist.energy_after, hist.heating_k);
            let sums = differentiate(sums, None, xs.as_ref(), cache);
            if !sums.is_empty() {
                crate::tally::scoring::score_summed(batch, t, point, distance, xs.as_ref(), hist, &sums);
                return;
            }
        }
        if t.derivative.is_some() {
            let sums = differentiate(Vec::new(), None, xs.as_ref(), cache);
            crate::tally::scoring::score_summed(batch, t, point, distance, xs.as_ref(), hist, &sums);
            return;
        }
        score_one(batch, t, point, distance, xs.as_ref(), hist);
        return;
    };
    // `score_tracklength_tally_general`'s loop over nuclide bins: the flux is
    // the same in each, a reaction rate is the nuclide's share.
    let per_density = t.filters.iter().any(|f| matches!(f, crate::tally::filter::FilterKind::Nuclide(n) if !n.multiply_density));
    // OpenMC skips every fission score where the material the particle is in
    // has no macroscopic fission (`score_general_ce_nonanalog`,
    // `if (p.macro_xs().fission == 0) continue`), per-density bins included.
    let no_fission = macro_xs.is_some_and(|x| x.fission == 0.0);
    for (bin, nuclide) in bins.iter().enumerate() {
        // With `multiply_density` off a nuclide bin is scored as if the
        // material held that nuclide alone at 1 atom/(b cm).
        let alone = match (per_density, nuclide, material) {
            (true, Some(i), Some(m)) => Some(Material::new(m.id, "", vec![crate::material::material::NuclideComponent::new(*i, 1.0)], m.temperature_kelvin)),
            _ => None,
        };
        let material = alone.as_ref().or(material);
        let mut xs = match nuclide {
            Some(i) => material.map(|m| m.nuclide_macro_xs_urr(*i, point.energy, nuclides, urr_seed, cache)),
            None => macro_xs.copied(),
        };
        if let (true, Some(x), Some(m)) = (n_gamma, xs.as_mut(), material) {
            x.n_gamma = m.n_gamma_macro_xs(*nuclide, point.energy, nuclides, urr_seed, cache);
        }
        if let (true, Some(x)) = (no_fission, xs.as_mut()) {
            (x.fission, x.nu_fission, x.nu_fission_delayed) = (0.0, 0.0, 0.0);
        }
        let mut of_bin = *hist;
        of_bin.nuclide_bin = Some(bin);
        if let (true, Some(m)) = (delayed, material) {
            if !no_fission {
                crate::tally::scoring::score_delayed_nuclides(batch, t, point, distance, &of_bin, m, nuclides, *nuclide, urr_seed, cache);
            }
            continue;
        }
        if let Some(m) = material {
            let flux = of_bin.collision_flux.unwrap_or(point.weight * distance);
            let sums = crate::tally::scoring::nuclide_sums(t, point.energy, flux, m, nuclides, *nuclide, no_fission, urr_seed, cache, of_bin.energy_after, of_bin.heating_k);
            let sums = differentiate(sums, *nuclide, xs.as_ref(), cache);
            if !sums.is_empty() {
                crate::tally::scoring::score_summed(batch, t, point, distance, xs.as_ref(), &of_bin, &sums);
                continue;
            }
        }
        if t.derivative.is_some() {
            let sums = differentiate(Vec::new(), *nuclide, xs.as_ref(), cache);
            crate::tally::scoring::score_summed(batch, t, point, distance, xs.as_ref(), &of_bin, &sums);
            continue;
        }
        score_one(batch, t, point, distance, xs.as_ref(), &of_bin);
    }
}

/// Score the collision's reaction-filtered tallies, its MT now sampled.
#[allow(clippy::too_many_arguments)]
fn waits_for_outcome(t: &Tally) -> bool {
    t.filters.iter().any(|f| matches!(f, crate::tally::filter::FilterKind::Reaction(_)))
        || t.scores.iter().any(|s| matches!(s, crate::tally::tally::ScoreType::InverseVelocity))
}

fn score_reaction_tallies(
    tally: Option<&Tally>,
    extra: Option<&mut ExtraScoring>,
    batch: &mut [f64],
    at_collision: &Option<(ScorePoint, crate::material::material::MacroXs, EventHistory, u64, FluxDerivs)>,
    event_mt: i32,
    energy_after: f64,
    material: &Material,
    nuclides: &[Nuclide],
    cache: &mut crate::material::material::NuclideXsCache,
) {
    let Some((point, mxs, at, urr_seed, derivs)) = at_collision else { return };
    let wants = waits_for_outcome;
    let mut at = *at;
    at.event_mt = event_mt;
    at.energy_after = Some(energy_after);
    if let Some(t) = tally {
        if wants(t) {
            at.deriv_flux = derivs.of(t);
            score_flight(batch, t, point, 1.0, Some(mxs), &at, Some(material), nuclides, *urr_seed, cache);
        }
    }
    if let Some(x) = extra {
        x.each_tally(|t, batch| {
            if wants(t) {
                at.deriv_flux = derivs.of(t);
                score_flight(batch, t, point, 1.0, Some(mxs), &at, Some(material), nuclides, *urr_seed, cache);
            }
        });
    }
}

/// What [`score_analog_tallies`] needs of a collision's outcome.
struct CollisionOutcome {
    scatter: bool,
    mt: i32,
    e_out: f64,
    u_out: Direction,
    nuclide: usize,
    /// Total, absorption, fission and nu-fission of the nuclide \[b\].
    micro: [f64; 4],
    k: f64,
    survival_biasing: bool,
    /// `products_[0].yield_` of the scattering reaction.
    scatter_yield: f64,
    /// The scattering cosine as sampled; `None` for the dot product.
    mu: Option<f64>,
}

/// The scattering cosine a sampler draws: run it from `seed` about the z axis,
/// where `rotate_angle` returns `w == mu` exactly. The transport stream is not
/// advanced.
fn replayed_mu(mut seed: u64, sample: impl FnOnce(Direction, &mut u64) -> Direction) -> f64 {
    sample(Direction::new(0.0, 0.0, 1.0), &mut seed).w
}

/// Score a finished collision into every analog tally. `at_collision` holds
/// the state entering it.
#[allow(clippy::too_many_arguments)]
fn score_analog_tallies(
    tally: Option<&Tally>,
    extra: Option<&mut ExtraScoring>,
    batch: &mut [f64],
    at_collision: &Option<(ScorePoint, crate::material::material::MacroXs, EventHistory, u64, FluxDerivs)>,
    outcome: &CollisionOutcome,
    nuclides: &[Nuclide],
    material: &Material,
    cache: &mut crate::material::material::NuclideXsCache,
    sites: &[Site],
    bank_secondaries: bool,
) {
    let nuc = &nuclides[outcome.nuclide];
    let Some((point, mxs, at, urr_seed, derivs)) = at_collision else { return };
    let analog = |t: &Tally| t.estimator == TallyEstimator::Analog;
    if !(tally.is_some_and(analog) || extra.as_deref().is_some_and(|x| x.tallies().iter().any(analog))) {
        return;
    }
    let mut secondaries: Vec<crate::tally::analog::BankedNeutron> = sites
        .iter()
        .map(|s| crate::tally::analog::BankedNeutron { energy: s.e, delayed_group: s.delayed_group, weight: s.wgt })
        .collect();
    // The extra neutrons of an (n,xn): copies of the outgoing neutron
    // (`src/physics.cpp`, `create_secondary`). Under the shared secondary
    // bank they are already the last sites; otherwise the history holds them.
    let extra_neutrons = if outcome.scatter && outcome.scatter_yield > 1.0 && outcome.scatter_yield.fract() == 0.0 {
        outcome.scatter_yield as usize - 1
    } else {
        0
    };
    let fission_sites = if bank_secondaries { secondaries.len().saturating_sub(extra_neutrons) } else { secondaries.len() };
    if !bank_secondaries {
        let weight = point.weight;
        secondaries.extend((0..extra_neutrons).map(|_| crate::tally::analog::BankedNeutron {
            energy: outcome.e_out,
            delayed_group: None,
            weight,
        }));
    }
    let bank = &secondaries[..fission_sites];
    let u_in = point.direction;
    let release = nuc.fission_release();
    let q = release.map_or([0.0; 3], |r| {
        use crate::material::nuclide::function_at;
        [r.q_reaction, function_at(r.q_prompt.as_ref(), point.energy), function_at(r.q_recoverable.as_ref(), point.energy)]
    });
    let yields = [
        release.map_or(0.0, |r| crate::material::nuclide::function_at(r.prompt_nu.as_ref(), point.energy)),
        nuc.delayed().map_or(0.0, |d| (0..d.n_groups()).map(|k| d.group_yield_at(k, point.energy)).sum()),
    ];
    let event = crate::tally::analog::AnalogEvent {
        yields,
        q,
        decay_constants: nuc.delayed().map_or(&[], |d| &d.lambda),
        scatter: outcome.scatter,
        mt: outcome.mt,
        energy_out: if outcome.scatter { outcome.e_out } else { point.energy },
        mu: outcome.mu.unwrap_or(u_in.u * outcome.u_out.u + u_in.v * outcome.u_out.v + u_in.w * outcome.u_out.w),
        survival_biasing: outcome.survival_biasing,
        nuclide: outcome.nuclide,
        xs: outcome.micro,
        sigma_t: mxs.total,
        speed: crate::tally::scoring::neutron_speed_cm_per_s(if outcome.scatter { outcome.e_out } else { point.energy }),
        k_banking: outcome.k,
        bank,
        secondaries: &secondaries,
        scatter_yield: outcome.scatter_yield,
    };
    if let Some(t) = tally {
        if analog(t) {
            let scale = analog_factors(t, derivs, point, material, nuclides, *urr_seed, outcome.nuclide, cache);
            crate::tally::analog::score_analog(batch, t, point, &event, at, &scale);
        }
    }
    if let Some(x) = extra {
        x.each_tally(|t, batch| {
            if analog(t) {
                let scale = analog_factors(t, derivs, point, material, nuclides, *urr_seed, outcome.nuclide, cache);
                crate::tally::analog::score_analog(batch, t, point, &event, at, &scale);
            }
        });
    }
}

/// `apply_derivative_to_score` for an analog tally: one factor per score, or
/// none for a tally without a derivative.
#[allow(clippy::too_many_arguments)]
fn analog_factors(t: &Tally, derivs: &FluxDerivs, point: &ScorePoint, material: &Material, nuclides: &[Nuclide], urr_seed: u64, event_nuclide: usize, cache: &mut crate::material::material::NuclideXsCache) -> Vec<f64> {
    let Some(d) = t.derivative else { return Vec::new() };
    let at = crate::tally::differential::At { material_idx: point.material_idx, material, nuclides, energy: point.energy, urr_seed };
    t.scores.iter().map(|s| crate::tally::differential::analog_factor(&d, derivs.of(t), s, &at, event_nuclide, cache)).collect()
}

/// [`score_flight`]'s deposit: a segment, or a point for a collision.
fn score_one(batch: &mut [f64], t: &Tally, point: &ScorePoint, distance: f64, macro_xs: Option<&crate::material::material::MacroXs>, hist: &EventHistory) {
    match hist.collision_flux {
        Some(flux) => score_collision_point_hist(batch, t, point, flux, macro_xs, hist),
        None => score_track_length_hist(batch, t, point, distance, macro_xs, hist),
    }
}

/// Score a surface crossing into the run's tally and each extra one.
fn score_surface(tally: Option<&Tally>, extra: Option<&mut ExtraScoring>, batch: &mut [f64], geom: &Geometry, hist: &EventHistory, event: &SurfaceEvent) {
    if let Some(t) = tally {
        score_crossing(batch, t, geom, hist, event);
    }
    if let Some(x) = extra {
        x.each_tally(|t, batch| score_crossing(batch, t, geom, hist, event));
    }
}

fn tally_reads_macro_xs(t: &Tally) -> bool {
    t.scores.iter().any(|s| !matches!(s, crate::tally::tally::ScoreType::Flux))
}



/// [`transport_history_vr`] with an explicit start of the URR probability-table
/// stream. `urr_start = None` derives it from the tracking stream as the port
/// always has (`future_seed(URR_STRIDE, *seed)`), so every existing caller is
/// bit-identical; `Some(s)` is OpenMC's `seeds[STREAM_URR_PTABLE]`
/// ([`crate::rng::openmc_seeding::OpenMcSeeding`], gh:#1386).
#[allow(clippy::too_many_arguments)]
/// The path after a collision `d` along the flight, with the new direction
/// `u`, as OpenMC carries it: every level advanced, the surface cleared, and,
/// only for a collision `near_surface`, `reconcile_cell_after_collision`
/// (`src/geometry.cpp`) searching again from the first level that no longer
/// contains the particle (gh:#2150). `None` means search from the root.
fn carry_after_collision(
    geom: &Geometry,
    mut path: GeometryPath,
    d: f64,
    u: Direction,
    near_surface: bool,
) -> Option<GeometryPath> {
    path.advance(d);
    geom.set_direction(&mut path, u);
    path.on_surface = SurfaceToken::NONE;
    if !near_surface {
        return Some(path);
    }
    match geom.first_inconsistent_level(&path) {
        None => Some(path),
        Some(level) => geom.relocate(path, level, SurfaceToken::NONE, None),
    }
}

pub(crate) fn transport_history_vr_urr<O: FnMut(TraceEvent)>(
    site: Site,
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    // Majorants indexed by `TrackingMethod::Delta`. EMPTY when no region
    // declares delta tracking, which is every model predating bn:op-867c --
    // and that is what makes this change bit-identical for all of them.
    majorants: &[Majorant],
    k_running: f64,
    next_bank: &mut Vec<Site>,
    seed: &mut u64,
    tally: Option<&Tally>,
    batch: &mut [f64],
    leak_edges: &[f64],
    leak_batch: &mut [f64],
    // More tallies and leakage grids beside `tally` (gh #940), scored on the
    // same events. Only [`CsgPowerIteration::step_scored`] passes `Some`,
    // and it runs surface tracking only (no majorants), so the
    // delta-tracking estimators never see them. Scoring draws no random
    // number, so a run with extras is the run without them bit for bit.
    mut extra: Option<&mut ExtraScoring>,
    vr: &VarianceReduction,
    // Tally estimator inside delta-tracked regions (gh:#598). Draws no
    // randomness: the histories are the same whichever is chosen.
    delta_estimator: DeltaTallyEstimator,
    // Track capture (GitHub #271). `None` records nothing and costs a single
    // `Option` check per event; recording draws no randomness, so a run with
    // capture on gives the same eigenvalue bit for bit as one without.
    mut tracks: Option<&mut TrackRecorder>,
    // Surface-source recording (GitHub #264). Records every crossing of a
    // watched surface WITH ITS WEIGHT, for replay as a second stage's source.
    // Like track capture this draws no randomness.
    mut surface_source: Option<&mut SurfaceSource>,
    // Distribcell offset tables (GitHub #261). Supplied when a tally carries a
    // `DistribcellFilter` or a `CellInstanceFilter`; `None` otherwise, and the
    // instance is then `None`, which those filters treat as "no match" rather
    // than as instance 0.
    distribcell: Option<&DistribcellOffsets>,
    // **Birth weight** (GitHub #264). `1.0` for every analog source and for
    // every fission secondary, which is what this loop assumed unconditionally
    // before a surface source existed.
    //
    // A replayed surface crossing is the exception and the reason this is a
    // parameter: the recorded particle carried a weight when it crossed, and
    // starting it at 1.0 would discard exactly the information the recording
    // exists to preserve. Stage two would then answer a different problem from
    // stage one, in proportion to how far the weights had drifted from 1 —
    // which under variance reduction is arbitrarily far.
    birth_weight: f64,
    urr_start: Option<u64>,
    // OpenMC's `p.neutron_xs` when the driver revives the secondaries itself:
    // one cache per source history. `None`: one for this call.
    xs_carry: Option<&mut crate::material::material::XsCache>,
    // Step-level events (gh:#784): every `locate`, distance-to-boundary
    // query, crossing and collision, for the rung-5 tutorial demo. Every
    // untraced caller passes `no_trace`; observing draws no random number,
    // so a traced history is the untraced one bit for bit.
    observe: &mut O,
    two_body_cap: bool,
    // The most sites `next_bank` may hold ([`openmc_bank_capacity`]);
    // `usize::MAX` where there is no fission bank to fill.
    bank_capacity: usize,
) -> HistoryOutcome {
    // OpenMC's `data::energy_max[neutron]` (GitHub #463 item 2).
    let e_cap_fission = library_energy_max_ev(nuclides);
    // Collision tracks (gh:#1392): off unless a bank rides in `extra`.
    // Building a record draws no random number, so the history is the same.
    let ct_on = extra.as_deref().is_some_and(ExtraScoring::records_collisions);
    let ct_bank_start = next_bank.len();
    let mut ct_pops: u64 = 0;
    // Virtual collisions rejected inside delta regions (bn:op-867c.5).
    // Stays zero on a purely surface-tracked model.
    let mut virtual_collisions: u64 = 0;
    let mut majorant_violations: u64 = 0;
    let mut delta_lost: u64 = 0;
    let mut collisions: u64 = 0;
    let mut lost_locate: u64 = 0;
    let mut stuck_events: u64 = 0;
    let mut leak_vacuum: u64 = 0;
    // How each neutron of the history ended (gh:#908): counting only, no
    // random number, so `k` and the stream are untouched.
    let mut ends = super::keff::HistoryCounts::default();
    let mut leak_infinity: u64 = 0;
    // Path length accumulated by histories that hit the event budget. A stuck
    // history that has travelled ~0 cm is OSCILLATING on a surface; one that has
    // travelled far is legitimately crossing a great many tiles. The two need
    // opposite fixes, so they are distinguished rather than guessed at.
    let mut stuck_path_cm = 0.0_f64;
    let mut stuck_last_e = 0.0_f64;
    let mut path_cm = 0.0_f64;
    // ── The particle clock (gh:#262, gh:#261) ──────────────────────────────
    //
    // **Time since this particle was born, in seconds.** Accumulated as
    // `d / v(E)` on every flight segment, both the collision branch and the
    // boundary branch — a clock advanced on only one of them would run slow by
    // however much of the path crossed surfaces, which on a lattice is most of
    // it.
    //
    // Before this the crate had no clock at all: `FilterEvent::time` and
    // `TrackState::time` were both hardcoded `0.0`, so a `TimeFilter` binned
    // every event into whichever bin contains zero and a track file reported
    // every state at t = 0. `scoring.rs` said so in its own comment rather than
    // leaving it to be discovered, which is why this is a gap being closed and
    // not a bug being fixed.
    //
    // `v(E)` is [`crate::tally::scoring::neutron_speed_cm_per_s`], which is
    // **non-relativistic** — `sqrt(2E/m)`. That is 1.1 % low in `v` at 20 MeV
    // and negligible below, and it is the same helper the `InverseVelocity`
    // score already uses, so the two cannot disagree with each other.
    // Set from each popped particle's birth time before it is read.
    let mut time_s: f64;
    // **The URR probability-table stream** (GitHub #407), OpenMC's
    // `STREAM_URR_PTABLE`: one per history, separate from the transport
    // stream, so a band draw never shifts it. A nuclide's band at the current
    // energy is `future_prn(nuclide_idx, urr_seed)` (`material::urr_xi`), and
    // it serves the flight, the choice of nuclide and the reaction alike. The
    // stream advances by the number of nuclides whenever the energy has
    // changed since the band was last used, which is OpenMC's
    // `advance_prn_seed(data::nuclides.size(), ..)` after a collision that
    // changed `E` (`physics.cpp`).
    let mut urr_seed = match urr_start {
        Some(s0) => s0,
        None => crate::rng::lcg::future_seed(URR_STRIDE, *seed),
    };
    // Reset for each popped particle before it is read (see the pop below).
    let mut urr_e_last: f64;
    let mut own_xs_memo = crate::material::material::XsCache::default();
    let xs_memo = xs_carry.unwrap_or(&mut own_xs_memo);
    let mut neg_dist: u64 = 0;
    let mut neg_level: u64 = 0;
    let mut neg_worst = 0.0_f64;
    let mut neg_from_lattice: u64 = 0;
    let mut neg_from_surface: u64 = 0;
    /// Jump-ahead distance for the URR stream, another multiple of the
    /// per-particle stride, disjoint from the two above.
    const URR_STRIDE: u64 = 5 * crate::rng::lcg::DEFAULT_STRIDE;
    let mut production = 0.0;
    // OpenMC's k estimators for this history (gh:#2150).
    let mut k_collision = 0.0_f64;
    let mut k_absorption = 0.0_f64;
    let mut k_tracklength = 0.0_f64;
    let mut delta_flight = false;
    // (site, weight, optional own RNG stream). `None` continues the shared
    // stream, which is what every secondary before #258 did and is what keeps
    // an analog run bit-identical. `Some` is used ONLY for weight-window split
    // children, which get a disjoint sub-stream by `future_seed` jump-ahead —
    // `CLAUDE.md`'s `op-rbo` lesson is that a quoted sigma is only meaningful
    // if the streams behind it are independent, and a split is the one place
    // in this loop that creates a genuinely new particle rather than
    // continuing an existing one.
    // **The weight-window bookkeeping travels WITH the banked particle.**
    //
    // Upstream keeps `wgt_born`, `wgt_ww_born` and `n_split` on the particle
    // and copies all three onto every bank site -- in `split` (`particle.cpp:
    // 140-142`) AND in `create_secondary` (`:114-116`) -- restoring them in
    // `from_source` (`:201-202`). This port dropped them, giving every popped
    // particle a fresh `WindowState`, and that is not a cosmetic divergence:
    //
    //   * `n_split` reset to 0 on every daughter, so `MAX_HISTORY_SPLITS`
    //     never bit and the split cascade had no depth limit at all;
    //   * `ww_born` reset to -1, so a daughter re-anchored the window to its
    //     own REDUCED weight. The birth normalisation then scaled the window
    //     down until the daughter was above the upper bound again -- and it
    //     split again. Exponential growth, by construction.
    //
    // Measured before the fix: the shielded-room test ran 5.6 HOURS against a
    // 64-second budget, having produced no result three times over. The
    // per-split conservation test passed throughout, because it exercises one
    // split in isolation and never iterates.
    // The fifth element is the particle's BIRTH TIME \[s\]. A split daughter or a
    // secondary must resume from the clock reading at which it was created, not
    // from wherever its sibling's history happened to finish — carrying it on the
    // stack is the same reason `WindowState` is carried here rather than
    // recreated per pop.
    let mut stack: Vec<(Site, f64, Option<u64>, WindowState, f64)> = vec![(
        site,
        birth_weight,
        None,
        // A banked secondary keeps its parent's anchors. Otherwise the window
        // normalisation anchors on the weight the particle was BORN with, so
        // a replayed crossing anchors on its recorded weight, not on 1.0.
        site.born.unwrap_or(WindowState { weight_born: birth_weight, ..WindowState::default() }),
        // A banked fission neutron keeps its parent's time (gh:#2201).
        // ~~Born at t = 0~~ until 2026-12-24.
        site.time,
    )];

    // Safety cap on events per history: a particle in a purely-scattering
    // reflective medium with vanishing absorption could otherwise bounce forever.
    // gh:#699 item 5: a setting, default OpenMC's 1e6 (was a constant 100 000).
    let max_events: u32 = vr.max_particle_events;

    // The first pop is the SOURCE particle; every later pop is a split
    // daughter or an (n,2n) / multiplicity secondary, which upstream restores
    // from the bank without a birth window (`is_secondary`,
    // `simulation.cpp:757-761`).
    let mut source_pop = true;
    while let Some((start, start_wgt, own_seed, start_ww, start_time)) = stack.pop() {
        ct_pops += 1;
        time_s = start_time;
        // OpenMC's `lifetime`: time since this particle was made
        // (`from_source` zeroes it); what IFP's generation time reads.
        let mut lifetime_s = 0.0_f64;
        // A newly popped particle keeps the history's URR stream as it stands
        // and draws its first bands at its own energy without advancing it,
        // as an OpenMC secondary revived from the bank does.
        urr_e_last = f64::NAN;
        // **The precursor group this particle descends from** (gh:#262). Every
        // secondary it produces that is NOT a fission neutron inherits this:
        // the quantity is "which precursor did this lineage come from", not
        // "was this particular emission delayed".
        let my_group = start.delayed_group;
        // A split child transports on its own stream; everything else
        // continues the shared one, exactly as before #258.
        let mut owned_seed = own_seed.unwrap_or(0);
        let seed: &mut u64 = match own_seed {
            Some(_) => &mut owned_seed,
            None => &mut *seed,
        };
        let mut r = start.r;
        let mut u = start.u;
        let mut e = start.e;
        let mut on_surface = SurfaceToken::NONE;
        // gh:#698: the coordinate level at which `on_surface` names a surface (the
        // crossing's own level); the cell search applies the token only there.
        let mut on_level: usize = 0;
        let mut events = 0u32;
        // Statistical weight. Fission sites are always born at 1 (upstream
        // `create_fission_sites`: `site.wgt = 1./weight`, and `weight` is 1
        // without uniform-fission-source weighting), so the weight is a
        // within-history quantity and never needs storing on a `Site`.
        // Under analog transport it stays exactly 1.0 and every `w` below is
        // the literal 1.0 the analog kernel passed before this change.
        let mut w = start_wgt;
        // Birth weight, for `survival_normalization` and for the weight
        // window's birth renormalisation.
        // Inherited from whoever banked this particle, never re-derived from
        // its own weight -- see the note on `stack` above.
        let mut ww_state = start_ww;
        let w_birth = ww_state.weight_born;
        observe(TraceEvent::Start { r, u, e });
        // Event-history state for the history-field tally filters (gh:#261,
        // 2026-11-18): reads and tallies only, no random number, no decision.
        let mut hist = EventHistory::at_birth(r);
        if !vr.fixed_source {
            hist.heating_k = Some(k_running);
        }
        // `p.flux_derivs` (zeroed at each birth) and the collision whose
        // term `score_collision_derivative` adds after that collision's
        // scores: material, event nuclide, incident energy.
        let mut derivs = FluxDerivs::default();
        if let Some(t) = tally {
            derivs.declare(t);
        }
        if let Some(x) = extra.as_deref() {
            x.tallies().iter().for_each(|t| derivs.declare(t));
        }
        let mut pending_collision: Option<(usize, usize, f64)> = None;

        if let Some(t) = tracks.as_deref_mut() {
            // Unconditionally: `begin` is what counts a refused track, and
            // `record` is a no-op when there is no current track. Guarding
            // this with `is_full` left `dropped_tracks` permanently zero.
            {
                t.begin();
                t.record(TrackState {
                    r,
                    u,
                    energy: e,
                    time: time_s,
                    weight: w,
                    cell: usize::MAX,
                    material: None,
                    event: TrackEvent::Born,
                });
            }
        }

        // gh:#1582 item 2. Upstream sets `wgt_ww_born = -1` and plays the window
        // game on a source particle BEFORE its first flight
        // (`initialize_history`, `simulation.cpp:757-761`), so `ww_born`
        // anchors at the source, not at the first surface or collision. A
        // secondary or daughter keeps the anchors it was banked with.
        if core::mem::take(&mut source_pop)
            && vr.weight_window_at_birth
            && vr.weight_windows.is_some()
            && weight_window_checkpoint(
                vr,
                r,
                u,
                e,
                &mut w,
                &mut ww_state,
                seed,
                my_group,
                time_s,
                &mut stack,
                vr.bank_secondaries.then_some(&mut *next_bank),
                vr.weight_window_no_window_born_one,
            )
        {
            record_track_state(&mut tracks, observe, r, u, e, time_s, 0.0, TrackEvent::Rouletted, usize::MAX, None);
            continue;
        }

        // note, the 'history here is not a lifetime, but a Rust 
        // loop label.
        //
        // This allows the break 'history; seen later to 
        // break out from the correct loop rather than something unspecified 
        // this is ok
        // The path the last event left the particle on, as OpenMC carries it
        // (gh:#2150): `None` means search from the root (birth, a boundary
        // condition, a lost-particle retry, delta tracking).
        let mut carried: Option<GeometryPath> = None;
        // `delta_can_skip_internal_surfaces`, asked at the first delta flight.
        let mut delta_skips: Option<bool> = None;
        // A surface crossing waiting for the cell it leads to, to be scored.
        let mut pending_surface: Option<SurfaceEvent> = None;
        // The energy cutoff applies after a collision, not at birth.
        let mut collided = false;
        'history: loop {
            // `src/physics.cpp:79`: a collision left it below the cutoff.
            if crate::physics::scatter::below_energy_cutoff(e) || (collided && e < vr.energy_cutoff_ev) {
                break 'history;
            }
            events += 1;
            if events > max_events {
                // Stuck history (should be vanishingly rare): upstream warns and
                // sets `wgt = 0`, no leak (`particle.cpp:548-552`). gh:#699 item
                // 2/5. ~~Counted as a leak at its last-known energy.~~
                // **CORRECTED 2026-11-19.** Counted in `stuck_events` and
                // `ends.lost`; not in the lost-particle LIMIT (upstream does not
                // count it as lost either).
                stuck_events += 1;
                stuck_path_cm += path_cm;
                stuck_last_e = e;
                ends.record_lost();
                record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::Lost, usize::MAX, None);
                break 'history;
            }
            // Locate: which cell/material are we in?
            // gh:#699: a failed search clears the surface token, advances by
            // `TINY_BIT` along the flight direction and searches again; only a
            // second failure marks the particle lost (`Particle::cross_surface`,
            // OpenMC `src/particle.cpp:707-730`; `TINY_BIT = 1e-8` cm).
            //
            // CHANGED 2026-12-20 (gh:#2150, maintainer: "Port all these four
            // behaviours, make sure it has parity with openmc"): the search order
            // is upstream's three steps. (1) The neighbour search at the
            // crossing's level; (2) on failure, an exhaustive search from the
            // root with the surface still set and NO nudge (`n_coord() = 1;
            // exhaustive_find_cell`, `particle.cpp:713-716`), which we skipped;
            // (3) only then the `TINY_BIT` nudge with the surface CLEARED
            // (`surface() = SURFACE_NONE`, `:722`). ~~The nudge kept the old
            // surface token~~, so the flight after a nudge still treated the
            // particle as coincident with a surface it had left.
            let located = match match carried.take() {
                Some(p) => Some(p),
                None if on_surface == SurfaceToken::NONE => geom.locate(r, u, on_surface),
                None => match geom.locate_at_level(r, u, on_surface, on_level) {
                    Some(p) => Some(p),
                    None => geom.locate(r, u, on_surface),
                },
            } {
                Some(p) => Some(p),
                None => {
                    let r_retry = Position::new(
                        r.x + u.u * OPENMC_TINY_BIT,
                        r.y + u.v * OPENMC_TINY_BIT,
                        r.z + u.w * OPENMC_TINY_BIT,
                    );
                    match geom.locate(r_retry, u, SurfaceToken::NONE) {
                        Some(p) => {
                            r = r_retry;
                            on_surface = SurfaceToken::NONE;
                            Some(p)
                        }
                        None => None,
                    }
                }
            };
            let Some(path) = located else {
                lost_locate += 1;
                // gh:#699: lost = weight 0 and NO leak score, as upstream's
                // `mark_as_lost`. ~~Scored as a leak at last-known energy.~~
                // **CORRECTED 2026-11-19.** Counted in `ends.lost` and
                // `lost_locate`, which feeds the lost-particle limit.
                ends.record_lost();
                // A particle lost on leaving a surface already has the state
                // of that crossing; OpenMC writes one, at death (states are
                // written at the start of an event and at death).
                if on_surface == SurfaceToken::NONE {
                    record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::Lost, usize::MAX, None);
                }
                break 'history;
            };
            let leaf = *path.leaf();
            let cell_idx = leaf.cell;
            // One walk of the coordinate stack per located path, not per
            // score: the instance depends on where the particle IS, not on
            // what is being tallied.
            let cell_instance =
                distribcell.and_then(|d| d.instance_of(geom, &path.levels));
            // The flight's start, kept for the crossing and mesh-surface
            // scores (gh:#261); `r` is advanced to the flight's end below.
            let r_flight = r;
            hist.located(cell_idx, path.material);
            hist.set_levels(path.levels.iter().map(|c| (c.cell, c.universe)));
            hist.set_level_instances(geom, &path.levels, tally);
            if let Some(crossing) = pending_surface.take() {
                let event = SurfaceEvent { cell_idx, universe_idx: leaf.universe, cell_instance, material_from: hist.material_last, ..crossing };
                score_surface(tally, extra.as_deref_mut(), batch, geom, &hist, &event);
            }

            // Advance the URR stream once the energy has changed since the
            // bands were last drawn (a collision changed it). The first flight
            // of each particle only records its energy: OpenMC advances after
            // a collision, never at birth.
            if urr_e_last.is_nan() {
                urr_e_last = e;
            } else if e != urr_e_last {
                let urr_advance = urr_advance_count(nuclides, urr_start.is_some());
                urr_seed = crate::rng::lcg::future_seed(urr_advance, urr_seed);
                urr_e_last = e;
            }
            let sigma_t = match path.material {
                Some(m) => xs_memo.total(materials, m, e, nuclides, urr_seed),
                None => 0.0, // void: stream freely to the next boundary
            };
            observe(TraceEvent::Located {
                r,
                cell: cell_idx,
                material: path.material,
                sigma_t,
                urr_seed,
            });

            // A delta flight stops only where its region ends
            // (`physics::delta_tracking::handoff`).
            let skips = matches!(path.tracking, TrackingMethod::Delta { .. })
                && *delta_skips.get_or_insert_with(|| geom.delta_can_skip_internal_surfaces());
            let d_bound = if skips {
                geom.distance_to_delta_boundary(&path)
            } else {
                geom.distance_to_boundary(&path)
            };
            if d_bound.distance < 0.0 {
                // A NEGATIVE distance-to-boundary steps the neutron backwards,
                // so it re-crosses the same surface forever until the event
                // budget kills it. Record where it came from rather than
                // silently absorbing it into the stuck count.
                neg_dist += 1;
                neg_level = d_bound.coord_level as u64;
                match d_bound.crossing {
                    Crossing::Lattice => neg_from_lattice += 1,
                    Crossing::Surface(_) => neg_from_surface += 1,
                    Crossing::None => {}
                }
                neg_worst = neg_worst.min(d_bound.distance);
                // gh:#699: upstream marks a particle with a negative boundary
                // distance as lost (`distance_to_boundary`, `src/geometry.cpp:
                // 473-477`) instead of streaming it backwards. ~~The history
                // continued with the negative distance.~~ **CORRECTED
                // 2026-11-19.** Ended like a failed locate, so it stays in the
                // leak-scored balance and in the lost-particle count below.
                lost_locate += 1;
                ends.record_lost();
                record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::Lost, usize::MAX, None);
                break 'history;
            }

            // ── How far to the next REAL collision, and in what material ───
            //
            // This is the ONLY thing that differs between surface and delta
            // tracking (bn:op-867c.4). Everything below -- the track-length
            // scoring, the collision physics, the boundary crossing, the leak
            // accounting -- is shared, because the collision block takes a
            // position, a material and an energy and does not care how the
            // particle got there.
            //
            // With no delta regions declared, `majorants` is empty and this
            // reduces to exactly the previous two lines, drawing the SAME
            // single `prn` in the same order. Every existing model is therefore
            // bit-identical across this change, which is how it is verified.
            let (d_col, col_material) = match path.tracking {
                // ANCHOR: surface_arm (mdBook include, lessons/surface-tracking.md)
                TrackingMethod::Surface => {
                    // The variate is kept only to report it (gh:#784); the
                    // draw and the distance are the same bits as before.
                    let (xi, d) = if sigma_t > 0.0 {
                        let xi = prn(seed);
                        (Some(xi), -xi.max(f64::MIN_POSITIVE).r_ln() / sigma_t)
                    } else {
                        (None, f64::INFINITY)
                    };
                    observe(TraceEvent::Segment {
                        xi,
                        d_collision: d,
                        d_boundary: d_bound.distance,
                        surface: match d_bound.crossing {
                            Crossing::Surface(i) => Some(i),
                            Crossing::Lattice | Crossing::None => None,
                        },
                    });
                    (d, path.material)
                }
                // ANCHOR_END: surface_arm
                // ANCHOR: delta_arm (mdBook include, lessons/delta-tracking.md)
                TrackingMethod::Delta { majorant } => {
                    let Some(maj) = majorants.get(majorant) else {
                        // A region declared a majorant index the caller did not
                        // supply. Leaking is the honest failure: delta tracking
                        // with no bound would silently bias, and falling back to
                        // surface tracking would silently change the method.
                        score_leak(leak_batch, leak_edges, e, w);
                        if let Some(x) = extra.as_deref_mut() {
                            x.leak(e, w);
                        }
                        ends.record_leak();
                        break 'history;
                    };
                    // Delta tracking inside the region, handed back at the
                    // nearest surface (`physics::delta_tracking::handoff`).
                    // The tentative-collision estimator scores inside it.
                    let tentative = match (tally, delta_estimator) {
                        (Some(t), DeltaTallyEstimator::TentativeCollision) => {
                            Some((t, &mut *batch))
                        }
                        _ => None,
                    };
                    let flight = fly_delta_region(
                        geom,
                        &path,
                        maj,
                        materials,
                        nuclides,
                        FlightStart { r, u, e, w, time_s },
                        d_bound.distance,
                        distribcell,
                        tentative,
                        seed,
                        urr_seed,
                        &mut xs_memo.nuc,
                        observe,
                    );
                    // ANCHOR_END: delta_arm
                    virtual_collisions += u64::from(flight.virtual_collisions);
                    majorant_violations += u64::from(flight.majorant_violations);
                    match flight.end {
                        RegionFlightEnd::Collision { distance, material } => {
                            (distance, Some(material))
                        }
                        // `d_col = INFINITY` sends it down the crossing arm.
                        RegionFlightEnd::StreamToSurface => (f64::INFINITY, path.material),
                        RegionFlightEnd::Lost => {
                            delta_lost += 1;
                            score_leak(leak_batch, leak_edges, e, w);
                            if let Some(x) = extra.as_deref_mut() {
                                x.leak(e, w);
                            }
                            ends.record_leak();
                            break 'history;
                        }
                    }
                }
            };

            // `src/particle.cpp`: a flight reaching the time cutoff ends there.
            let d_cut = if vr.time_cutoff_s < f64::INFINITY {
                (vr.time_cutoff_s - time_s) * crate::tally::scoring::neutron_speed_cm_per_s(e)
            } else {
                f64::INFINITY
            };
            let timed_out = d_cut < f64::INFINITY && d_cut <= d_col.min(d_bound.distance);
            let d_col = if timed_out { d_cut } else { d_col };

            // ── Track-length tally scoring ─────────────────────────────────
            // The particle streams `seg = min(d_col, d_bound)` through the current
            // cell at the current (pre-collision) energy `e`; deposit its
            // track-length flux/reaction-rate contribution before either the
            // collision changes `e` or the crossing changes the cell. `seg` is
            // finite even in a void (d_col = ∞ ⇒ seg = the boundary distance);
            // there `macro_xs` is `None`, so only the flux score deposits.
            // gh:#2150: OpenMC's `keff_tally_tracklength`
            // (`src/particle.cpp:314`), wgt·d·Σνf over every surface-tracked
            // flight, before the collision or crossing changes E or the cell.
            if matches!(path.tracking, TrackingMethod::Surface) {
                if let Some(m) = path.material {
                    let seg = d_col.min(d_bound.distance);
                    k_tracklength +=
                        w * seg * xs_memo.nu_fission(materials, m, e, nuclides, urr_seed).1;
                }
            } else {
                delta_flight = true;
            }
            // Differential tallies: the last collision's term, then this
            // flight's (`score_track_derivative`).
            if !derivs.0.is_empty() && matches!(path.tracking, TrackingMethod::Surface) {
                if let Some((m, nuclide, energy)) = pending_collision.take() {
                    let at = crate::tally::differential::At { material_idx: m, material: &materials[m], nuclides, energy, urr_seed };
                    for (d, flux) in derivs.0.iter_mut() {
                        crate::tally::differential::collision(d, flux, &at, nuclide, &mut xs_memo.nuc);
                    }
                }
                if let Some(m) = path.material {
                    let at = crate::tally::differential::At { material_idx: m, material: &materials[m], nuclides, energy: e, urr_seed };
                    for (d, flux) in derivs.0.iter_mut() {
                        crate::tally::differential::track(d, flux, &at, d_col.min(d_bound.distance), &mut xs_memo.nuc);
                    }
                }
            }
            if tally.is_some()
                || extra
                    .as_deref()
                    .is_some_and(|x| x.has_tallies() || x.scores_k_estimators())
            {
                match path.tracking {
                    // ── Surface tracking: TRACK-LENGTH estimator ───────────
                    // The flight is bounded by the nearest surface, so it
                    // cannot cross a material and `path.material` IS the
                    // material the whole segment traversed.
                    TrackingMethod::Surface => {
                        let seg = d_col.min(d_bound.distance);
                        // gh:#2154: the full set is read only by non-flux scores
                        // (`track_length_value`) and the k estimator below; a
                        // flux-only run skips building it. Flux ignores it, so
                        // the scores are unchanged.
                        let needs_mxs = tally.is_some_and(tally_reads_macro_xs)
                            || extra.as_deref().is_some_and(|x| {
                                x.scores_k_estimators() || x.tallies().iter().any(tally_reads_macro_xs)
                            });
                        let mxs = if needs_mxs {
                            path.material.map(|m| xs_memo.full(materials, m, e, nuclides, urr_seed))
                        } else {
                            None
                        };
                        let mat_idx = path.material.unwrap_or(usize::MAX);
                        // Spatial filters (mesh / Legendre) bin on the segment
                        // midpoint `r + 0.5·seg·u` — the track-length-
                        // representative point of the free flight (constant
                        // energy, single cell over the segment).
                        let mid = stream(r, u, 0.5 * seg);
                        // The surface this flight ends on, for a mesh-surface tally.
                        let ends_on = match d_bound.crossing {
                            Crossing::Surface(i) => Some(i),
                            Crossing::Lattice | Crossing::None => None,
                        };
                        let collides = d_col < d_bound.distance;
                        hist.flight = Some((r, stream(r, u, seg)));
                        if let Some(t) = tally {
                            let point = ScorePoint { cell_idx, material_idx: mat_idx, universe_idx: leaf.universe, cell_instance, energy: e, position: mid, direction: u, time: time_s, weight: w };
                            score_flight(batch, t, &point, seg, mxs.as_ref(), &hist, path.material.map(|m| &materials[m]), nuclides, urr_seed, &mut xs_memo.nuc);
                            score_mesh_surface_segment(batch, t, geom, &hist, &SegmentPoint { cell_idx, universe_idx: leaf.universe, cell_instance, energy: e, weight: w, r_flight, u, d: seg }, ends_on, collides);
                        }
                        if let Some(x) = extra.as_deref_mut() {
                            // gh:#2151: OpenMC's `keff_tally_tracklength`
                            // (`src/particle.cpp:314`), wgt·d·Σνf.
                            if let Some(mx) = mxs.as_ref() {
                                x.add_k_estimators(0.0, 0.0, w * seg * mx.nu_fission);
                            }
                            x.each_tally(|t, batch| {
                                let point = ScorePoint { cell_idx, material_idx: mat_idx, universe_idx: leaf.universe, cell_instance, energy: e, position: mid, direction: u, time: time_s, weight: w };
                                score_flight(batch, t, &point, seg, mxs.as_ref(), &hist, path.material.map(|m| &materials[m]), nuclides, urr_seed, &mut xs_memo.nuc);
                                score_mesh_surface_segment(batch, t, geom, &hist, &SegmentPoint { cell_idx, universe_idx: leaf.universe, cell_instance, energy: e, weight: w, r_flight, u, d: seg }, ends_on, collides);
                            });
                        }
                    }
                    // ── Delta tracking: no track length exists here ────────
                    // The tentative-collision estimator (the default) was
                    // scored inside the flight; the real-collision ablation
                    // is scored here. Both, and the history of this
                    // estimator: `physics::delta_tracking::handoff`.
                    TrackingMethod::Delta { .. } => {
                        // ── Mesh-surface currents (gh:#1713; NEW WORK, not
                        // upstream: OpenMC has no delta tracking). A delta
                        // flight is still one straight line from `r_flight`
                        // along `u`, bounded by the nearest surface, that ends
                        // in a REAL collision at `d_col` or at that surface
                        // (virtual collisions change neither `u` nor `E`), so
                        // the raytrace `r_last_current -> end` is the surface
                        // arm's, unchanged. This arm and the surface arm are
                        // exclusive per flight, and `end_flight` below runs
                        // once per flight for both, so nothing is scored twice
                        // and the span continues across a hand-off.
                        let seg = d_col.min(d_bound.distance);
                        let ends_on = match d_bound.crossing {
                            Crossing::Surface(i) => Some(i),
                            Crossing::Lattice | Crossing::None => None,
                        };
                        let collides = d_col < d_bound.distance;
                        if let Some(t) = tally {
                            score_mesh_surface_segment(batch, t, geom, &hist, &SegmentPoint { cell_idx, universe_idx: leaf.universe, cell_instance, energy: e, weight: w, r_flight, u, d: seg }, ends_on, collides);
                        }
                        if let Some(x) = extra.as_deref_mut() {
                            x.each_tally(|t, batch| {
                                score_mesh_surface_segment(batch, t, geom, &hist, &SegmentPoint { cell_idx, universe_idx: leaf.universe, cell_instance, energy: e, weight: w, r_flight, u, d: seg }, ends_on, collides);
                            });
                        }
                        if let (Some(t), true) = (
                            tally,
                            delta_estimator == DeltaTallyEstimator::RealCollision
                                && d_col < d_bound.distance,
                        ) {
                            if let Some(m) = col_material {
                                score_real_collision(
                                    t,
                                    batch,
                                    materials,
                                    nuclides,
                                    FlightStart { r, u, e, w, time_s },
                                    geom,
                                    distribcell,
                                    d_col,
                                    m,
                                    urr_seed,
                                    &mut xs_memo.nuc,
                                );
                            }
                        }
                    }
                }
            }

            // OpenMC's `r_last_current` for the mesh-surface raytrace (gh:#1709).
            hist.end_flight(
                geom,
                match d_bound.crossing {
                    Crossing::Surface(i) => Some(i),
                    Crossing::Lattice | Crossing::None => None,
                },
                d_col < d_bound.distance,
                r_flight,
                u,
                d_col.min(d_bound.distance),
            );
            if timed_out {
                // OpenMC's last state: where the cutoff stopped it, weight 0.
                let end = stream(r, u, d_col);
                let age = time_s + flight_time(d_col, e);
                record_track_state(&mut tracks, observe, end, u, e, age, 0.0, TrackEvent::Rouletted, cell_idx, path.material);
                break 'history;
            }
            if d_col < d_bound.distance {
                collisions += 1;
                collided = true;
                hist.collided();
                // ── Collision ──────────────────────────────────────────────
                time_s += flight_time(d_col, e);
                lifetime_s += flight_time(d_col, e);
                r = stream(r, u, d_col);
                // A delta flight may have left the cell it started in.
                let moved = if skips { geom.locate(r, u, SurfaceToken::NONE) } else { None };
                let (path, leaf, cell_idx, cell_instance) = match moved {
                    Some(at) => {
                        let leaf = *at.leaf();
                        let instance = distribcell.and_then(|d| d.instance_of(geom, &at.levels));
                        hist.material = at.material;
                        hist.set_levels(at.levels.iter().map(|c| (c.cell, c.universe)));
                        (at, leaf, leaf.cell, instance)
                    }
                    None => (path, leaf, cell_idx, cell_instance),
                };
                // OpenMC in two steps: `event_advance` clears the surface after
                // a flight longer than `TINY_BIT` (`particle.cpp:328-329`), and
                // `event_collide` then clears it at EVERY collision, remembering
                // only that the collision was near a surface (`:413`), which
                // decides whether the cell is re-checked afterwards (`:487`).
                // ~~A collision within 1e-8 cm of the surface keeps it.~~
                // **CORRECTED 2026-12-22**: that missed `event_collide`, and hid
                // the surface from the next flight (LCT-008 free run, batch 20).
                let near_surface = d_col <= OPENMC_TINY_BIT && on_surface != SurfaceToken::NONE;
                on_surface = SurfaceToken::NONE;
                // The material the DISPATCH resolved, not the one `locate`
                // reported at the start of the flight. Identical under surface
                // tracking; under delta tracking a flight crosses materials
                // virtually and ends wherever the real collision happened, so
                // reading `path.material` here would collide in the material the
                // particle STARTED in (bn:op-867c.4).
                let m = col_material.expect("collision requires a material");
                let material = &materials[m];

                // Analog reaction partition (mirrors keff.rs transport_history).
                //
                // THE COLLISION MATERIAL'S OWN TEMPERATURE, not the run-wide
                // `settings.temperature_k`.
                //
                // `Material::macro_xs` already evaluates at `self.temperature`,
                // so the flight distance and the tally scores respect per-material
                // temperature. Partitioning the collision at a global temperature
                // instead left the two inconsistent: a neutron would fly according
                // to one temperature and then have its collision split into
                // fission / capture / scatter according to another. Invisible
                // while every material sits at one temperature, and wrong the
                // moment they differ -- which is exactly what a fuel / moderator /
                // reflector temperature-coefficient map needs them to do.
                //
                // Same family as the `col_material` fix below and `bn:op-ra9f`
                // above: a per-material quantity read from the wrong source at
                // the collision site.
                let mat_temp = material.temperature_kelvin;
                let ci = material.sample_nuclide_urr(e, seed, nuclides, urr_seed, &mut xs_memo.nuc);
                let nuc_idx = material.components[ci].nuclide_idx;
                if !derivs.0.is_empty() {
                    pending_collision = Some((m, nuc_idx, e));
                }
                let ct_e_last = e;
                // What a reaction-filtered tally scores with once the reaction
                // is known (`score_collision_tally` runs after `collision`).
                let mut reaction_point = None;
                // An analog tally reads the scattering cosine as upstream
                // keeps it, not as the dot product of the two directions.
                let analog = |t: &Tally| t.estimator == TallyEstimator::Analog;
                let wants_mu = tally.is_some_and(analog) || extra.as_deref().is_some_and(|x| x.tallies().iter().any(analog));
                let mut sampled_mu: Option<f64> = None;
                // `score_collision_tally` (`src/particle.cpp:431`): at the
                // collision site, with the values entering the collision.
                // Analog tallies score after the collision too.
                let collision_tallies = |t: &Tally| t.estimator != TallyEstimator::TrackLength;
                if !delta_flight
                    && (tally.is_some_and(collision_tallies) || extra.as_deref().is_some_and(|x| x.tallies().iter().any(collision_tallies)))
                {
                    let mxs = xs_memo.full(materials, m, e, nuclides, urr_seed);
                    if mxs.total > 0.0 {
                        let mut at = hist;
                        at.collision_flux = Some(w / mxs.total);
                        let point = ScorePoint { cell_idx, material_idx: m, universe_idx: leaf.universe, cell_instance, energy: e, position: r, direction: u, time: time_s, weight: w };
                        if let Some(t) = tally {
                            at.deriv_flux = derivs.of(t);
                            score_flight(batch, t, &point, 1.0, Some(&mxs), &at, Some(material), nuclides, urr_seed, &mut xs_memo.nuc);
                        }
                        if let Some(x) = extra.as_deref_mut() {
                            x.each_tally(|t, batch| {
                                at.deriv_flux = derivs.of(t);
                                score_flight(batch, t, &point, 1.0, Some(&mxs), &at, Some(material), nuclides, urr_seed, &mut xs_memo.nuc);
                            });
                        }
                        reaction_point = Some((point, mxs, at, urr_seed, derivs.clone()));
                    }
                }
                // gh:#2150/#2151: OpenMC's `keff_tally_collision`
                // (`src/particle.cpp:399`), wgt·Σνf/Σt of the material.
                {
                    let (mt, mnf) = xs_memo.nu_fission(materials, m, e, nuclides, urr_seed);
                    if mt > 0.0 {
                        let kc = w * mnf / mt;
                        k_collision += kc;
                        if let Some(xk) = extra.as_deref_mut() {
                            xk.add_k_estimators(kc, 0.0, 0.0);
                        }
                    }
                }
                observe(TraceEvent::Collision {
                    r,
                    material: m,
                    nuclide: nuc_idx,
                    e,
                });
                let nuc = &nuclides[nuc_idx];
                // The SAME values the flight and the nuclide choice used
                // (GitHub #407, gh:#2197): OpenMC reads its cache here.
                // ~~A fresh `prn(seed)` from the transport stream~~ until
                // 2026-09-29.
                let x = xs_memo.nuc.micro(nuc, nuc_idx, e, mat_temp, urr_seed);
                // ── The reaction draw ─────────────────────────────────
                //
                // Analog: `xi = prn * Sigma_t`, and the ladder below decides
                // fission / capture / scatter, exactly as before #258.
                //
                // Survival biasing: fission sites are banked from the expected
                // production whether or not this collision "is" a fission, the
                // weight is reduced by the absorption probability instead of
                // the particle being killed, and the reaction is drawn from
                // the SCATTERING channels alone —
                // `sample_neutron_reaction` (`src/physics.cpp`) at `afa7a14`.
                // Offsetting the draw by `x.absorption` puts it past every
                // absorption threshold, so the **same** ladder serves both
                // paths and the fission/capture arms are simply unreachable
                // rather than duplicated with different bounds.
                // gh:#1386/#1444 (c): OpenMC `create_fission_sites` at EVERY collision with
                // a fissionable nuclide (src/physics.cpp:120-123), before the reaction draw.
                // Survival biasing always banks this way; analog does by default.
                // Whether this collision made a fission site (`p.fission()`).
                let mut made_sites = false;
                // The sites this collision banks start here (analog tallies).
                let bank_before = next_bank.len();
                if x.nu_fission > 0.0 && x.total > 0.0 {
                    // OpenMC `sample_fission()` runs before `create_fission_sites`:
                    // single-MT nuclides draw nothing; partial-fission nuclides
                    // (e.g. U234 MT=19/20/21/38) draw once to pick the reaction.
                    // gh:#2150: inside the URR tables (`use_ptable`) OpenMC takes the
                    // first fission reaction and draws nothing (`src/physics.cpp:594`).
                    // ~~Drawn unconditionally~~ until 2026-12-20: on Godiva it shifted
                    // the stream at a U-234 collision in batch 4.
                    let partial_idx = if nuc.needs_urr_draw(e) && nuc.sample_partial_fission_idx_is_mixture() {
                        Some(0)
                    } else {
                        nuc.sample_partial_fission_idx(e, seed)
                    };
                    // `create_fission_sites`: nu_t = wgt/keff * nuSigma_f/Sigma_t.
                    // gh:#692: uniform fission site weighting scales the expected
                    // site count by the mesh weight and births each site at
                    // `1 / weight` (`src/physics.cpp:180-183, 210`).
                    let ufs_w = ufs_weight(vr, r);
                    // `settings.create_fission_neutrons = False` (fixed
                    // source): the reaction is sampled, no site is made.
                    let n = if vr.create_fission_neutrons {
                        let nu_t = w * ufs_w * x.nu_fission / (k_running * x.total);
                        production += w * x.nu_fission / x.total;
                        let mut n = nu_t as usize;
                        if prn(seed) <= nu_t - n as f64 {
                            n += 1;
                        }
                        n
                    } else {
                        0
                    };
                    made_sites = n > 0;
                    let banked_before = next_bank.len();
                    for _ in 0..n {
                        let (g_born, e_born, u_born, decay) =
                            nuc.sample_fission_neutron_openmc_timed(
                                e,
                                e_cap_fission,
                                u,
                                partial_idx,
                                seed,
                            );
                        // OpenMC samples the site, finds the shared bank full
                        // and stops this collision there
                        // (`create_fission_sites`, `src/physics.cpp`): the
                        // later sites draw no random number and score nothing.
                        if next_bank.len() >= bank_capacity {
                            break;
                        }
                        if let Some(t) = tally {
                            score_fission_birth_hist(batch, t, cell_idx, m, leaf.universe, e, e_born, r, w, &hist);
                        }
                        if let Some(x) = extra.as_deref_mut() {
                            x.each_tally(|t, batch| {
                            score_fission_birth_hist(batch, t, cell_idx, m, leaf.universe, e, e_born, r, w, &hist);
                        });
                        }
                        next_bank.push(Site {
                            r,
                            u: u_born,
                            e: e_born,
                            delayed_group: g_born,
                            parent_lifetime_s: lifetime_s,
                            time: time_s - decay,
                            wgt: 1.0 / ufs_w,
                            ifp_ancestor: None,
                            born: None,
                        });
                    }
                    // IFP scores at a collision that banked a site
                    // (`p.fission()`), against the history's own ancestor.
                    if let (Some(t), Some(ancestor)) = (tally, site.ifp_ancestor) {
                        if next_bank.len() > banked_before {
                            score_ifp(batch, t, w, ancestor);
                        }
                    }
                }

                let xi = if vr.survival_biasing {
                    // `absorption()`: w -= w * Sigma_a / Sigma_t.
                    let (w_new, absorbed) =
                        survival_bias_absorption(w, x.absorption, x.total);
                    // gh:#2151: `absorption()` under survival biasing,
                    // wgt_absorb·νσf/σa (`src/physics.cpp:651-660`).
                    if x.absorption > 0.0 {
                        let ka = absorbed * x.nu_fission / x.absorption;
                        k_absorption += ka;
                        if let Some(xk) = extra.as_deref_mut() {
                            xk.add_k_estimators(0.0, ka, 0.0);
                        }
                    }
                    w = w_new;
                    // `sample_neutron_reaction` returns as soon as absorption
                    // leaves no weight: no scatter, the energy unchanged.
                    if w == 0.0 {
                        let ct_mt = if next_bank.len() > bank_before { 18 } else { 101 };
                        record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::Absorption, cell_idx, Some(m));
                        score_reaction_tallies(tally, extra.as_deref_mut(), batch, &reaction_point, ct_mt, e, material, nuclides, &mut xs_memo.nuc);
                        score_analog_tallies(
                            tally, extra.as_deref_mut(), batch, &reaction_point,
                            &CollisionOutcome { scatter: false, mt: ct_mt, e_out: e, u_out: u, nuclide: nuc_idx, micro: [x.total, x.absorption, x.fission, x.nu_fission], k: k_running, survival_biasing: true, scatter_yield: 1.0, mu: None },
                            nuclides, material, &mut xs_memo.nuc, &next_bank[bank_before..],
                            vr.bank_secondaries,
                        );
                        break 'history;
                    }

                    // Draw the outgoing reaction from the SCATTERING channels
                    // only. Offsetting by `x.absorption` lands past every
                    // absorption threshold, so the ladder below is reused
                    // unchanged rather than duplicated with different bounds.
                    let scatter_xs = (x.total - x.absorption).max(0.0);
                    if scatter_xs <= 0.0 {
                        break 'history; // pure absorber: nothing left to scatter
                    }
                    x.absorption + prn(seed) * scatter_xs
                } else {
                    // OpenMC's two-draw order: absorption check, then
                    // `scatter()`'s own `prn * (total - absorption)`.
                    crate::physics::scatter::scatter_ladder_xi(x.absorption, x.total, seed)
                };

                let group = crate::physics::scatter::classify_reaction(&x,
                    xi,
                );
                use crate::physics::scatter::ReactionGroup as Rg;
                let mut ct_mt = collision_track_group_mt(group);
                // The yield of an MT=5 or other neutron-emitting reaction.
                let mut other_yield = 1.0;
                // gh:#2151: analog `absorption()`, wgt·νσf/σa of the sampled
                // nuclide (`src/physics.cpp:672`), on a fission or capture end.
                if (group == Rg::Fission || group == Rg::Capture) && x.absorption > 0.0 {
                    let ka = w * x.nu_fission / x.absorption;
                    k_absorption += ka;
                    if let Some(xk) = extra.as_deref_mut() {
                        xk.add_k_estimators(0.0, ka, 0.0);
                    }
                }
                // `p.event_mt()`: a collision that made fission sites keeps the
                // fission MT through absorption; else an absorption is 101.
                if matches!(group, Rg::Fission | Rg::Capture) {
                    ct_mt = if made_sites { 18 } else { 101 };
                }
                if group == Rg::Fission {
                    ends.record_fission_end(e);
                    record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::Fission, cell_idx, Some(m));
                    score_reaction_tallies(tally, extra.as_deref_mut(), batch, &reaction_point, ct_mt, e, material, nuclides, &mut xs_memo.nuc);
                    score_analog_tallies(
                        tally, extra.as_deref_mut(), batch, &reaction_point,
                        &CollisionOutcome { scatter: false, mt: ct_mt, e_out: e, u_out: u, nuclide: nuc_idx, micro: [x.total, x.absorption, x.fission, x.nu_fission], k: k_running, survival_biasing: vr.survival_biasing, scatter_yield: 1.0, mu: None },
                        nuclides, material, &mut xs_memo.nuc, &next_bank[bank_before..],
                     vr.bank_secondaries,
                    );
                    if ct_on {
                        let progeny = (next_bank.len() - ct_bank_start) as u64 + ct_pops - 1 + stack.len() as u64;
                        record_collision_track(
                            &mut extra, geom, materials, nuclides, r, u, ct_e_last, e, time_s, 0.0, ct_mt,
                            my_group, cell_idx, leaf.universe, m, nuc_idx, collisions, progeny,
                        );
                    }
                    break 'history; // fission absorbs the incident neutron
                } else if group == Rg::Capture {
                    ends.record_capture();
                    record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::Absorption, cell_idx, Some(m));
                    score_reaction_tallies(tally, extra.as_deref_mut(), batch, &reaction_point, ct_mt, e, material, nuclides, &mut xs_memo.nuc);
                    score_analog_tallies(
                        tally, extra.as_deref_mut(), batch, &reaction_point,
                        &CollisionOutcome { scatter: false, mt: ct_mt, e_out: e, u_out: u, nuclide: nuc_idx, micro: [x.total, x.absorption, x.fission, x.nu_fission], k: k_running, survival_biasing: vr.survival_biasing, scatter_yield: 1.0, mu: None },
                        nuclides, material, &mut xs_memo.nuc, &next_bank[bank_before..],
                     vr.bank_secondaries,
                    );
                    if ct_on {
                        let progeny = (next_bank.len() - ct_bank_start) as u64 + ct_pops - 1 + stack.len() as u64;
                        record_collision_track(
                            &mut extra, geom, materials, nuclides, r, u, ct_e_last, e, time_s, 0.0, ct_mt,
                            my_group, cell_idx, leaf.universe, m, nuc_idx, collisions, progeny,
                        );
                    }
                    break 'history; // capture
                } else if let Rg::Inelastic(level_cutoff) = group {
                    let picked = nuc.sample_inelastic_at(e, Some(level_cutoff), seed);
                    if wants_mu {
                        sampled_mu = Some(replayed_mu(*seed, |axis, s| match picked {
                            Inelastic::Level { q, mt } => nuc.sample_level_inelastic_scatter(mt, q, e, axis, s).1,
                            Inelastic::Continuum { q } => nuc.sample_inelastic_emission_capped(91, e, axis, q, two_body_cap, s).1,
                        }));
                    }
                    let (e2, u2) = match picked {
                        // Discrete level: the CM angular law is the level's own ENDF
                        // MF=4 (op-tm9f). Isotropic-CM only when the evaluation
                        // carries none for this level -- sampling every inelastic
                        // collision isotropically understates <mu>, inflating
                        // Sigma_tr, suppressing leakage and raising k.
                        Inelastic::Level { q, mt } => {
                            ct_mt = mt as i32;
                            nuc.sample_level_inelastic_scatter(mt, q, e, u, seed)
                        }
                        Inelastic::Continuum { q } => {
                            nuc.sample_inelastic_emission_capped(91, e, u, q, two_body_cap, seed)
                        }
                    };
                    let u2 = material.lab_direction(nuc_idx, u2, seed);
                    // Inelastic is a scattering reaction and belongs in the
                    // nu-scatter matrix. Omitting it leaves the FAST groups
                    // short: inelastic is where a fast neutron loses most of its
                    // energy on a heavy nuclide.
                    if let Some(t) = tally {
                        score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w, ScatterEmission::Primary, u.u * u2.u + u.v * u2.v + u.w * u2.w, &hist);
                    }
                    if let Some(x) = extra.as_deref_mut() {
                        x.each_tally(|t, batch| {
                        score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w, ScatterEmission::Primary, u.u * u2.u + u.v * u2.v + u.w * u2.w, &hist);
                    });
                    }
                    e = e2;
                    u = u2;
                } else if group == Rg::N2n {
                    // (n,2n): the MT=16 Q is not carried here, so the cap stays at the
                    // elastic CM energy as before. Sharing the available energy between
                    // the two emitted neutrons is a separate gap (GitHub #192).
                    if wants_mu {
                        sampled_mu = Some(replayed_mu(*seed, |axis, s| nuc.sample_inelastic_emission_capped(16, e, axis, 0.0, two_body_cap, s).1));
                    }
                    let (e2, u2) = nuc.sample_inelastic_emission_capped(16, e, u, 0.0, two_body_cap, seed);
                    // The extra neutrons are copies of the primary, as OpenMC makes them
                    // (`src/physics.cpp:1195`).
                    let (sec_e2, sec_u2) = (e2, u2);
                    let u2 = material.lab_direction(nuc_idx, u2, seed);
                    // The secondary is drawn above unconditionally and only its
                    // EMISSION is gated, so the yield-2 ablation
                    // (`Nuclide::with_unit_n2n_multiplicity`) leaves both arms'
                    // RNG streams in exact lockstep.
                    if nuc.emits_n2n_secondary() && e2 >= vr.energy_cutoff_ev {
                        // Secondary from the same collision: continues the
                        // shared stream at its current position, as before.
                        if vr.bank_secondaries {
                            next_bank.push(Site { wgt: w, time: time_s, ..Site {
                                r,
                                u: sec_u2,
                                e: sec_e2,
                                delayed_group: my_group,
                                parent_lifetime_s: 0.0,
            time: 0.0,
                                wgt: 1.0,
                                ifp_ancestor: None,
                                born: Some(WindowState { ww_factor: 0.0, ..ww_state }),
                            } });
                        } else {
                            stack.push((
                            Site {
                                r,
                                u: sec_u2,
                                e: sec_e2,
                                delayed_group: my_group,
                                parent_lifetime_s: 0.0,
            time: 0.0,
                                wgt: 1.0,
                                ifp_ancestor: None,
                                born: Some(WindowState { ww_factor: 0.0, ..ww_state }),
                            },
                            w,
                            None,
                            ww_state,
                            // An (n,2n) second neutron is created here, so its
                            // clock starts at the collision time.
                            time_s,
                        ));
                        }
                    }
                    // Multiplicity counts: this is a NU-scatter matrix, so every
                    // neutron actually emitted scores its own (E_in, E_out). The
                    // secondary is scored only when emitted, matching its gate.
                    if let Some(t) = tally {
                        score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w, ScatterEmission::Primary, u.u * u2.u + u.v * u2.v + u.w * u2.w, &hist);
                        if nuc.emits_n2n_secondary() {
                            score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, sec_e2, r, w, ScatterEmission::Secondary, u.u * sec_u2.u + u.v * sec_u2.v + u.w * sec_u2.w, &hist);
                        }
                    }
                    if let Some(x) = extra.as_deref_mut() {
                        x.each_tally(|t, batch| {
                        score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w, ScatterEmission::Primary, u.u * u2.u + u.v * u2.v + u.w * u2.w, &hist);
                        if nuc.emits_n2n_secondary() {
                            score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, sec_e2, r, w, ScatterEmission::Secondary, u.u * sec_u2.u + u.v * sec_u2.v + u.w * sec_u2.w, &hist);
                        }
                    });
                    }
                    e = e2;
                    u = u2;
                } else if group == Rg::N3n {
                    // (n,3n): yield 3 -- the primary down-scatters and TWO extra neutrons
                    // are emitted. Before 2026-09-16 there was no branch here at all:
                    // MT=17 is inside MT=1, so the collision still happened but fell
                    // through to the ELASTIC arm and both extras were silently lost.
                    //
                    // Below the MT=17 threshold `x.n3n` is exactly 0, so this condition
                    // coincides with the old `else` boundary and the partition is
                    // bit-identical to before -- which is why adding it does not move any
                    // reactor-spectrum result.
                    if wants_mu {
                        sampled_mu = Some(replayed_mu(*seed, |axis, s| nuc.sample_inelastic_emission_capped(17, e, axis, 0.0, two_body_cap, s).1));
                    }
                    let (e2, u2) = nuc.sample_inelastic_emission_capped(17, e, u, 0.0, two_body_cap, seed);
                    // The extra neutrons are copies of the primary, as OpenMC makes them
                    // (`src/physics.cpp:1195`).
                    let secondary_u = u2;
                    let u2 = material.lab_direction(nuc_idx, u2, seed);
                    for _ in 0..2 {
                        let (se, su) = (e2, secondary_u);
                        if nuc.emits_n2n_secondary() && e2 >= vr.energy_cutoff_ev {
                            if vr.bank_secondaries {
                                next_bank.push(Site { wgt: w, time: time_s, ..Site {
                                    r,
                                    u: su,
                                    e: se,
                                    delayed_group: my_group,
                                    parent_lifetime_s: 0.0,
            time: 0.0,
                                    wgt: 1.0,
                                    ifp_ancestor: None,
                                    born: Some(WindowState { ww_factor: 0.0, ..ww_state }),
                                } });
                            } else {
                                stack.push((
                                Site {
                                    r,
                                    u: su,
                                    e: se,
                                    delayed_group: my_group,
                                    parent_lifetime_s: 0.0,
            time: 0.0,
                                    wgt: 1.0,
                                    ifp_ancestor: None,
                                    born: Some(WindowState { ww_factor: 0.0, ..ww_state }),
                                },
                                w,
                                None,
                                ww_state,
                                time_s,
                            ));
                            }
                            if let Some(t) = tally {
                                score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, se, r, w, ScatterEmission::Secondary, u.u * su.u + u.v * su.v + u.w * su.w, &hist);
                            }
                            if let Some(x) = extra.as_deref_mut() {
                                x.each_tally(|t, batch| {
                                score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, se, r, w, ScatterEmission::Secondary, u.u * su.u + u.v * su.v + u.w * su.w, &hist);
                            });
                            }
                        }
                    }
                    if let Some(t) = tally {
                        score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w, ScatterEmission::Primary, u.u * u2.u + u.v * u2.v + u.w * u2.w, &hist);
                    }
                    if let Some(x) = extra.as_deref_mut() {
                        x.each_tally(|t, batch| {
                        score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w, ScatterEmission::Primary, u.u * u2.u + u.v * u2.v + u.w * u2.w, &hist);
                    });
                    }
                    e = e2;
                    u = u2;
                } else if group == Rg::Mt5 || group == Rg::Other {
                    // MT=5 "(n,anything)" and the other neutron-emitting
                    // reactions (GitHub #365 audit), as OpenMC's
                    // `inelastic_scatter`: one neutron is sampled, a whole
                    // yield adds copies of it, any other yield multiplies the
                    // weight (`src/physics.cpp:1192-1202`, gh:#2150).
                    if wants_mu {
                        sampled_mu = Some(replayed_mu(*seed, |axis, s| {
                            if group == Rg::Mt5 {
                                nuc.sample_inelastic_emission_capped(5, e, axis, 0.0, two_body_cap, s).1
                            } else {
                                nuc.sample_other_emission_capped(crate::physics::scatter::other_block_cutoff(&x, xi), e, axis, two_body_cap, s).u
                            }
                        }));
                    }
                    let (e2, u2, outcome) = if group == Rg::Mt5 {
                        let (e2, u2) = nuc.sample_inelastic_emission_capped(5, e, u, 0.0, two_body_cap, seed);
                        (e2, u2, YieldOutcome::from_yield(nuc.mt5_yield(e)))
                    } else {
                        let o = nuc.sample_other_emission_capped(crate::physics::scatter::other_block_cutoff(&x, xi), e, u, two_body_cap, seed);
                        ct_mt = o.mt;
                        (o.e, o.u, o.outcome)
                    };
                    // The yield's weight before and after, and the neutrons
                    // beyond the primary that nu-scatter counts.
                    let w_in = w;
                    other_yield = match outcome {
                        YieldOutcome::Copies(n) => 1.0 + f64::from(n as u32),
                        YieldOutcome::Weight(y) => y,
                    };
                    let (copies, extra_nu) = match outcome {
                        YieldOutcome::Copies(n) => (n, None),
                        YieldOutcome::Weight(y) => {
                            w *= y;
                            (0, Some(w_in * (y - 1.0)))
                        }
                    };
                    // The secondaries keep their own direction; only the
                    // primary is resampled (`physics.cpp`).
                    let secondary_u = u2;
                    let u2 = material.lab_direction(nuc_idx, u2, seed);
                    let mu2 = u.u * u2.u + u.v * u2.v + u.w * u2.w;
                    for _ in 0..copies {
                        // `create_secondary` makes none below the energy cutoff.
                        if e2 >= vr.energy_cutoff_ev {
                            let born = WindowState { ww_factor: 0.0, ..ww_state };
                            let secondary = Site { r, u: secondary_u, e: e2, delayed_group: my_group, parent_lifetime_s: 0.0, time: time_s, wgt: w, ifp_ancestor: None, born: Some(born) };
                            if vr.bank_secondaries {
                                next_bank.push(secondary);
                            } else {
                                stack.push((secondary, w, None, born, time_s));
                            }
                        }
                        if let Some(t) = tally {
                            score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w, ScatterEmission::Secondary, mu2, &hist);
                        }
                        if let Some(x) = extra.as_deref_mut() {
                            x.each_tally(|t, batch| {
                                score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w, ScatterEmission::Secondary, mu2, &hist);
                            });
                        }
                    }
                    if let Some(t) = tally {
                        score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w_in, ScatterEmission::Primary, mu2, &hist);
                        if let Some(wx) = extra_nu {
                            score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, wx, ScatterEmission::YieldExtra, mu2, &hist);
                        }
                    }
                    if let Some(x) = extra.as_deref_mut() {
                        x.each_tally(|t, batch| {
                            score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w_in, ScatterEmission::Primary, mu2, &hist);
                            if let Some(wx) = extra_nu {
                                score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, wx, ScatterEmission::YieldExtra, mu2, &hist);
                            }
                        });
                    }
                    e = e2;
                    u = u2;
                    if w == 0.0 {
                        break; // a zero yield ends the history
                    }
                } else {
                    // Scattering. Below its cutoff a moderator nuclide carrying an
                    // S(α,β) table thermalizes via the bound-atom law (lab-frame
                    // outgoing energy + cosine, up-scatter allowed); otherwise the
                    // free-gas / anisotropic-elastic kernel applies as before.
                    // ANCHOR: scatter_fork (mdBook include, Monte Carlo tutorial rung 2, gh:#524)
                    let (e2, u2, mu_lab) = nuc.sample_elastic_or_bound_mu(e, u, mat_temp, &x, xi, seed);
                    // ANCHOR_END: scatter_fork
                    sampled_mu = Some(mu_lab);
                    let u_sampled = u2;
                    let u2 = material.lab_direction(nuc_idx, u2, seed);
                    // Isotropic-in-lab replaced the direction: upstream then
                    // takes the dot product (`src/physics.cpp`, `scatter`).
                    if u2.u != u_sampled.u || u2.v != u_sampled.v || u2.w != u_sampled.w {
                        sampled_mu = None;
                    }
                    // Scattering-matrix estimator: score the (E_in, E_out) pair
                    // BEFORE `e` is overwritten, so a tally carrying both an
                    // EnergyFilter and an EnergyOutFilter bins one element of
                    // Sigma_s,g->g'. `e2` may exceed `e` -- thermal up-scatter
                    // is real physics here, not an error to clamp away.
                    //
                    // A tally without an outgoing-energy filter is unaffected:
                    // it would bin this event by incoming energy alone, which is
                    // why only ScatterN/Events receive weight and the flux score
                    // is left to the track-length estimator (see
                    // `score_scatter_matrix`).
                    if let Some(t) = tally {
                        score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w, ScatterEmission::Primary, u.u * u2.u + u.v * u2.v + u.w * u2.w, &hist);
                    }
                    if let Some(x) = extra.as_deref_mut() {
                        x.each_tally(|t, batch| {
                        score_scatter_matrix_full(batch, t, cell_idx, m, leaf.universe, e, e2, r, w, ScatterEmission::Primary, u.u * u2.u + u.v * u2.v + u.w * u2.w, &hist);
                    });
                    }
                    e = e2;
                    u = u2;
                }
                // Roulette on the weight survival biasing reduced, AFTER the
                // scatter and the URR advance, as `sample_neutron_reaction`
                // does (`src/physics.cpp:169-171`). ~~Played before the
                // reaction draw~~ until 2026-12-24 (gh:#2201), which shifted
                // the random stream. Only without weight windows (gh:#684).
                if vr.survival_biasing && vr.weight_windows.is_none() {
                    let (cutoff, survive) = if vr.survival_normalization {
                        (vr.weight_cutoff * w_birth, vr.weight_survive * w_birth)
                    } else {
                        (vr.weight_cutoff, vr.weight_survive)
                    };
                    if w < cutoff {
                        w = russian_roulette(w, survive, seed);
                        if w == 0.0 {
                            // OpenMC advances the URR stream before the
                            // roulette; a secondary of this history reads it.
                            if e != urr_e_last {
                                urr_seed = crate::rng::lcg::future_seed(
                                    urr_advance_count(nuclides, urr_start.is_some()),
                                    urr_seed,
                                );
                                urr_e_last = e;
                            }
                            record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::Rouletted, cell_idx, Some(m));
                            score_reaction_tallies(tally, extra.as_deref_mut(), batch, &reaction_point, ct_mt, e, material, nuclides, &mut xs_memo.nuc);
                            score_analog_tallies(
                                tally, extra.as_deref_mut(), batch, &reaction_point,
                                &CollisionOutcome { scatter: true, mt: ct_mt, e_out: e, u_out: u, nuclide: nuc_idx, micro: [x.total, x.absorption, x.fission, x.nu_fission], k: k_running, survival_biasing: true, scatter_yield: match group { Rg::N2n => 2.0, Rg::N3n => 3.0, _ => other_yield }, mu: sampled_mu },
                                nuclides, material, &mut xs_memo.nuc, &next_bank[bank_before..],
                             vr.bank_secondaries,
                            );
                            break 'history;
                        }
                    }
                }
                score_reaction_tallies(tally, extra.as_deref_mut(), batch, &reaction_point, ct_mt, e, material, nuclides, &mut xs_memo.nuc);
                score_analog_tallies(
                    tally, extra.as_deref_mut(), batch, &reaction_point,
                    &CollisionOutcome { scatter: true, mt: ct_mt, e_out: e, u_out: u, nuclide: nuc_idx, micro: [x.total, x.absorption, x.fission, x.nu_fission], k: k_running, survival_biasing: vr.survival_biasing, scatter_yield: match group { Rg::N2n => 2.0, Rg::N3n => 3.0, _ => other_yield }, mu: sampled_mu },
                    nuclides, material, &mut xs_memo.nuc, &next_bank[bank_before..],
                 vr.bank_secondaries,
                );
                if ct_on {
                    let progeny = (next_bank.len() - ct_bank_start) as u64 + ct_pops - 1 + stack.len() as u64;
                    record_collision_track(
                        &mut extra, geom, materials, nuclides, r, u, ct_e_last, e, time_s, w, ct_mt,
                        my_group, cell_idx, leaf.universe, m, nuc_idx, collisions, progeny,
                    );
                }
                // `weight_window_checkpoint_collision` — AFTER the outgoing
                // energy is set, because the window is resolved in energy and
                // the particle's importance is that of where it is going, not
                // where it came from.
                // Outside the window mesh or energy range, a neutron plays
                // the survival-biasing roulette instead (`src/physics.cpp:67-72`).
                let outside = vr.weight_windows.as_ref().is_some_and(|ww| ww.look_up(r, e).is_none());
                if outside && vr.survival_biasing {
                    let (cutoff, survive) = if vr.survival_normalization {
                        (vr.weight_cutoff * w_birth, vr.weight_survive * w_birth)
                    } else {
                        (vr.weight_cutoff, vr.weight_survive)
                    };
                    if w < cutoff {
                        w = russian_roulette(w, survive, seed);
                    }
                }
                let killed = w == 0.0
                    || weight_window_checkpoint(
                        vr,
                        r,
                        u,
                        e,
                        &mut w,
                        &mut ww_state,
                        seed,
                        my_group,
                        time_s,
                        &mut stack,
                        vr.bank_secondaries.then_some(&mut *next_bank),
                        false,
                    );
                // One state per collision, with the weight the window left:
                // OpenMC writes it at the next flight, or at death.
                let (state_w, event) = if killed { (0.0, TrackEvent::Rouletted) } else { (w, TrackEvent::Scatter) };
                record_track_state(&mut tracks, observe, r, u, e, time_s, state_w, event, cell_idx, Some(m));
                if killed {
                    break 'history;
                }
                if matches!(path.tracking, TrackingMethod::Surface) {
                    carried = carry_after_collision(geom, path, d_col, u, near_surface);
                }
            } else {
                // ── Boundary crossing ──────────────────────────────────────
                // A delta flight may reach the boundary from another cell than
                // it started in: find the cell just inside it.
                let moved = if skips {
                    geom.locate(stream(r, u, (d_bound.distance - OPENMC_TINY_BIT).max(0.0)), u, SurfaceToken::NONE)
                        .filter(|at| at.levels.len() > d_bound.coord_level)
                } else {
                    None
                };
                let (path, leaf, cell_idx, cell_instance) = match moved {
                    Some(at) => {
                        let leaf = *at.leaf();
                        let instance = distribcell.and_then(|d| d.instance_of(geom, &at.levels));
                        hist.material = at.material;
                        hist.set_levels(at.levels.iter().map(|c| (c.cell, c.universe)));
                        (at, leaf, leaf.cell, instance)
                    }
                    None => (path, leaf, cell_idx, cell_instance),
                };
                hist.crossed_boundary();
                path_cm += d_bound.distance;
                time_s += flight_time(d_bound.distance, e);
                lifetime_s += flight_time(d_bound.distance, e);
                r = stream(r, u, d_bound.distance);
                match d_bound.crossing {
                    Crossing::Surface(i_surf) => {
                        // `src/particle.cpp:376-385`: a surface-source
                        // crossing is recorded BEFORE the crossing when the
                        // surface carries a boundary condition and AFTER when
                        // it does not.
                        //
                        // That split is not a detail. On a BC surface the
                        // post-crossing state is either gone (vacuum) or
                        // reflected, and neither is what a replay wants; on an
                        // internal surface the post-crossing state IS the
                        // far-side starting point. A first version of this
                        // recorded only the "after" case, and so recorded
                        // **nothing at all** for a vacuum boundary - which is
                        // the surface a two-stage shielding run exists to
                        // record at.
                        let has_bc = !matches!(
                            geom.surfaces[i_surf].bc(),
                            BoundaryType::Transmissive
                        );
                        if has_bc {
                            let crossing = SurfaceCrossing { r, u, energy: e, weight: w, surface_idx: i_surf, time: time_s };
                            record_surface_crossing(surface_source.as_deref_mut(), extra.as_deref_mut(), crossing, |cell| {
                                (geom.surfaces[i_surf].bc(), path.levels.iter().any(|l| l.cell == cell), false)
                            });
                        }
                        let crossed =
                            geom.cross_surface_in_frame(i_surf, &path, d_bound.coord_level, r, u, seed);
                        // `handle_albedo`: the weight a boundary keeps is
                        // sent on; the rest is scored as leaked.
                        if let Some(albedo) = geom.albedo(i_surf).filter(|_| has_bc && crossed.alive) {
                            let lost = w * (1.0 - albedo);
                            score_leak(leak_batch, leak_edges, e, lost);
                            if let Some(x) = extra.as_deref_mut() {
                                x.leak(e, lost);
                            }
                            w *= albedo;
                        }
                        // Surface tallies (gh:#261, #2201). OpenMC scores
                        // them after the crossing: a leak at once, in the
                        // cell left; a reflection before and after turning;
                        // any other crossing once the new cell is found
                        // (next pass, `pending_surface`).
                        {
                            let turns = crossed.alive
                                && matches!(geom.surfaces[i_surf].bc(), BoundaryType::Reflective | BoundaryType::White);
                            let event = SurfaceEvent {
                                surface: i_surf,
                                r,
                                u,
                                sense: crate::tally::history_events::crossing_sign(geom, &path.levels, i_surf, d_bound.distance),
                                energy: e,
                                weight: w,
                                time: time_s,
                                cell_idx,
                                universe_idx: leaf.universe,
                                cell_instance,
                                cell_from: cell_idx,
                                material_from: hist.material_last,
                            };
                            if !crossed.alive || turns {
                                let mut here = hist;
                                here.levels_last = core::array::from_fn(|l| hist.levels[l].0);
                                here.n_levels_last = hist.n_levels;
                                score_surface(tally, extra.as_deref_mut(), batch, geom, &here, &event);
                                if turns {
                                    let after = SurfaceEvent { u: crossed.u, sense: -event.sense, material_from: hist.material, ..event };
                                    score_surface(tally, extra.as_deref_mut(), batch, geom, &here, &after);
                                }
                            } else {
                                pending_surface = Some(SurfaceEvent { r: crossed.r, u: crossed.u, ..event });
                            }
                        }
                        if !crossed.alive {
                            // Vacuum leak — `e` is the true escape energy
                            // (unchanged since the last collision).
                            leak_vacuum += 1;
                            score_leak(leak_batch, leak_edges, e, w);
                            if let Some(x) = extra.as_deref_mut() {
                                x.leak(e, w);
                            }
                            ends.record_leak();
                            record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::Leak, cell_idx, path.material);
                            break 'history;
                        }
                        let (r_at_surface, u_at_surface) = (r, u);
                        r = crossed.r;
                        u = crossed.u;
                        // Carry which SIDE of the surface the particle landed on,
                        // so the next `locate` cannot re-select the cell it just
                        // left (GitHub #168 — see `Geometry::cross_surface`).
                        on_surface = crossed.on_surface;
                        on_level = d_bound.coord_level;
                        // A surface that changed neither position nor
                        // direction: OpenMC searches on from the crossing's
                        // level (gh:#2150). Otherwise (a boundary condition)
                        // the next search starts at the root.
                        let passed = crossed.r.x.to_bits() == r_at_surface.x.to_bits()
                            && crossed.r.y.to_bits() == r_at_surface.y.to_bits()
                            && crossed.r.z.to_bits() == r_at_surface.z.to_bits()
                            && crossed.u.u.to_bits() == u_at_surface.u.to_bits()
                            && crossed.u.v.to_bits() == u_at_surface.v.to_bits()
                            && crossed.u.w.to_bits() == u_at_surface.w.to_bits();
                        // `surf_source_` with NO boundary condition: record
                        // AFTER the crossing. The far-side state is what a
                        // replayed particle must start from.
                        if !has_bc {
                            let crossing = SurfaceCrossing { r, u, energy: e, weight: w, surface_idx: i_surf, time: time_s };
                            record_surface_crossing(surface_source.as_deref_mut(), extra.as_deref_mut(), crossing, |cell| {
                                // The far side is only searched for when a
                                // cell filter asks for it.
                                let entered = geom
                                    .locate(r, u, on_surface)
                                    .is_some_and(|at| at.levels.iter().any(|l| l.cell == cell));
                                (BoundaryType::Transmissive, path.levels.iter().any(|l| l.cell == cell), entered)
                            });
                        }
                        // `weight_window_checkpoint_surface`.
                        if vr.weight_window_checkpoint_surface
                            && weight_window_checkpoint(
                            vr,
                            r,
                            u,
                            e,
                            &mut w,
                            &mut ww_state,
                            seed,
                            my_group,
                            time_s,
                            &mut stack,
                            vr.bank_secondaries.then_some(&mut *next_bank),
                            vr.weight_window_no_window_born_one,
                        ) {
                            record_track_state(&mut tracks, observe, r, u, e, time_s, 0.0, TrackEvent::Rouletted, cell_idx, path.material);
                            break 'history;
                        }
                        // One state per crossing, with the weight the window left.
                        record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::SurfaceCrossing, cell_idx, path.material);
                        if passed && matches!(path.tracking, TrackingMethod::Surface) {
                            let mut moved = path;
                            moved.advance(d_bound.distance);
                            carried = geom.relocate(moved, d_bound.coord_level, on_surface, Some(on_level));
                        }
                    }
                    Crossing::Lattice => {
                        record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::SurfaceCrossing, cell_idx, path.material);
                        on_surface = SurfaceToken::NONE;
                        if matches!(path.tracking, TrackingMethod::Surface) {
                            carried = geom.cross_lattice(path, d_bound.coord_level, d_bound.distance);
                        }
                    }
                    Crossing::None => {
                        // Streamed to infinity — a leak at the true escape energy.
                        leak_infinity += 1;
                        score_leak(leak_batch, leak_edges, e, w);
                        if let Some(x) = extra.as_deref_mut() {
                            x.leak(e, w);
                        }
                        ends.record_leak();
                        record_track_state(&mut tracks, observe, r, u, e, time_s, w, TrackEvent::Leak, cell_idx, path.material);
                        break 'history;
                    }
                }
            }
        }
        // A particle killed right after a scatter that changed its energy
        // still owes OpenMC's URR advance (`sample_neutron_reaction` advances
        // before any window or cutoff kill); the next particle reads it.
        if !urr_e_last.is_nan() && e != urr_e_last {
            urr_seed = crate::rng::lcg::future_seed(urr_advance_count(nuclides, urr_start.is_some()), urr_seed);
        }
    }
    if let Some(t) = tracks.as_deref_mut() {
        t.finish();
    }
    HistoryOutcome {
        urr_seed,
        production,
        k_collision,
        k_absorption,
        k_tracklength,
        delta_flight,
        ends,
        virtual_collisions,
        majorant_violations,
        delta_lost,
        collisions,
        lost_locate,
        stuck_events,
        stuck_path_cm,
        stuck_last_e,
        neg_dist,
        neg_level,
        neg_worst,
        neg_from_lattice,
        neg_from_surface,
        leak_vacuum,
        leak_infinity,
    }
}

/// [`keff_trigger_met`] on OpenMC's **combined** estimate, which is what
/// upstream's `check_keff_trigger` tests (`src/tallies/trigger.cpp:126-156`,
/// v0.16.0; gh:#2201). ~~The per-generation `k` alone~~ until 2026-12-24,
/// which is kept as the fallback where no combined estimate exists (a
/// delta-tracked flight).
fn keff_trigger_stops(settings: &KeffSettings, active: bool, active_k: &[f64], combined: Option<(f64, f64)>) -> bool {
    let (Some(trig), Some((k, sd))) = (settings.keff_trigger, combined) else {
        return keff_trigger_met(settings, active, active_k);
    };
    if !active || active_k.len() < settings.keff_trigger_min_active.max(2) {
        return false;
    }
    use crate::tally::trigger::TriggerMetric;
    let uncertainty = match trig.metric {
        TriggerMetric::Variance => sd * sd,
        TriggerMetric::StandardDeviation => sd,
        TriggerMetric::RelativeError => sd / k,
    };
    uncertainty <= trig.threshold
}

/// `check_triggers` (`src/tallies/trigger.cpp`): stop once the `k` trigger and
/// every tally trigger are met. A tally trigger alone also stops a run, from
/// `keff_trigger_min_active` active generations (gh:#2201).
fn triggers_stop(settings: &KeffSettings, active: bool, active_k: &[f64], combined: Option<(f64, f64)>, tally: Option<&Tally>) -> bool {
    let tally = tally.filter(|t| !t.triggers.is_empty());
    let keff_met = keff_trigger_stops(settings, active, active_k, combined);
    let Some(tally) = tally else {
        return keff_met;
    };
    let checkable = active && active_k.len() >= settings.keff_trigger_min_active.max(2);
    checkable && (settings.keff_trigger.is_none() || keff_met) && tally.trigger_ratio() <= 1.0
}

/// `k` trigger (GitHub #263): whether the eigenvalue's own uncertainty meets
/// the requested metric. Checked only on active generations, and only once
/// there are at least two of them — a standard error from one realisation is
/// not a number. Shared by the sequential and parallel paths (GitHub #461).
fn keff_trigger_met(settings: &KeffSettings, active: bool, active_k: &[f64]) -> bool {
    let Some(trig) = settings.keff_trigger else {
        return false;
    };
    // gh:#703: first checked at `keff_trigger_min_active` active generations
    // (default 20, never fewer than 2), as upstream checks triggers only from
    // `n_batches` on (`src/tallies/trigger.cpp:160-172`).
    if !active || active_k.len() < settings.keff_trigger_min_active.max(2) {
        return false;
    }
    let stats = crate::tally::trigger::BinStats {
        sum: active_k.iter().sum(),
        sum_sq: active_k.iter().map(|k| k * k).sum(),
    };
    let ratio = crate::tally::trigger::bin_ratio(stats, active_k.len(), &trig);
    crate::tally::trigger::satisfied(ratio)
}

/// Resample `n` sites for the next generation by uniform combing
/// ([`crate::physics::fission::comb_resample`], GitHub #460).
fn resample(bank: &[Site], n: usize, seed: &mut u64) -> Vec<Site> {
    // Uniform combing, as OpenMC's `synchronize_bank` (GitHub #460). ~~Each of
    // the `n` sites was drawn independently with replacement~~ until
    // 2026-09-30.
    crate::physics::fission::comb_resample(bank, n, seed)
}

/// The initial source of a CSG k-eigenvalue run: [`sample_box_source_openmc`]
/// on OpenMC's per-particle `STREAM_SOURCE` seeds (gh:#1386). ~~The synthetic
/// box source on the run's sequential stream (default)~~ was the default until
/// 2026-12-19, when OpenMC's seeding became the only one.
fn initial_source(
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    source_box: SourceBox,
    settings: &KeffSettings,
    seed: &mut u64,
) -> Vec<Site> {
    // `seed` is not drawn from: OpenMC's STREAM_SOURCE seeds each particle
    let _ = seed;
    let layout = settings.seeding.layout(settings.seed, settings.n_particles);
    if !settings.external_source.is_empty() {
        return sample_external_sources(geom, nuclides, &settings.external_source, &layout);
    }
    sample_box_source_openmc(
        geom,
        materials,
        nuclides,
        source_box,
        &layout,
        settings.source_only_fissionable,
        settings.source_energy_ev,
    )
}

/// `SCORE_IFP_*` (`src/tallies/tally_scoring.cpp:943-1002`): weight times the
/// ancestor's lifetime, weight when it was delayed (binned by its group under a
/// delayed-group filter), and weight. No flux: a collision tally that counts.
fn score_ifp(batch: &mut [f64], tally: &Tally, weight: f64, (group, lifetime): (usize, f64)) {
    let groups = tally.filters.iter().find_map(|f| match f {
        crate::tally::filter::FilterKind::DelayedGroup(g) => Some(&g.groups),
        _ => None,
    });
    let n_scores = tally.scores.len();
    for (i, score) in tally.scores.iter().enumerate() {
        let (value, bin) = match score {
            crate::tally::tally::ScoreType::IfpTimeNumerator => (lifetime * weight, 0),
            crate::tally::tally::ScoreType::IfpDenominator => (weight, 0),
            crate::tally::tally::ScoreType::IfpBetaNumerator if group > 0 => match groups {
                Some(groups) => match groups.iter().position(|&g| g == group - 1) {
                    Some(bin) => (weight, bin),
                    None => continue,
                },
                None => (weight, 0),
            },
            _ => continue,
        };
        if let Some(slot) = batch.get_mut(bin * n_scores + i) {
            *slot += value;
        }
    }
}

/// The next generation's source from the fission bank of generation `gen`
/// (0-based): ~~[`resample`] on the run's stream, or under
/// `SeedingMode::OpenMc`~~ (only seeding since 2026-12-19) `synchronize_bank`'s comb on
/// `init_seed(total_gen + gen + 1, STREAM_TRACKING)` ([`comb_resample_openmc`]).
pub(crate) fn resample_for_generation(
    settings: &KeffSettings,
    gen: usize,
    bank: &[Site],
    n: usize,
    seed: &mut u64,
) -> Vec<Site> {
    // `seed` is not drawn from: OpenMC's comb has its own seed
    let _ = seed;
    let layout = settings.seeding.layout(settings.seed, settings.n_particles);
    let mut s = layout.bank_comb_seed(gen as i64 + 1, 1);
    comb_resample_openmc(bank, n, &mut s)
}

/// The initial source from `settings.source` (`sample_external_source`): each
/// particle, on its own source stream, picks one of several sources by
/// strength and samples it.
fn sample_external_sources(
    geom: &Geometry,
    nuclides: &[Nuclide],
    sources: &[crate::source::source::IndependentSource],
    layout: &OpenMcRunLayout,
) -> Vec<Site> {
    let e_max = nuclides.iter().map(|n| n.data_energy_max()).fold(f64::INFINITY, f64::min);
    let strengths: Vec<f64> = sources.iter().map(|s| s.strength).collect();
    let choose = crate::source::distribution::DiscreteIndex::new(&strengths);
    (0..layout.n_particles as usize)
        .map(|i| {
            let mut seed = layout.source_seed(i as i64);
            let source = if sources.len() > 1 { &sources[choose.sample(&mut seed)] } else { &sources[0] };
            let inside = |r: Position| geom.locate(r, Direction::new(0.0, 0.0, 1.0), SurfaceToken::NONE).is_some();
            let (site, time) = source.sample_openmc(&mut seed, inside, e_max);
            Site { r: site.r, u: site.u, e: site.e, delayed_group: None, parent_lifetime_s: 0.0, time, wgt: site.wgt, ifp_ancestor: None, born: None }
        })
        .collect()
}

/// OpenMC's `MAX_SOURCE_REJECTIONS_PER_SAMPLE` (`include/openmc/source.h:33`).
const MAX_SOURCE_REJECTIONS_PER_SAMPLE: usize = 1_000_000;

/// OpenMC's initial source: source particle `i` (0-based) is sampled on its own
/// `seeds[STREAM_SOURCE]` ([`OpenMcRunLayout::source_seed`]), as
/// `initialize_source` does (`src/eigenvalue.cpp`), in
/// `IndependentSource::sample`'s order (`src/source.cpp`):
///
/// 1. position (`SpatialBox`: x, y, z), rejected while it is outside the
///    geometry or, when `only_fissionable`, outside a fissionable material;
/// 2. isotropic direction ([`isotropic_direction_openmc`], azimuth first);
/// 3. energy from OpenMC's default spectrum, Watt(0.988 MeV, 2.249 /MeV),
///    resampled at or above the data's maximum energy.
///
/// [`KeffSettings::source_energy_ev`] replaces step 3 with a fixed energy.
///
/// A box with `lower == upper` is a **point** source (`SpatialPoint`), which
/// draws no random number for the position.
///
/// ~~The energy was a fixed 2 MeV and a point drew three numbers~~
/// **CORRECTED 2026-12-23**: neither matched OpenMC, so no run started from the
/// same neutrons (gh:#2201). Other source energy distributions are not
/// supported. Gives up on a site after
/// [`MAX_SOURCE_REJECTIONS_PER_SAMPLE`] rejections, where OpenMC aborts.
/// ~~10 000~~ **CORRECTED 2026-12-23**: that dropped sites OpenMC finds, when
/// the fuel is a tiny part of the source box (17 of 400 on a TRISO lattice).
fn sample_box_source_openmc(
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    source_box: SourceBox,
    layout: &OpenMcRunLayout,
    only_fissionable: bool,
    energy_ev: Option<f64>,
) -> Vec<Site> {
    use crate::rng::distributions::{isotropic_direction_openmc, watt};
    let n = layout.n_particles as usize;
    let mut source: Vec<Site> = Vec::with_capacity(n);
    let point = source_box.lower == source_box.upper;
    // `data::energy_max`: the lowest of the nuclides' upper energies.
    let e_max = nuclides.iter().map(|n| n.data_energy_max()).fold(f64::INFINITY, f64::min);
    for i in 0..n {
        let mut seed = layout.source_seed(i as i64);
        for _ in 0..MAX_SOURCE_REJECTIONS_PER_SAMPLE {
            let r = if point {
                source_box.lower
            } else {
                Position::new(
                    source_box.lower.x + prn(&mut seed) * (source_box.upper.x - source_box.lower.x),
                    source_box.lower.y + prn(&mut seed) * (source_box.upper.y - source_box.lower.y),
                    source_box.lower.z + prn(&mut seed) * (source_box.upper.z - source_box.lower.z),
                )
            };
            // A point outside the geometry is rejected either way, as OpenMC
            // rejects a source site it cannot find a cell for.
            let Some(path) = geom.locate(r, Direction::new(0.0, 0.0, 1.0), SurfaceToken::NONE) else {
                continue;
            };
            // `Material::fissionable`: any of its nuclides can fission.
            let fissile = || {
                path.material.is_some_and(|m| {
                    materials[m]
                        .components
                        .iter()
                        .any(|c| nuclides[c.nuclide_idx].is_fissionable())
                })
            };
            if only_fissionable && !fissile() {
                continue;
            }
            let (dx, dy, dz) = isotropic_direction_openmc(&mut seed);
            // A `Discrete` distribution of one value draws nothing.
            let e = energy_ev.unwrap_or_else(|| {
                let mut e = watt(&mut seed, 0.988e6, 2.249e-6);
                for _ in 0..MAX_SOURCE_REJECTIONS_PER_SAMPLE {
                    if e < e_max {
                        break;
                    }
                    e = watt(&mut seed, 0.988e6, 2.249e-6);
                }
                e
            });
            source.push(Site {
                r,
                u: Direction::new(dx, dy, dz),
                e,
                delayed_group: None,
                parent_lifetime_s: 0.0,
            time: 0.0,
                wgt: 1.0,
                ifp_ancestor: None,
                born: None,
            });
            break;
        }
    }
    source
}

/// Shannon entropy \[bits\] of a generation's fission bank on `mesh`, taken
/// BEFORE the bank is resampled (OpenMC `src/eigenvalue.cpp:587`).
fn bank_entropy(mesh: &crate::tally::mesh::RegularMesh, bank: &[Site]) -> Option<f64> {
    let sites: Vec<crate::particle::bank::BankSite> = bank
        .iter()
        .map(|s| crate::particle::bank::BankSite {
            r: s.r,
            u: s.u,
            e: s.e,
            wgt: s.wgt,
            seed: 0,
        })
        .collect();
    mesh.shannon_entropy(&sites)
}

/// The run-level diagnostics of a CSG power iteration, folded in from each
/// history's [`HistoryOutcome`] in history order (so the sequential and
/// parallel drivers reduce identically).
#[derive(Debug, Clone, Copy, Default)]
struct RunTotals {
    virtual_collisions: u64,
    majorant_violations: u64,
    delta_lost: u64,
    collisions: u64,
    lost_locate: u64,
    stuck_events: u64,
    stuck_path_cm: f64,
    stuck_last_e: f64,
    neg_dist: u64,
    neg_level: u64,
    neg_worst: f64,
    neg_from_lattice: u64,
    neg_from_surface: u64,
    leak_vacuum: u64,
    leak_infinity: u64,
    histories: u64,
}

impl RunTotals {
    /// Fold in one history.
    fn absorb(&mut self, o: &HistoryOutcome) {
        self.virtual_collisions += o.virtual_collisions;
        self.majorant_violations += o.majorant_violations;
        self.delta_lost += o.delta_lost;
        self.collisions += o.collisions;
        self.lost_locate += o.lost_locate;
        self.stuck_events += o.stuck_events;
        self.stuck_path_cm += o.stuck_path_cm;
        self.neg_dist += o.neg_dist;
        self.neg_from_lattice += o.neg_from_lattice;
        self.neg_from_surface += o.neg_from_surface;
        if o.neg_dist > 0 {
            self.neg_level = o.neg_level;
        }
        self.neg_worst = self.neg_worst.min(o.neg_worst);
        if o.stuck_last_e > 0.0 {
            self.stuck_last_e = o.stuck_last_e;
        }
        self.leak_vacuum += o.leak_vacuum;
        self.leak_infinity += o.leak_infinity;
        self.histories += 1;
    }

    /// The run's [`KeffResult`].
    fn into_result(
        self,
        k_mean: f64,
        k_std: f64,
        k_combined: Option<(f64, f64)>,
        k_by_generation: Vec<f64>,
        entropy: Vec<f64>,
    ) -> KeffResult {
        if self.majorant_violations > 0 {
            log::warn!(
                "{} tentative collision sites had Sigma_t above the majorant: the \
                 majorant does not bound these materials as they are now (rebuild it \
                 after changing a temperature or density) and k is biased (gh:#721)",
                self.majorant_violations
            );
        }
        KeffResult {
            k_mean,
            k_std,
            k_combined,
            k_by_generation,
            entropy,
            virtual_collisions: self.virtual_collisions,
            majorant_violations: self.majorant_violations,
            delta_lost: self.delta_lost,
            collisions: self.collisions,
            lost_locate: self.lost_locate,
            stuck_events: self.stuck_events,
            stuck_path_cm: self.stuck_path_cm,
            neg_dist: self.neg_dist,
            neg_level: self.neg_level,
            neg_worst: self.neg_worst,
            neg_from_lattice: self.neg_from_lattice,
            neg_from_surface: self.neg_from_surface,
            stuck_last_e: self.stuck_last_e,
            leak_vacuum: self.leak_vacuum,
            leak_infinity: self.leak_infinity,
            histories: self.histories,
        }
    }
}

/// Mean and standard error of the mean (1σ) of the active-generation
/// eigenvalues — [`raffles::estimators::mean_and_stderr`]. ~~Four identical
/// private copies of this function lived in `physics::keff`,
/// `physics::transport_csg`, `physics::physics_mg` and
/// `pebble_beds::keff_delta`.~~ **MOVED 2026-10-02** (GitHub #500) after the
/// four were diffed and found character-identical; this driver still decides
/// which generations are active.

#[cfg(test)]
mod leakage_tests {
    use crate::geometry::cell::{inside};
    use super::*;
    use crate::geometry::cell::{Cell, HalfSpaceSense, RegionToken};
    use crate::geometry::surface::{BoundaryType, Sphere, SurfaceKind};
    use crate::geometry::universe::Universe;
    use crate::material::material::{Material, NuclideComponent};
    use crate::material::nuclide::Nuclide;
    use crate::physics::keff::KeffSettings;
    use crate::tally::filter::{EnergyFilter, FilterKind, MaterialFilter};
    use crate::tally::tally::{ScoreType, Tally, TallyBin};

    /// Godiva (HEU-MET-FAST-001) LOW-tier material + nuclide array, embedded data.
    fn godiva() -> (Vec<Material>, Vec<Nuclide>) {
        let nuclides = vec![
            Nuclide::from_core("U234").unwrap(),
            Nuclide::from_core("U235").unwrap(),
            Nuclide::from_core("U238").unwrap(),
        ];
        let m = Material::new(1, "Godiva", vec![
                NuclideComponent::new(0, 4.9184e-4),
                NuclideComponent::new(1, 4.4994e-2),
                NuclideComponent::new(2, 2.4984e-3),
            ], 293.6);
        (vec![m], nuclides)
    }

    /// Single HEU sphere of radius `r_cm` with boundary condition `bc`.
    fn heu_sphere(r_cm: f64, bc: BoundaryType) -> Geometry {
        Geometry::new(vec![SurfaceKind::sphere(0.0, 0.0, 0.0, r_cm, bc)], vec![Cell::material(
                1,
                inside(0).tokens(),
                0,
                293.6,
            )], vec![Universe::new(0, vec![0])], vec![], 0)
    }

    /// A 2-group (thermal/fast) energy × 1-material flux tally + a matching
    /// coarse leak grid, as the reactor-physics helper will build them.
    fn tally_and_leak_grid() -> (Tally, Vec<f64>) {
        let edges = vec![0.0, 0.625, 2.0e7];
        let tally = Tally::new(0, "rp", vec![
                FilterKind::energy(edges.clone()),
                FilterKind::material(vec![0]),
            ], vec![ScoreType::Flux, ScoreType::Absorption, ScoreType::NuFission]);
        (tally, edges)
    }

    fn settings() -> KeffSettings {
        KeffSettings::new(400, 10, 20)
    }

    fn src() -> SourceBox {
        SourceBox {
            lower: Position::new(-3.0, -3.0, -3.0),
            upper: Position::new(3.0, 3.0, 3.0),
        }
    }

    /// gh:#699: a model with a hole (a transmissive fuel sphere with NO cell
    /// outside it) loses every history that leaves the fuel. The run must be
    /// refused, not returned as a plausible `k`; the explicit tolerant limit
    /// (`max_lost_particles = u64::MAX`) restores the old behaviour, and a
    /// vacuum boundary on the same sphere loses nothing.
    #[test]
    fn a_model_with_a_hole_is_refused_not_returned_as_k() {
        let (mats, nucs) = godiva();
        let s = KeffSettings::new(100, 2, 3);
        let holed = heu_sphere(8.7407, BoundaryType::Transmissive);
        let err = crate::outrammc::Model::from_parts(&holed, &mats, src(), &s).run_tallied(&nucs, None).unwrap_err();
        let (lost, simulated) = err.lost_particles.expect("refused for lost particles");
        // gh:#699: stopped MID-RUN, at the first generation where the limit holds
        // (every history of the holed model is lost), not after all five.
        assert!(lost >= 10 && simulated < 500 && simulated % 100 == 0, "lost {lost} of {simulated}");
        assert!(err.to_string().contains("lost particles"), "{err}");

        let tolerant = KeffSettings { max_lost_particles: u64::MAX, ..s.clone() };
        let r = crate::outrammc::Model::from_parts(&holed, &mats, src(), &tolerant).run_tallied(&nucs, None).expect("tolerant");
        assert!(r.lost_locate >= 10, "lost_locate {}", r.lost_locate);

        let closed = heu_sphere(8.7407, BoundaryType::Vacuum);
        let ok = crate::outrammc::Model::from_parts(&closed, &mats, src(), &s).run_tallied(&nucs, None).expect("vacuum loses none");
        assert_eq!(ok.lost_locate, 0);
    }

    /// gh:#675: `normalise_tallies` divides each realization by the generation's
    /// source weight, so every bin's mean is the raw mean over `n_particles`, `k`
    /// is untouched, and the default (`false`) leaves the raw sums as recorded. On
    /// the sequential and the parallel driver.
    #[test]
    fn normalised_tallies_are_the_raw_ones_per_source_particle() {
        use crate::physics::keff::{ComputeType, ThreadCount};
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.7407, BoundaryType::Vacuum);
        for compute in [ComputeType::CpuSingleThread, ComputeType::CpuMultiThread(ThreadCount::Fixed(2))] {
            let run = |norm: bool| {
                let (mut t, _) = tally_and_leak_grid();
                let s = KeffSettings { compute, normalise_tallies: norm, ..KeffSettings::new(300, 2, 4) };
                let r = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run_tallied(&nucs, Some(&mut t)) { Ok(r) => r, Err(e) => panic!("{e}") };
                (r.k_by_generation, t.bins.iter().map(|b| b.mean_realized()).collect::<Vec<f64>>())
            };
            let (k_raw, raw) = run(false);
            let (k_norm, norm) = run(true);
            assert_eq!(k_raw, k_norm, "{compute:?}: normalising must not touch k");
            assert!(raw.iter().any(|v| *v > 0.0));
            for (r, n) in raw.iter().zip(&norm) {
                assert!((r / 300.0 - n).abs() <= 1e-12 * r.abs().max(1e-300), "{compute:?}: {r} / 300 vs {n}");
            }
        }
    }

    /// gh:#686: the parallel driver folds each chunk's per-history tally batches
    /// into one chunk batch (memory `PAR_CHUNK x n_bins`, not `n_particles x
    /// n_bins`). The tally stays thread-count independent bit for bit (1 vs 4
    /// threads), the flux is positive, and `k` is untouched by the reduction.
    #[test]
    fn chunked_tally_reduction_is_thread_count_independent() {
        use crate::physics::keff::{ComputeType, ThreadCount};
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.7407, BoundaryType::Vacuum);
        let run = |threads: usize| {
            let (mut t, _) = tally_and_leak_grid();
            let s = KeffSettings { compute: ComputeType::CpuMultiThread(ThreadCount::Fixed(threads)), ..KeffSettings::new(700, 2, 3) };
            let r = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run_tallied(&nucs, Some(&mut t)) { Ok(r) => r, Err(e) => panic!("{e}") };
            (r.k_by_generation, t.bins.iter().map(|b| (b.sum, b.sum_sq)).collect::<Vec<_>>())
        };
        let (k1, b1) = run(1);
        let (k4, b4) = run(4);
        assert_eq!(k1, k4);
        assert_eq!(b1, b4, "chunk reduction must not depend on the thread count");
        assert!(b1.iter().any(|(s, _)| *s > 0.0));
    }

    /// gh:#675: a triggered run reports how many active generations it realized
    /// (the count a tally must be read with), and it is below `n_active`;
    /// untriggered it equals `n_active`.
    #[test]
    fn active_generations_is_the_realization_count_even_when_a_trigger_stops_the_run() {
        use crate::tally::trigger::{Trigger, TriggerMetric};
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.7407, BoundaryType::Vacuum);
        let plain = KeffSettings::new(100, 2, 30);
        let r = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &plain).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
        assert_eq!(r.active_generations(&plain), 30);
        let trig = Trigger { metric: TriggerMetric::StandardDeviation, threshold: 1.0, ignore_zeros: false };
        let trg = KeffSettings { keff_trigger: Some(trig), keff_trigger_min_active: 5, ..plain.clone() };
        let r = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &trg).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
        assert_eq!(r.active_generations(&trg), 5, "stopped at the minimum, far below n_active");
    }

    /// gh:#699 items 2 and 5: a history cut off at `max_particle_events` is
    /// counted stuck and LOST (weight 0), never scored as a leak, and the
    /// balance `tracked = leaked + captured + fissions + lost` closes. With the
    /// default cap (1e6) nothing is cut off.
    #[test]
    fn a_capped_history_is_lost_not_leaked_and_the_balance_closes() {
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.7407, BoundaryType::Vacuum);
        let mut vr = crate::physics::variance_reduction::VarianceReduction::default();
        vr.max_particle_events = 1;
        let s = KeffSettings { variance_reduction: vr, ..KeffSettings::new(50, 1, 1) };
        let r = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
        assert!(r.stuck_events > 0, "a 1-event cap cuts histories off");
        let d = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &KeffSettings::new(50, 1, 1)).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
        assert_eq!(d.stuck_events, 0, "the default cap cuts nothing off");
    }

    /// gh:#698: a 2x2 lattice of a pin universe bounded by its own planes, which
    /// coincide with the tile edges (the issue's model: 20 000 / 20 000 histories
    /// lost before). The tie now resolves to the lattice edge and the token is
    /// applied only at the crossing's level, so a k-eigenvalue run through it
    /// loses no history, and the lost-particle limit is not triggered.
    #[test]
    fn a_lattice_of_tile_bounded_pins_loses_no_histories() {
        use crate::geometry::cell::CellFill;
        use crate::geometry::lattice::{Lattice, RectLattice};
        let (mats, nucs) = godiva();
        let (pitch, h) = (1.26_f64, 0.63_f64);
        let xp = |x0: f64, bc| SurfaceKind::x_plane(x0, bc);
        let yp = |y0: f64, bc| SurfaceKind::y_plane(y0, bc);
        let (v, t) = (BoundaryType::Vacuum, BoundaryType::Transmissive);
        let surfaces = vec![
            xp(0.0, v), xp(2.0 * pitch, v), yp(0.0, v), yp(2.0 * pitch, v),
            xp(-h, t), xp(h, t), yp(-h, t), yp(h, t),
        ];
        let hs = |i: usize, sense| RegionToken::HalfSpace { surface_idx: i, sense };
        let (out, ins, and) = (HalfSpaceSense::Outside, HalfSpaceSense::Inside, RegionToken::Intersection);
        let root = Cell::fill(
            1,
            vec![hs(0, out), hs(1, ins), and, hs(2, out), and, hs(3, ins), and],
            CellFill::Lattice(0),
            Position::ZERO,
        );
        let pin = Cell::material(
            2,
            vec![hs(4, out), hs(5, ins), and, hs(6, out), and, hs(7, ins), and],
            0,
            293.6,
        );
        let geom = Geometry::new(surfaces, vec![root, pin], vec![
                Universe::new(0, vec![0]),
                Universe::new(1, vec![1]),
            ], vec![Lattice::Rect(RectLattice::new(1, [2, 2, 1], Position::new(0.0, 0.0, -0.5), [pitch, pitch, 1.0], vec![1, 1, 1, 1]))], 0);
        let source = SourceBox { lower: Position::new(0.2, 0.2, -0.3), upper: Position::new(2.3, 2.3, 0.3) };
        let s = KeffSettings::new(300, 2, 3);
        let r = crate::outrammc::Model::from_parts(&geom, &mats, source, &s).run_tallied(&nucs, None).expect("no lost-particle refusal");
        assert_eq!(r.lost_locate, 0, "no history may be lost in a tile-bounded lattice");
        assert_eq!(r.neg_dist, 0);
        assert!(r.k_mean > 0.0);
    }

    /// gh:#692 unbiasedness: UFS leaves the expected `k` unchanged. Ten seeds of
    /// 400 particles x (5 + 15) on the Godiva sphere with and without a 4x4x4 UFS
    /// mesh; the difference of the ensemble means must be within four combined
    /// standard errors of the ensemble means (the seeds are fixed, so the result is
    /// deterministic). Prints the numbers for the record.
    #[test]
    fn uniform_fission_site_weighting_leaves_k_unbiased() {
        use crate::physics::variance_reduction::VarianceReduction;
        use crate::tally::mesh::RegularMesh;
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.7407, BoundaryType::Vacuum);
        let mesh = RegularMesh { lower_left: [-9.0; 3], upper_right: [9.0; 3], dimension: [4; 3] };
        let ens = |vr: VarianceReduction| -> (f64, f64) {
            let ks: Vec<f64> = (1..=10u64)
                .map(|seed| {
                    // Source-weight normalisation: with OpenMC's n_particles the
                    // UFS run is biased (the module's `TODO` note).
                    let s = KeffSettings {
                        variance_reduction: vr.clone(),
                        k_normalisation: crate::physics::keff::KNormalisation::SourceWeight,
                        ..KeffSettings::new(400, 5, 15).seed(seed)
                    };
                    (match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") }).k_mean
                })
                .collect();
            let m = ks.iter().sum::<f64>() / ks.len() as f64;
            let var = ks.iter().map(|k| (k - m) * (k - m)).sum::<f64>() / (ks.len() - 1) as f64;
            (m, (var / ks.len() as f64).sqrt())
        };
        let (mb, sb) = ens(VarianceReduction::default());
        let (mu, su) = ens(VarianceReduction::default().with_ufs(mesh));
        let sigma = (sb * sb + su * su).sqrt();
        println!("UFS ensemble: base k = {mb:.5} +- {sb:.5}, UFS k = {mu:.5} +- {su:.5}, diff = {:.5} ({:.2} sigma)", mu - mb, (mu - mb) / sigma);
        assert!((mu - mb).abs() < 4.0 * sigma, "UFS shifted k by {:.2} sigma", (mu - mb) / sigma);
    }

    /// gh:#692 flattening: with UFS the fission-site COUNT per mesh element is
    /// flatter than without. Godiva sphere, 8x8x8 mesh over [-9, 9], 20 000
    /// particles, 30 stepped generations; the metric is the coefficient of
    /// variation of the per-element site counts over the elements whose centre is
    /// inside 7.5 cm (a fixed set, so both runs are compared on the same
    /// elements), which must be lower with UFS.
    ///
    /// **Measured 2026-11-20:** CV 0.301 without UFS, 0.217 with. **The same
    /// measurement on a coarse 4x4x4 mesh with 2000 particles went the other way**
    /// (CV 0.100 without, 0.213 with): at 4 cm resolution Godiva's source is
    /// nearly uniform already, and UFS feeds the sampling noise of the measured
    /// source fraction (~13 % at ~60 sites per element) back into the site
    /// counts. UFS flattens a genuinely peaked source; it adds noise to a flat
    /// one. (A `max/min` over "elements with enough sites" is not used: UFS
    /// populates more elements, which changes the set it ranges over.)
    #[test]
    fn uniform_fission_site_weighting_flattens_the_site_count() {
        use crate::physics::variance_reduction::VarianceReduction;
        use crate::tally::mesh::{RegularMesh, RegularMeshExt};
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.7407, BoundaryType::Vacuum);
        let mesh = RegularMesh { lower_left: [-9.0; 3], upper_right: [9.0; 3], dimension: [8; 3] };
        let centre = |b: usize| {
            let (i, j, k) = (b / 64, (b / 8) % 8, b % 8);
            let c = |n: usize| -9.0 + 2.25 * (n as f64 + 0.5);
            (c(i), c(j), c(k))
        };
        let cv = |vr: VarianceReduction| -> f64 {
            let s = KeffSettings { variance_reduction: vr, ..KeffSettings::new(20000, 30, 0).seed(3) };
            let mut it = CsgPowerIteration::new(&geom, &mats, &nucs, src(), &s);
            for _ in 0..30 {
                if it.step(&geom, &mats, &nucs).is_none() {
                    break;
                }
            }
            let mut counts = vec![0.0f64; 512];
            for site in &it.source {
                if let Some(b) = mesh.get_bin(site.r) {
                    counts[b] += 1.0;
                }
            }
            let inside: Vec<f64> = (0..512)
                .filter(|&b| {
                    let (x, y, z) = centre(b);
                    (x * x + y * y + z * z).sqrt() < 7.5
                })
                .map(|b| counts[b])
                .collect();
            let m = inside.iter().sum::<f64>() / inside.len() as f64;
            let var = inside.iter().map(|c| (c - m) * (c - m)).sum::<f64>() / inside.len() as f64;
            var.sqrt() / m
        };
        let base = cv(VarianceReduction::default());
        let ufs = cv(VarianceReduction::default().with_ufs(mesh.clone()));
        println!("site-count CV over the inner elements: base {base:.3}, UFS {ufs:.3}");
        assert!(ufs < base, "UFS must flatten the site count: CV {ufs:.3} vs {base:.3}");
    }

    /// gh:#692: uniform fission site weighting is wired into the drivers. A
    /// one-element mesh has weight exactly 1 everywhere, so it reproduces the
    /// no-UFS run bit for bit (plumbing is a no-op). A 4x4x4 mesh over the
    /// sphere changes the stream, still returns a finite k near the no-UFS k
    /// (UFS leaves the expectation unchanged), and the sites it banks carry
    /// weight `1 / ufs_weight` rather than 1.
    #[test]
    fn uniform_fission_site_weighting_is_wired_into_the_drivers() {
        use crate::tally::mesh::RegularMesh;
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.7407, BoundaryType::Vacuum);
        let mesh = |n: usize| RegularMesh { lower_left: [-9.0; 3], upper_right: [9.0; 3], dimension: [n; 3] };
        let run = |vr: crate::physics::variance_reduction::VarianceReduction| {
            let s = KeffSettings {
                variance_reduction: vr,
                k_normalisation: crate::physics::keff::KNormalisation::SourceWeight,
                ..KeffSettings::new(400, 5, 15)
            };
            match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") }
        };
        let base = run(crate::physics::variance_reduction::VarianceReduction::default());
        let one = run(crate::physics::variance_reduction::VarianceReduction::default().with_ufs(mesh(1)));
        assert_eq!(base.k_by_generation, one.k_by_generation, "weight 1 everywhere is a no-op");
        let fine = run(crate::physics::variance_reduction::VarianceReduction::default().with_ufs(mesh(4)));
        assert!(fine.k_mean.is_finite() && (fine.k_mean - base.k_mean).abs() < 0.08, "k {} vs {}", fine.k_mean, base.k_mean);
        assert_ne!(base.k_by_generation, fine.k_by_generation, "a real mesh changes the run");

        // The sites carry 1/weight: bank one generation by hand through the helper.
        let vr = crate::physics::variance_reduction::VarianceReduction::default().with_ufs(mesh(2));
        let mk = |x: f64| Site { r: Position::new(x, 0.0, 0.0), u: Direction::new(1.0, 0.0, 0.0), e: 1.0e6, delayed_group: None, parent_lifetime_s: 0.0, time: 0.0, wgt: 1.0, ifp_ancestor: None, born: None };
        // 3 sites in the +x half, 1 in the -x half: weights differ by element.
        let source = vec![mk(3.0), mk(4.0), mk(5.0), mk(-3.0)];
        let mut source = source;
        let n_source = source.len();
        let g = vr_for_generation(&vr, &mut source, n_source, false);
        let (hi, lo) = (ufs_weight(&g, Position::new(3.0, 0.0, 0.0)), ufs_weight(&g, Position::new(-3.0, 0.0, 0.0)));
        assert!(lo > hi, "the sparse half gets the larger weight: {lo} vs {hi}");
        assert_eq!(ufs_weight(&vr, Position::new(3.0, 0.0, 0.0)), 1.0, "no per-generation weights: no biasing");
    }

    /// gh:#684: with survival biasing AND weight windows on, the cutoff roulette
    /// is not played. A window that covers every weight (lower bound far below
    /// any weight) never acts itself, so a run with `weight_cutoff = 1.0` (roulette
    /// at every sub-unit weight) must equal, bit for bit, the same run with
    /// `weight_cutoff = 0.0` (never). Control: without the window the cutoff DOES
    /// change the run.
    #[test]
    fn survival_biasing_with_weight_windows_plays_no_cutoff_roulette() {
        use crate::physics::weight_windows::WeightWindows;
        use crate::tally::mesh::RegularMesh;
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.7407, BoundaryType::Vacuum);
        let mesh = RegularMesh {
            lower_left: [-10.0; 3],
            upper_right: [10.0; 3],
            dimension: [1, 1, 1],
        };
        let ww = WeightWindows::new(mesh, vec![0.0, 2.0e7], vec![1.0e-9], vec![1.0e9]).unwrap();
        let run = |cutoff: f64, windowed: bool| {
            let mut vr = crate::physics::variance_reduction::VarianceReduction::default();
            vr.survival_biasing = true;
            vr.weight_cutoff = cutoff;
            if windowed {
                vr = vr.with_weight_windows(ww.clone());
            }
            let s = KeffSettings { variance_reduction: vr, ..KeffSettings::new(100, 1, 2) };
            (match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") }).k_by_generation
        };
        assert_eq!(run(1.0, true), run(0.0, true), "windows on: the cutoff must not act");
        assert_ne!(run(1.0, false), run(0.0, false), "control: windows off, it does");
    }

    /// gh:#703: the `k` trigger is not evaluated before
    /// `keff_trigger_min_active` active generations (default 20, never below 2),
    /// even when two generations would satisfy it.
    #[test]
    fn the_k_trigger_waits_for_its_minimum_of_active_generations() {
        use crate::tally::trigger::{Trigger, TriggerMetric};
        let trig = Trigger { metric: TriggerMetric::StandardDeviation, threshold: 1.0, ignore_zeros: false };
        let mut s = KeffSettings { keff_trigger: Some(trig), ..KeffSettings::default() };
        assert_eq!(s.keff_trigger_min_active, 20);
        let k: Vec<f64> = (0..25).map(|i| 1.0 + 1.0e-4 * (i % 3) as f64).collect();
        assert!(!keff_trigger_met(&s, true, &k[..2]), "2 generations never suffice");
        assert!(!keff_trigger_met(&s, true, &k[..19]), "below the minimum");
        assert!(keff_trigger_met(&s, true, &k[..20]), "at the minimum, sd < 1");
        s.keff_trigger_min_active = 0;
        assert!(!keff_trigger_met(&s, true, &k[..1]), "still at least 2");
        assert!(keff_trigger_met(&s, true, &k[..2]), "an explicit minimum of 0 restores 2");
        assert!(!keff_trigger_met(&s, false, &k), "inactive generations never");
    }

    /// [`CsgPowerIteration`] IS the single-thread reference, stepped: its
    /// per-generation `k` and its final mean match `outrammc::Model::run` (no
    /// tally) bit for bit, on a vacuum and on a reflective sphere (gh:#549).
    #[test]
    fn stepping_matches_run_keff_csg_seq_bit_for_bit() {
        let (mats, nucs) = godiva();
        for bc in [BoundaryType::Vacuum, BoundaryType::Reflective] {
            let g = heu_sphere(8.7407, bc);
            let s = settings();
            let whole = match crate::outrammc::Model::from_parts(&g, &mats, src(), &s).sequential().run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
            let mut it = CsgPowerIteration::new(&g, &mats, &nucs, src(), &s);
            let mut ks = Vec::new();
            let mut last = None;
            while let Some(r) = it.step(&g, &mats, &nucs) {
                ks.push(r.k);
                last = r.k_mean;
            }
            assert!(it.finished() && it.generations_done() == 30);
            assert_eq!(ks.iter().map(|k| k.to_bits()).collect::<Vec<_>>(), whole.k_by_generation.iter().map(|k| k.to_bits()).collect::<Vec<_>>());
            let (m, e) = last.expect("active generations ran");
            assert_eq!((m.to_bits(), e.to_bits()), (whole.k_mean.to_bits(), whole.k_std.to_bits()));
        }
    }

    /// Total leakage rate = mean over active generations of the summed leak
    /// spectrum, per source neutron.
    fn total_leak(bins: &[TallyBin], n_active: u64) -> f64 {
        bins.iter().map(|b| b.mean(n_active)).sum::<f64>() / 400.0
    }

    /// A **reflective** HEU sphere has no escape path, so the tallied leakage
    /// spectrum is ~0 (only pathological stuck histories could contribute, and
    /// HEU absorbs, so there are none).
    #[test]
    fn reflective_sphere_has_no_leakage() {
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.0, BoundaryType::Reflective);
        let (mut tally, edges) = tally_and_leak_grid();
        let mut leak = vec![TallyBin::default(); edges.len() - 1];
        let s = settings();
        let res = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run_full(&nucs, Some(&mut tally), &edges, Some(&mut leak), |_| {}) { Ok(r) => r, Err(e) => e.partial };
        assert!(
            res.k_mean > 0.5,
            "reflective HEU sphere should be supercritical-ish, k={}",
            res.k_mean
        );
        let leaked = total_leak(&leak, s.n_active as u64);
        assert!(
            leaked < 1.0e-6,
            "reflective sphere leaked {leaked} per source neutron (expected ~0)"
        );
        // Each active generation recorded one realization per leak bin.
        assert_eq!(leak[0].count, s.n_active as u64);
    }

    /// A **vacuum** HEU sphere below critical size leaks a substantial fraction
    /// of its neutrons; the tallied leakage spectrum must be strictly positive
    /// and populate the fast group (fission-source energy).
    #[test]
    fn vacuum_sphere_leaks() {
        let (mats, nucs) = godiva();
        let geom = heu_sphere(6.0, BoundaryType::Vacuum); // < Godiva critical radius
        let (mut tally, edges) = tally_and_leak_grid();
        let mut leak = vec![TallyBin::default(); edges.len() - 1];
        let s = settings();
        let _res = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run_full(&nucs, Some(&mut tally), &edges, Some(&mut leak), |_| {}) { Ok(r) => r, Err(e) => e.partial };
        let leaked = total_leak(&leak, s.n_active as u64);
        assert!(
            leaked > 0.05,
            "sub-critical vacuum HEU sphere should leak appreciably, got {leaked} per source neutron"
        );
        // Fast group (bin 1) carries leakage — neutrons escape near birth energy.
        assert!(
            leak[1].mean(s.n_active as u64) > 0.0,
            "fast-group leakage must be positive"
        );
    }

    /// `outrammc::Model::run` (no leakage sink) is byte-identical to before — the new
    /// path is opt-in only. Cross-check the single-thread eigenvalue is stable.
    #[test]
    fn plain_run_keff_csg_unchanged() {
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.0, BoundaryType::Vacuum);
        let s = settings();
        let a = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
        let b = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
        assert_eq!(
            a.k_by_generation, b.k_by_generation,
            "single-thread outrammc::Model::run must be bit-reproducible"
        );
    }

    /// The progress callback only observes (gh:#579): it is called once per
    /// generation, in order, with each generation's k, and the run's result
    /// is bit-identical to the run without it, on both the single-thread and
    /// the multi-thread path.
    #[test]
    fn the_progress_callback_observes_without_changing_the_run() {
        use crate::physics::keff::{ComputeType, ThreadCount};
        let (mats, nucs) = godiva();
        let geom = heu_sphere(8.7407, BoundaryType::Vacuum);
        let paths = [
            ComputeType::CpuSingleThread,
            ComputeType::CpuMultiThread(ThreadCount::Fixed(3)),
        ];
        for compute in paths {
            let s = KeffSettings {
                compute,
                ..settings()
            };
            let plain = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
            let mut seen = Vec::new();
            let watched = match crate::outrammc::Model::from_parts(&geom, &mats, src(), &s).run_with_progress(&nucs, None, |g| seen.push(g)) { Ok(r) => r, Err(e) => e.partial };
            assert_eq!(plain.k_by_generation, watched.k_by_generation, "{compute:?}");
            assert_eq!(plain.k_mean, watched.k_mean, "{compute:?}");
            assert_eq!(seen.len(), s.n_inactive + s.n_active);
            for (i, g) in seen.iter().enumerate() {
                assert_eq!(g.index, i);
                assert_eq!(g.k, watched.k_by_generation[i]);
                assert_eq!(g.active, i >= s.n_inactive);
            }
        }
    }
}

// At the end of the file, away from the rest of `CsgPowerIteration`, so that
// adding it (2026-10-13, GitHub #859) moved no line the lessons' code walks
// point at.
impl CsgPowerIteration {
    /// Where the next generation's neutrons start (the initial source before
    /// the first [`Self::step`]), as
    /// [`crate::physics::keff::PowerIteration::source_positions`] gives for
    /// the sphere. Reading it draws no random number.
    pub fn source_positions(&self) -> Vec<Position> {
        self.source.iter().map(|s| s.r).collect()
    }
}

// At the end of the file for the same reason (2026-10-14, GitHub #859).
impl CsgPowerIteration {
    /// **Shannon entropy of the fission source on `mesh`, in bits**: the
    /// source the next generation starts from (the initial source before the
    /// first [`Self::step`]), binned on the mesh, through the same
    /// [`raffles::estimators::shannon_entropy_bits`] the sphere iteration
    /// uses ([`crate::tally::mesh::RegularMeshExt::shannon_entropy`]).
    ///
    /// A source site of this iteration carries no weight, so every site
    /// counts one. A site outside the mesh is not counted, as in OpenMC
    /// (`src/eigenvalue.cpp`, `shannon_entropy`). `None` when no site lies in
    /// the mesh. Reading it draws no random number and changes nothing.
    ///
    /// The diagnostic is for judging `n_inactive`: the entropy drifts while
    /// the source is still settling and scatters about a level once it has.
    pub fn source_entropy(&self, mesh: &crate::tally::mesh::RegularMesh) -> Option<f64> {
        use crate::tally::mesh::RegularMeshExt;
        let mut counts = vec![0.0; mesh.n_bins()];
        for s in &self.source {
            if let Some(bin) = mesh.get_bin(s.r) {
                counts[bin] += 1.0;
            }
        }
        raffles::estimators::shannon_entropy_bits(&counts)
    }
}

// At the end of the file for the same reason (2026-10-17, GitHub #939).
impl CsgPowerIteration {
    /// **Change the number of neutrons per generation** from the next
    /// generation on: the current source is resampled to `n` sites by the
    /// same uniform comb every generation uses ([`resample`], OpenMC's
    /// `synchronize_bank`), on this iteration's own random stream, and each
    /// later generation transports `n` histories and divides its production
    /// by `n`.
    ///
    /// For the beginner `MCSettings` presets (gh:#939): the source is
    /// converged cheaply at ~1000 neutrons per generation, then raised to the
    /// production population. A run that never calls this draws exactly what
    /// it drew before. `n = 0`, the current population, or an empty source
    /// does nothing.
    pub fn set_population(&mut self, n: usize) {
        if n == 0 || self.source.is_empty() || n == self.settings.n_particles {
            return;
        }
        self.comb_source(n, None);
        self.settings.n_particles = n;
    }

    /// Neutrons per generation the next [`Self::step`] transports.
    pub fn population(&self) -> usize {
        self.settings.n_particles
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Scored stepping: extra tallies, per-generation totals and IFP (gh #940).
// At the end of the file for the same reason as the blocks above.
// ─────────────────────────────────────────────────────────────────────────────

/// **More tallies and leakage grids, scored on one run beside each other**
/// (gh #940, the beginner `Diagnostics`).
///
/// The transport kernel takes one tally; a run that answers several
/// questions at once (a six-factor split, a fine spectrum, a mesh map) needs
/// several, each with its own filters. Each tally here gets its own
/// per-generation batch, and each leakage grid its own per-generation
/// accumulator; [`CsgPowerIteration::step_scored`] fills them, and the caller
/// either [`Self::flush`]es a generation into the persistent bins as one
/// realization (an active generation) or [`Self::discard`]s it (an inactive
/// one).
///
/// **Scoring draws no random number**, so adding or removing a tally changes
/// no history: every tally sees exactly the events it would see alone, and
/// gives the same numbers bit for bit (pinned by
/// `extra_scoring_changes_nothing_and_matches_a_lone_tally`).
///
/// Only surface tracking scores extras. ~~[`CsgPowerIteration`] runs without
/// majorants, so the delta-tracking estimators never apply.~~ **CORRECTED
/// 2026-10-18 (gh #926):** it carries majorants when given
/// [`CsgPowerIteration::with_majorants`]; extras are still not scored inside
/// a delta-tracked region, so the beginner run refuses diagnostics on a
/// model that has one.
#[derive(Debug, Clone, Default)]
pub struct ExtraScoring {
    tallies: Vec<Tally>,
    batches: Vec<Vec<f64>>,
    leak_edges: Vec<Vec<f64>>,
    leak_bins: Vec<Vec<TallyBin>>,
    leak_batches: Vec<Vec<f64>>,
    /// Collision tracks (gh:#1392). `None` unless
    /// [`Self::with_collision_track`] was called, which is every run before
    /// it: nothing recorded, nothing drawn.
    collision_track: Option<crate::physics::collision_track::CollisionTrackBank>,
    /// OpenMC's per-particle k estimators (gh:#2151). `None` unless
    /// [`Self::with_k_estimators`] was called.
    k_estimators: Option<KEstimatorAccumulator>,
    /// Surface-source crossings of the active generations (gh:#2201), and how
    /// many of them earlier generations kept. `None` unless
    /// [`Self::with_surface_source`] was called.
    surface_source: Option<(SurfaceSource, usize)>,
    /// Sum each parallel history's scores on their own before adding them to
    /// the chunk, as the run's own tally is summed, so an extra tally has the
    /// bits it would have alone ([`Self::per_history`]).
    per_history: bool,
}

/// One generation's sums of OpenMC's three k estimators (gh:#2151), before
/// division by the source weight: `keff_tally_collision`,
/// `keff_tally_absorption` and `keff_tally_tracklength`
/// (OpenMC v0.16.0 `src/particle.cpp:314,399`, `src/physics.cpp:672`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct KEstimatorSums {
    /// Σ `wgt·Σνf/Σt` over collisions (macroscopic, the collision material).
    pub collision: f64,
    /// Σ `wgt·νσf/σa` of the sampled nuclide over analog absorptions
    /// (under survival biasing, the absorbed weight times the same ratio).
    pub absorption: f64,
    /// Σ `wgt·d·Σνf` over surface-tracked flights.
    pub tracklength: f64,
}

/// The generation's sums and the open history's, added to the generation
/// when the history ends, as OpenMC adds a particle's `keff_tally_*` to
/// the globals at its death (`src/particle.cpp:574-600`).
#[derive(Debug, Clone, Copy, Default)]
struct KEstimatorAccumulator {
    generation: KEstimatorSums,
    history: KEstimatorSums,
}

impl KEstimatorAccumulator {
    fn close_history(&mut self) {
        self.generation.collision += self.history.collision;
        self.generation.absorption += self.history.absorption;
        self.generation.tracklength += self.history.tracklength;
        self.history = KEstimatorSums::default();
    }
}

impl ExtraScoring {
    /// Nothing to score yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sum parallel histories as the run's own tally is summed (one history,
    /// then the next). Without it an extra tally's sums are associated event
    /// by event within a chunk, which differs in the last bits. The
    /// sequential driver needs nothing: it adds event by event either way.
    #[must_use]
    pub(crate) fn per_history(mut self) -> Self {
        self.per_history = true;
        self
    }

    /// The tallies, with their accumulated bins, in the order added.
    pub(crate) fn into_tallies(self) -> Vec<Tally> {
        self.tallies
    }

    /// Scale this batch's tally sums, before [`Self::flush`].
    pub(crate) fn scale(&mut self, norm: f64) {
        for b in &mut self.batches {
            b.iter_mut().for_each(|v| *v *= norm);
        }
    }

    /// Add a tally (its bins are reset); returns its index.
    pub fn add_tally(&mut self, mut tally: Tally) -> usize {
        let n = tally.n_bins();
        tally.bins = vec![TallyBin::default(); n];
        self.tallies.push(tally);
        self.batches.push(vec![0.0; n]);
        self.tallies.len() - 1
    }

    /// Add a leakage grid: ascending energy edges \[eV\], `edges.len() - 1`
    /// bins, each counting the weight of neutrons that leak at an energy in
    /// it (the tail-drop convention of `EnergyFilter`). Returns its index.
    pub fn add_leak_grid(&mut self, edges: Vec<f64>) -> usize {
        let n = edges.len().saturating_sub(1);
        self.leak_edges.push(edges);
        self.leak_bins.push(vec![TallyBin::default(); n]);
        self.leak_batches.push(vec![0.0; n]);
        self.leak_edges.len() - 1
    }

    /// Every tally, in the order added.
    pub fn tallies(&self) -> &[Tally] {
        &self.tallies
    }

    /// Every leakage grid's edges, in the order added.
    pub fn leak_grids(&self) -> &[Vec<f64>] {
        &self.leak_edges
    }

    /// Tally `i`, with its persistent (flushed) bins.
    pub fn tally(&self, i: usize) -> &Tally {
        &self.tallies[i]
    }

    /// Tally `i`'s scores of the generation just stepped, not yet flushed.
    pub fn batch(&self, i: usize) -> &[f64] {
        &self.batches[i]
    }

    /// Leakage grid `i`'s edges \[eV\].
    pub fn leak_edges(&self, i: usize) -> &[f64] {
        &self.leak_edges[i]
    }

    /// Leakage grid `i`'s persistent bins.
    pub fn leak_bins(&self, i: usize) -> &[TallyBin] {
        &self.leak_bins[i]
    }

    /// Leakage grid `i`'s counts of the generation just stepped.
    pub fn leak_batch(&self, i: usize) -> &[f64] {
        &self.leak_batches[i]
    }

    /// **Record collision tracks** (OpenMC's `<collision_track>`, gh:#1392):
    /// the CSG kernel hands every surface-tracked collision to a
    /// [`crate::physics::collision_track::CollisionTrackBank`] under `config`.
    /// Recording draws no random number, so the histories are those of a run
    /// without it, bit for bit. [`Self::flush`] keeps an active generation's
    /// records and [`Self::discard`] drops an inactive one's.
    pub fn with_collision_track(
        mut self,
        config: crate::physics::collision_track::CollisionTrackConfig,
    ) -> Self {
        self.collision_track = Some(crate::physics::collision_track::CollisionTrackBank::new(config));
        self
    }

    /// Record surface-source crossings (`surf_source_write` in an eigenvalue
    /// run): active generations only, as the caller's [`Self::flush`] and
    /// [`Self::discard`] say.
    #[must_use]
    pub fn with_surface_source(mut self, recorder: SurfaceSource) -> Self {
        self.surface_source = Some((recorder, 0));
        self
    }

    /// The recorded crossings, when recording.
    pub fn surface_source(&self) -> Option<&SurfaceSource> {
        self.surface_source.as_ref().map(|(s, _)| s)
    }

    pub(crate) fn surface_source_mut(&mut self) -> Option<&mut SurfaceSource> {
        self.surface_source.as_mut().map(|(s, _)| s)
    }

    /// The collision-track bank, when recording.
    pub fn collision_track(&self) -> Option<&crate::physics::collision_track::CollisionTrackBank> {
        self.collision_track.as_ref()
    }

    /// The collision-track bank, mutably (to call
    /// [`crate::physics::collision_track::CollisionTrackBank::flush_bank`] at a
    /// batch end).
    pub fn collision_track_mut(
        &mut self,
    ) -> Option<&mut crate::physics::collision_track::CollisionTrackBank> {
        self.collision_track.as_mut()
    }

    /// Whether collisions are recorded at all.
    #[inline]
    pub(crate) fn records_collisions(&self) -> bool {
        self.collision_track.is_some()
    }

    /// The particle id the next history's records carry.
    #[inline]
    pub(crate) fn begin_history(&mut self, id: i64) {
        if let Some(b) = self.collision_track.as_mut() {
            b.begin_history(id);
        }
        if let Some(k) = self.k_estimators.as_mut() {
            k.close_history();
        }
    }

    /// **Accumulate OpenMC's three k estimators** (gh:#2151): collision,
    /// absorption and track length, summed per history and added to the
    /// generation at the history's end, as OpenMC does. Scoring draws no
    /// random number, so `k` and the banks are those of a run without it.
    /// Read the generation's sums with [`Self::take_k_estimators`] before
    /// [`Self::flush`] / [`Self::discard`], which reset them.
    pub fn with_k_estimators(mut self) -> Self {
        self.k_estimators = Some(KEstimatorAccumulator::default());
        self
    }

    /// Whether the k estimators are accumulated.
    #[inline]
    pub(crate) fn scores_k_estimators(&self) -> bool {
        self.k_estimators.is_some()
    }

    /// Add to the open history's k estimators (no-op when they are off).
    #[inline]
    pub(crate) fn add_k_estimators(&mut self, collision: f64, absorption: f64, tracklength: f64) {
        if let Some(k) = self.k_estimators.as_mut() {
            k.history.collision += collision;
            k.history.absorption += absorption;
            k.history.tracklength += tracklength;
        }
    }

    /// The generation's k-estimator sums (closing the last history), and
    /// zero them; `None` unless [`Self::with_k_estimators`] was called.
    pub fn take_k_estimators(&mut self) -> Option<KEstimatorSums> {
        match self.k_estimators.as_mut() {
            Some(k) => {
                k.close_history();
                let out = k.generation;
                k.generation = KEstimatorSums::default();
                Some(out)
            }
            None => None,
        }
    }

    /// Hand one collision to the bank, if recording.
    #[inline]
    pub(crate) fn record_collision(
        &mut self,
        rec: crate::physics::collision_track::CollisionRecord,
        nuclides: &[Nuclide],
    ) {
        if let Some(b) = self.collision_track.as_mut() {
            b.record(rec, nuclides);
        }
    }

    /// Close the generation as one realization of every tally and grid.
    pub fn flush(&mut self) {
        if let Some(b) = self.collision_track.as_mut() {
            b.flush_generation();
        }
        if let Some((s, kept)) = self.surface_source.as_mut() {
            *kept = s.crossings.len();
        }
        if let Some(k) = self.k_estimators.as_mut() {
            *k = KEstimatorAccumulator::default();
        }
        for (t, b) in self.tallies.iter_mut().zip(self.batches.iter_mut()) {
            flush_batch(t, b);
        }
        for (l, b) in self.leak_bins.iter_mut().zip(self.leak_batches.iter_mut()) {
            flush_bins(l, b);
        }
    }

    /// Drop the generation's scores (an inactive generation).
    pub fn discard(&mut self) {
        if let Some(b) = self.collision_track.as_mut() {
            b.discard_generation();
        }
        if let Some((s, kept)) = self.surface_source.as_mut() {
            s.crossings.truncate(*kept);
            s.dropped = 0;
        }
        if let Some(k) = self.k_estimators.as_mut() {
            *k = KEstimatorAccumulator::default();
        }
        for b in self.batches.iter_mut().chain(self.leak_batches.iter_mut()) {
            b.iter_mut().for_each(|x| *x = 0.0);
        }
    }

    pub(crate) fn has_tallies(&self) -> bool {
        !self.tallies.is_empty()
    }

    /// A zeroed copy to score one parallel chunk into (gh #955): the same
    /// tallies (filters and scores, **no persistent bins**: scoring writes
    /// only the batches) and leakage grids, every batch zero.
    pub(crate) fn scratch(&self) -> Self {
        Self {
            tallies: self
                .tallies
                .iter()
                .map(|t| Tally {
                    id: t.id,
                    name: t.name.clone(),
                    filters: t.filters.clone(),
                    scores: t.scores.clone(),
                    bins: Vec::new(), derivative: None, estimator: t.estimator,
                    triggers: Vec::new(),
                })
                .collect(),
            batches: self.batches.iter().map(|b| vec![0.0; b.len()]).collect(),
            leak_edges: self.leak_edges.clone(),
            leak_bins: Vec::new(),
            leak_batches: self
                .leak_batches
                .iter()
                .map(|b| vec![0.0; b.len()])
                .collect(),
            collision_track: self
                .collision_track
                .as_ref()
                .map(crate::physics::collision_track::CollisionTrackBank::scratch),
            k_estimators: self.k_estimators.map(|_| KEstimatorAccumulator::default()),
            surface_source: self.surface_source.as_ref().map(|(s, kept)| {
                let mut empty = SurfaceSource::recording(s.surfaces.clone(), s.max_particles - kept);
                empty.cell = s.cell;
                (empty, 0)
            }),
            per_history: self.per_history,
        }
    }

    /// Add a [`Self::scratch`]'s batches into this generation's batches.
    pub(crate) fn absorb(&mut self, chunk: &Self) {
        if let (Some(b), Some(c)) = (self.collision_track.as_mut(), chunk.collision_track.as_ref()) {
            b.absorb(c);
        }
        if let (Some((s, _)), Some((c, _))) = (self.surface_source.as_mut(), chunk.surface_source.as_ref()) {
            for &crossing in &c.crossings {
                s.record(crossing);
            }
        }
        if let (Some(k), Some(c)) = (self.k_estimators.as_mut(), chunk.k_estimators) {
            let mut c = c;
            c.close_history();
            k.close_history();
            k.generation.collision += c.generation.collision;
            k.generation.absorption += c.generation.absorption;
            k.generation.tracklength += c.generation.tracklength;
        }
        for (b, c) in self.batches.iter_mut().zip(&chunk.batches) {
            for (x, y) in b.iter_mut().zip(c) {
                *x += y;
            }
        }
        for (b, c) in self.leak_batches.iter_mut().zip(&chunk.leak_batches) {
            for (x, y) in b.iter_mut().zip(c) {
                *x += y;
            }
        }
    }

    /// Run `f` on every tally with its batch.
    #[inline]
    pub(crate) fn each_tally<F: FnMut(&Tally, &mut [f64])>(&mut self, mut f: F) {
        for (t, b) in self.tallies.iter().zip(self.batches.iter_mut()) {
            f(t, b);
        }
    }

    /// Score one leaked neutron on every grid.
    #[inline]
    pub(crate) fn leak(&mut self, e: f64, w: f64) {
        for (edges, b) in self.leak_edges.iter().zip(self.leak_batches.iter_mut()) {
            score_leak(b, edges, e, w);
        }
    }
}

/// **What one generation's histories did**, beside `k` (gh #940): how each
/// neutron ended, the run-health counters, and (with IFP on) the IFP
/// scores of this generation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GenerationTotals {
    /// Source histories transported.
    pub histories: u64,
    /// How every neutron ended: leaked, captured, fissioned (analog ends;
    /// see [`crate::physics::keff::HistoryCounts`]).
    pub ends: crate::physics::keff::HistoryCounts,
    /// Real collisions.
    pub collisions: u64,
    /// Histories ended because no cell held the particle (scored as leaks).
    pub lost_locate: u64,
    /// Histories ended by the event cap (scored as leaks).
    pub stuck_events: u64,
    /// Escapes through a vacuum surface (the genuine leaks).
    pub leak_vacuum: u64,
    /// Escapes with no surface ahead (a geometry not closed by vacuum).
    pub leak_infinity: u64,
    /// Negative distances to a boundary.
    pub neg_dist: u64,
    /// This generation's IFP scores; all zero with IFP off.
    pub ifp: crate::physics::ifp::IfpTallies,
}

impl CsgPowerIteration {
    /// **Carry IFP lineage** from now on (OpenMC's `ifp_n_generation` and
    /// friends, `src/ifp.cpp`), so [`Self::step_scored`] scores the three
    /// `SCORE_IFP_*` quantities for adjoint-weighted `β_eff` and `Λ`
    /// (gh #262 item 4, gh #940).
    ///
    /// The lineage of a banked site is its parent's source lineage extended
    /// by the site's own delayed group (0 = prompt, 1.. = precursor group)
    /// and the parent's lifetime at the fission (`ifp()`,
    /// `src/ifp.cpp:13-26`); the fissions of a history score against that
    /// history's source lineage, at the weight of the fissioning neutron
    /// (`SCORE_IFP_*`, `src/tallies/tally_scoring.cpp:943-1000`, OpenMC
    /// `d7d3284a1`). The source in hand when this is called starts with
    /// empty lineages, so nothing scores for the first `n_generation`
    /// generations after it.
    ///
    /// Lineage is bookkeeping beside the transport and draws no random
    /// number: `k` is unchanged bit for bit.
    ///
    /// # Errors
    /// The run is not analog (survival biasing or weight windows): the
    /// fission count used as the analog fission score would be wrong.
    pub fn enable_ifp(
        &mut self,
        settings: crate::physics::ifp::IfpSettings,
    ) -> Result<(), String> {
        if !self.settings.variance_reduction.is_analog() {
            return Err("IFP here scores analog fissions; it needs an analog run \
                        (no survival biasing, no weight windows)"
                .into());
        }
        self.ifp = Some((
            settings,
            vec![crate::physics::ifp::IfpLineage::default(); self.source.len()],
        ));
        Ok(())
    }

    /// **One generation, scoring `extra` and returning its totals**
    /// ([`GenerationTotals`]), with IFP when [`Self::enable_ifp`] was called.
    /// It draws exactly what [`Self::step`] draws, so `k` and the next
    /// source are bit for bit the same. The caller then flushes or discards
    /// `extra`'s batches.
    pub fn step_scored(
        &mut self,
        geom: &Geometry,
        materials: &[Material],
        nuclides: &[Nuclide],
        extra: &mut ExtraScoring,
    ) -> Option<(CsgGenerationReport, GenerationTotals)> {
        self.step_inner(geom, materials, nuclides, &mut no_trace, Some(extra))
    }

    /// The common generation of [`Self::step_traced`] and [`Self::step_scored`].
    fn step_inner<O: FnMut(TraceEvent)>(
        &mut self,
        geom: &Geometry,
        materials: &[Material],
        nuclides: &[Nuclide],
        observe: &mut O,
        mut extra: Option<&mut ExtraScoring>,
    ) -> Option<(CsgGenerationReport, GenerationTotals)> {
        use crate::physics::ifp::{IfpLineage, IfpTallies};
        if self.finished {
            return None;
        }
        // Cell temperatures are the default (GitHub #313, 2026-11-14): a material
        // cell whose declared temperature differs from its material's is pointed at
        // a copy of that material at the cell's temperature, as OpenMC's per-cell
        // `sqrtkT`. `Geometry::without_cell_temperatures` is the ablation.
        // The majorants are widened over the rebound copies, so they bound what
        // transport reads (GitHub #1577).
        let bound = crate::material::cell_temperature::with_cell_temperatures_and_majorants(
            geom, materials, nuclides, &self.majorants,
        );
        let (geom, materials, majorants): (&Geometry, &[Material], &[Majorant]) = match &bound {
            Some((g, m, j)) => (g, m.as_slice(), j.as_slice()),
            None => (geom, materials, &self.majorants),
        };
        let n = self.settings.n_particles;
        let mut next_bank: Vec<Site> = Vec::with_capacity(n);
        let mut next_lineage: Vec<IfpLineage> = Vec::new();
        let mut production = 0.0_f64;
        let mut sums = ([0.0_f64; 3], false); // gh:#2150: k estimators, any delta flight
        let (mut batch, mut leak_batch) = (Vec::new(), Vec::new());
        let mut totals = GenerationTotals::default();
        let mut ifp_scores = IfpTallies::default();
        let vr_gen = vr_for_generation(
            &self.settings.variance_reduction,
            &mut self.source,
            n,
            self.generation == 0,
        );
        let mut history_starts: Vec<usize> = Vec::new();
        for (i, site) in self.source.iter().enumerate() {
            let before = next_bank.len();
            if self.captured_bank.is_some() {
                history_starts.push(before);
            }
            // OpenMC seeding: OpenMC's tracking and URR seeds for this
            // history (gh:#1386); the default continues the iteration's stream,
            // copied in and out so it is bit-identical.
            let openmc = self.settings.seeding.openmc_history_seeds(
                self.settings.seed,
                self.source.len(),
                self.generation,
                i,
            );
            let mut hseed = match openmc {
                Some((trk, _)) => trk,
                None => self.seed,
            };
            let urr_start = openmc.map(|(_, urr)| urr);
            if let Some(x) = extra.as_deref_mut() {
                // Collision tracks (gh:#1392): OpenMC's particle id on one rank.
                x.begin_history(i as i64 + 1);
            }
            let outcome = transport_history_vr_urr(
                *site,
                geom,
                materials,
                nuclides,
                majorants,
                self.k_running,
                &mut next_bank,
                &mut hseed,
                None,
                &mut batch,
                &[],
                &mut leak_batch,
                extra.as_deref_mut(),
                &vr_gen,
                self.settings.delta_tally_estimator,
                None,
                None,
                None,
                site.wgt,
                urr_start,
                None,
                observe, self.settings.two_body_cap,
                openmc_bank_capacity(self.settings.n_particles));
            if openmc.is_none() {
                self.seed = hseed;
            }
            production += outcome.production;
            sums.0[0] += outcome.k_collision;
            sums.0[1] += outcome.k_absorption;
            sums.0[2] += outcome.k_tracklength;
            sums.1 |= outcome.delta_flight;
            if outcome.lost_locate > 0 {
                let per_batch = self.settings.generations_per_batch.max(1);
                self.lost.push(crate::physics::lost::LostParticle {
                    batch: self.generation / per_batch + 1,
                    generation: self.generation % per_batch + 1,
                    id: i as u64 + 1,
                    r: site.r,
                    u: site.u,
                    e: site.e,
                    wgt: site.wgt,
                    time: site.time,
                });
            }
            account_history(
                &self.ifp,
                i,
                &outcome,
                &next_bank[before..],
                site.delayed_group,
                &mut totals,
                &mut ifp_scores,
                &mut next_lineage,
            );
        }
        totals.ifp = ifp_scores;
        if self.captured_bank.is_some() {
            self.captured_bank = Some(banked_sites(&next_bank, &history_starts));
        }
        Some(self.close_generation(production, sums, next_bank, next_lineage, totals))
    }

    /// **[`Self::step_scored`] with the histories run in parallel** on
    /// rayon's current pool (gh #955): the global pool, sized by
    /// `RAYON_NUM_THREADS`, or the pool the caller `install`s. On `wasm32`
    /// it runs serially (`crate::wasm_par`), with the same answer.
    ///
    /// The histories are those of `outrammc::Model::run`
    /// ([`ComputeType::CpuMultiThread`]; with [`Self::with_majorants`],
    /// `outrammc::Model::run`'s multi-thread route, delta tracking
    /// included): history `i` of generation `g`
    /// runs on its own stream derived from `(settings.seed, g, i)`, and the
    /// source is sampled and combed on this iteration's sequential stream.
    /// So:
    ///
    /// - **`k` does not depend on the number of threads, bit for bit**: every
    ///   history draws the same numbers and the generation is reduced in
    ///   history order (productions summed, banks concatenated, IFP lineage
    ///   extended) on any pool;
    /// - at a fixed population it is **`outrammc::Model::run`'s `k` bit for
    ///   bit** (pinned by `step_par_matches_run_keff_csg_par_on_any_pool`);
    /// - it is **not** [`Self::step`]'s `k`: a different, statistically
    ///   equivalent set of random streams.
    ///
    /// `extra` is scored in fixed chunks of [`PAR_CHUNK`] histories, each
    /// into its own scratch, added back in chunk order: its sums too are
    /// independent of the thread count. Scoring and IFP lineage draw no
    /// random number, so `k` is the `k` of `step_par(.., None)`.
    ///
    /// Use one of `step`/`step_par` for a whole run; mixing them is
    /// deterministic but matches neither reference.
    pub fn step_par(
        &mut self,
        geom: &Geometry,
        materials: &[Material],
        nuclides: &[Nuclide],
        mut extra: Option<&mut ExtraScoring>,
    ) -> Option<(CsgGenerationReport, GenerationTotals)> {
        use crate::physics::ifp::{IfpLineage, IfpTallies};
        if self.finished {
            return None;
        }
        // Cell temperatures are the default (GitHub #313, 2026-11-14): a material
        // cell whose declared temperature differs from its material's is pointed at
        // a copy of that material at the cell's temperature, as OpenMC's per-cell
        // `sqrtkT`. `Geometry::without_cell_temperatures` is the ablation.
        // The majorants are widened over the rebound copies, so they bound what
        // transport reads (GitHub #1577).
        let bound = crate::material::cell_temperature::with_cell_temperatures_and_majorants(
            geom, materials, nuclides, &self.majorants,
        );
        let (geom, materials, majorants): (&Geometry, &[Material], &[Majorant]) = match &bound {
            Some((g, m, j)) => (g, m.as_slice(), j.as_slice()),
            None => (geom, materials, &self.majorants),
        };
        let vr_gen = vr_for_generation(
            &self.settings.variance_reduction,
            &mut self.source,
            self.settings.n_particles,
            self.generation == 0,
        );
        let chunks = transport_generation_par(
            &self.source,
            geom,
            materials,
            nuclides,
            majorants,
            self.k_running,
            self.settings.seed,
            self.generation,
            &self.settings,
            None,
            &[],
            extra.as_deref(),
            &vr_gen,
        );
        let mut next_bank: Vec<Site> = Vec::with_capacity(self.settings.n_particles);
        let mut next_lineage: Vec<IfpLineage> = Vec::new();
        let mut production = 0.0_f64;
        let mut sums = ([0.0_f64; 3], false); // gh:#2150: k estimators, any delta flight
        let mut totals = GenerationTotals::default();
        let mut ifp_scores = IfpTallies::default();
        let mut i = 0;
        for chunk in chunks {
            for h in chunk.histories {
                production += h.outcome.production;
                sums.0[0] += h.outcome.k_collision;
                sums.0[1] += h.outcome.k_absorption;
                sums.0[2] += h.outcome.k_tracklength;
                sums.1 |= h.outcome.delta_flight;
                let before = next_bank.len();
                next_bank.extend(h.bank);
                account_history(
                    &self.ifp,
                    i,
                    &h.outcome,
                    &next_bank[before..],
                    self.source[i].delayed_group,
                    &mut totals,
                    &mut ifp_scores,
                    &mut next_lineage,
                );
                i += 1;
            }
            if let (Some(x), Some(c)) = (extra.as_deref_mut(), chunk.extra.as_ref()) {
                x.absorb(c);
            }
        }
        totals.ifp = ifp_scores;
        Some(self.close_generation(production, sums, next_bank, next_lineage, totals))
    }

    /// The end of every generation, serial or parallel: `k`, the active
    /// list, the finish test, and the comb of the bank into the next source
    /// (with its IFP lineage) on this iteration's own stream.
    fn close_generation(
        &mut self,
        production: f64,
        (est, any_delta): ([f64; 3], bool),
        next_bank: Vec<Site>,
        next_lineage: Vec<crate::physics::ifp::IfpLineage>,
        totals: GenerationTotals,
    ) -> (CsgGenerationReport, GenerationTotals) {
        let gen = self.generation;
        let n = self.settings.n_particles;
        let active = gen >= self.settings.n_inactive;
        // gh:#2150: OpenMC's generation k and banking keff (`OpenMcKeff`).
        let source_weight = self.source.iter().map(|s| s.wgt).sum::<f64>(); // gh:#692
        let (running, tracklength) = self.openmc_keff.accumulate_generation(est);
        let k_gen = OpenMcKeff::generation_k(
            tracklength,
            production,
            source_weight,
            n,
            any_delta,
            !next_bank.is_empty(),
            self.settings.k_normalisation,
        );
        self.openmc_keff.add_estimators(running, source_weight, any_delta, active, self.settings.ends_batch(gen));
        self.k_running = self.openmc_keff.after_generation(k_gen, active);
        if active {
            self.active_k.push(k_gen);
        }
        self.generation += 1;
        let bank_size = next_bank.len();
        if self.generation == self.settings.n_inactive + self.settings.n_active
            || next_bank.is_empty()
        {
            self.finished = true;
        }
        if !next_bank.is_empty() && !self.finished {
            self.source = next_bank;
            if let Some((_, l)) = self.ifp.as_mut() {
                *l = next_lineage;
            }
            self.comb_source(n, Some(gen));
        }
        (
            CsgGenerationReport {
                index: gen,
                active,
                k: k_gen,
                k_mean: active.then(|| self.openmc_keff.mean_std()),
                bank_size,
            },
            totals,
        )
    }

    /// **Replace source site `i`'s phase space** before the next generation
    /// (gh:#2150 diagnostics): to rerun a generation from another code's
    /// exact site, so a divergence can be told apart from a difference it
    /// inherited. Its weight, delayed group and lifetime are kept. Returns
    /// `false` when `i` is past the source.
    pub fn replace_source_site(&mut self, i: usize, r: Position, u: Direction, e: f64) -> bool {
        match self.source.get_mut(i) {
            Some(s) => {
                s.r = r;
                s.u = u;
                s.e = e;
                true
            }
            None => false,
        }
    }

    /// **OpenMC's combined `k` and its standard deviation** over the active
    /// generations so far (`openmc_get_keff`; see
    /// [`crate::physics::keff::KeffResult::k_combined`]). `None` before any
    /// active generation's estimators can combine, or with a delta-tracked
    /// flight.
    pub fn k_combined(&self) -> Option<(f64, f64)> {
        if self.active_k.is_empty() {
            return None;
        }
        self.openmc_keff.combined()
    }

    /// **Start the active cycles now** (gh:#2150), for a caller that decides
    /// the inactive count at run time (the beginner `model` route): every
    /// generation from the next one on is active, so its `k` enters OpenMC's
    /// running mean and fission sites are banked with that mean, as
    /// `outrammc::Model::run` does after its `n_inactive`. The total number of
    /// generations is unchanged. Before gh:#2150 the active flag only chose
    /// what was recorded; now it changes the banking `keff`, so a caller that
    /// built the iteration with `n_inactive: 0` banked with the mean from the
    /// first generation and stopped matching `outrammc::Model::run` bit for bit.
    pub fn begin_active(&mut self) {
        let total = self.settings.n_inactive + self.settings.n_active;
        self.settings.n_inactive = self.generation.min(total);
        self.settings.n_active = total - self.settings.n_inactive;
    }

    /// OpenMC's mean `k` and standard deviation over the active generations
    /// so far (`calculate_average_keff`; gh:#2150): `None` before any.
    pub fn k_mean_std(&self) -> Option<(f64, f64)> {
        if self.active_k.is_empty() {
            return None;
        }
        Some(self.openmc_keff.mean_std())
    }

    /// Comb `self.source` (and the IFP lineage with it) to `n` sites. The
    /// comb draws one variate whatever it combs
    /// ([`crate::physics::fission::comb_resample`]), so combing indices and
    /// gathering is the same draw as combing the sites.
    ///
    /// `completed_gen` is the 0-based generation whose bank is being combed
    /// (`Some` from [`Self::close_generation`], `None` from
    /// [`Self::set_population`]). With `Some` (OpenMC's seeding, the only one since 2026-12-19), the
    /// comb uses OpenMC's own seed and tooth arithmetic
    /// ([`comb_resample_openmc`]); otherwise this iteration's stream.
    fn comb_source(&mut self, n: usize, completed_gen: Option<usize>) {
        let openmc_seed = match completed_gen {
            Some(g) => {
                let layout = self.settings.seeding.layout(self.settings.seed, self.settings.n_particles);
                Some(layout.bank_comb_seed(g as i64 + 1, 1))
            }
            None => None,
        };
        match self.ifp.as_mut() {
            None => match openmc_seed {
                Some(mut s) => self.source = comb_resample_openmc(&self.source, n, &mut s),
                None => self.source = resample(&self.source, n, &mut self.seed),
            },
            Some((_, lineage)) => {
                let idx: Vec<usize> = (0..self.source.len()).collect();
                let picked = match openmc_seed {
                    Some(mut s) => comb_resample_openmc(&idx, n, &mut s),
                    None => crate::physics::fission::comb_resample(&idx, n, &mut self.seed),
                };
                self.source = picked.iter().map(|&i| self.source[i]).collect();
                *lineage = picked.iter().map(|&i| lineage[i].clone()).collect();
            }
        }
    }
}

/// Fold one history into its generation's [`GenerationTotals`] and, with
/// IFP on, score its fissions against its source lineage and extend the
/// lineage to the sites it banked (`banked`). Shared by the serial and the
/// parallel step so the two count the same way.
fn account_history(
    ifp: &Option<(
        crate::physics::ifp::IfpSettings,
        Vec<crate::physics::ifp::IfpLineage>,
    )>,
    i: usize,
    outcome: &HistoryOutcome,
    banked: &[Site],
    parent_group: Option<usize>,
    totals: &mut GenerationTotals,
    ifp_scores: &mut crate::physics::ifp::IfpTallies,
    next_lineage: &mut Vec<crate::physics::ifp::IfpLineage>,
) {
    totals.histories += 1;
    totals.ends.add(&outcome.ends);
    totals.collisions += outcome.collisions;
    totals.lost_locate += outcome.lost_locate;
    totals.stuck_events += outcome.stuck_events;
    totals.leak_vacuum += outcome.leak_vacuum;
    totals.leak_infinity += outcome.leak_infinity;
    totals.neg_dist += outcome.neg_dist;
    if let Some((settings, lineage)) = ifp {
        let parent = &lineage[i];
        // Analog: every fission ends a neutron of weight 1.
        for _ in 0..outcome.ends.fissions() {
            ifp_scores.score_fission(settings, parent, 1.0);
        }
        // OpenMC's `ifp()` records the fissioning neutron's own birth group
        // (`p.delayed_group()`), not the new site's (`src/ifp.cpp:13-26`).
        let group = parent_group.map_or(0, |g| g + 1);
        for s in banked {
            next_lineage.push(parent.push(settings, group, s.parent_lifetime_s));
        }
    }
}

#[cfg(test)]
mod scored_step_tests {
    use crate::geometry::cell::{inside};
    use super::*;
    use crate::geometry::cell::{Cell, HalfSpaceSense, RegionToken};
    use crate::geometry::surface::{Sphere, SurfaceKind};
    use crate::geometry::universe::Universe;
    use crate::material::material::NuclideComponent;
    use crate::physics::ifp::IfpSettings;
    use crate::tally::filter::{EnergyFilter, FilterKind, MaterialFilter};
    use crate::tally::tally::ScoreType;

    fn godiva_core() -> (Geometry, Vec<Material>, Vec<Nuclide>) {
        let g = Geometry::new(vec![SurfaceKind::sphere(0.0, 0.0, 0.0, 8.7407, BoundaryType::Vacuum)], vec![Cell::material(
                1,
                inside(0).tokens(),
                0,
                293.6,
            )], vec![Universe::new(0, vec![0])], vec![], 0);
        let m = Material::new(1, "HEU", vec![
                NuclideComponent::new(0, 4.4994e-2),
                NuclideComponent::new(1, 2.4984e-3),
            ], 293.6);
        let n = vec![
            Nuclide::from_core("U235").unwrap(),
            Nuclide::from_core("U238").unwrap(),
        ];
        (g, vec![m], n)
    }

    fn tally(edges: Vec<f64>) -> Tally {
        Tally {
            id: 0,
            name: "t".into(),
            filters: vec![
                FilterKind::energy(edges),
                FilterKind::material(vec![0]),
            ],
            scores: vec![ScoreType::Flux, ScoreType::NuFission],
            bins: vec![], derivative: None, estimator: Default::default(),
            triggers: Vec::new(),
        }
    }

    /// **Extras change nothing, and a tally gives the same bits alone as
    /// beside others**: the same seed with no extras, with one tally, and
    /// with that tally plus another tally and two leak grids gives the same
    /// `k` every generation (across a population change), and the shared
    /// tally's bins are equal bit for bit. IFP lineage also leaves `k`
    /// unchanged, and scores once lineages are deep enough.
    #[test]
    fn extra_scoring_changes_nothing_and_matches_a_lone_tally() {
        let (g, m, n) = godiva_core();
        let s = KeffSettings::new(300, 0, 8).seed(7);
        let sb = SourceBox {
            lower: Position::new(-8.7, -8.7, -8.7),
            upper: Position::new(8.7, 8.7, 8.7),
        };
        let mut plain = CsgPowerIteration::new(&g, &m, &n, sb, &s);
        let mut ks = Vec::new();
        while let Some(r) = plain.step(&g, &m, &n) {
            ks.push(r.k);
            if r.index == 3 {
                plain.set_population(400);
            }
        }
        let run = |extra: &mut ExtraScoring, ifp: bool| {
            let mut it = CsgPowerIteration::new(&g, &m, &n, sb, &s);
            if ifp {
                it.enable_ifp(IfpSettings {
                    n_generation: 2,
                    ..IfpSettings::default()
                })
                .unwrap();
            }
            let mut k = Vec::new();
            let mut ifp_denominator = 0.0;
            let mut tracked = 0;
            while let Some((r, t)) = it.step_scored(&g, &m, &n, extra) {
                extra.flush();
                k.push(r.k);
                ifp_denominator += t.ifp.denominator;
                tracked += t.ends.tracked;
                if r.index == 3 {
                    it.set_population(400);
                }
            }
            (k, ifp_denominator, tracked)
        };
        let mut lone = ExtraScoring::new();
        lone.add_tally(tally(vec![0.0, 0.625, 1.0e5, 2.0e7]));
        let (k1, d1, t1) = run(&mut lone, false);
        let mut both = ExtraScoring::new();
        both.add_tally(tally(vec![1.0, 1.0e3, 1.0e6, 2.0e7]));
        both.add_leak_grid(vec![0.0, 1.0e5, 2.0e7]);
        let i = both.add_tally(tally(vec![0.0, 0.625, 1.0e5, 2.0e7]));
        both.add_leak_grid(vec![0.0, 2.0e7]);
        let (k2, _, _) = run(&mut both, false);
        let (k3, d3, _) = run(&mut ExtraScoring::new(), true);
        assert_eq!(ks, k1);
        assert_eq!(ks, k2);
        assert_eq!(ks, k3, "IFP lineage must not change k");
        assert_eq!(lone.tally(0).bins, both.tally(i).bins);
        assert!(lone.tally(0).bins.iter().any(|b| b.sum > 0.0));
        assert_eq!(d1, 0.0, "IFP off scores nothing");
        assert!(d3 > 0.0, "IFP scores once lineages are 2 deep");
        assert!(t1 >= 300 * 8, "every source neutron ends somewhere");
        // The one-bin grid holds every leak the finer grid splits.
        let fine: f64 = both.leak_bins(0).iter().map(|b| b.sum).sum();
        assert_eq!(fine, both.leak_bins(1)[0].sum);
        assert!(fine > 0.0);
        assert_eq!(both.leak_edges(1), &[0.0, 2.0e7]);
        assert!(both.batch(0).iter().all(|&x| x == 0.0));
        assert!(both.leak_batch(0).iter().all(|&x| x == 0.0));
        both.discard();
    }

    /// **A full fission bank keeps the first `3 n` sites**, as OpenMC's
    /// `thread_safe_append` does on one thread (gh:#2201), even though the
    /// generation is transported in chunks.
    ///
    /// Methodology: one generation banked with `keff = 0.2`, so about five
    /// times more sites are born than the source holds, against the same
    /// generation with room for all of them. A site stored before the bank
    /// filled cannot depend on the limit, so the capped bank must be exactly
    /// the first `3 n` sites of the other. Result 2026-12-23: passes.
    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    #[test]
    fn a_full_fission_bank_keeps_the_first_sites() {
        let (g, m, n) = godiva_core();
        let settings = KeffSettings::new(150, 0, 1).seed(3);
        let source_box = SourceBox {
            lower: Position::new(-8.7, -8.7, -8.7),
            upper: Position::new(8.7, 8.7, 8.7),
        };
        let it = CsgPowerIteration::new(&g, &m, &n, source_box, &settings);
        let bank = |n_particles: usize| -> Vec<(u64, u64, u64, u64)> {
            let limit = KeffSettings { n_particles, ..settings.clone() };
            transport_generation_par(&it.source, &g, &m, &n, &[], 0.2, limit.seed, 1, &limit, None, &[], None, &limit.variance_reduction)
                .iter()
                .flat_map(|chunk| chunk.histories.iter().flat_map(|h| h.bank.iter()))
                .map(|s| (s.r.x.to_bits(), s.r.y.to_bits(), s.r.z.to_bits(), s.e.to_bits()))
                .collect()
        };
        let all = bank(1_000_000);
        let capped = bank(it.source.len());
        let capacity = openmc_bank_capacity(it.source.len());
        assert!(all.len() > capacity, "the bank must overflow: {} sites", all.len());
        assert_eq!(capped.len(), capacity);
        assert_eq!(capped, all[..capacity]);
    }

    /// **`step_par` is `outrammc::Model::run`, on any pool** (gh #955): at a
    /// fixed population its per-generation `k` equals `outrammc::Model::run`'s
    /// bit for bit, on pools of 1, 2 and 4 threads; with a tally, two leak
    /// grids and IFP attached, `k` is unchanged and every tally bin, leak
    /// bin and IFP score is equal bit for bit between 1 and 4 threads. A
    /// population change mid-run is also thread-count independent.
    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    #[test]
    fn step_par_matches_run_keff_csg_par_on_any_pool() {
        let (g, m, n) = godiva_core();
        let s = KeffSettings::new(300, 2, 6).seed(7);
        let sb = SourceBox {
            lower: Position::new(-8.7, -8.7, -8.7),
            upper: Position::new(8.7, 8.7, 8.7),
        };
        let reference = match crate::outrammc::Model::from_parts(&g, &m, sb, &s).threads(ThreadCount::Fixed(3)).run(&n) { Ok(r) => r, Err(e) => panic!("{e}") };
        let pool = |t: usize| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(t)
                .build()
                .unwrap()
        };
        for t in [1, 2, 4] {
            let k = pool(t).install(|| {
                let mut it = CsgPowerIteration::new(&g, &m, &n, sb, &s);
                let mut k = Vec::new();
                while let Some((r, _)) = it.step_par(&g, &m, &n, None) {
                    k.push(r.k);
                }
                k
            });
            assert_eq!(k, reference.k_by_generation, "{t} threads");
        }
        // ~~Not the single-thread streams: a different estimate.~~ CHANGED
        // 2026-12-19: under OpenMC's seeding (the only one) every history has
        // its own seeds, so the sequential `step` is the same run bit for bit.
        let mut seq = CsgPowerIteration::new(&g, &m, &n, sb, &s);
        let k_seq: Vec<f64> = core::iter::from_fn(|| seq.step(&g, &m, &n).map(|r| r.k)).collect();
        assert_eq!(k_seq, reference.k_by_generation);

        // Diagnostics and a population change, 1 against 4 threads.
        let scored = |t: usize| {
            pool(t).install(|| {
                let mut extra = ExtraScoring::new();
                extra.add_tally(tally(vec![0.0, 0.625, 1.0e5, 2.0e7]));
                extra.add_leak_grid(vec![0.0, 1.0e5, 2.0e7]);
                extra.add_leak_grid(vec![0.0, 2.0e7]);
                let mut it = CsgPowerIteration::new(&g, &m, &n, sb, &s);
                it.enable_ifp(IfpSettings {
                    n_generation: 2,
                    ..IfpSettings::default()
                })
                .unwrap();
                let (mut k, mut ifp, mut totals) = (Vec::new(), Vec::new(), Vec::new());
                while let Some((r, tot)) = it.step_par(&g, &m, &n, Some(&mut extra)) {
                    extra.flush();
                    k.push(r.k);
                    ifp.push(tot.ifp.clone());
                    totals.push(tot);
                    if r.index == 3 {
                        it.set_population(450);
                    }
                }
                (k, ifp, totals, extra)
            })
        };
        let (k1, ifp1, tot1, x1) = scored(1);
        let (k4, ifp4, tot4, x4) = scored(4);
        assert_eq!(k1, k4);
        assert_eq!(
            &k1[..4],
            &reference.k_by_generation[..4],
            "extras + IFP draw nothing"
        );
        assert_eq!(ifp1, ifp4);
        assert_eq!(tot1, tot4);
        assert!(ifp1.iter().any(|i| i.denominator > 0.0), "IFP scored");
        assert_eq!(x1.tally(0).bins, x4.tally(0).bins);
        assert_eq!(x1.leak_bins(0), x4.leak_bins(0));
        assert_eq!(x1.leak_bins(1), x4.leak_bins(1));
        assert!(x1.tally(0).bins.iter().any(|b| b.sum > 0.0));
        assert_eq!(
            tot1.iter().map(|t| t.histories).sum::<u64>(),
            300 * 4 + 450 * 4
        );
    }
}

/// gh:#1582: the checkpoint-level parity knobs, reached through
/// `weight_window_checkpoint`. The end-to-end birth anchor is exercised in
/// `tests/variance_reduction_parallel_and_weighted_fission.rs`.
#[cfg(test)]
mod weight_window_parity_tests {
    use super::*;
    use crate::physics::weight_windows::WeightWindows;
    use crate::tally::mesh::RegularMesh;

    fn windows(max_lb_ratio: f64) -> WeightWindows {
        let mesh = RegularMesh {
            lower_left: [0.0, 0.0, 0.0],
            upper_right: [1.0, 1.0, 1.0],
            dimension: [1, 1, 1],
        };
        // The one cell has a valid window only above 1 MeV; below it the
        // lower bound is -1, i.e. "no window here".
        let mut ww = WeightWindows::new(
            mesh,
            vec![0.0, 1.0e6, 2.0e7],
            vec![-1.0, 0.25],
            vec![-1.0, 1.0],
        )
        .unwrap();
        ww.max_lb_ratio = max_lb_ratio;
        ww
    }

    fn call(
        vr: &VarianceReduction,
        e: f64,
        w: &mut f64,
        st: &mut WindowState,
        stack: &mut Vec<(Site, f64, Option<u64>, WindowState, f64)>,
        born_one: bool,
    ) -> bool {
        let mut seed = 7u64;
        weight_window_checkpoint(
            vr,
            Position::new(0.5, 0.5, 0.5),
            Direction::new(0.0, 0.0, 1.0),
            e,
            w,
            st,
            &mut seed,
            None,
            0.0,
            stack,
            None,
            born_one,
        )
    }

    /// Item 4: no valid window sets `ww_born = 1` where upstream goes through
    /// `apply_weight_windows` (surface, birth) and not at the collision
    /// checkpoint, only while `ww_born` is still unset, and a window-less call
    /// afterwards leaves that anchor alone.
    #[test]
    fn a_window_less_checkpoint_sets_ww_born_to_one_only_where_upstream_does() {
        let vr = VarianceReduction::default().with_weight_windows(windows(1.0));
        let mut stack = Vec::new();
        // Collision call (born_one = false): untouched.
        let mut st = WindowState::default();
        let mut w = 1.0;
        assert!(!call(&vr, 1.0e5, &mut w, &mut st, &mut stack, false));
        assert_eq!(st.ww_born, -1.0);
        // Surface / birth call: anchored at 1.
        assert!(!call(&vr, 1.0e5, &mut w, &mut st, &mut stack, true));
        assert_eq!(st.ww_born, 1.0);
        // Already anchored: a later window-less call does not move it.
        st.ww_born = 0.625;
        assert!(!call(&vr, 1.0e5, &mut w, &mut st, &mut stack, true));
        assert_eq!(st.ww_born, 0.625);
        // An out-of-energy-range call is also "no window".
        let mut st = WindowState::default();
        assert!(!call(&vr, 3.0e7, &mut w, &mut st, &mut stack, true));
        assert_eq!(st.ww_born, 1.0);
        // A dead particle is skipped, as `apply_weight_windows` does.
        let mut st = WindowState::default();
        let mut dead = 0.0;
        assert!(!call(&vr, 1.0e5, &mut dead, &mut st, &mut stack, true));
        assert_eq!(st.ww_born, -1.0);
        assert!(stack.is_empty());
    }

    /// Item 3: a split daughter does not carry `ww_factor` (upstream's
    /// `Particle::split`), unless the legacy knob asks for it; the parent
    /// keeps its own factor, and `ww_born` / `n_split` are inherited either way.
    #[test]
    fn a_split_daughter_does_not_inherit_ww_factor_unless_asked() {
        for keeps in [false, true] {
            let vr = VarianceReduction::default()
                .with_weight_windows(windows(2.0))
                .with_weight_window_split_keeps_ww_factor(keeps);
            let mut stack = Vec::new();
            // A factor set earlier in the history (2.0) scales the window to
            // [0.8, 3.2]; weight 10 is still above it, so the particle splits.
            let mut st = WindowState { ww_born: 0.625, ww_factor: 2.0, ..WindowState::default() };
            let mut w = 10.0;
            assert!(!call(&vr, 5.0e6, &mut w, &mut st, &mut stack, true));
            assert!(st.ww_factor > 1.0, "the parent keeps its factor");
            assert!(!stack.is_empty(), "the particle must split");
            for (_, dw, _, dst, _) in &stack {
                assert_eq!(dst.ww_factor, if keeps { st.ww_factor } else { 0.0 });
                assert_eq!(dst.ww_born, st.ww_born);
                assert_eq!(dst.n_split, st.n_split);
                assert_eq!(*dw, w, "every copy carries the same weight");
            }
        }
    }
}

/// **One site of a bank, as OpenMC's `SourceSite` carries it** (gh:#2150):
/// what [`CsgPowerIteration::source_sites`] and
/// [`CsgPowerIteration::fission_bank`] return, for comparing a batch's banks
/// with OpenMC's bit for bit.
///
/// `delayed_group` is OpenMC's numbering: `0` for a prompt neutron, `g + 1`
/// for precursor group `g`. A source site has `parent_id = progeny_id = -1`
/// (OpenMC leaves both unset on a source bank).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BankedSite {
    /// Position, cm.
    pub r: Position,
    /// Direction (unit vector).
    pub u: Direction,
    /// Energy, eV.
    pub e: f64,
    /// Statistical weight.
    pub wgt: f64,
    /// 0 prompt, `g + 1` delayed group `g` (OpenMC's `delayed_group`).
    pub delayed_group: i32,
    /// Index of the source history that banked it, from 0 (OpenMC's
    /// `parent_id`, `p.current_work()`, `src/physics.cpp:232`).
    pub parent_id: i64,
    /// Order among its parent's banked sites, from 0. OpenMC's `progeny_id`
    /// also counts secondaries a particle banks for itself, so its numbers can
    /// skip; the ORDER within a parent is the same, and that order is what
    /// OpenMC's `sort_bank` keys on.
    pub progeny_id: i64,
}

fn banked_site(s: &Site, parent_id: i64, progeny_id: i64) -> BankedSite {
    BankedSite {
        r: s.r,
        u: s.u,
        e: s.e,
        wgt: s.wgt,
        delayed_group: match s.delayed_group {
            Some(g) => g as i32 + 1,
            None => 0,
        },
        parent_id,
        progeny_id,
    }
}

/// **How many fission sites one generation can bank**: OpenMC's shared fission
/// bank holds `3 * n_particles` (`init_fission_bank`, `src/simulation.cpp`).
/// Once full, a collision still samples one site, fails to store it and stops
/// (`create_fission_sites`, `src/physics.cpp`), so the rest of that history
/// draws different random numbers from one with room (gh:#2197, gh:#2201).
/// Reached only with very few particles per generation.
///
/// ~~We sample every site and drop the excess afterwards.~~ **CORRECTED
/// 2026-12-23:** the history loop now stops as OpenMC does. The parallel
/// drivers rerun an overflowing generation in history order, so the result is
/// still independent of the thread count, and equals OpenMC on **one** thread
/// (on several, OpenMC itself warns that a full bank is non-deterministic).
/// The distributed driver applies the limit per chunk of histories only.
pub(crate) fn openmc_bank_capacity(n_particles: usize) -> usize {
    n_particles.saturating_mul(3)
}

#[cfg(test)]
#[test]
fn the_fission_bank_holds_three_sites_per_particle() {
    assert_eq!(openmc_bank_capacity(100), 300);
    assert_eq!(openmc_bank_capacity(usize::MAX), usize::MAX);
}

/// The bank as [`BankedSite`]s, with each site's parent from the index of
/// the history that started at `history_starts[i]`. The bank is already in
/// OpenMC's sorted order: histories in order, each history's sites in the
/// order banked.
fn banked_sites(bank: &[Site], history_starts: &[usize]) -> Vec<BankedSite> {
    let mut out = Vec::with_capacity(bank.len());
    for (h, &start) in history_starts.iter().enumerate() {
        let end = match history_starts.get(h + 1) {
            Some(&e) => e,
            None => bank.len(),
        };
        for (k, s) in bank[start..end].iter().enumerate() {
            out.push(banked_site(s, h as i64, k as i64));
        }
    }
    out
}

// gh:#2150: read the banks of a batch, for bit parity with OpenMC.
impl CsgPowerIteration {
    /// **Keep each generation's fission bank** so [`Self::fission_bank`] can
    /// return it (gh:#2150). Recording draws no random number, so every `k`
    /// is the one of a run without it. Only [`Self::step`] and its traced and
    /// scored forms record; [`Self::step_par`] does not.
    pub fn with_bank_capture(mut self) -> Self {
        self.captured_bank = Some(Vec::new());
        self
    }

    /// The histories lost by the generations stepped with [`Self::step`] so
    /// far, in history order: what OpenMC's particle restart files hold.
    pub fn lost_particles(&self) -> &[crate::physics::lost::LostParticle] {
        &self.lost
    }

    /// **The source the next generation starts from**, as [`BankedSite`]s:
    /// the initial source before the first step, then each combed source
    /// (OpenMC's `synchronize_bank`). Reading it draws no random number.
    pub fn source_sites(&self) -> Vec<BankedSite> {
        self.source.iter().map(|s| banked_site(s, -1, -1)).collect()
    }

    /// **The last generation's fission bank before the comb**, in OpenMC's
    /// sorted order (`sort_bank`: by parent, then progeny). Empty before the
    /// first step, and always empty without [`Self::with_bank_capture`].
    pub fn fission_bank(&self) -> &[BankedSite] {
        match &self.captured_bank {
            Some(b) => b.as_slice(),
            None => &[],
        }
    }
}

#[cfg(test)]
mod openmc_keff_tests {
    use super::OpenMcKeff;

    /// OpenMC's `calculate_average_keff` (`src/eigenvalue.cpp:375-425`):
    /// inactive banks with the generation's own `k`, active with the running
    /// mean; the std is `sqrt((s2/n - mean^2)/(n-1))` (gh:#2150).
    #[test]
    fn keff_follows_openmc_average_keff() {
        let mut k = OpenMcKeff::default();
        assert_eq!(k.after_generation(0.75, false), 0.75);
        assert_eq!(k.mean_std(), (0.0, 0.0), "no active generation yet");
        assert_eq!(k.after_generation(1.0, true), 1.0);
        assert_eq!(k.mean_std(), (1.0, 0.0), "one active generation: std 0");
        let keff = k.after_generation(0.9, true);
        assert_eq!(keff.to_bits(), ((1.0_f64 + 0.9) / 2.0).to_bits());
        let (mean, std) = k.mean_std();
        let s1 = 1.0_f64 + 0.9;
        let s2 = 1.0_f64 + 0.9 * 0.9;
        let m = s1 / 2.0;
        assert_eq!(mean.to_bits(), m.to_bits());
        assert_eq!(std.to_bits(), ((s2 / 2.0 - m * m) / 1.0).sqrt().to_bits());
        // A generation that banked nothing records 0; otherwise track length
        // over n_particles, and production over weight only with delta flights.
        assert_eq!(OpenMcKeff::generation_k(150.0, 160.0, 200.0, 200, false, false, crate::physics::keff::KNormalisation::OpenMc), 0.0);
        assert_eq!(OpenMcKeff::generation_k(150.0, 160.0, 200.0, 200, false, true, crate::physics::keff::KNormalisation::OpenMc), 0.75);
        assert_eq!(OpenMcKeff::generation_k(150.0, 160.0, 300.0, 200, false, true, crate::physics::keff::KNormalisation::SourceWeight), 0.5, "by the weight");
        assert_eq!(OpenMcKeff::generation_k(150.0, 160.0, 300.0, 200, false, true, crate::physics::keff::KNormalisation::OpenMc), 0.75, "OpenMC: by n");
        assert_eq!(OpenMcKeff::generation_k(150.0, 160.0, 200.0, 200, true, true, crate::physics::keff::KNormalisation::OpenMc), 0.8);
        // The banking keff never reaches zero.
        assert_eq!(OpenMcKeff::default().after_generation(0.0, false), 1.0e-6);
    }
}
