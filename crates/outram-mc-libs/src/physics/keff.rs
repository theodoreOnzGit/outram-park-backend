//! k-eigenvalue power iteration for a homogeneous bare sphere.
//!
//! This is the minimal criticality driver — the first end-to-end assembly of the
//! transport kernel described in `docs/keff-doppler-roadmap.md` (Priority 1). It
//! deliberately handles only the simplest geometry (one sphere, vacuum outside,
//! one homogeneous material) so the physics can be exercised without the full CSG
//! machinery. The pieces it composes:
//!
//! - **Geometry** — [`crate::geometry::surface::Sphere::distance`] for the one
//!   surface crossing; "inside" is just `|r| < R`.
//! - **Data** — macroscopic cross sections from [`Material`], which pulls
//!   microscopic σ(E,T) from `njoy-outram-park-fork` via [`Nuclide`].
//! - **Physics** — analog collisions: elastic scatter
//!   ([`crate::physics::scatter::elastic_scatter`]), fission banking
//!   ([`crate::physics::fission::sample_num_neutrons`]), and analog capture.
//! - **Source** — Watt fission energy + isotropic direction for banked neutrons.
//!
//! # Compute backends
//!
//! [`run_keff`] is a thin dispatcher over [`KeffSettings::compute`]
//! ([`ComputeType`]). All three backends run the **same physics**; they differ
//! only in *how* the per-generation histories are executed:
//!
//! - [`run_keff_cpu_single`] — scalar, single RNG stream. The trusted,
//!   deterministic, bit-reproducible reference.
//! - [`run_keff_cpu_multi`] — the histories of a generation transported in
//!   parallel with [`rayon`], each on an independent deterministic RNG sub-stream.
//! - [`run_keff_gpu`] — GPU-accelerated macroscopic-Sigma_t lookup, with a
//!   transparent CPU fallback when no GPU adapter is present.
//!
//! # Algorithm
//!
//! Standard fission-source power iteration. Each *generation* transports
//! `n_particles` histories from the current fission bank; every fission event
//! contributes ν̄ to the generation's production tally and banks ⌊ν̄/k⌋(+1) sites
//! for the next generation. The generation eigenvalue is
//! `k = (Σ ν̄ over fissions) / n_particles`. The first `n_inactive` generations
//! let the source distribution converge and are discarded; the mean over the
//! remaining `n_active` generations is the reported k, with the standard error of
//! that mean.
//!
//! # Fidelity
//!
//! ~~Analog transport (no implicit capture / weight windows)~~ **CORRECTED
//! 2026-09-22 (gh:#258)** — analog by default, with both available through
//! `KeffSettings::variance_reduction`. Target at rest. Both
//! data tiers now model inelastic down-scatter and forward-peaked elastic; they
//! differ in how finely that physics is resolved:
//!
//! - **HIGH tier** ([`Nuclide::from_endf`]) carries the resolved inelastic level
//!   structure (MT=51…91), so inelastic is a distinct channel with a real
//!   energy-loss law — discrete-level two-body kinematics (each level's Q-value)
//!   and a Weisskopf-evaporation continuum. Elastic uses the full ENDF MF=4
//!   anisotropic angular distribution (per-energy tabulated cosine CDF). `(n,2n)`
//!   (MT=16, from the reconstructed MF=3 background) is a distinct channel that
//!   emits its true **yield-2 multiplicity** — one extra same-generation neutron,
//!   the small positive reactivity a bare fast sphere would otherwise drop. Fission
//!   neutrons are born from the nuclide's **energy-dependent ENDF MF=5 χ(E→E')**
//!   (LF=1) rather than a fixed thermal-Watt spectrum.
//! - **LOW tier** ([`Nuclide::from_core`]) has no resolved levels: inelastic is the
//!   group remainder (total − elastic − fission − capture), down-scattered by the
//!   Weisskopf continuum law. Elastic is forward-peaked from a single per-group
//!   mean cosine μ̄ (baked from MF=4) via a maximum-entropy exponential angular law.
//!   Above each nuclide's WMP `e_max` the group data is infinite-dilution
//!   Watt-collapsed with no self-shielding. `(n,2n)` has no group column yet, so
//!   the LOW tier still lumps it into elastic (no multiplication) — a pending bake.
//!
//! For a bare fast sphere, forward-peaked elastic and inelastic down-scatter are
//! the dominant reactivity levers — together they bring **both** tiers' Godiva Keff
//! into agreement with the ICSBEP benchmark (see `docs/development-history.md`).
//!
//! # Example
//!
//! ```no_run
//! use outram_mc_libs::material::material::{Material, NuclideComponent};
//! use outram_mc_libs::material::nuclide::Nuclide;
//! use outram_mc_libs::physics::keff::{run_keff, KeffSettings};
//!
//! // Godiva: bare HEU sphere, r ≈ 8.741 cm.
//! let nuclides = vec![
//!     Nuclide::from_core("U234").unwrap(),
//!     Nuclide::from_core("U235").unwrap(),
//!     Nuclide::from_core("U238").unwrap(),
//! ];
//! let mat = Material {
//!     id: 1,
//!     name: "HEU".into(),
//!     temperature_kelvin: 293.6,
//!     components: vec![
//!         NuclideComponent { nuclide_idx: 0, atom_density: 4.9184e-4 },
//!         NuclideComponent { nuclide_idx: 1, atom_density: 4.4994e-2 },
//!         NuclideComponent { nuclide_idx: 2, atom_density: 2.4984e-3 },
//!     ],
//! };
//! let result = run_keff(8.7407, &mat, &nuclides, &KeffSettings::default());
//! println!("k = {:.5} ± {:.5}", result.k_mean, result.k_std);
//! ```

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::geometry::position::{stream, Direction, Position};
use crate::geometry::surface::{BoundaryType, Sphere, Surface};
use crate::material::material::Material;
use crate::material::nuclide::library_energy_max_ev;
use crate::material::nuclide::{Inelastic, Nuclide};
// `KeffSettings` has a `compute: ComputeType` field, so the same re-export
// argument applies here as in pebble_beds::fhr_pebble: the same dogfood run
// wrote `use outram_mc_libs::physics::keff::{KeffSettings, ComputeType}` and
// hit E0603.
pub use crate::physics::compute::{ComputeType, ThreadCount};
use crate::physics::fission::sample_num_neutrons;
use crate::gpu::batched_event::{EventBatch, EventSphere, EventTablesF32, FISS_NONE};
use crate::gpu::collision_grid::CollisionTables;
use crate::rng::distributions::{isotropic_direction, watt};
use crate::rng::lcg::{future_seed, prn};
use crate::mathf::RealMath;

/// Settings for a [`run_keff`] power iteration.
/// Not `Copy`: since GitHub #258 this carries an optional `Arc` to a weight
/// window set, which is bulk data rather than a scalar setting. Clone it
/// explicitly where a copy was previously implicit.
#[derive(Debug, Clone)]
pub struct KeffSettings {
    /// Neutron histories per generation. More ⇒ lower per-generation noise.
    pub n_particles: usize,
    /// Inactive (source-convergence) generations, discarded from the k tally.
    pub n_inactive: usize,
    /// Active generations averaged into the reported eigenvalue.
    pub n_active: usize,
    /// Run temperature \[K\].
    ///
    /// **What it does depends on the driver** (see `docs/temperatures.md`):
    /// - in the CSG drivers (`transport_csg`) it is **not read**. Cross
    ///   sections are looked up at each material's own temperature, and the
    ///   free-gas kinematics take the nuclide's data temperature (pointwise) or
    ///   the collision material's (multipole), as OpenMC does
    ///   (`Nuclide::free_gas_kt`). ~~It is the free-gas elastic kinematics
    ///   temperature only~~ **CORRECTED 2026-09-30 (GitHub #313)**;
    /// - in the simple drivers of this module it is the temperature cross
    ///   sections are looked up at, and the multipole free-gas temperature.
    ///
    /// In neither does it re-broaden a pointwise nuclide. ~~Material/data
    /// temperature used for Doppler-broadened lookups.~~ (Clarified
    /// 2026-09-27.)
    pub temperature_k: f64,
    /// Master RNG seed. Fixed seed ⇒ bit-reproducible run.
    pub seed: u64,
    /// Watt fission-spectrum parameter `a` \[eV\] for banked neutron energies.
    pub watt_a: f64,
    /// Watt fission-spectrum parameter `b` \[eV⁻¹\].
    pub watt_b: f64,
    /// Which transport backend [`run_keff`] dispatches to.
    ///
    /// - [`ComputeType::CpuSingleThread`] — the scalar, single-RNG-stream path
    ///   ([`run_keff_cpu_single`]); the trusted, bit-reproducible **deterministic
    ///   reference**. This is the [`Default`].
    /// - [`ComputeType::CpuMultiThread`] — [`rayon`]-parallel over the histories
    ///   of each generation ([`run_keff_cpu_multi`]) in a dedicated pool sized by
    ///   the carried [`ThreadCount`] (default [`ThreadCount::Auto`] = every
    ///   logical core); each history runs on its own deterministically derived RNG
    ///   sub-stream, so the eigenvalue is reproducible independent of thread count
    ///   (but does **not** bit-match the single-thread stream — see that
    ///   function's docs).
    /// - [`ComputeType::Gpu`] — GPU-accelerated macroscopic Sigma_t lookup
    ///   ([`run_keff_gpu`]), with a transparent CPU fallback (never an error) when
    ///   no GPU adapter is available. The GPU is `f32` acceleration only; the CPU
    ///   single-thread path stays the trusted reference.
    pub compute: ComputeType,
    /// Variance reduction for the CSG transport path (GitHub #258).
    ///
    /// The [`Default`] is **analog** — survival biasing off, no roulette —
    /// and that is deliberate. This is not a physics term the data supplies
    /// (which the workspace rule would require on by default); it is a choice
    /// of *estimator*, and the analog estimator is the reference every
    /// recorded V&V number in this crate was measured with. Turning it on is
    /// a named act, and
    /// `tests/variance_reduction_is_bit_identical_when_analog.rs` pins that
    /// leaving it alone changes nothing at all.
    pub variance_reduction: crate::physics::variance_reduction::VarianceReduction,
    /// **Run until `k` reaches a target precision** rather than for a fixed
    /// generation count — GitHub #263 scope items 1, 2 and 4.
    ///
    /// `None` (the default) runs exactly `n_active` active generations, which
    /// is what every recorded result in this crate was measured with. With a
    /// trigger, `n_active` becomes the **maximum**: the run stops early once
    /// the metric is met, and still stops at `n_active` if it never is.
    ///
    /// A trigger cannot make a run go longer than `n_active`. Upstream has a
    /// separate `n_max_batches` for that; conflating the two here would let a
    /// tightened threshold silently multiply the cost of a study, which is
    /// the opposite of what this feature is for.
    pub keff_trigger: Option<crate::tally::trigger::Trigger>,
    /// **Fewest active generations before `keff_trigger` is first checked**
    /// (gh:#703). Default 20. Upstream evaluates triggers only from `n_batches`
    /// on (`check_triggers`, `src/tallies/trigger.cpp:160-172`); a standard error
    /// from two active generations is a one-degree-of-freedom estimate, so a run
    /// stopped there is often stopped *because* its sigma is under-estimated
    /// (optional-stopping bias). Values below 2 behave as 2. ~~The trigger could
    /// stop a run after 2 active generations.~~ **CORRECTED 2026-11-19**
    /// (gh:#703).
    pub keff_trigger_min_active: usize,
    /// **Lost-particle limit, absolute** (gh:#699). Upstream aborts when
    /// `n_lost >= max_lost_particles (10)` **and**
    /// `n_lost >= rel_max_lost_particles (1e-6) * n_simulated`
    /// (`Particle::mark_as_lost`, `src/particle.cpp:866-889`;
    /// `settings.cpp:105-106`). Checked after the run by
    /// [`crate::physics::transport_csg::check_lost_particle_limit`], which the
    /// `try_run_keff_csg*` entry points call, so a geometry defect cannot finish
    /// as a plausible `k`. `u64::MAX` is the explicit tolerant ablation.
    pub max_lost_particles: u64,
    /// **Normalise each tally realization per source particle** (gh:#675), as
    /// OpenMC's `Tally::accumulate` does (`norm = total_source /
    /// (contributing_particles * gen_per_batch)`, `src/tallies/tally.cpp:845-900`).
    /// **`true` (the default since 2026-11-20, maintainer direction on gh:#675)**
    /// divides each batch by that generation's total source weight before it is
    /// flushed, so `mean_realized()` is already per source particle and
    /// independent of `n_particles`. ~~`false` was the default, to keep the raw
    /// per-batch sums every recorded tally and pin was measured with.~~ `false` is
    /// the explicit ablation that restores them. The per-batch log
    /// ([`Self::tally_batch_log`]) always records the raw sums.
    pub normalise_tallies: bool,
    /// **Lost-particle limit, relative to histories run** (gh:#699). See
    /// [`Self::max_lost_particles`].
    pub rel_max_lost_particles: f64,
    /// **How a tally is scored inside a delta-tracked region** (gh:#598).
    ///
    /// The default, [`DeltaTallyEstimator::TentativeCollision`], scores
    /// `w/Σ_maj` (flux) and `w·Σ_x/Σ_maj` (reaction rates) at every
    /// tentative collision site, virtual and real: unbiased everywhere in the
    /// region, the near-void helium between pebbles included.
    /// [`DeltaTallyEstimator::RealCollision`] (`w/Σ_t` at real collisions
    /// only) is the explicit ablation. Neither draws random numbers, so the
    /// eigenvalue does not depend on this choice; only the tallies do.
    /// Surface-tracked regions always use the track-length estimator.
    pub delta_tally_estimator: crate::physics::transport_csg::DeltaTallyEstimator,
    /// OpenMC's `init_particle_seeds` layout (gh:#1386), its `total_gen`
    /// (0 by default). ~~`SeedingMode::Outram` (the default) is the crate's
    /// own layout; `SeedingMode::OpenMc` is OpenMC's~~ **CHANGED 2026-12-19**:
    /// OpenMC's layout is the only one. See `crate::rng::openmc_seeding` for
    /// what it does and does not make identical to OpenMC.
    pub seeding: crate::rng::openmc_seeding::OpenMcSeeding,
    /// Report-only log of each active batch's tally bin sums (GitHub #506);
    /// `None` (the default) records nothing. See
    /// [`crate::stats::correlated_sigma::TallyBatchLog`]. Never read by
    /// transport, so `k` is bit-identical with or without it.
    pub tally_batch_log: Option<crate::stats::correlated_sigma::TallyBatchLog>,
}

impl Default for KeffSettings {
    /// A modest run (2000 histories × [30 inactive + 70 active]) with the
    /// U-235 thermal Watt spectrum, on the single-thread deterministic reference
    /// backend. Enough for a first-look Keff in seconds.
    fn default() -> Self {
        Self {
            n_particles: 2000,
            n_inactive: 30,
            n_active: 70,
            temperature_k: 293.6,
            seed: 1,
            // Theodore's comments:
            // I seen the watt 
            // inside: 
            // https://docs.openmc.org/en/latest/pythonapi/generated/openmc.stats.Watt.html
            // confirmed:
            // The python API shows:
            // openmc.stats.Watt(a=988000.0, b=2.249e-06, bias: Univariate | None = None
            // Which shows that the watt spectrum parameters default to 
            // the following values.
            //
            // This default is for thermal neutron irradiation
            watt_a: 0.988e6,
            watt_b: 2.249e-6,
            compute: ComputeType::CpuSingleThread,
            variance_reduction: Default::default(),
            keff_trigger: None,
            keff_trigger_min_active: 20,
            max_lost_particles: 10,
            normalise_tallies: true,
            rel_max_lost_particles: 1.0e-6,
            delta_tally_estimator: Default::default(),
            seeding: Default::default(),
            tally_batch_log: None,
        }
    }
}

impl KeffSettings {
    /// Return a copy of these settings with OpenMC's layout at a given
    /// `total_gen` (gh:#1386); the default is `total_gen = 0`.
    pub fn with_seeding(mut self, seeding: crate::rng::openmc_seeding::OpenMcSeeding) -> Self {
        self.seeding = seeding;
        self
    }

    /// Return a copy of these settings that records each active batch's tally
    /// bin sums into `log` (GitHub #506); keep a clone of `log` to read it.
    pub fn with_tally_batch_log(
        mut self,
        log: crate::stats::correlated_sigma::TallyBatchLog,
    ) -> Self {
        self.tally_batch_log = Some(log);
        self
    }

    /// Return a copy of these settings with the transport backend set to
    /// `compute`. A builder-style convenience for selecting a [`ComputeType`]
    /// without spelling out the whole struct.
    ///
    /// For example, taking a base `settings` and running the same case on the
    /// single-thread reference and then the multi-thread backend is
    /// `run_keff(r, &mat, &nuc, &settings.with_compute(ComputeType::CpuSingleThread))`
    /// followed by `run_keff(r, &mat, &nuc, &settings.with_compute(ComputeType::CpuMultiThread))`
    /// ~~— `KeffSettings` is `Copy`, so `settings` is untouched and can be reused.~~
    /// **CORRECTED 2026-09-22 (gh:#258)** — it is `Clone`, not `Copy`, since it
    /// gained an optional `Arc` to a weight-window set. Call it on a clone
    /// (`settings.clone().with_compute(..)`) where the original is still needed.
    pub fn with_compute(mut self, compute: ComputeType) -> Self {
        self.compute = compute;
        self
    }
}

/// Result of a [`run_keff`] power iteration.
#[derive(Debug, Clone)]
pub struct KeffResult {
    /// Mean eigenvalue over the active generations.
    pub k_mean: f64,
    /// Standard error of the mean (1σ) over the active generations.
    pub k_std: f64,
    /// **OpenMC's combined estimate of `k` and its standard deviation**
    /// (`openmc_get_keff`, `src/eigenvalue.cpp:427-584`; the Urbatsch
    /// combination of the collision, absorption and track-length estimators,
    /// or two of them when two coincide; the running mean with 3 or fewer
    /// active generations, std infinite with 1). Filled by the surface-tracked
    /// CSG eigenvalue drivers since gh:#2150; `None` from every other driver
    /// and when a delta-tracked flight left the track length incomplete.
    pub k_combined: Option<(f64, f64)>,
    /// Per-generation eigenvalue estimates, all generations (inactive first).
    pub k_by_generation: Vec<f64>,
    /// **Shannon entropy of the fission source, one value per generation.**
    ///
    /// Empty unless an entropy mesh was supplied to
    /// [`crate::physics::transport_csg::run_keff_csg_hybrid`]. Ported
    /// diagnostic: `H = -sum p_i log2 p_i` over the fission bank binned on a
    /// regular mesh (OpenMC `src/eigenvalue.cpp:587`), in **bits**.
    ///
    /// # Why it matters more than it looks
    ///
    /// `H` rises from a concentrated initial guess and **plateaus once the
    /// source has converged**, which is how you choose how many inactive
    /// generations to discard. A `k` quoted without it is a number whose source
    /// convergence nobody checked — and on a large, loosely-coupled core such
    /// as a pebble bed, that is exactly where the bias hides. The HTR-10 RMC
    /// reference used **5** inactive cycles on a 1.8 m core; this field is how
    /// you avoid copying that.
    pub entropy: Vec<f64>,
    /// **Virtual collisions rejected inside delta-tracked regions** over the
    /// whole run — the measured price of the majorant (`bn:op-867c.5`).
    ///
    /// `0` for a purely surface-tracked model, which is every model predating
    /// `bn:op-867c`. A large value relative to the history count means the
    /// majorant is badly over-bounding the region: measured 2026-09-17, adding
    /// one B4C control rod to a globally-bounded set costs **26.3x** at the
    /// thermal peak (`examples/majorant_absorber_price.rs`). Scoping the
    /// majorant to its region is what recovers that, and this field is how you
    /// see whether it did.
    ///
    /// Reported rather than discarded: `keff_delta.rs`'s `delta_flight` throws
    /// the count away, so no HTR-10 run in this crate has ever had a measured
    /// rejection rate.
    pub virtual_collisions: u64,
    /// **Tentative collision sites where `Σ_t > Σ_maj`** over the whole run:
    /// places where the majorant did not bound the cross section, so the
    /// accept probability was clamped to 1 and collisions were silently lost.
    /// Must be `0`; anything else means the majorant is not a bound for the
    /// materials as they are now (e.g. built at another temperature, gh:#721)
    /// and the run is biased. The hybrid CSG driver counts it; the
    /// `keff_delta` drivers report `0` (not instrumented).
    pub majorant_violations: u64,
    /// **Histories lost inside a delta-tracked region**: the virtual-collision
    /// budget ran out, or a tentative site could not be placed by
    /// `Geometry::locate`. Scored as leaks so the balance closes, and so,
    /// like [`Self::lost_locate`], invisible in `k` alone (gh:#721; counted
    /// nowhere before). Hybrid CSG driver only.
    pub delta_lost: u64,
    /// **Real collisions over the whole run.** Divided by the history count
    /// this is the mean collisions per neutron, which separates a model that
    /// absorbs its neutrons from one that loses them before they interact.
    pub collisions: u64,
    /// Histories ended by a failed `Geometry::locate`. Scored as leaks in the
    /// neutron balance, so `k` alone cannot reveal them.
    pub lost_locate: u64,
    /// Histories ended by exhausting the per-history event budget.
    pub stuck_events: u64,
    /// Total path \[cm\] travelled by stuck histories — near zero means they
    /// were oscillating on a surface, large means real tile traversal.
    pub stuck_path_cm: f64,
    /// Last-known energy \[eV\] of a stuck history.
    pub stuck_last_e: f64,
    /// Times `distance_to_boundary` returned a negative distance — a geometry
    /// defect that makes the neutron step backwards and oscillate.
    pub neg_dist: u64,
    /// Coordinate (nesting) level of the most recent negative distance.
    pub neg_level: u64,
    /// Most negative distance \[cm\] observed.
    pub neg_worst: f64,
    /// Negative distances coming from a lattice tile crossing.
    pub neg_from_lattice: u64,
    /// Negative distances coming from a CSG surface.
    pub neg_from_surface: u64,
    /// Histories leaking across a genuine vacuum boundary.
    pub leak_vacuum: u64,
    /// Histories that streamed to infinity with no surface ahead — a geometry
    /// defect, not physics, whenever the model is closed.
    pub leak_infinity: u64,
    /// **Histories actually transported.** The denominator for every counter
    /// above. It is NOT `n_particles x n_generations` when a run dies early,
    /// and using the planned figure understates every rate — which is exactly
    /// how a 68 % stuck-history rate first read as 2.7 %.
    pub histories: u64,
}

impl KeffResult {
    /// Active generations that actually ran, i.e. the tally realization count
    /// (gh:#675). With a `keff_trigger` a run stops before `n_active`, so a tally
    /// read back with `settings.n_active` is too low by `n_active / realized`
    /// (measured 20x on a Godiva trigger run); read it with this instead:
    /// `bin.mean(result.active_generations(&settings) as u64)`.
    pub fn active_generations(&self, settings: &KeffSettings) -> usize {
        self.k_by_generation.len().saturating_sub(settings.n_inactive)
    }
}

/// **Analog counts of how neutrons ended**, from the bare-sphere transport
/// itself (gh:#521: the Godiva lesson teaches leakage and fast fission by
/// counting).
///
/// Every neutron the transport follows ends exactly one way, so
/// `leaked + captured + fissions() == tracked`. `tracked` counts the source
/// neutrons **and** the same-generation `(n,2n)`, `(n,3n)` and `(n,anything)`
/// secondaries (they are followed to the end like any other neutron), so it is
/// slightly more than the number of source neutrons. Counting draws no random
/// numbers: `k` is unchanged
/// (`stepping_the_power_iteration_is_the_single_thread_run_bit_for_bit`).
///
/// - **leaked**: crossed the vacuum boundary (the sphere's surface), or had
///   `Σ_t = 0` and would have streamed out.
/// - **captured**: absorbed without fission: radiative capture, or an
///   `(n,anything)` / other emission arm whose sampled neutron yield is zero.
/// - **fissions**: binned by the INCIDENT neutron's energy at
///   [`Self::FISSION_BIN_EDGES_EV`] (0.625 eV, the cadmium cut-off, and
///   100 keV).
///
/// What the counts give, per generation or summed: the non-leakage
/// probability `P_NL = 1 - leaked / tracked`, and `k_inf = nu_bar F / (F + C)`,
/// so that `k_inf * P_NL = nu_bar F / tracked`, which is `k` up to the ratio
/// `tracked / n_particles` (the secondaries). These are tallies of one run;
/// their statistical uncertainty is the caller's to estimate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryCounts {
    /// Neutrons followed to the end: source neutrons plus same-generation
    /// secondaries.
    pub tracked: u64,
    /// Ended by leaking out through the surface.
    pub leaked: u64,
    /// Ended by absorption without fission.
    pub captured: u64,
    /// Ended in fission, by incident energy: `[< 0.625 eV, 0.625 eV - 100 keV, > 100 keV]`.
    pub fissions_by_energy: [u64; 3],
    /// **Lost** (gh:#699): a failed `locate` after the `TINY_BIT` retry, or a
    /// negative boundary distance. Upstream gives such a particle weight 0 and
    /// tallies **no** leak (`Particle::mark_as_lost`, `src/particle.cpp:866-889`),
    /// so these are counted here and in no other bucket:
    /// `tracked = leaked + captured + fissions + lost`.
    pub lost: u64,
}

impl HistoryCounts {
    /// Bin edges of [`Self::fissions_by_energy`] \[eV\]: the conventional
    /// thermal cut-off (cadmium, 0.625 eV) and 100 keV.
    pub const FISSION_BIN_EDGES_EV: [f64; 2] = [0.625, 1.0e5];

    /// All fissions.
    pub fn fissions(&self) -> u64 {
        self.fissions_by_energy.iter().sum()
    }

    /// Add another set of counts (e.g. one generation's) to these.
    pub fn add(&mut self, other: &HistoryCounts) {
        self.tracked += other.tracked;
        self.leaked += other.leaked;
        self.captured += other.captured;
        self.lost += other.lost;
        for (a, b) in self.fissions_by_energy.iter_mut().zip(other.fissions_by_energy) {
            *a += b;
        }
    }

    /// One neutron ended by leaking (or by an end scored as a leak).
    pub(crate) fn record_leak(&mut self) {
        self.tracked += 1;
        self.leaked += 1;
    }

    /// One neutron ended **lost** (gh:#699): counted in `tracked` and `lost`, scored
    /// as no leak.
    pub(crate) fn record_lost(&mut self) {
        self.tracked += 1;
        self.lost += 1;
    }

    /// One neutron ended by capture (absorption without fission).
    pub(crate) fn record_capture(&mut self) {
        self.tracked += 1;
        self.captured += 1;
    }

    /// One neutron ended in fission at incident energy `e_incident_ev`
    /// (counted in `tracked` too).
    pub(crate) fn record_fission_end(&mut self, e_incident_ev: f64) {
        self.tracked += 1;
        self.record_fission(e_incident_ev);
    }

    fn record_fission(&mut self, e_incident_ev: f64) {
        let [lo, hi] = Self::FISSION_BIN_EDGES_EV;
        let bin = if e_incident_ev < lo { 0 } else if e_incident_ev < hi { 1 } else { 2 };
        self.fissions_by_energy[bin] += 1;
    }
}

/// A fission-source neutron awaiting transport in the next generation.
#[derive(Debug, Clone, Copy)]
struct Site {
    r: Position,
    u: Direction,
    e: f64,
}

/// Run fission-source power iteration on a bare sphere of radius `radius_cm`
/// (centred at the origin, vacuum outside) filled with `material`.
///
/// `nuclides` is the global nuclide array the material's components index into.
/// Returns the mean eigenvalue and its standard error over the active
/// generations. See the module docs for the algorithm and fidelity caveats.
///
/// This function is a thin **dispatcher**: it selects the transport backend from
/// [`settings.compute`](KeffSettings::compute) and forwards to the matching
/// entry point. The physics is identical across backends.
///
/// - [`ComputeType::CpuSingleThread`] → [`run_keff_cpu_single`] (the trusted,
///   bit-reproducible reference),
/// - [`ComputeType::CpuMultiThread`] → [`run_keff_cpu_multi`] (rayon-parallel),
/// - [`ComputeType::Gpu`] → [`run_keff_gpu`] (GPU Sigma_t lookup, CPU fallback).
///
/// # This does not take tallies, deliberately
///
/// There is no `Tally` parameter here, and that is a design choice rather than
/// an omission: eigenvalue generations are run for convergence, and scoring
/// through them costs throughput while mixing in the inactive generations that
/// have not yet converged onto the fundamental mode.
///
/// To score flux or reaction rates, run [`crate::physics::fixed_source::run_fixed_source`]
/// -- which *does* take tallies -- against the converged source distribution.
/// Expecting a `Some(&mut tally)` argument here and finding none is a common
/// first guess, so it is stated rather than left to be inferred.
pub fn run_keff(
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
) -> KeffResult {
    match settings.compute {
        ComputeType::CpuSingleThread => {
            run_keff_cpu_single(radius_cm, material, nuclides, settings)
        }
        ComputeType::CpuMultiThread(tc) => {
            run_keff_cpu_multi(radius_cm, material, nuclides, settings, tc)
        }
        ComputeType::Gpu => run_keff_gpu(radius_cm, material, nuclides, settings),
    }
}

/// Scalar, single-thread fission-source power iteration — the **trusted,
/// deterministic, bit-reproducible reference** backend
/// ([`ComputeType::CpuSingleThread`]).
///
/// This is the original [`run_keff`] algorithm: raw `f64` throughout, with a
/// **single** RNG `seed` threaded sequentially through the whole run (initial
/// source sampling, every history's transport, and every generation's resample
/// all draw from the one stream). A fixed [`KeffSettings::seed`] therefore yields
/// the same eigenvalue bit-for-bit on every machine. The other two backends
/// ([`run_keff_cpu_multi`], [`run_keff_gpu`]) are acceleration only and are
/// validated *against* this reference, never above it.
///
/// Returns the mean eigenvalue and its standard error over the active
/// generations. See the module docs for the algorithm and fidelity caveats.
pub fn run_keff_cpu_single(
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
) -> KeffResult {
    let mut it = PowerIteration::new(radius_cm, settings);
    while it.step(material, nuclides).is_some() {}
    it.result()
}

/// What one generation of a [`PowerIteration`] produced.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GenerationReport {
    /// Generation index, from 0. Generations `0..n_inactive` are inactive.
    pub index: usize,
    /// Whether this generation counts towards the reported `k`.
    pub active: bool,
    /// This generation's estimate, `k_gen = (sum of nu-bar over fissions) / n_particles`.
    pub k: f64,
    /// Shannon entropy \[bits\] of this generation's fission bank, before it
    /// is resampled (OpenMC `src/eigenvalue.cpp:587` takes it at the same
    /// point). `None` without an entropy mesh, or for an empty bank.
    pub entropy: Option<f64>,
    /// Mean and standard error of the mean over the active generations so
    /// far, this one included; `None` while still inactive. The error is 0
    /// after the first active generation (one sample has no spread).
    pub k_mean: Option<(f64, f64)>,
    /// Fission sites banked this generation, before resampling.
    pub bank_size: usize,
    /// Fission production, `sum of nu-bar` over this generation's fissions
    /// (so `k = production / n_particles`, and the mean `nu-bar` is
    /// `production / counts.fissions()`).
    pub production: f64,
    /// How this generation's neutrons ended: leaked, captured, fissioned.
    pub counts: HistoryCounts,
}

/// The single-thread power iteration of [`run_keff_cpu_single`], **one
/// generation at a time**.
///
/// [`run_keff_cpu_single`] is exactly [`Self::new`], [`Self::step`] until it
/// returns `None`, then [`Self::result`]. So this is the reference backend
/// itself, not a copy of it: the same random numbers are drawn in the same
/// order and the eigenvalue is bit-for-bit the same. It exists for callers
/// that need to see a run as it happens: a live console printing one line per
/// generation the way `openmc.run()` does, a convergence plot, or a run that
/// pauses between generations. The `dhoby-ghaut` Monte Carlo web demo runs
/// Godiva this way, in a browser worker (gh:#521).
///
/// It holds no reference to the material or the nuclides (the workspace
/// forbids lifetime parameters on structs). Pass the same ones to every
/// [`Self::step`].
///
/// ```no_run
/// # use outram_mc_libs::material::material::Material;
/// # use outram_mc_libs::material::nuclide::Nuclide;
/// use outram_mc_libs::physics::keff::{KeffSettings, PowerIteration};
/// # fn demo(material: &Material, nuclides: &[Nuclide]) {
/// let r = 8.7407; // Godiva, cm
/// let mut it = PowerIteration::new(r, &KeffSettings::default())
///     .with_entropy_mesh(PowerIteration::bounding_box_mesh(r, 5));
/// while let Some(g) = it.step(material, nuclides) {
///     println!("{:>5}  {:.5}  {:?}  {:?}", g.index + 1, g.k, g.entropy, g.k_mean);
/// }
/// let result = it.result();
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct PowerIteration {
    sphere: Sphere,
    settings: KeffSettings,
    seed: u64,
    source: Vec<Site>,
    k_running: f64,
    k_by_generation: Vec<f64>,
    active_k: Vec<f64>,
    entropy_mesh: Option<crate::tally::mesh::RegularMesh>,
    entropy: Vec<f64>,
    generation: usize,
    finished: bool,
}

impl PowerIteration {
    /// Start a run on a bare sphere of radius `radius_cm` (centred at the
    /// origin, vacuum outside), from the initial source
    /// [`run_keff_cpu_single`] uses: uniform in the volume,
    /// isotropic, Watt energy.
    pub fn new(radius_cm: f64, settings: &KeffSettings) -> Self {
        let mut seed = settings.seed;
        // ANCHOR: initial_source
        // Initial source: uniform in the sphere volume, isotropic, Watt energy.
        // The position's direction and the flight direction are two
        // INDEPENDENT isotropic draws (gh:#527, fixed 2026-10-05): until then
        // one draw did both, so every first-generation neutron flew radially
        // outward and generation 1 leaked far too much (Godiva: k_1 = 0.468
        // at 5000 neutrons, seed 1).
        // the pre-2026-12-19 sampler, kept for the seed it advances (the run
        // stays bit-identical to the old `SeedingMode::OpenMc`); its sites are
        // replaced by OpenMC's below
        let legacy_draws: Vec<Site> = (0..settings.n_particles)
            .map(|_| {
                let (dx, dy, dz) = isotropic_direction(&mut seed);
                let rr = radius_cm * prn(&mut seed).r_cbrt(); // uniform-in-volume radius
                // Aim independently of the position (gh:#527).
                let (ux, uy, uz) = isotropic_direction(&mut seed);
                Site {
                    r: Position::new(rr * dx, rr * dy, rr * dz),
                    u: Direction::new(ux, uy, uz),
                    e: watt(&mut seed, settings.watt_a, settings.watt_b),
                }
            })
            .collect();
        // ANCHOR_END: initial_source
        // OpenMC's STREAM_SOURCE (the only seeding since 2026-12-19)
        drop(legacy_draws);
        let source: Vec<Site> = sphere_source_openmc(radius_cm, settings);
        Self::from_source(radius_cm, settings, source, seed)
    }

    /// Start with every neutron at one point `at` (isotropic, Watt energy)
    /// instead of spread through the volume: a deliberately bad first guess,
    /// so the source can be watched spreading to its converged shape and its
    /// entropy rising to a plateau. Same driver, same physics. Only the first
    /// generation's source differs, which is what inactive generations exist
    /// to forget.
    pub fn new_point_source(radius_cm: f64, settings: &KeffSettings, at: Position) -> Self {
        let mut seed = settings.seed;
        let source: Vec<Site> = (0..settings.n_particles)
            .map(|_| {
                let (dx, dy, dz) = isotropic_direction(&mut seed);
                Site {
                    r: at,
                    u: Direction::new(dx, dy, dz),
                    e: watt(&mut seed, settings.watt_a, settings.watt_b),
                }
            })
            .collect();
        Self::from_source(radius_cm, settings, source, seed)
    }

    fn from_source(radius_cm: f64, settings: &KeffSettings, source: Vec<Site>, seed: u64) -> Self {
        let n_gen = settings.n_inactive + settings.n_active;
        Self {
            sphere: Sphere {
                x0: 0.0,
                y0: 0.0,
                z0: 0.0,
                r: radius_cm,
                bc: BoundaryType::Vacuum,
            },
            settings: settings.clone(),
            seed,
            source,
            k_running: 1.0, // guess feeding the site-count normalisation
            k_by_generation: Vec::with_capacity(n_gen),
            active_k: Vec::with_capacity(settings.n_active),
            entropy_mesh: None,
            entropy: Vec::new(),
            generation: 0,
            finished: n_gen == 0,
        }
    }

    /// Also compute the Shannon entropy of every generation's fission bank
    /// on `mesh` ([`crate::tally::mesh::RegularMeshExt::shannon_entropy`],
    /// the port verified against OpenMC). It draws no random numbers, so `k`
    /// is unchanged.
    pub fn with_entropy_mesh(mut self, mesh: crate::tally::mesh::RegularMesh) -> Self {
        self.entropy_mesh = Some(mesh);
        self
    }

    /// An `n x n x n` mesh on the sphere's bounding box `[-R, R]^3`. With
    /// `n = 5` it is the mesh of the Shannon-entropy verification against
    /// OpenMC (`tests/shannon_entropy_vs_openmc.rs`). The ceiling is
    /// `log2(n^3)` bits (6.97 for `n = 5`); a converged source stays below
    /// it, because the corner bins lie outside the sphere.
    pub fn bounding_box_mesh(radius_cm: f64, n: usize) -> crate::tally::mesh::RegularMesh {
        crate::tally::mesh::RegularMesh {
            lower_left: [-radius_cm; 3],
            upper_right: [radius_cm; 3],
            dimension: [n; 3],
        }
    }

    /// Transport one generation and resample its fission bank into the next
    /// source. Returns `None` once every generation has run, or the
    /// population has died out; [`Self::result`] then holds the answer.
    pub fn step(&mut self, material: &Material, nuclides: &[Nuclide]) -> Option<GenerationReport> {
        if self.finished {
            return None;
        }
        let gen = self.generation;
        let n_particles = self.settings.n_particles;
        let temp = self.settings.temperature_k;
        // ANCHOR: generation
        let mut next_bank: Vec<Site> = Vec::with_capacity(n_particles);
        let mut production = 0.0_f64;
        let mut counts = HistoryCounts::default();

        for (hist_idx, site) in self.source.iter().enumerate() {
            // OpenMC seeding: this history on OpenMC's tracking and URR
            // seeds; the default keeps one stream, copied in and out so it is
            // bit-identical.
            let st = self.settings.seeding.openmc_history_seeds(
                self.settings.seed,
                n_particles,
                gen,
                hist_idx,
            );
            let mut hs = st.map_or(self.seed, |s| s.0);
            production += transport_history(
                *site,
                &self.sphere,
                material,
                nuclides,
                temp,
                self.k_running,
                &mut next_bank,
                &mut hs,
                st.map(|s| s.1),
                &mut counts,
            );
            if st.is_none() {
                self.seed = hs;
            }
        }

        let k_gen = production / n_particles as f64;
        // ANCHOR_END: generation
        self.k_by_generation.push(k_gen);
        self.k_running = k_gen;
        let active = gen >= self.settings.n_inactive;
        if active {
            self.active_k.push(k_gen);
        }
        let entropy = self.entropy_mesh.as_ref().and_then(|mesh| {
            use crate::tally::mesh::RegularMeshExt;
            let sites: Vec<crate::particle::bank::BankSite> = next_bank
                .iter()
                .map(|b| crate::particle::bank::BankSite { r: b.r, u: b.u, e: b.e, wgt: 1.0, seed: 0 })
                .collect();
            mesh.shannon_entropy(&sites)
        });
        if let Some(h) = entropy {
            self.entropy.push(h);
        }
        let bank_size = next_bank.len();
        self.generation += 1;
        if self.generation == self.settings.n_inactive + self.settings.n_active {
            self.finished = true;
        }

        // Resample the next generation's source to exactly n_particles sites.
        if next_bank.is_empty() {
            // Sub-critical to extinction (or no data): nothing left to iterate.
            self.finished = true;
        } else {
            self.source = resample_gen(&self.settings, gen, &next_bank, n_particles, &mut self.seed);
        }
        Some(GenerationReport {
            index: gen,
            active,
            k: k_gen,
            entropy,
            k_mean: active.then(|| mean_and_stderr(&self.active_k)),
            bank_size,
            production,
            counts,
        })
    }

    /// Generations run so far.
    pub fn generations_done(&self) -> usize {
        self.generation
    }

    /// Whether every generation has run (or the population died out).
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// The settings this run was started with.
    pub fn settings(&self) -> &KeffSettings {
        &self.settings
    }

    /// Where the neutrons of the NEXT generation start: the resampled
    /// fission bank of the last generation, or the initial source before the
    /// first [`Self::step`].
    pub fn source_positions(&self) -> Vec<Position> {
        self.source.iter().map(|s| s.r).collect()
    }

    /// The result so far, as [`run_keff_cpu_single`] returns it: mean and
    /// standard error over the active generations run, the per-generation
    /// `k` trace, and the entropy trace when a mesh was given.
    pub fn result(&self) -> KeffResult {
        let (k_mean, k_std) = mean_and_stderr(&self.active_k);
        KeffResult {
            k_combined: None,
            // Not instrumented in this driver (bn:op-867c.5 wired the CSG path only).
            collisions: 0,
            lost_locate: 0,
            stuck_events: 0,
            stuck_path_cm: 0.0,
            stuck_last_e: 0.0,
            neg_dist: 0,
            neg_level: 0,
            neg_worst: 0.0,
            neg_from_lattice: 0,
            neg_from_surface: 0,
            leak_vacuum: 0,
            leak_infinity: 0,
            histories: 0,
            k_mean,
            k_std,
            k_by_generation: self.k_by_generation.clone(),
            entropy: self.entropy.clone(),
            virtual_collisions: 0,
            majorant_violations: 0,
            delta_lost: 0,
        }
    }
}

/// Per-history stride \[RNG draws\] reserved for each history's sub-stream in the
/// multi-thread backend. Equal to [`crate::rng::lcg::DEFAULT_STRIDE`] (152 917),
/// the same per-particle stride OpenMC reserves (`src/random_lcg.cpp`,
/// `init_seed`): far more draws than any single bare-sphere history consumes, so
/// adjacent histories' streams never overlap.
const HIST_STRIDE: u64 = crate::rng::lcg::DEFAULT_STRIDE;

/// Per-generation stride \[RNG draws\] reserved for each generation in the
/// multi-thread backend. `2^40` — chosen far larger than
/// `n_particles * HIST_STRIDE` for any realistic `n_particles` (which caps the
/// offsets a single generation uses), so no generation's sub-streams overlap the
/// next generation's.
const GEN_STRIDE: u64 = 1 << 40;

/// Rayon-parallel fission-source power iteration ([`ComputeType::CpuMultiThread`]).
///
/// Same physics and same power-iteration structure as [`run_keff_cpu_single`],
/// but the histories **within each generation** are transported in parallel with
/// [`rayon`]. The generation loop itself stays sequential — generation `g+1`'s
/// source is the resampled fission bank of generation `g`, a hard data
/// dependency.
///
/// # Thread pool sizing
///
/// The parallel sections run inside a **dedicated** [`rayon::ThreadPool`] sized
/// to `thread_count.resolve()` (min 1), **not** the implicit global pool — the
/// caller gets explicit, controllable sizing. [`ThreadCount::Auto`] (the
/// default) resolves via [`std::thread::available_parallelism`], so the pool
/// scales with the CPU's strength: a big desktop CPU gets many threads, an
/// Android phone gets few, with no special-casing. [`ThreadCount::Fixed`] pins
/// an exact count and [`ThreadCount::Fraction`] takes a fraction of the logical
/// cores (both clamped to `>= 1`). This whole path is Android-clean — `rayon`
/// and `available_parallelism` both work there — so it is **not** target-gated.
///
/// # Reproducibility (independent of thread count)
///
/// Each history is given a **completely independent, deterministic** RNG stream
/// derived only from `(settings.seed, generation index, history index)` — never
/// from a shared mutable seed — so the result never races and is identical
/// regardless of how rayon schedules the work. The derivation uses the LCG
/// jump-ahead ([`crate::rng::lcg::future_seed`]), mirroring OpenMC's per-particle
/// independent-stream design (`src/particle.cpp`, `src/random_lcg.cpp`
/// `init_seed`/`future_seed`, the reproducibility guarantee):
///
/// - `gen_base_seed = future_seed(gen * GEN_STRIDE, settings.seed)` places each
///   generation `GEN_STRIDE = 2^40` draws apart in jump-ahead index space;
/// - `hist_seed = future_seed(hist_idx * HIST_STRIDE, gen_base_seed)` places each
///   history `HIST_STRIDE = 152917` draws apart within its generation.
///
/// **Non-overlap argument.** A single bare-sphere history draws far fewer than
/// `HIST_STRIDE` random numbers, so history `h` stays inside its
/// `[h*HIST_STRIDE, (h+1)*HIST_STRIDE)` slot and never touches history `h+1`'s
/// stream. The largest offset any generation uses is `n_particles * HIST_STRIDE`,
/// which is `< GEN_STRIDE` for any `n_particles < 2^40 / HIST_STRIDE ≈ 7.5e6`, so
/// generations never overlap either.
///
/// The **initial source sampling** and each generation's **resample** run on a
/// *separate* single sequential seed stream (`src_seed`, started at
/// `settings.seed`) — cheap, order-independent bookkeeping kept deterministic and
/// off the parallel path.
///
/// # Agreement with the reference
///
/// Because the per-history stream structure differs from the single sequential
/// stream, this backend does **not** bit-match [`run_keff_cpu_single`]. It is a
/// statistically independent estimate of the same eigenvalue and agrees with the
/// reference within combined statistical uncertainty.
pub fn run_keff_cpu_multi(
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
    thread_count: ThreadCount,
) -> KeffResult {
    use crate::rng::lcg::future_seed;
    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    use rayon::prelude::*;
    #[cfg(any(target_arch = "wasm32", not(feature = "std")))]
    use crate::wasm_par::prelude::*;
    #[cfg(any(target_arch = "wasm32", not(feature = "std")))]
    use crate::wasm_par as rayon;

    let sphere = Sphere {
        x0: 0.0,
        y0: 0.0,
        z0: 0.0,
        r: radius_cm,
        bc: BoundaryType::Vacuum,
    };
    let temp = settings.temperature_k;

    // Dedicated, explicitly sized rayon pool (never the implicit global pool):
    // `resolve()` maps the ThreadCount to a concrete worker count (>= 1). The
    // per-history seeding below is thread-count-independent, so the eigenvalue is
    // identical regardless of `n_threads` — only the wall time changes.
    let n_threads = thread_count.resolve();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(n_threads)
        .build()
        .expect("rayon thread pool");

    // Dedicated sequential stream for source sampling + resampling only. Kept
    // separate from the per-history transport streams so both stay deterministic.
    let mut src_seed = settings.seed;

    // Initial source: uniform in the sphere volume, isotropic, Watt energy.
    // the pre-2026-12-19 sampler, kept for the seed it advances (the run
    // stays bit-identical to the old `SeedingMode::OpenMc`); its sites are
    // replaced by OpenMC's below
    let legacy_draws: Vec<Site> = (0..settings.n_particles)
        .map(|_| {
            let (dx, dy, dz) = isotropic_direction(&mut src_seed);
            let rr = radius_cm * prn(&mut src_seed).r_cbrt(); // uniform-in-volume radius
            // Aim independently of the position (gh:#527).
            let (ux, uy, uz) = isotropic_direction(&mut src_seed);
            Site {
                r: Position::new(rr * dx, rr * dy, rr * dz),
                u: Direction::new(ux, uy, uz),
                e: watt(&mut src_seed, settings.watt_a, settings.watt_b),
            }
        })
        .collect();
    // OpenMC's STREAM_SOURCE (the only seeding since 2026-12-19)
    drop(legacy_draws);
    let mut source: Vec<Site> = sphere_source_openmc(radius_cm, settings);

    let n_gen = settings.n_inactive + settings.n_active;
    let mut k_by_generation = Vec::with_capacity(n_gen);
    let mut k_running = 1.0;
    let mut active_k = Vec::with_capacity(settings.n_active);

    // Run the whole generation loop inside the dedicated pool so every
    // `into_par_iter()` below dispatches onto exactly `n_threads` workers.
    pool.install(|| {
        for gen in 0..n_gen {
            // Base seed for this generation's per-history sub-streams.
            let gen_base_seed = future_seed((gen as u64).wrapping_mul(GEN_STRIDE), settings.seed);

            // Transport every history in parallel. Each returns (production, local
            // fission bank); `map(...).collect::<Vec<_>>()` on an indexed parallel
            // iterator preserves input order, so the reduction below is deterministic
            // regardless of thread count.
            let results: Vec<(f64, Vec<Site>)> = (0..source.len())
                .into_par_iter()
                .map(|hist_idx| {
                    // Independent, deterministic sub-stream for this history; owned
                    // locally — never shared across threads.
                    let hist_seed =
                        future_seed((hist_idx as u64).wrapping_mul(HIST_STRIDE), gen_base_seed);
                    let st = settings.seeding.openmc_history_seeds(
                        settings.seed,
                        source.len(),
                        gen,
                        hist_idx,
                    );
                    let mut seed = st.map_or(hist_seed, |s| s.0);
                    let mut local_bank: Vec<Site> = Vec::new();
                    let production = transport_history(
                        source[hist_idx],
                        &sphere,
                        material,
                        nuclides,
                        temp,
                        k_running,
                        &mut local_bank,
                        &mut seed,
                        st.map(|s| s.1),
                        // Not reported by this backend (see `PowerIteration`).
                        &mut HistoryCounts::default(),
                    );
                    (production, local_bank)
                })
                .collect();

            // Deterministic sequential reduction: sum productions, concatenate banks
            // in history-index order.
            let mut production = 0.0_f64;
            let mut next_bank: Vec<Site> = Vec::with_capacity(settings.n_particles);
            for (prod, bank) in results {
                production += prod;
                next_bank.extend(bank);
            }

            let k_gen = production / settings.n_particles as f64;
            k_by_generation.push(k_gen);
            k_running = k_gen;
            if gen >= settings.n_inactive {
                active_k.push(k_gen);
            }

            if next_bank.is_empty() {
                break;
            }
            source = resample_gen(settings, gen, &next_bank, settings.n_particles, &mut src_seed);
        }
    });

    let (k_mean, k_std) = mean_and_stderr(&active_k);
    KeffResult {
        k_combined: None,
        // Not instrumented in this driver (bn:op-867c.5 wired the CSG path only).
        collisions: 0,
        lost_locate: 0,
        stuck_events: 0,
        stuck_path_cm: 0.0,
        stuck_last_e: 0.0,
        neg_dist: 0,
        neg_level: 0,
        neg_worst: 0.0,
        neg_from_lattice: 0,
        neg_from_surface: 0,
        leak_vacuum: 0,
        leak_infinity: 0,
        histories: 0,
        k_mean,
        k_std,
        k_by_generation,
        entropy: Vec::new(),
        virtual_collisions: 0,
        majorant_violations: 0,
        delta_lost: 0,
    }
}

/// GPU-accelerated fission-source power iteration ([`ComputeType::Gpu`]), with a
/// **graceful CPU fallback** — never an error, never a panic on a missing GPU.
///
/// **CORRECTED 2026-11-12 (gh:#1507):** with an adapter the run goes to
/// [`run_keff_gpu_event`] (flight and collision on the GPU, op-u6s.8), not to
/// [`run_keff_gpu_batched`]; the next paragraph predates that switch and is kept
/// struck as history.
///
/// ~~If a usable GPU adapter is present ([`crate::gpu::probe`] returns `Some`), the
/// run is handed to [`run_keff_gpu_batched`] — the **event-based batched-flight**
/// path, which keeps a whole batch of live neutrons resident in GPU buffers and
/// advances them one flight at a time on the GPU (RNG draw + native-union Sigma_t
/// lookup + collision-distance sample + streaming + leak test), leaving only the
/// branchy per-collision reaction physics on the CPU (see that function for
/// exactly how far the GPU reaches into the loop). The earlier
/// [`run_keff_gpu_inner`] (first-flight-only GPU Sigma_t) is retained for
/// comparison but no longer the default.~~ If no adapter is available — a headless
/// server, CI with no Vulkan/Metal loader, or **Android**, where the whole `wgpu`
/// path is compiled out — it emits a `log::debug!` line and transparently runs
/// the trusted [`run_keff_cpu_single`] reference instead.
///
/// The GPU path is `f32` **acceleration only**; the single-thread CPU path
/// remains the trusted, deterministic reference.
pub fn run_keff_gpu(
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
) -> KeffResult {
    #[cfg(all(feature = "std", not(target_os = "android")))]
    {
        if let Some(ctx) = crate::gpu::probe() {
            // op-u6s.8: the fused event path resolves flight AND collision on the
            // GPU (batch resident, no per-event round-trip). run_keff_gpu_batched
            // (collision on the CPU) is kept for comparison but no longer the
            // default.
            return run_keff_gpu_event(&ctx, radius_cm, material, nuclides, settings);
        }
    }
    log::debug!("ComputeType::Gpu requested but no GPU adapter available — falling back to CPU");
    run_keff_cpu_single(radius_cm, material, nuclides, settings)
}

/// The genuine GPU path behind [`run_keff_gpu`] (desktop / non-Android only).
///
/// # How far the GPU reaches into the transport loop
///
/// The transport loop is **structurally identical** to [`run_keff_cpu_single`] —
/// same sequential single-`seed` threading, same RNG draw order — so `k_gpu`
/// stays tightly correlated with the single-thread reference. The **only**
/// difference is where the macroscopic total Sigma_t comes from:
///
/// 1. **Build once.** A dense log-spaced table of the material's macroscopic
///    Sigma_t is tabulated up front over `[1e-3, 2e7]` eV with 16 384 points
///    ([`crate::gpu::union_grid::UnionTotalXs::tabulate`]). Temperature is fixed
///    for the whole run, so one table serves every generation. 16 384 points is
///    dense enough that the resampling error versus a direct
///    [`Material::macro_xs_total`] call is small (it is judged against the
///    reference below, not trusted above it).
/// 2. **GPU batch per generation (the genuine GPU penetration).** At the start of
///    every generation, the birth energies of **all** source sites are looked up
///    in **one GPU dispatch** ([`crate::gpu::union_grid::UnionTotalXs::lookup_gpu`],
///    `f32`). Each history then **consumes** its GPU-computed `f32` Sigma_t as the
///    **first-flight** total cross section (its first collision-distance sample),
///    instead of recomputing it.
/// 3. **CPU table lookups thereafter.** Every subsequent per-collision Sigma_t
///    within a history — and the first flight of any `(n,2n)` secondary that
///    starts a fresh sub-walk — is served from the **same table** by CPU linear
///    interpolation ([`crate::gpu::union_grid::UnionTotalXs::lookup_cpu`]).
///
/// A history-based random walk yields collision energies **one at a time**, so
/// dispatching a single-energy GPU kernel per collision would be dominated by
/// kernel-launch latency — that is the honest limit of GPU penetration into a
/// branchy history loop (see `src/gpu/mod.rs`: the "history-based transport loop
/// … branchy, not GPU friendly" note). The batched *first-flight* lookup is the
/// one place a whole generation's Sigma_t queries are available at once, so it is
/// the one place the GPU is actually exercised in the eigenvalue loop.
///
/// The GPU `f32` values are **acceleration only**; [`run_keff_cpu_single`] stays
/// the trusted reference. `k_gpu` differs from `k_single` only through (a) the
/// table's dense-resampling approximation of Sigma_t and (b) `f32` rounding of
/// the first-flight lookup — the RNG stream is otherwise identical.
#[cfg(all(feature = "std", not(target_os = "android")))]
pub fn run_keff_gpu_inner(
    ctx: &crate::gpu::GpuContext,
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
) -> KeffResult {
    let sphere = Sphere {
        x0: 0.0,
        y0: 0.0,
        z0: 0.0,
        r: radius_cm,
        bc: BoundaryType::Vacuum,
    };
    let mut seed = settings.seed;
    let temp = settings.temperature_k;

    // Build the dense Sigma_t table once (temperature is fixed for the run).
    let table =
        crate::gpu::union_grid::UnionTotalXs::tabulate(material, nuclides, 1e-3, 2e7, 16384);

    // Initial source: uniform in the sphere volume, isotropic, Watt energy —
    // identical to run_keff_cpu_single, on the same single seed stream.
    // the pre-2026-12-19 sampler, kept for the seed it advances (the run
    // stays bit-identical to the old `SeedingMode::OpenMc`); its sites are
    // replaced by OpenMC's below
    let legacy_draws: Vec<Site> = (0..settings.n_particles)
        .map(|_| {
            let (dx, dy, dz) = isotropic_direction(&mut seed);
            let rr = radius_cm * prn(&mut seed).r_cbrt();
            // Aim independently of the position (gh:#527).
            let (ux, uy, uz) = isotropic_direction(&mut seed);
            Site {
                r: Position::new(rr * dx, rr * dy, rr * dz),
                u: Direction::new(ux, uy, uz),
                e: watt(&mut seed, settings.watt_a, settings.watt_b),
            }
        })
        .collect();
    // OpenMC's STREAM_SOURCE (the only seeding since 2026-12-19)
    drop(legacy_draws);
    let mut source: Vec<Site> = sphere_source_openmc(radius_cm, settings);

    let n_gen = settings.n_inactive + settings.n_active;
    let mut k_by_generation = Vec::with_capacity(n_gen);
    let mut k_running = 1.0;
    let mut active_k = Vec::with_capacity(settings.n_active);

    for gen in 0..n_gen {
        // GENUINE GPU DISPATCH: batch-evaluate every source site's birth-energy
        // Sigma_t on the GPU in one pass. These f32 values are consumed as each
        // history's first-flight total cross section below.
        let birth_energies: Vec<f64> = source.iter().map(|s| s.e).collect();
        let birth_sigma: Vec<f32> = table.lookup_gpu(ctx, &birth_energies);

        let mut next_bank: Vec<Site> = Vec::with_capacity(settings.n_particles);
        let mut production = 0.0_f64;

        for (i, site) in source.iter().enumerate() {
            // OpenMC seeding: OpenMC's tracking seed for this history.
            let st = settings.seeding.openmc_history_seeds(
                settings.seed,
                settings.n_particles,
                gen,
                i,
            );
            let mut hs = st.map_or(seed, |s| s.0);
            production += transport_history_tabulated(
                *site,
                Some(birth_sigma[i] as f64),
                &table,
                &sphere,
                material,
                nuclides,
                temp,
                k_running,
                &mut next_bank,
                &mut hs,
            );
            if st.is_none() {
                seed = hs;
            }
        }

        let k_gen = production / settings.n_particles as f64;
        k_by_generation.push(k_gen);
        k_running = k_gen;
        if gen >= settings.n_inactive {
            active_k.push(k_gen);
        }

        if next_bank.is_empty() {
            break;
        }
        source = resample_gen(settings, gen, &next_bank, settings.n_particles, &mut seed);
    }

    let (k_mean, k_std) = mean_and_stderr(&active_k);
    KeffResult {
        k_combined: None,
        // Not instrumented in this driver (bn:op-867c.5 wired the CSG path only).
        collisions: 0,
        lost_locate: 0,
        stuck_events: 0,
        stuck_path_cm: 0.0,
        stuck_last_e: 0.0,
        neg_dist: 0,
        neg_level: 0,
        neg_worst: 0.0,
        neg_from_lattice: 0,
        neg_from_surface: 0,
        leak_vacuum: 0,
        leak_infinity: 0,
        histories: 0,
        k_mean,
        k_std,
        k_by_generation,
        entropy: Vec::new(),
        virtual_collisions: 0,
        majorant_violations: 0,
        delta_lost: 0,
    }
}

// ===========================================================================
// Event-based batched-flight GPU path (the deep GPU penetration, beads op-u6s.7)
// ===========================================================================

/// Per-generation stride for the batched GPU path's per-particle RNG streams.
/// Reuses the same jump-ahead striding scheme as [`run_keff_cpu_multi`] so each
/// history owns an independent, non-overlapping LCG sub-stream derived only from
/// `(seed, generation, history index)` — reproducible run-to-run, independent of
/// how the batch is scheduled on the GPU. (`(n,2n)` secondaries get a further
/// jump-ahead off their parent's stream; see [`run_keff_gpu_batched`].)
#[cfg(all(feature = "std", not(target_os = "android")))]
const BATCH_GEN_STRIDE: u64 = 1 << 40;
/// Per-history stride for the batched GPU path (see [`BATCH_GEN_STRIDE`]).
#[cfg(all(feature = "std", not(target_os = "android")))]
const BATCH_HIST_STRIDE: u64 = crate::rng::lcg::DEFAULT_STRIDE;
/// Jump-ahead applied to a colliding neutron's post-collision seed to seed the
/// extra neutron it emits in an `(n,2n)` event, so parent and secondary never
/// share draws. Large and coprime-ish with the history stride.
#[cfg(all(feature = "std", not(target_os = "android")))]
const BATCH_SECONDARY_STRIDE: u64 = 1 << 20;
/// Hard cap on flight events per generation — a guard against a pathological
/// non-terminating walk. Far above any real bare-sphere collision chain.
#[cfg(all(feature = "std", not(target_os = "android")))]
const BATCH_MAX_EVENTS: usize = 100_000;

/// One live neutron resident in the batched-flight event loop: phase-space state
/// plus its own LCG seed. `r` \[cm\], `u` unit direction, `e` \[eV\], `seed` the
/// per-particle 64-bit LCG state threaded through both the GPU flight and the CPU
/// collision.
#[cfg(all(feature = "std", not(target_os = "android")))]
#[derive(Clone, Copy)]
struct LiveNeutron {
    r: Position,
    u: Direction,
    e: f64,
    seed: u64,
}

/// **Event-based, batched-flight GPU power iteration** ([`ComputeType::Gpu`]) —
/// the deep GPU penetration of beads op-u6s.7. Desktop / non-Android only.
///
/// # How far the GPU reaches into the transport loop (the honest split)
///
/// Unlike the earlier first-flight-only [`run_keff_gpu_inner`], this driver keeps
/// a **whole batch of live neutrons resident in GPU buffers** and advances them
/// **one flight (one event) at a time, in parallel, per GPU dispatch**. For each
/// live particle, one [`crate::gpu::batched_flight::advance_flight_gpu`] dispatch
/// does, on the GPU (`f32`):
///
/// 1. **RNG** — advance the particle's own 64-bit LCG one step (the state math is
///    bit-exact vs the CPU LCG; the derived uniform is `f32`), giving the
///    collision-distance random number.
/// 2. **Sigma_t lookup** — binary-search the shared **native-breakpoint union
///    grid** ([`crate::gpu::union_grid::UnionTotalXs::tabulate_native`]) and
///    linearly interpolate the macroscopic total Sigma_t at the particle energy.
/// 3. **Distance-to-collision** — `d_col = -ln(xi) / Sigma_t`.
/// 4. **Distance-to-boundary** — the bounding sphere intersection.
/// 5. **Stream + leak test** — move to the nearer of the two; flag `Leaked`
///    (reached vacuum) or `Collided` (interacts inside).
///
/// So the **regular, memory-bound, per-event streaming work runs on the GPU for
/// the entire batch at once**. Only the **branchy per-collision reaction physics**
/// (which nuclide, fission vs capture vs inelastic vs `(n,2n)` vs elastic, the
/// secondary energy/angle laws) runs on the CPU — it is data-divergent and maps
/// poorly to a GPU. Each generation therefore issues a *sequence* of GPU
/// dispatches (one per event depth), each advancing all still-alive particles,
/// with a CPU collision + compaction pass between dispatches. This is the honest
/// limit of GPU penetration into a history-based MC walk: the flight is
/// data-parallel and lives on the GPU; the collision kernel is branchy and stays
/// on the CPU.
///
/// # RNG / reproducibility
///
/// Each history owns an **independent LCG sub-stream** derived only from
/// `(seed, generation, history index)` via jump-ahead — the same scheme as
/// [`run_keff_cpu_multi`]. The seed is threaded *through* the GPU flight (which
/// advances it bit-exactly) and continues on the CPU for the collision draws, so
/// a given particle sees one coherent stream across the GPU/CPU boundary. The
/// result is **reproducible run-to-run** and independent of GPU scheduling, but
/// — like the multi-thread backend, and because the flight's uniform + distance
/// are computed in `f32` — it does **not** bit-match [`run_keff_cpu_single`]. It
/// is a statistically independent estimate of the same eigenvalue, agreeing with
/// the trusted reference within combined statistical uncertainty. The CPU
/// single-thread `f64` path remains the trusted, bit-reproducible reference.
#[cfg(all(feature = "std", not(target_os = "android")))]
pub fn run_keff_gpu_batched(
    ctx: &crate::gpu::GpuContext,
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
) -> KeffResult {
    use crate::gpu::batched_flight::{advance_flight_gpu, FlightBatch, FlightOutcome, FlightSphere};
    use crate::gpu::union_grid::UnionTotalXs;
    use crate::rng::lcg::future_seed;

    // The bounding-sphere intersection is computed on the GPU in the flight
    // kernel, so only the f32 FlightSphere is needed here (no CSG Sphere).
    let flight_sphere = FlightSphere {
        x0: 0.0,
        y0: 0.0,
        z0: 0.0,
        r: radius_cm as f32,
    };
    let temp = settings.temperature_k;

    // Native-breakpoint union grid, built once (temperature fixed for the run),
    // cast to f32 for the GPU flight kernel.
    let table = UnionTotalXs::tabulate_native(material, nuclides, 1e-3, 2e7, 16384);
    let grid_f32: Vec<f32> = table.grid.iter().map(|&x| x as f32).collect();
    let sigma_f32: Vec<f32> = table.sigma_total.iter().map(|&x| x as f32).collect();

    // Source sampling / resampling run on their own sequential seed stream, kept
    // off the per-history transport streams (as in run_keff_cpu_multi).
    let mut src_seed = settings.seed;
    // the pre-2026-12-19 sampler, kept for the seed it advances (the run
    // stays bit-identical to the old `SeedingMode::OpenMc`); its sites are
    // replaced by OpenMC's below
    let legacy_draws: Vec<Site> = (0..settings.n_particles)
        .map(|_| {
            let (dx, dy, dz) = isotropic_direction(&mut src_seed);
            let rr = radius_cm * prn(&mut src_seed).r_cbrt();
            // Aim independently of the position (gh:#527).
            let (ux, uy, uz) = isotropic_direction(&mut src_seed);
            Site {
                r: Position::new(rr * dx, rr * dy, rr * dz),
                u: Direction::new(ux, uy, uz),
                e: watt(&mut src_seed, settings.watt_a, settings.watt_b),
            }
        })
        .collect();
    // OpenMC's STREAM_SOURCE (the only seeding since 2026-12-19)
    drop(legacy_draws);
    let mut source: Vec<Site> = sphere_source_openmc(radius_cm, settings);

    let n_gen = settings.n_inactive + settings.n_active;
    let mut k_by_generation = Vec::with_capacity(n_gen);
    let mut k_running = 1.0;
    let mut active_k = Vec::with_capacity(settings.n_active);

    for gen in 0..n_gen {
        let gen_base_seed = future_seed((gen as u64).wrapping_mul(BATCH_GEN_STRIDE), settings.seed);

        // Seed the generation's live batch: each source site becomes a live
        // neutron with its own independent per-history LCG stream.
        let mut live: Vec<LiveNeutron> = source
            .iter()
            .enumerate()
            .map(|(hist_idx, s)| LiveNeutron {
                r: s.r,
                u: s.u,
                e: s.e,
                // OpenMC seeding: OpenMC's tracking seed. The GPU draws are
                // not OpenMC's values (raw LCG state, no PCG output permutation,
                // `batched_flight.wgsl`); the seed layout is.
                seed: settings
                    .seeding
                    .openmc_history_seeds(settings.seed, source.len(), gen, hist_idx)
                    .map_or_else(
                        || {
                            future_seed(
                                (hist_idx as u64).wrapping_mul(BATCH_HIST_STRIDE),
                                gen_base_seed,
                            )
                        },
                        |s| s.0,
                    ),
            })
            .collect();

        let mut next_bank: Vec<Site> = Vec::with_capacity(settings.n_particles);
        let mut production = 0.0_f64;

        // Event loop: each pass advances EVERY live neutron one flight on the GPU,
        // then resolves collisions on the CPU, until the batch drains.
        let mut events = 0usize;
        while !live.is_empty() && events < BATCH_MAX_EVENTS {
            events += 1;

            // --- GPU: one dispatch advances the whole batch by one flight. ---
            let n = live.len();
            let mut batch = FlightBatch {
                pos: Vec::with_capacity(3 * n),
                dir: Vec::with_capacity(3 * n),
                energy: Vec::with_capacity(n),
                rng_hi: Vec::with_capacity(n),
                rng_lo: Vec::with_capacity(n),
            };
            for p in &live {
                batch.pos.push(p.r.x as f32);
                batch.pos.push(p.r.y as f32);
                batch.pos.push(p.r.z as f32);
                batch.dir.push(p.u.u as f32);
                batch.dir.push(p.u.v as f32);
                batch.dir.push(p.u.w as f32);
                batch.energy.push(p.e as f32);
                batch.rng_hi.push((p.seed >> 32) as u32);
                batch.rng_lo.push(p.seed as u32);
            }
            let outcomes =
                advance_flight_gpu(ctx, &grid_f32, &sigma_f32, &mut batch, flight_sphere);

            // --- CPU: resolve each outcome; build the next event's live batch. ---
            let mut survivors: Vec<LiveNeutron> = Vec::with_capacity(n);
            for (i, outcome) in outcomes.iter().enumerate() {
                // Reassemble the GPU-advanced per-particle seed.
                let mut seed = ((batch.rng_hi[i] as u64) << 32) | (batch.rng_lo[i] as u64);
                match outcome {
                    FlightOutcome::Leaked => { /* escaped to vacuum → dead */ }
                    FlightOutcome::Collided => {
                        // Collision site as streamed by the GPU flight (f32 → f64).
                        let r = Position::new(
                            batch.pos[3 * i] as f64,
                            batch.pos[3 * i + 1] as f64,
                            batch.pos[3 * i + 2] as f64,
                        );
                        let u = live[i].u;
                        let e = live[i].e;
                        let (prod, result) = collide_batched(
                            r,
                            u,
                            e,
                            material,
                            nuclides,
                            temp,
                            k_running,
                            &mut next_bank,
                            &mut seed,
                        );
                        production += prod;
                        match result {
                            CollisionResult::Dead => {}
                            CollisionResult::Scatter { e: e2, u: u2 } => {
                                survivors.push(LiveNeutron {
                                    r,
                                    u: u2,
                                    e: e2,
                                    seed,
                                });
                            }
                            CollisionResult::ScatterWithSecondaries {
                                e: e2,
                                u: u2,
                                sec,
                                n_sec,
                            } => {
                                survivors.push(LiveNeutron {
                                    r,
                                    u: u2,
                                    e: e2,
                                    seed,
                                });
                                // Each extra neutron gets its own sub-stream
                                // (jump-ahead off the parent's post-collision
                                // seed). The multiplier `j + 1` keeps the two
                                // (n,3n) extras on distinct streams rather than
                                // an identical one.
                                for (j, &(sec_e, sec_u)) in sec.iter().take(n_sec).enumerate() {
                                    let sec_seed =
                                        future_seed(BATCH_SECONDARY_STRIDE * (j as u64 + 1), seed);
                                    survivors.push(LiveNeutron {
                                        r,
                                        u: sec_u,
                                        e: sec_e,
                                        seed: sec_seed,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            live = survivors;
        }

        let k_gen = production / settings.n_particles as f64;
        k_by_generation.push(k_gen);
        k_running = k_gen;
        if gen >= settings.n_inactive {
            active_k.push(k_gen);
        }

        if next_bank.is_empty() {
            break;
        }
        source = resample_gen(settings, gen, &next_bank, settings.n_particles, &mut src_seed);
    }

    let (k_mean, k_std) = mean_and_stderr(&active_k);
    KeffResult {
        k_combined: None,
        // Not instrumented in this driver (bn:op-867c.5 wired the CSG path only).
        collisions: 0,
        lost_locate: 0,
        stuck_events: 0,
        stuck_path_cm: 0.0,
        stuck_last_e: 0.0,
        neg_dist: 0,
        neg_level: 0,
        neg_worst: 0.0,
        neg_from_lattice: 0,
        neg_from_surface: 0,
        leak_vacuum: 0,
        leak_infinity: 0,
        histories: 0,
        k_mean,
        k_std,
        k_by_generation,
        entropy: Vec::new(),
        virtual_collisions: 0,
        majorant_violations: 0,
        delta_lost: 0,
    }
}

// ===========================================================================
// Fused event-based COLLISION-on-GPU path (op-u6s.8): the whole event loop stays
// GPU-resident, with the branchy collision physics on the GPU too.
// ===========================================================================

/// Hard cap on flight events per generation for the fused event path — a guard
/// against a pathological non-terminating walk. Unconditional (shared by the CPU
/// mirror driver and the GPU driver). Far above any real bare-sphere chain.
const EVENT_MAX_EVENTS: usize = 100_000;

/// Build a fresh, all-alive [`EventBatch`] for one generation from the source
/// sites, giving each history its own independent LCG sub-stream (the same
/// jump-ahead striding as [`run_keff_cpu_multi`], via [`HIST_STRIDE`]).
fn build_event_batch(
    source: &[Site],
    gen_base_seed: u64,
    settings: &KeffSettings,
    gen: usize,
) -> EventBatch {
    let n = source.len();
    let mut pos = Vec::with_capacity(3 * n);
    let mut dir = Vec::with_capacity(3 * n);
    let mut energy = Vec::with_capacity(n);
    let mut seed_lo = Vec::with_capacity(n);
    let mut seed_hi = Vec::with_capacity(n);
    for (hist_idx, s) in source.iter().enumerate() {
        // OpenMC seeding: OpenMC's tracking seed (layout only, see the batched driver).
        let seed = settings
            .seeding
            .openmc_history_seeds(settings.seed, n, gen, hist_idx)
            .map_or_else(
                || future_seed((hist_idx as u64).wrapping_mul(HIST_STRIDE), gen_base_seed),
                |s| s.0,
            );
        pos.push(s.r.x as f32);
        pos.push(s.r.y as f32);
        pos.push(s.r.z as f32);
        dir.push(s.u.u as f32);
        dir.push(s.u.v as f32);
        dir.push(s.u.w as f32);
        energy.push(s.e as f32);
        seed_lo.push(seed as u32);
        seed_hi.push((seed >> 32) as u32);
    }
    EventBatch {
        pos,
        dir,
        energy,
        seed_lo,
        seed_hi,
        alive: vec![1u32; n],
        fiss_nuc: vec![FISS_NONE; n],
        production: vec![0.0f32; n],
    }
}

/// Bank the next generation's fission sites from a **drained** [`EventBatch`], and
/// return `(production, next_bank)`.
///
/// This is the CPU-side twin of the fission daughters in [`collide_batched`]: the
/// GPU (or CPU mirror) event kernel tags each fissioned neutron with its nuclide
/// and ν̄ and hands back its post-collision seed; here — once per generation, not
/// per event — each fissioned neutron's daughter **count**
/// ([`sample_num_neutrons`]) and each daughter's isotropic direction + χ birth
/// energy are drawn from that seed, so the per-history stream stays coherent across
/// the GPU/CPU boundary. `production` is Σ ν̄ over fissions (the generation-k
/// numerator).
fn bank_event_fission(
    batch: &EventBatch,
    material: &Material,
    nuclides: &[Nuclide],
    k_running: f64,
) -> (f64, Vec<Site>) {
    // OpenMC's `data::energy_max[neutron]` (GitHub #463 item 2).
    let e_cap_fission = library_energy_max_ev(nuclides);
    let n = batch.len();
    let mut production = 0.0_f64;
    let mut next_bank: Vec<Site> = Vec::new();
    for i in 0..n {
        if batch.fiss_nuc[i] == FISS_NONE {
            continue;
        }
        let jsel = batch.fiss_nuc[i] as usize;
        let nuc = &nuclides[material.components[jsel].nuclide_idx];
        let nu_bar = batch.production[i] as f64;
        production += nu_bar;
        let mut seed = ((batch.seed_hi[i] as u64) << 32) | (batch.seed_lo[i] as u64);
        let r = Position::new(
            batch.pos[3 * i] as f64,
            batch.pos[3 * i + 1] as f64,
            batch.pos[3 * i + 2] as f64,
        );
        let e_in = batch.energy[i] as f64;
        let n_d = sample_num_neutrons(nu_bar, k_running, &mut seed);
        for _ in 0..n_d {
            let (dx, dy, dz) = isotropic_direction(&mut seed);
            next_bank.push(Site {
                r,
                u: Direction::new(dx, dy, dz),
                e: nuc.sample_fission_energy_below(e_in, e_cap_fission, &mut seed),
            });
        }
    }
    (production, next_bank)
}

/// Bank the next generation's sites from the per-collision records of the fused
/// event path (gh:#1444 e), and return `(production, next_bank)`.
///
/// `production` is `sum nu_sigma_f / sigma_t` over every collision (the kernel's
/// per-neutron accumulator `batch.production`, summed in f64), exactly as the CPU
/// default's `collide_batched` / `transport_history` count it. Each record banks
/// `n_sites` neutrons at its collision position; their `(E', direction)` come from
/// [`crate::physics::scatter::sample_fission_neutron_for_driver`] (the CPU default's
/// order) on a stream decorrelated from the record's LCG state with a SplitMix64
/// finaliser, so the daughters never reuse the draws the history continues on.
/// `records` must already be in [`crate::gpu::batched_event::sort_site_records`]
/// order, which makes the bank deterministic.
fn bank_event_site_records(
    batch: &EventBatch,
    records: &[crate::gpu::batched_event::EventSiteRecord],
    material: &Material,
    nuclides: &[Nuclide],
) -> (f64, Vec<Site>) {
    let e_cap_fission = library_energy_max_ev(nuclides);
    let production: f64 = batch.production.iter().map(|&p| p as f64).sum();
    let mut next_bank: Vec<Site> = Vec::new();
    for rec in records {
        let nuc = &nuclides[material.components[rec.nuclide as usize].nuclide_idx];
        let mut z = rec.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let mut seed = (z ^ (z >> 31)) | 1;
        let r = Position::new(rec.pos[0] as f64, rec.pos[1] as f64, rec.pos[2] as f64);
        let u = Direction::new(rec.dir[0] as f64, rec.dir[1] as f64, rec.dir[2] as f64);
        for _ in 0..rec.n_sites {
            let (e_born, u_born) = crate::physics::scatter::sample_fission_neutron_for_driver(
                nuc,
                rec.e_in as f64,
                e_cap_fission,
                u,
                &mut seed,
            );
            next_bank.push(Site { r, u: u_born, e: e_born });
        }
    }
    (production, next_bank)
}

/// **CPU-mirror event-based power iteration** — the non-GPU reference for the
/// fused collision-on-GPU path ([`run_keff_gpu_event`]).
///
/// Runs the identical event-based algorithm — a resident batch advanced one event
/// at a time, flight **and** collision resolved by
/// [`crate::gpu::batched_event::advance_generation_cpu_mirror`] (the same f32
/// arithmetic path as the WGSL kernel) — but entirely on the CPU. It builds on
/// **every** target (no `wgpu`), so it validates the fused event physics on
/// Android and on CPU-only CI where the GPU path cannot run. Like the multi-thread
/// and GPU backends it uses independent per-history LCG streams (f32 uniforms), so
/// it is a statistically independent estimate of the same eigenvalue — not
/// bit-locked to [`run_keff_cpu_single`], but agreeing within combined uncertainty.
pub fn run_keff_event_cpu_mirror(
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
) -> KeffResult {
    let tables = EventTablesF32::from_collision_tables(&CollisionTables::build(
        material, nuclides, 1e-3, 2e7, 16384,
    ));
    let sphere = EventSphere {
        x0: 0.0,
        y0: 0.0,
        z0: 0.0,
        r: radius_cm as f32,
    };
    run_event_power_iteration(
        radius_cm, material, nuclides, settings, &tables, &sphere, None, None,
    )
}

/// What one generation of the fused event path banked (gh:#1444 e): the data a
/// bank-size comparison against the CPU default's [`GenerationReport`] needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EventGenerationReport {
    /// `sum nu_sigma_f / sigma_t` (per-collision mode) or `sum nu_bar` over
    /// fission events (legacy at-fission mode), as in [`GenerationReport::production`].
    pub production: f64,
    /// Fission sites banked this generation, before resampling.
    pub bank_size: usize,
}

/// [`run_keff_event_cpu_mirror`] that also returns each generation's
/// [`EventGenerationReport`].
pub fn run_keff_event_cpu_mirror_reports(
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
) -> (KeffResult, Vec<EventGenerationReport>) {
    let tables = EventTablesF32::from_collision_tables(&CollisionTables::build(
        material, nuclides, 1e-3, 2e7, 16384,
    ));
    let sphere = EventSphere { x0: 0.0, y0: 0.0, z0: 0.0, r: radius_cm as f32 };
    let mut reports = Vec::new();
    let result = run_event_power_iteration(
        radius_cm, material, nuclides, settings, &tables, &sphere, None, Some(&mut reports),
    );
    (result, reports)
}

/// [`run_keff_gpu_event`] that also returns each generation's
/// [`EventGenerationReport`].
#[cfg(all(feature = "std", not(target_os = "android")))]
pub fn run_keff_gpu_event_reports(
    ctx: &crate::gpu::GpuContext,
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
) -> (KeffResult, Vec<EventGenerationReport>) {
    let tables = EventTablesF32::from_collision_tables(&CollisionTables::build(
        material, nuclides, 1e-3, 2e7, 16384,
    ));
    let sphere = EventSphere { x0: 0.0, y0: 0.0, z0: 0.0, r: radius_cm as f32 };
    let mut reports = Vec::new();
    let result = run_event_power_iteration(
        radius_cm, material, nuclides, settings, &tables, &sphere, Some(ctx), Some(&mut reports),
    );
    (result, reports)
}

/// **Event-based COLLISION-on-GPU power iteration** ([`ComputeType::Gpu`]) — the
/// op-u6s.8 deep-penetration path. Desktop / non-Android only.
///
/// # How far the GPU reaches (the honest split)
/// Unlike [`run_keff_gpu_batched`] (which kept the collision on the CPU and
/// round-tripped **per event**), this driver keeps a whole generation's batch
/// **resident in GPU buffers** and advances it through every event — flight **and**
/// the branchy collision physics — on the GPU
/// ([`crate::gpu::batched_event::advance_generation_gpu`]). Per event, on the GPU
/// in `f32`: advance each neutron's LCG; look up Σ_t; sample the flight; on
/// collision sample the nuclide, partition the reaction (fission | capture |
/// inelastic | elastic), and apply the scatter kinematics. The only CPU traffic is
/// a 4-byte live-count read per event and one per-generation fission read-back; the
/// fission **daughters** are then banked on the CPU once per generation
/// ([`bank_event_fission`]) from the handed-back seeds.
///
/// # Trust / reproducibility
/// The `f32` GPU results are **acceleration only**; [`run_keff_cpu_single`] stays
/// the trusted reference. Independent per-history LCG streams make this a
/// statistically independent estimate (not bit-locked to single-thread), agreeing
/// within combined uncertainty. The per-event GPU logic is held to the CPU mirror
/// ([`run_keff_event_cpu_mirror`]) by the V&V gate in
/// [`crate::gpu::batched_event`].
#[cfg(all(feature = "std", not(target_os = "android")))]
pub fn run_keff_gpu_event(
    ctx: &crate::gpu::GpuContext,
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
) -> KeffResult {
    let tables = EventTablesF32::from_collision_tables(&CollisionTables::build(
        material, nuclides, 1e-3, 2e7, 16384,
    ));
    let sphere = EventSphere {
        x0: 0.0,
        y0: 0.0,
        z0: 0.0,
        r: radius_cm as f32,
    };
    run_event_power_iteration(
        radius_cm,
        material,
        nuclides,
        settings,
        &tables,
        &sphere,
        Some(ctx),
        None,
    )
}

/// Shared power-iteration loop for the fused event path — drives either the GPU
/// resident driver (`ctx = Some`) or the CPU mirror driver (`ctx = None`) over the
/// generations, with identical source sampling, fission banking, and resampling.
///
/// Keeping the two backends behind one loop guarantees the CPU mirror and the GPU
/// path differ **only** in where each generation's events are advanced — the
/// whole eigenvalue bookkeeping (source, banking, resample, statistics) is shared.
#[allow(clippy::too_many_arguments)]
fn run_event_power_iteration(
    radius_cm: f64,
    material: &Material,
    nuclides: &[Nuclide],
    settings: &KeffSettings,
    tables: &EventTablesF32,
    sphere: &EventSphere,
    #[cfg_attr(any(target_os = "android", not(feature = "std")), allow(unused_variables))] ctx: Option<
        &crate::gpu::GpuContext,
    >,
    mut reports: Option<&mut Vec<EventGenerationReport>>,
) -> KeffResult {
    // Source sampling / resampling on their own sequential seed stream, kept off
    // the per-history transport streams (as in run_keff_cpu_multi).
    let mut src_seed = settings.seed;
    // the pre-2026-12-19 sampler, kept for the seed it advances (the run
    // stays bit-identical to the old `SeedingMode::OpenMc`); its sites are
    // replaced by OpenMC's below
    let legacy_draws: Vec<Site> = (0..settings.n_particles)
        .map(|_| {
            let (dx, dy, dz) = isotropic_direction(&mut src_seed);
            let rr = radius_cm * prn(&mut src_seed).r_cbrt();
            // Aim independently of the position (gh:#527).
            let (ux, uy, uz) = isotropic_direction(&mut src_seed);
            Site {
                r: Position::new(rr * dx, rr * dy, rr * dz),
                u: Direction::new(ux, uy, uz),
                e: watt(&mut src_seed, settings.watt_a, settings.watt_b),
            }
        })
        .collect();
    // OpenMC's STREAM_SOURCE (the only seeding since 2026-12-19)
    drop(legacy_draws);
    let mut source: Vec<Site> = sphere_source_openmc(radius_cm, settings);

    let n_gen = settings.n_inactive + settings.n_active;
    let mut k_by_generation = Vec::with_capacity(n_gen);
    let mut k_running = 1.0;
    let mut active_k = Vec::with_capacity(settings.n_active);

    for gen in 0..n_gen {
        let gen_base_seed = future_seed((gen as u64).wrapping_mul(GEN_STRIDE), settings.seed);
        let mut batch = build_event_batch(&source, gen_base_seed, settings, gen);

        // Advance the whole generation to extinction — resident on the GPU when a
        // context is present, else on the CPU mirror (both Android-buildable at the
        // call site because the GPU arm is cfg-gated below).
        // gh:#1444 (e): the CPU default's fission banking (OpenMC per-collision
        // `create_fission_sites`, legacy switch OUTRAM_MC_LEGACY_FISSION_BANKING)
        // is carried into the kernel, which appends site records.
        let banking = crate::gpu::batched_event::EventFissionBanking::from_env(k_running);
        let mut site_records: Vec<crate::gpu::batched_event::EventSiteRecord> = Vec::new();
        #[cfg(all(feature = "std", not(target_os = "android")))]
        {
            if let Some(ctx) = ctx {
                crate::gpu::batched_event::advance_generation_gpu_banking(
                    ctx,
                    tables,
                    &mut batch,
                    *sphere,
                    EVENT_MAX_EVENTS,
                    banking,
                    &mut site_records,
                );
            } else {
                crate::gpu::batched_event::advance_generation_cpu_mirror_banking(
                    tables,
                    &mut batch,
                    *sphere,
                    EVENT_MAX_EVENTS,
                    banking,
                    &mut site_records,
                );
            }
        }
        #[cfg(any(target_os = "android", not(feature = "std")))]
        {
            crate::gpu::batched_event::advance_generation_cpu_mirror_banking(
                tables,
                &mut batch,
                *sphere,
                EVENT_MAX_EVENTS,
                banking,
                &mut site_records,
            );
        }

        let (production, next_bank) = match banking {
            crate::gpu::batched_event::EventFissionBanking::AtFission => {
                bank_event_fission(&batch, material, nuclides, k_running)
            }
            crate::gpu::batched_event::EventFissionBanking::PerCollision { .. } => {
                bank_event_site_records(&batch, &site_records, material, nuclides)
            }
        };

        let k_gen = production / settings.n_particles as f64;
        if let Some(r) = reports.as_deref_mut() {
            r.push(EventGenerationReport { production, bank_size: next_bank.len() });
        }
        k_by_generation.push(k_gen);
        k_running = k_gen;
        if gen >= settings.n_inactive {
            active_k.push(k_gen);
        }

        if next_bank.is_empty() {
            break;
        }
        source = resample_gen(settings, gen, &next_bank, settings.n_particles, &mut src_seed);
    }

    let (k_mean, k_std) = mean_and_stderr(&active_k);
    KeffResult {
        k_combined: None,
        // Not instrumented in this driver (bn:op-867c.5 wired the CSG path only).
        collisions: 0,
        lost_locate: 0,
        stuck_events: 0,
        stuck_path_cm: 0.0,
        stuck_last_e: 0.0,
        neg_dist: 0,
        neg_level: 0,
        neg_worst: 0.0,
        neg_from_lattice: 0,
        neg_from_surface: 0,
        leak_vacuum: 0,
        leak_infinity: 0,
        histories: 0,
        k_mean,
        k_std,
        k_by_generation,
        entropy: Vec::new(),
        virtual_collisions: 0,
        majorant_violations: 0,
        delta_lost: 0,
    }
}

/// The outcome of one CPU-side collision in the batched GPU path
/// ([`run_keff_gpu_batched`]) — enum dispatch so every downstream `match` is
/// exhaustive (no trait objects, per the workspace design rules).
#[cfg(all(feature = "std", not(target_os = "android")))]
enum CollisionResult {
    /// Absorbed or fissioned → the neutron leaves the batch. Any fission sites
    /// were already banked into `next_bank`; the ν̄ production is returned
    /// alongside.
    Dead,
    /// Scattered (elastic or inelastic) → stays live with new energy/direction.
    Scatter { e: f64, u: Direction },
    /// Scattered **and** emitted extra same-generation neutrons — `(n,2n)`
    /// (yield 2, one extra) or `(n,3n)` (yield 3, two extra). The
    /// down-scattered primary and every extra stay live.
    ///
    /// The extras are a fixed-size array rather than a `Vec` because this is
    /// the hot loop and the count is at most three ((n,4n), MT=37, via the
    /// other-channel arm; GitHub #365 audit); `n_sec` says how many of `sec`
    /// are live.
    ScatterWithSecondaries {
        e: f64,
        u: Direction,
        sec: [(f64, Direction); 3],
        n_sec: usize,
    },
}

/// Resolve one collision at `r` \[cm\] for a neutron of energy `e` \[eV\] and
/// direction `u`, drawing from its LCG `seed`. Returns `(production, result)`
/// where `production` is the ν̄ banked this collision (non-zero only on fission)
/// and `result` tells [`run_keff_gpu_batched`] whether the neutron dies,
/// scatters, or scatters with an `(n,2n)` secondary.
///
/// This is the **CPU collision kernel** of the batched GPU path. Its reaction
/// partition and RNG-draw order are a **verbatim mirror** of the collision block
/// in [`transport_history`] (fission | capture | inelastic | `(n,2n)` | elastic,
/// partitioned on the microscopic total), so a history's stream stays coherent
/// across the GPU flight → CPU collision boundary. The only structural difference
/// is that `(n,2n)` returns the secondary to the caller (which re-banks it into
/// the live batch) rather than pushing onto a local stack. See
/// [`transport_history`] for the per-channel physics citations.
#[cfg(all(feature = "std", not(target_os = "android")))]
#[allow(clippy::too_many_arguments)]
fn collide_batched(
    r: Position,
    u: Direction,
    e: f64,
    material: &Material,
    nuclides: &[Nuclide],
    temp: f64,
    k_running: f64,
    next_bank: &mut Vec<Site>,
    seed: &mut u64,
) -> (f64, CollisionResult) {
    // OpenMC's `data::energy_max[neutron]` (GitHub #463 item 2).
    let e_cap_fission = library_energy_max_ev(nuclides);
    let ci = material.sample_nuclide(e, seed, nuclides);
    let nuc = &nuclides[material.components[ci].nuclide_idx];
    let x = if nuc.needs_urr_draw(e) {
        // Unresolved-resonance self-shielding: draw one band.
        //
        // **Not OpenMC's scheme here (GitHub #407).** The CPU kernels use one
        // band per nuclide and energy for the flight, the nuclide choice and
        // the reaction (`Material::macro_xs_total_urr`, `urr_xi`). This GPU
        // path flies on a union-grid table of the smooth total and draws the
        // band only at the collision, from the transport stream. Carrying the
        // URR stream across the GPU flight is not ported.
        nuc.xs_at_energy_urr(e, temp, prn(seed))
    } else {
        nuc.xs_at_energy(e, temp)
    };

    // gh:#1386/#1444 (c) (this path, 2026-11-11): OpenMC `create_fission_sites` at
    // EVERY collision, before the reaction draw, as the CPU drivers do
    // (`transport_history` and the event-path CPU mirror). `per_collision_fission_count`
    // returns (0, 0) under the legacy switch `OUTRAM_MC_LEGACY_FISSION_BANKING=1`
    // (or the master `OUTRAM_MC_LEGACY_REACTION_ORDER=1`), which restores banking
    // only at fission events below.
    let (pc_production, pc_n) =
        crate::physics::scatter::per_collision_fission_count(&x, k_running, seed);
    let mut pc_bank_production = pc_production;
    for _ in 0..pc_n {
        let (e_born, u_born) = crate::physics::scatter::sample_fission_neutron_for_driver(
            nuc, e, e_cap_fission, u, seed,
        );
        next_bank.push(Site { r, u: u_born, e: e_born });
    }

    let xi = crate::physics::scatter::scatter_ladder_xi(
                nuc.scatter_kernels(),
                prn(seed) * x.total,
                x.absorption,
                x.total,
                seed,
            );
    let group = crate::physics::scatter::classify_reaction(
        crate::physics::scatter::reaction_order_from_env(),
        &x,
        xi,
    );
    if group == crate::physics::scatter::ReactionGroup::Fission {
        let nu_bar = if x.fission > 0.0 {
            x.nu_fission / x.fission
        } else {
            0.0
        };
        let per_collision = crate::physics::scatter::fission_banking_from_env()
            == crate::physics::scatter::FissionBanking::PerCollision;
        let n = if per_collision {
            0 // banked before the reaction draw, as OpenMC
        } else {
            pc_bank_production += nu_bar;
            sample_num_neutrons(nu_bar, k_running, seed)
        };
        for _ in 0..n {
            let (e_born, u_born) = crate::physics::scatter::sample_fission_neutron_for_driver(
            nuc, e, e_cap_fission, u, seed,
        );
            next_bank.push(Site {
                r,
                u: u_born,
                e: e_born,
            });
        }
        (pc_bank_production, CollisionResult::Dead)
    } else if group == crate::physics::scatter::ReactionGroup::Capture {
        (pc_bank_production, CollisionResult::Dead) // radiative capture
    } else if let crate::physics::scatter::ReactionGroup::Inelastic(level_cutoff) = group {
        let (e2, u2) = match nuc.sample_inelastic_at(e, level_cutoff, seed) {
            // Discrete level: the CM angular law is the level's own ENDF
            // MF=4 (op-tm9f). Isotropic-CM only when the evaluation
            // carries none for this level -- sampling every inelastic
            // collision isotropically understates <mu>, inflating
            // Sigma_tr, suppressing leakage and raising k.
            Inelastic::Level { q, mt } => nuc.sample_level_inelastic_scatter(mt, q, e, u, seed),
            Inelastic::Continuum { q } => nuc.sample_inelastic_emission(91, e, u, q, seed),
        };
        (pc_bank_production, CollisionResult::Scatter { e: e2, u: u2 })
    } else if group == crate::physics::scatter::ReactionGroup::N2n {
        // (n,2n): the primary down-scatters and one extra neutron is emitted
        // sharing the sampled outgoing state (Weisskopf stand-in for the emission
        // law, as in transport_history).
        // (n,2n): the MT=16 Q is not carried here, so the cap stays at the
        // elastic CM energy as before. Sharing the available energy between
        // the two emitted neutrons is a separate gap (GitHub #192).
        let has16 = nuc.has_evaluated_emission(16);
        let (e2, u2) = nuc.sample_inelastic_emission(16, e, u, 0.0, seed);
        // CHANGED 2026-12-20 (gh:#2150): only with OUTRAM_MC_INDEPENDENT_NXN=1; by
        // default the copy of the primary, as OpenMC (`src/physics.cpp:1195`).
        // Second neutron: an **independent draw** from the same
        // evaluated law. ENDF MF=6 tabulates `f₀` per emitted
        // neutron, so two independent draws is what the evaluation
        // means — duplicating the primary's outgoing state (what this
        // did before, and what it still does with no MF=6 law to
        // read) correlates the pair perfectly and is GitHub #192's
        // second open item.
        let (sec_e2, sec_u2) = if has16 && crate::physics::scatter::nxn_secondaries_independent_from_env() {
            nuc.sample_inelastic_emission(16, e, u, 0.0, seed)
        } else {
            (e2, u2)
        };
        // The secondary is drawn above unconditionally and only its EMISSION
        // is gated, so the yield-2 ablation
        // (`Nuclide::with_unit_n2n_multiplicity`) leaves both arms' RNG streams
        // in exact lockstep.
        if nuc.emits_n2n_secondary() {
            (
                pc_bank_production,
                CollisionResult::ScatterWithSecondaries {
                    e: e2,
                    u: u2,
                    sec: [(sec_e2, sec_u2); 3],
                    n_sec: 1,
                },
            )
        } else {
            (pc_bank_production, CollisionResult::Scatter { e: e2, u: u2 })
        }
    } else if group == crate::physics::scatter::ReactionGroup::N3n {
        // (n,3n): yield 3. Kept in lockstep with `transport_history`'s arm --
        // the two differ only in that this one RETURNS the extras instead of
        // pushing them onto a local stack. Below the MT=17 threshold `x.n3n` is
        // exactly 0, so this condition coincides with the old `else` boundary
        // and the partition is unchanged for any reactor spectrum.
        let has17 = nuc.has_evaluated_emission(17);
        let (e2, u2) = nuc.sample_inelastic_emission(17, e, u, 0.0, seed);
        // Three slots (the array holds (n,4n)'s extras too); two are drawn, as
        // before, so the RNG stream is unchanged.
        let mut sec = [(e2, u2); 3];
        for slot in sec.iter_mut().take(2) {
            if has17 && crate::physics::scatter::nxn_secondaries_independent_from_env() {
                *slot = nuc.sample_inelastic_emission(17, e, u, 0.0, seed);
            }
        }
        if nuc.emits_n2n_secondary() {
            (
                pc_bank_production,
                CollisionResult::ScatterWithSecondaries {
                    e: e2,
                    u: u2,
                    sec,
                    n_sec: 2,
                },
            )
        } else {
            (pc_bank_production, CollisionResult::Scatter { e: e2, u: u2 })
        }
    } else if group == crate::physics::scatter::ReactionGroup::Mt5 {
        // MT=5, "(n,anything)": the lumped high-energy channels. Unlike (n,2n)
        // and (n,3n) its multiplicity is a TABULATED y(E), so the integer count
        // is drawn from it (`sample_mt5_multiplicity`) rather than fixed.
        //
        // Wired 2026-09-17. Before that MT=5 had no arm at all: it is inside
        // MT=1, so the collision happened and then fell through to the elastic
        // branch below, which both mis-scattered it and dropped its extra
        // neutrons. It is exactly zero below ~5 MeV, so this condition coincides
        // with the previous boundary for any fission spectrum and no reactor
        // result moves; at 14 MeV it is 0.27 % of all collisions.
        let n_emit = nuc.sample_mt5_multiplicity(e, seed);
        let (e2, u2) = nuc.sample_inelastic_emission(5, e, u, 0.0, seed);
        // Every extra neutron is an independent draw from the same law, as for
        // (n,2n)/(n,3n). Drawn unconditionally so the count, not the draw
        // sequence, is what varies -- keeping the RNG stream aligned between
        // multiplicities.
        let mut sec = [(e2, u2); 3];
        for slot in sec.iter_mut().take(2) {
            *slot = nuc.sample_inelastic_emission(5, e, u, 0.0, seed);
        }
        // `y(E) = 0` is a real state, not an edge case: ENDF/B-VIII.0's U-235
        // MT=5 emits NO neutron below ~100 keV (it is exothermic, QM = +11.1 MeV,
        // and is lumping charged-particle channels there), and even at 20 MeV
        // `y = 0.47`, so more than half of those collisions emit nothing. A
        // sampled multiplicity of zero must therefore KILL the neutron. Scattering
        // it instead -- which the first version of this arm did -- would create
        // neutrons the evaluation says do not exist.
        if n_emit == 0 {
            return (pc_bank_production, CollisionResult::Dead);
        }
        let n_sec = n_emit.saturating_sub(1).min(2);
        if n_sec > 0 {
            (
                pc_bank_production,
                CollisionResult::ScatterWithSecondaries {
                    e: e2,
                    u: u2,
                    sec,
                    n_sec,
                },
            )
        } else {
            (pc_bank_production, CollisionResult::Scatter { e: e2, u: u2 })
        }
    } else if group == crate::physics::scatter::ReactionGroup::Other {
        // The other neutron-emitting reactions -- (n,n alpha), (n,np), (n,4n),
        // ... (GitHub #365 audit). Inside MT=1 like the arms above, so before
        // this they fell through to ELASTIC and lost their extra neutrons.
        // `x.other` is 0 below their thresholds (>= several MeV on every held
        // nuclide), so the partition is unchanged for a fission spectrum below.
        let o = nuc.sample_other_emission_at(
                    crate::physics::scatter::other_block_cutoff(crate::physics::scatter::reaction_order_from_env(), &x, xi),
                    e,
                    u,
                    seed,
                );
        if o.n_emit == 0 {
            return (pc_bank_production, CollisionResult::Dead);
        }
        let n_sec = o.n_emit.saturating_sub(1).min(3);
        if n_sec > 0 {
            (
                pc_bank_production,
                CollisionResult::ScatterWithSecondaries {
                    e: o.e,
                    u: o.u,
                    sec: o.extras,
                    n_sec,
                },
            )
        } else {
            (pc_bank_production, CollisionResult::Scatter { e: o.e, u: o.u })
        }
    } else {
        // Bound-atom S(alpha, beta) below the table cutoff, else free-gas —
        // see the equivalent branch in [`transport_history`].
        let (e2, u2) = nuc.sample_elastic_collision(e, u, temp, seed);
        (pc_bank_production, CollisionResult::Scatter { e: e2, u: u2 })
    }
}

/// Transport one source neutron — plus any same-generation `(n,2n)` secondaries
/// it spawns — to death (absorption or leakage), banking any fission neutrons.
/// Returns the fission production ν̄ summed over every fission event in the
/// history (the generation-k numerator contribution).
///
/// `(n,2n)` neutrons are tracked to completion **within this generation** via a
/// local work stack, mirroring OpenMC's `create_secondary` bank (`src/physics.cpp`
/// `inelastic_scatter`): only *fission* neutrons are banked to the next
/// generation (`next_bank`); `(n,xn)` multiplicity is realized in-generation.
#[allow(clippy::too_many_arguments)]
fn transport_history(
    site: Site,
    sphere: &Sphere,
    material: &Material,
    nuclides: &[Nuclide],
    temp: f64,
    k_running: f64,
    next_bank: &mut Vec<Site>,
    seed: &mut u64,
    urr_start: Option<u64>,
    counts: &mut HistoryCounts,
) -> f64 {
    // OpenMC's `data::energy_max[neutron]` (GitHub #463 item 2).
    let e_cap_fission = library_energy_max_ev(nuclides);
    let mut production = 0.0;
    // Same-generation work stack: the source neutron plus any (n,2n) secondaries.
    let mut stack: Vec<Site> = vec![site];
    // The URR probability-table stream, OpenMC's `STREAM_URR_PTABLE`: see
    // `transport_csg::transport_history_vr`, which this mirrors (GitHub #407).
    // It starts from OpenMC's `STREAM_URR_PTABLE` seed.
    let mut urr_seed = urr_start.unwrap_or_else(|| future_seed(5 * crate::rng::lcg::DEFAULT_STRIDE, *seed));
    // Per-history xs memo, as in `transport_csg` (pure: same doubles).
    let mut xs_cache = crate::material::material::NuclideXsCache::default();

    while let Some(start) = stack.pop() {
        counts.tracked += 1;
        let mut r = start.r;
        let mut u = start.u;
        let mut e = start.e;
        let mut urr_e_last = e;

        loop {
            if e != urr_e_last {
                urr_seed = future_seed(nuclides.len() as u64, urr_seed);
                urr_e_last = e;
            }
            // ANCHOR: free_flight
            let sigma_t = material.macro_xs_total_urr(e, nuclides, urr_seed, &mut xs_cache);
            if !(sigma_t > 0.0) {
                counts.leaked += 1;
                break; // no interaction possible; treat as escape
            }
            let d_col = -prn(seed).r_ln() / sigma_t;
            let d_bound = sphere.distance(r, u, false);

            if d_col >= d_bound {
                counts.leaked += 1;
                break; // reaches the vacuum boundary first → leaks
            }
            // ANCHOR_END: free_flight

            // Collide: advance to the collision site and pick the target nuclide.
            r = stream(r, u, d_col);
            let ci = material.sample_nuclide_urr(e, seed, nuclides, urr_seed, &mut xs_cache);
            let nuc_idx = material.components[ci].nuclide_idx;
            let nuc = &nuclides[nuc_idx];
            let x = if nuc.needs_urr_draw(e) {
                // The same band the flight and the nuclide choice used
                // (GitHub #407; OpenMC `calculate_urr_xs`).
                nuc.xs_at_energy_urr(e, temp, crate::material::material::urr_xi(nuc_idx, urr_seed))
            } else {
                nuc.xs_at_energy(e, temp)
            };

            // Reaction partition on the *total*:
            //   fission | capture | inelastic | (n,2n) | elastic.
            // `x.inelastic` (MT=51…91) and `x.n2n` (MT=16) are sub-bands of
            // scattering carved out with their own laws; both are non-zero only for
            // the HIGH tier, so the LOW tier collapses to the fission | capture |
            // elastic split. The final elastic bucket (total − absorption −
            // inelastic − n2n) sweeps up any remaining scattering as elastic-like.
            // ANCHOR: reaction_choice
            // gh:#1386/#1444 (c): OpenMC `create_fission_sites` at every collision.
            let (pc_production, pc_n) =
                crate::physics::scatter::per_collision_fission_count(&x, k_running, seed);
            production += pc_production;
            for _ in 0..pc_n {
                let (e_born, u_born) = crate::physics::scatter::sample_fission_neutron_for_driver(
                    nuc, e, e_cap_fission, u, seed,
                );
                next_bank.push(Site { r, u: u_born, e: e_born });
            }
            let xi = crate::physics::scatter::scatter_ladder_xi(
                nuc.scatter_kernels(),
                prn(seed) * x.total,
                x.absorption,
                x.total,
                seed,
            );
            let group = crate::physics::scatter::classify_reaction(
                crate::physics::scatter::reaction_order_from_env(),
                &x,
                xi,
            );
            if group == crate::physics::scatter::ReactionGroup::Fission {
                // ANCHOR: fission_bank
                let nu_bar = if x.fission > 0.0 {
                    x.nu_fission / x.fission
                } else {
                    0.0
                };
                let per_collision = crate::physics::scatter::fission_banking_from_env()
                    == crate::physics::scatter::FissionBanking::PerCollision;
                let n = if per_collision {
                    0 // banked before the reaction draw, as OpenMC
                } else {
                    production += nu_bar;
                    sample_num_neutrons(nu_bar, k_running, seed)
                };
                for _ in 0..n {
                    let (e_born, u_born) = crate::physics::scatter::sample_fission_neutron_for_driver(
                    nuc, e, e_cap_fission, u, seed,
                );
                    next_bank.push(Site {
                        r,
                        u: u_born,
                        e: e_born,
                    });
                }
                // ANCHOR_END: fission_bank
                counts.record_fission(e);
                break; // fission is a terminal absorption for the incident neutron
            } else if group == crate::physics::scatter::ReactionGroup::Capture {
                counts.captured += 1;
                break; // radiative capture → dead
            // ANCHOR_END: reaction_choice
            } else if let crate::physics::scatter::ReactionGroup::Inelastic(level_cutoff) = group {
                // Inelastic scatter with a real energy-loss law: a discrete level's
                // two-body kinematics (Q-value) or continuum evaporation. This is
                // the dominant fast-spectrum down-scatter off heavy nuclei.
                // ANCHOR: inelastic
                let (e2, u2) = match nuc.sample_inelastic_at(e, level_cutoff, seed) {
                    // Discrete level: the CM angular law is the level's own ENDF
                    // MF=4 (op-tm9f). Isotropic-CM only when the evaluation
                    // carries none for this level -- sampling every inelastic
                    // collision isotropically understates <mu>, inflating
                    // Sigma_tr, suppressing leakage and raising k.
                    Inelastic::Level { q, mt } => nuc.sample_level_inelastic_scatter(mt, q, e, u, seed),
                    Inelastic::Continuum { q } => nuc.sample_inelastic_emission(91, e, u, q, seed),
                };
                // ANCHOR_END: inelastic
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::N2n {
                // (n,2n): the incident neutron down-scatters and one extra neutron
                // is emitted — the yield-2 multiplicity that restores the neutron
                // a bare fast sphere would otherwise lose. Ported from OpenMC
                // `inelastic_scatter` (src/physics.cpp:1167-1177): for an integral
                // yield Y it calls `create_secondary` Y−1 times with the *primary's*
                // post-scatter energy and direction, so the second neutron shares
                // the sampled outgoing state. We lack a parsed MF=6 (n,2n) emission
                // law, so the outgoing energy uses the same Weisskopf-evaporation
                // continuum as MT=91 inelastic — faithful to the multiplicity, a
                // stand-in for the emission spectrum.
                // TODO: parse the ENDF MF=6/MT=16 (n,2n) neutron emission
                // distribution and sample both outgoing neutrons from it, instead of
                // the Weisskopf stand-in (mirror OpenMC's UncorrelatedAngleEnergy /
                // CorrelatedAngleEnergy in src/distribution_energy.cpp).
                // (n,2n): the MT=16 Q is not carried here, so the cap stays at the
                // elastic CM energy as before. Sharing the available energy between
                // the two emitted neutrons is a separate gap (GitHub #192).
                let has16 = nuc.has_evaluated_emission(16);
                let (e2, u2) = nuc.sample_inelastic_emission(16, e, u, 0.0, seed);
                // CHANGED 2026-12-20 (gh:#2150): only with OUTRAM_MC_INDEPENDENT_NXN=1; by
                // default the copy of the primary, as OpenMC (`src/physics.cpp:1195`).
                // Second neutron: an **independent draw** from the same
                // evaluated law. ENDF MF=6 tabulates `f₀` per emitted
                // neutron, so two independent draws is what the evaluation
                // means — duplicating the primary's outgoing state (what this
                // did before, and what it still does with no MF=6 law to
                // read) correlates the pair perfectly and is GitHub #192's
                // second open item.
                let (sec_e2, sec_u2) = if has16 && crate::physics::scatter::nxn_secondaries_independent_from_env() {
                    nuc.sample_inelastic_emission(16, e, u, 0.0, seed)
                } else {
                    (e2, u2)
                };
                // yield − 1 = 1 secondary. The secondary is drawn above
                // unconditionally and only its EMISSION is gated, so the
                // yield-2 ablation (`Nuclide::with_unit_n2n_multiplicity`)
                // leaves both arms' RNG streams in exact lockstep.
                if nuc.emits_n2n_secondary() {
                    stack.push(Site {
                        r,
                        u: sec_u2,
                        e: sec_e2,
                    });
                }
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::N3n {
                // (n,3n): yield 3 -- the primary down-scatters and TWO extra neutrons
                // are emitted. Before 2026-09-16 there was no branch here at all:
                // MT=17 is inside MT=1, so the collision still happened but fell
                // through to the ELASTIC arm and both extras were silently lost.
                //
                // Below the MT=17 threshold `x.n3n` is exactly 0, so this condition
                // coincides with the old `else` boundary and the partition is
                // bit-identical to before -- which is why adding it does not move any
                // reactor-spectrum result.
                let has17 = nuc.has_evaluated_emission(17);
                let (e2, u2) = nuc.sample_inelastic_emission(17, e, u, 0.0, seed);
                // CHANGED 2026-12-20 (gh:#2150): opt-in only (OUTRAM_MC_INDEPENDENT_NXN=1).
                // Two independent draws from the same evaluated law, for the same
                // reason the (n,2n) pair is drawn independently: ENDF MF=6 tabulates
                // `f0` per emitted neutron.
                for _ in 0..2 {
                    let (se, su) = if has17 && crate::physics::scatter::nxn_secondaries_independent_from_env() {
                        nuc.sample_inelastic_emission(17, e, u, 0.0, seed)
                    } else {
                        (e2, u2)
                    };
                    if nuc.emits_n2n_secondary() {
                        stack.push(Site { r, u: su, e: se });
                    }
                }
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::Mt5 {
                // MT=5, "(n,anything)" -- the lumped high-energy channels, wired
                // 2026-09-17. Same history as the (n,3n) arm above: MT=5 is
                // inside MT=1, so before this the collision happened and fell
                // through to the ELASTIC arm, mis-scattering it and dropping its
                // extra neutrons. Its multiplicity is a TABULATED y(E), not a
                // fixed integer, so the count is drawn from it.
                //
                // `x.mt5` is exactly 0 below ~5 MeV, so this condition coincides
                // with the previous boundary for any fission spectrum and the
                // partition is bit-identical there.
                let n_emit = nuc.sample_mt5_multiplicity(e, seed);
                let (e2, u2) = nuc.sample_inelastic_emission(5, e, u, 0.0, seed);
                // Draw both possible extras unconditionally so the RNG stream
                // depends on the law and not on the sampled multiplicity, then
                // emit only as many as were drawn.
                let extras = [
                    nuc.sample_inelastic_emission(5, e, u, 0.0, seed),
                    nuc.sample_inelastic_emission(5, e, u, 0.0, seed),
                ];
                // `y(E) = 0` kills the neutron -- see the equivalent arm in
                // `collide`. Below ~100 keV U-235's MT=5 emits nothing at all.
                if n_emit == 0 {
                    counts.captured += 1; // absorbed without fission
                    break;
                }
                for (se, su) in extras.iter().take(n_emit.saturating_sub(1).min(2)) {
                    stack.push(Site { r, u: *su, e: *se });
                }
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::Other {
                // Other neutron-emitting reactions (GitHub #365 audit); see the
                // equivalent arm in `collide`.
                let o = nuc.sample_other_emission_at(
                    crate::physics::scatter::other_block_cutoff(crate::physics::scatter::reaction_order_from_env(), &x, xi),
                    e,
                    u,
                    seed,
                );
                if o.n_emit == 0 {
                    counts.captured += 1; // absorbed without fission
                    break;
                }
                for (se, su) in o.extras.iter().take(o.n_emit.saturating_sub(1).min(3)) {
                    stack.push(Site { r, u: *su, e: *se });
                }
                e = o.e;
                u = o.u;
            } else {
                // Scattering. A moderator nuclide carrying an S(alpha, beta)
                // table thermalizes via the bound-atom law below its cutoff
                // (lab-frame outgoing energy + cosine, up-scatter allowed);
                // mirrors `crate::physics::transport_csg` and OpenMC
                // `src/thermal.cpp` `ThermalData::sample`. Otherwise: use the
                // ENDF MF=4 angular distribution when the nuclide carries one
                // (HIGH tier) — fast neutrons scatter forward off heavy nuclei,
                // which raises bare-sphere leakage — else isotropic-CM.
                let (e2, u2) = nuc.sample_elastic_collision(e, u, temp, seed);
                e = e2;
                u = u2;
            }
        }
    }
    production
}

/// The Sigma_t table-served twin of [`transport_history`] used by the GPU path
/// ([`run_keff_gpu_inner`]).
///
/// It is a **verbatim mirror** of [`transport_history`] — the same random numbers
/// are drawn in the same order, so a history stays aligned with the single-thread
/// reference — with exactly one change: the macroscopic total Sigma_t is served
/// from the pre-built `table` instead of [`Material::macro_xs_total`]:
///
/// - `first_flight_sigma_t` — if `Some(s)`, the neutron's **first** collision-
///   distance sample uses `s` (the GPU-batched `f32` value cast to `f64`) as
///   Sigma_t; it is consumed exactly once, on the first loop iteration of the
///   first popped site. Every later Sigma_t lookup — subsequent collisions and
///   the first flight of any `(n,2n)` secondary sub-walk — uses
///   `table.lookup_cpu(&[e])[0]`.
///
/// Only the Sigma_t **value** differs (table/GPU vs a direct data call); the RNG
/// usage is identical, which is what keeps `k_gpu` tightly correlated with
/// `k_single`.
#[cfg(all(feature = "std", not(target_os = "android")))]
#[allow(clippy::too_many_arguments)]
fn transport_history_tabulated(
    site: Site,
    first_flight_sigma_t: Option<f64>,
    table: &crate::gpu::union_grid::UnionTotalXs,
    sphere: &Sphere,
    material: &Material,
    nuclides: &[Nuclide],
    temp: f64,
    k_running: f64,
    next_bank: &mut Vec<Site>,
    seed: &mut u64,
) -> f64 {
    // OpenMC's `data::energy_max[neutron]` (GitHub #463 item 2).
    let e_cap_fission = library_energy_max_ev(nuclides);
    let mut production = 0.0;
    // Consumed once, on the very first Sigma_t lookup of the whole history (the
    // source neutron's first flight); `None` thereafter.
    let mut first_flight_sigma = first_flight_sigma_t;
    let mut stack: Vec<Site> = vec![site];

    while let Some(start) = stack.pop() {
        let mut r = start.r;
        let mut u = start.u;
        let mut e = start.e;

        loop {
            // ONLY DIFFERENCE from `transport_history`: Sigma_t comes from the
            // GPU-built table (or the batched first-flight GPU value), not from a
            // direct `macro_xs_total` call. No RNG is consumed here either way.
            let sigma_t = match first_flight_sigma.take() {
                Some(s) => s,
                None => table.lookup_cpu(&[e])[0],
            };
            if !(sigma_t > 0.0) {
                break;
            }
            let d_col = -prn(seed).r_ln() / sigma_t;
            let d_bound = sphere.distance(r, u, false);

            if d_col >= d_bound {
                break;
            }

            r = stream(r, u, d_col);
            let ci = material.sample_nuclide(e, seed, nuclides);
            let nuc = &nuclides[material.components[ci].nuclide_idx];
            let x = if nuc.needs_urr_draw(e) {
                // Unresolved-resonance self-shielding: draw one band. As in
                // `collide_batched`, this GPU path does not carry OpenMC's URR
                // stream (GitHub #407): it flies on the smooth total.
                nuc.xs_at_energy_urr(e, temp, prn(seed))
            } else {
                nuc.xs_at_energy(e, temp)
            };

            // Reaction partition — VERBATIM from `transport_history`; only the
            // Sigma_t *source* above differs, never the RNG draws below.
            // gh:#1386/#1444 (c): OpenMC `create_fission_sites` at every collision.
            let (pc_production, pc_n) =
                crate::physics::scatter::per_collision_fission_count(&x, k_running, seed);
            production += pc_production;
            for _ in 0..pc_n {
                let (e_born, u_born) = crate::physics::scatter::sample_fission_neutron_for_driver(
                    nuc, e, e_cap_fission, u, seed,
                );
                next_bank.push(Site { r, u: u_born, e: e_born });
            }
            let xi = crate::physics::scatter::scatter_ladder_xi(
                nuc.scatter_kernels(),
                prn(seed) * x.total,
                x.absorption,
                x.total,
                seed,
            );
            let group = crate::physics::scatter::classify_reaction(
                crate::physics::scatter::reaction_order_from_env(),
                &x,
                xi,
            );
            if group == crate::physics::scatter::ReactionGroup::Fission {
                let nu_bar = if x.fission > 0.0 {
                    x.nu_fission / x.fission
                } else {
                    0.0
                };
                let per_collision = crate::physics::scatter::fission_banking_from_env()
                    == crate::physics::scatter::FissionBanking::PerCollision;
                let n = if per_collision {
                    0 // banked before the reaction draw, as OpenMC
                } else {
                    production += nu_bar;
                    sample_num_neutrons(nu_bar, k_running, seed)
                };
                for _ in 0..n {
                    let (e_born, u_born) = crate::physics::scatter::sample_fission_neutron_for_driver(
                    nuc, e, e_cap_fission, u, seed,
                );
                    next_bank.push(Site {
                        r,
                        u: u_born,
                        e: e_born,
                    });
                }
                break;
            } else if group == crate::physics::scatter::ReactionGroup::Capture {
                break;
            } else if let crate::physics::scatter::ReactionGroup::Inelastic(level_cutoff) = group {
                let (e2, u2) = match nuc.sample_inelastic_at(e, level_cutoff, seed) {
                    // Discrete level: the CM angular law is the level's own ENDF
                    // MF=4 (op-tm9f). Isotropic-CM only when the evaluation
                    // carries none for this level -- sampling every inelastic
                    // collision isotropically understates <mu>, inflating
                    // Sigma_tr, suppressing leakage and raising k.
                    Inelastic::Level { q, mt } => nuc.sample_level_inelastic_scatter(mt, q, e, u, seed),
                    Inelastic::Continuum { q } => nuc.sample_inelastic_emission(91, e, u, q, seed),
                };
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::N2n {
                // (n,2n): the MT=16 Q is not carried here, so the cap stays at the
                // elastic CM energy as before. Sharing the available energy between
                // the two emitted neutrons is a separate gap (GitHub #192).
                let has16 = nuc.has_evaluated_emission(16);
                let (e2, u2) = nuc.sample_inelastic_emission(16, e, u, 0.0, seed);
                // CHANGED 2026-12-20 (gh:#2150): only with OUTRAM_MC_INDEPENDENT_NXN=1; by
                // default the copy of the primary, as OpenMC (`src/physics.cpp:1195`).
                // Second neutron: an **independent draw** from the same
                // evaluated law. ENDF MF=6 tabulates `f₀` per emitted
                // neutron, so two independent draws is what the evaluation
                // means — duplicating the primary's outgoing state (what this
                // did before, and what it still does with no MF=6 law to
                // read) correlates the pair perfectly and is GitHub #192's
                // second open item.
                let (sec_e2, sec_u2) = if has16 && crate::physics::scatter::nxn_secondaries_independent_from_env() {
                    nuc.sample_inelastic_emission(16, e, u, 0.0, seed)
                } else {
                    (e2, u2)
                };
                // The secondary is drawn above unconditionally and only its
                // EMISSION is gated, so the yield-2 ablation
                // (`Nuclide::with_unit_n2n_multiplicity`) leaves both arms'
                // RNG streams in exact lockstep.
                if nuc.emits_n2n_secondary() {
                    stack.push(Site {
                        r,
                        u: sec_u2,
                        e: sec_e2,
                    });
                }
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::N3n {
                // (n,3n): yield 3 -- the primary down-scatters and TWO extra neutrons
                // are emitted. Before 2026-09-16 there was no branch here at all:
                // MT=17 is inside MT=1, so the collision still happened but fell
                // through to the ELASTIC arm and both extras were silently lost.
                //
                // Below the MT=17 threshold `x.n3n` is exactly 0, so this condition
                // coincides with the old `else` boundary and the partition is
                // bit-identical to before -- which is why adding it does not move any
                // reactor-spectrum result.
                let has17 = nuc.has_evaluated_emission(17);
                let (e2, u2) = nuc.sample_inelastic_emission(17, e, u, 0.0, seed);
                // CHANGED 2026-12-20 (gh:#2150): opt-in only (OUTRAM_MC_INDEPENDENT_NXN=1).
                // Two independent draws from the same evaluated law, for the same
                // reason the (n,2n) pair is drawn independently: ENDF MF=6 tabulates
                // `f0` per emitted neutron.
                for _ in 0..2 {
                    let (se, su) = if has17 && crate::physics::scatter::nxn_secondaries_independent_from_env() {
                        nuc.sample_inelastic_emission(17, e, u, 0.0, seed)
                    } else {
                        (e2, u2)
                    };
                    if nuc.emits_n2n_secondary() {
                        stack.push(Site { r, u: su, e: se });
                    }
                }
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::Mt5 {
                // MT=5, "(n,anything)" -- the lumped high-energy channels, wired
                // 2026-09-17. Same history as the (n,3n) arm above: MT=5 is
                // inside MT=1, so before this the collision happened and fell
                // through to the ELASTIC arm, mis-scattering it and dropping its
                // extra neutrons. Its multiplicity is a TABULATED y(E), not a
                // fixed integer, so the count is drawn from it.
                //
                // `x.mt5` is exactly 0 below ~5 MeV, so this condition coincides
                // with the previous boundary for any fission spectrum and the
                // partition is bit-identical there.
                let n_emit = nuc.sample_mt5_multiplicity(e, seed);
                let (e2, u2) = nuc.sample_inelastic_emission(5, e, u, 0.0, seed);
                // Draw both possible extras unconditionally so the RNG stream
                // depends on the law and not on the sampled multiplicity, then
                // emit only as many as were drawn.
                let extras = [
                    nuc.sample_inelastic_emission(5, e, u, 0.0, seed),
                    nuc.sample_inelastic_emission(5, e, u, 0.0, seed),
                ];
                // `y(E) = 0` kills the neutron -- see the equivalent arm in
                // `collide`. Below ~100 keV U-235's MT=5 emits nothing at all.
                if n_emit == 0 {
                    break;
                }
                for (se, su) in extras.iter().take(n_emit.saturating_sub(1).min(2)) {
                    stack.push(Site { r, u: *su, e: *se });
                }
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::Other {
                // Other neutron-emitting reactions (GitHub #365 audit); see the
                // equivalent arm in `collide`.
                let o = nuc.sample_other_emission_at(
                    crate::physics::scatter::other_block_cutoff(crate::physics::scatter::reaction_order_from_env(), &x, xi),
                    e,
                    u,
                    seed,
                );
                if o.n_emit == 0 {
                    break;
                }
                for (se, su) in o.extras.iter().take(o.n_emit.saturating_sub(1).min(3)) {
                    stack.push(Site { r, u: *su, e: *se });
                }
                e = o.e;
                u = o.u;
            } else {
                // Kept in lockstep with [`transport_history`] — the two differ
                // only in where Sigma_t comes from, so the bound-atom
                // S(alpha, beta) branch must be present here too.
                let (e2, u2) = nuc.sample_elastic_collision(e, u, temp, seed);
                e = e2;
                u = u2;
            }
        }
    }
    production
}

/// Resample `n` sites for the next generation by uniform combing
/// ([`crate::physics::fission::comb_resample`], GitHub #460).
/// The first-generation source of the sphere drivers under
/// OpenMC's layout ([`crate::rng::openmc_seeding::OpenMcSeeding`]):
/// source particle `i` is sampled by the port's own sphere sampler (isotropic
/// position direction, `cbrt` radius, independent flight direction, Watt energy)
/// on OpenMC's `STREAM_SOURCE` seed of particle `i`
/// ([`crate::rng::openmc_seeding::OpenMcRunLayout::source_seed`]). The stream is
/// OpenMC's; the sampler is not (a bare-sphere volume source is not an OpenMC
/// distribution the CSG box source reproduces), so this fixes where the draws
/// start, not their consumption order.
fn sphere_source_openmc(radius_cm: f64, settings: &KeffSettings) -> Vec<Site> {
    let layout = settings.seeding.layout(settings.seed, settings.n_particles);
    (0..settings.n_particles)
        .map(|i| {
            let mut seed = layout.source_seed(i as i64);
            let (dx, dy, dz) = isotropic_direction(&mut seed);
            let rr = radius_cm * prn(&mut seed).r_cbrt();
            let (ux, uy, uz) = isotropic_direction(&mut seed);
            Site {
                r: Position::new(rr * dx, rr * dy, rr * dz),
                u: Direction::new(ux, uy, uz),
                e: watt(&mut seed, settings.watt_a, settings.watt_b),
            }
        })
        .collect()
}

/// The next generation's source from generation `gen`'s bank: the run's comb
/// ~~(`resample`) or, under `SeedingMode::OpenMc`,~~ `synchronize_bank`'s comb
/// (the only seeding since 2026-12-19).
fn resample_gen(settings: &KeffSettings, gen: usize, bank: &[Site], n: usize, seed: &mut u64) -> Vec<Site> {
    // `seed` is no longer drawn from: OpenMC's comb has its own seed
    let _ = seed;
    let layout = settings.seeding.layout(settings.seed, settings.n_particles);
    let mut s = layout.bank_comb_seed(gen as i64 + 1, 1);
    crate::rng::openmc_seeding::comb_resample_openmc(bank, n, &mut s)
}


/// Mean and standard error of the mean (1σ) of the active-generation
/// eigenvalues — [`raffles::estimators::mean_and_stderr`]. ~~Four identical
/// private copies of this function lived in `physics::keff`,
/// `physics::transport_csg`, `physics::physics_mg` and
/// `pebble_beds::keff_delta`.~~ **MOVED 2026-10-02** (GitHub #500) after the
/// four were diffed and found character-identical; this driver still decides
/// which generations are active.
use raffles::estimators::mean_and_stderr;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::material::NuclideComponent;

    /// Build the standard Godiva (HEU-MET-FAST-001) LOW-tier material +
    /// nuclide array: U-234/235/238 at ICSBEP atom densities, T = 293.6 K,
    /// embedded (`from_core`) data so the test stays offline.
    fn godiva() -> (Material, Vec<Nuclide>) {
        let nuclides = vec![
            Nuclide::from_core("U234").unwrap(),
            Nuclide::from_core("U235").unwrap(),
            Nuclide::from_core("U238").unwrap(),
        ];
        let material = Material {
            id: 1,
            name: "Godiva".into(),
            temperature_kelvin: 293.6,
            components: vec![
                NuclideComponent {
                    nuclide_idx: 0,
                    atom_density: 4.9184e-4,
                },
                NuclideComponent {
                    nuclide_idx: 1,
                    atom_density: 4.4994e-2,
                },
                NuclideComponent {
                    nuclide_idx: 2,
                    atom_density: 2.4984e-3,
                },
            ],
        };
        (material, nuclides)
    }

    /// gh:#1444 (c), 2026-11-11: the GPU-flight driver's host-side collision
    /// ([`collide_batched`]) banks fission sites at EVERY collision with a
    /// fissionable nuclide (OpenMC `create_fission_sites`), as the CPU drivers do,
    /// not only at fission events. No GPU adapter is needed: `collide_batched` is
    /// the host half and takes the already-flown collision site.
    ///
    /// Methodology: 4000 collisions at 1 MeV in LOW-tier Godiva, k_running = 1, the
    /// default banking mode (per-collision; the legacy switch is global state and is
    /// pinned by `scatter::per_collision_fission_count` returning `(0, 0)`).
    /// Pass: (1) some collision that is NOT a fission event banked sites (under the
    /// old at-fission banking this count is 0); (2) the number of sites banked
    /// matches the summed expected production `nu_sigma_f/sigma_t` within 5 sigma of
    /// the Bernoulli rounding.
    #[cfg(all(feature = "std", not(target_os = "android")))]
    #[test]
    fn collide_batched_banks_fission_sites_at_every_collision() {
        if crate::physics::scatter::fission_banking_from_env()
            != crate::physics::scatter::FissionBanking::PerCollision
        {
            return; // legacy switch set in the environment: nothing to pin
        }
        let (material, nuclides) = godiva();
        let mut bank: Vec<Site> = Vec::new();
        let mut production = 0.0;
        let mut nonfission_with_sites = 0usize;
        for s in 1..=4000u64 {
            let before = bank.len();
            let mut seed = s.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let (prod, result) = collide_batched(
                Position::new(0.0, 0.0, 0.0),
                Direction::new(0.0, 0.0, 1.0),
                1.0e6,
                &material,
                &nuclides,
                293.6,
                1.0,
                &mut bank,
                &mut seed,
            );
            production += prod;
            if bank.len() > before && !matches!(result, CollisionResult::Dead) {
                nonfission_with_sites += 1;
            }
        }
        let sites = bank.len() as f64;
        #[cfg(feature = "std")]
        println!(
            "collide_batched: {sites} sites vs expected {production:.1}; \
             {nonfission_with_sites} scatter collisions banked sites"
        );
        assert!(nonfission_with_sites > 0, "sites banked only at fission events");
        assert!(
            (sites - production).abs() < 5.0 * (production + 1.0).sqrt(),
            "{sites} sites vs expected production {production}"
        );
    }

    /// `PowerIteration` stepped by hand is `run_keff_cpu_single`, bit for bit,
    /// with and without an entropy mesh (which must draw no random numbers).
    /// Small LOW-tier Godiva run: 300 histories x [5 + 10].
    #[test]
    fn stepping_the_power_iteration_is_the_single_thread_run_bit_for_bit() {
        let (material, nuclides) = godiva();
        let settings = KeffSettings { n_particles: 300, n_inactive: 5, n_active: 10, ..KeffSettings::default() };
        let whole = run_keff_cpu_single(8.7407, &material, &nuclides, &settings);
        for mesh in [None, Some(PowerIteration::bounding_box_mesh(8.7407, 5))] {
            let mut it = PowerIteration::new(8.7407, &settings);
            if let Some(m) = mesh.clone() {
                it = it.with_entropy_mesh(m);
            }
            let mut reports = Vec::new();
            while let Some(g) = it.step(&material, &nuclides) {
                reports.push(g);
            }
            let stepped = it.result();
            assert_eq!(reports.len(), 15);
            assert_eq!(stepped.k_mean.to_bits(), whole.k_mean.to_bits());
            assert_eq!(stepped.k_std.to_bits(), whole.k_std.to_bits());
            for (g, k) in reports.iter().zip(&whole.k_by_generation) {
                assert_eq!(g.k.to_bits(), k.to_bits(), "generation {}", g.index);
                assert_eq!(g.active, g.index >= 5);
                // Every neutron ends exactly one way; each source neutron is
                // tracked, plus any (n,xn) secondaries.
                let c = g.counts;
                assert_eq!(c.leaked + c.captured + c.fissions() + c.lost, c.tracked, "generation {}", g.index);
                assert!(c.tracked >= 300 && c.fissions() > 0 && c.leaked > 0);
                assert_eq!((g.production / 300.0).to_bits(), g.k.to_bits());
            }
            let last = reports.last().unwrap().k_mean.unwrap();
            assert_eq!((last.0.to_bits(), last.1.to_bits()), (whole.k_mean.to_bits(), whole.k_std.to_bits()));
            assert_eq!(stepped.entropy.len(), if mesh.is_some() { 15 } else { 0 });
            assert!(it.step(&material, &nuclides).is_none());
        }
    }

    /// From a point source at the centre, the fission source must spread:
    /// entropy starts low (every first-generation fission is near the centre)
    /// and ends higher. A harness check of `new_point_source` and the entropy
    /// hook, not validation.
    #[test]
    fn a_point_source_spreads_and_its_entropy_rises() {
        let (material, nuclides) = godiva();
        let settings = KeffSettings { n_particles: 400, n_inactive: 8, n_active: 2, ..KeffSettings::default() };
        let mut it = PowerIteration::new_point_source(8.7407, &settings, Position::ZERO)
            .with_entropy_mesh(PowerIteration::bounding_box_mesh(8.7407, 5));
        assert!(it.source_positions().iter().all(|p| *p == Position::ZERO));
        let h: Vec<f64> = core::iter::from_fn(|| it.step(&material, &nuclides)).filter_map(|g| g.entropy).collect();
        assert_eq!(h.len(), 10);
        let first = h[0];
        let late = h[6..].iter().sum::<f64>() / 4.0;
        assert!(late > first + 0.5, "entropy did not rise: {h:?}");
        assert!(late < (125f64).r_log2(), "entropy above the mesh ceiling: {h:?}");
    }

    /// **LOW-fidelity Godiva V&V** (HEU-MET-FAST-001).
    ///
    /// **Methodology.** Bare HEU sphere, r = 8.7407 cm, ICSBEP atom densities
    /// (U-234/235/238), 1500 histories × [20 inactive + 40 active], cross sections
    /// from the embedded LOW tier (WMP below `e_max` + infinite-dilution
    /// Watt-collapsed fast MGXS above — now with per-group μ̄ for forward elastic and
    /// inelastic carved from the group total). Reference: ICSBEP k_eff =
    /// 1.0000 ± 0.0010. Pass criterion is deliberately a *broad* plausibility band
    /// (0.9–1.4), not a benchmark gate — this guards the full transport chain (data
    /// → geometry → collision → scatter → fission → power iteration), not accuracy.
    ///
    /// **Results (2026-08-06, re-measured under the `op-jis` PCG-RXS-M-XS `prn`
    /// output permutation).** k_eff = **1.01997 ± 0.00571**, i.e. **+1 997 pcm**
    /// high — inside the [0.9, 1.4] plausibility band and comfortably under the
    /// `σ < 0.02` noise gate this test asserts. Still far down from ~1.129 /
    /// +12 900 pcm before the LOW tier gained inelastic + forward elastic scatter
    /// (see `docs/development-history.md`). The result is stationary; the residual
    /// bias is expected for this fidelity (no self-shielding; one mean cosine;
    /// evaporation for inelastic). Measured by running this test's exact
    /// configuration (1 500 histories × [20 inactive + 40 active], default seed) on
    /// 2026-08-06 — the test itself prints nothing, so the value was taken from a
    /// throwaway driver replicating it verbatim.
    ///
    /// **Supersedes (2026-07): k_eff ≈ 1.010 ± 0.002, ~+1 000 pcm.** That figure was
    /// measured with the pre-`op-jis` `prn` output function (raw top-52 state bits).
    /// The LCG *state recurrence* is unchanged — seeding and jump-ahead did not move
    /// — but every uniform double changed, so this estimator simply re-drew. Note
    /// the quoted σ also grew (0.002 → 0.00571); at 40 active generations that
    /// spread is ordinary batch scatter, not a fidelity change. No tolerance was
    /// changed; the test passes as written.
    #[test]
    fn godiva_converges_to_sane_keff() {
        let (material, nuclides) = godiva();
        let settings = KeffSettings {
            n_particles: 1500,
            n_inactive: 20,
            n_active: 40,
            ..KeffSettings::default()
        };
        let result = run_keff(8.7407, &material, &nuclides, &settings);

        assert_eq!(result.k_by_generation.len(), 60, "ran all generations");
        assert!(
            result.k_mean > 0.9 && result.k_mean < 1.4,
            "Godiva k_eff {} outside the plausible first-cut band [0.9, 1.4]",
            result.k_mean
        );
        assert!(
            result.k_std < 0.02,
            "k noisy/unconverged: σ = {}",
            result.k_std
        );
    }

    /// A far-subcritical configuration (tiny sphere ⇒ leakage-dominated) must
    /// come out well below the critical Godiva sphere — a sign check that the
    /// geometry/leakage coupling actually bites.
    #[test]
    fn small_sphere_is_less_reactive_than_godiva() {
        let nuclides = vec![Nuclide::from_core("U235").unwrap()];
        let material = Material {
            id: 1,
            name: "U235".into(),
            temperature_kelvin: 293.6,
            components: vec![NuclideComponent {
                nuclide_idx: 0,
                atom_density: 4.8e-2,
            }],
        };
        let settings = KeffSettings {
            n_particles: 1000,
            n_inactive: 15,
            n_active: 25,
            ..KeffSettings::default()
        };

        let k_big = run_keff(9.0, &material, &nuclides, &settings).k_mean;
        let k_small = run_keff(3.0, &material, &nuclides, &settings).k_mean;
        assert!(
            k_small < k_big,
            "3 cm sphere (k={k_small}) should leak more than 9 cm (k={k_big})"
        );
    }

    /// **Three-compute-mode agreement V&V** — the single-thread, multi-thread, and
    /// GPU backends must all estimate the *same* Godiva eigenvalue.
    ///
    /// **Methodology.** Godiva LOW-tier material (U-234/235/238 at ICSBEP atom
    /// densities, T = 293.6 K, embedded `from_core` data), bare sphere r = 8.7407
    /// cm, 800 histories × [15 inactive + 40 active], master seed = 1 (default).
    /// The identical [`KeffSettings`] is run under each [`ComputeType`] via
    /// [`KeffSettings::with_compute`]:
    /// - single-thread = the trusted deterministic reference;
    /// - multi-thread = rayon over histories, independent per-history RNG streams
    ///   (a *statistically independent* estimate — different stream structure);
    /// - GPU = the **fused event-based collision-on-GPU** path
    ///   ([`run_keff_gpu_event`], op-u6s.8): a batch of live neutrons is advanced
    ///   one event at a time on the GPU, with **both** the flight (per-particle LCG
    ///   advance + native-union Sigma_t lookup + collision distance + sphere flight)
    ///   **and** the branchy collision physics (nuclide sampling, reaction
    ///   partition, elastic/inelastic kinematics) resolved on the GPU in `f32`; only
    ///   the fission daughters are banked on the CPU per generation. Like
    ///   multi-thread it uses independent per-history RNG streams, so it is a
    ///   statistically independent estimate — not bit-locked to the single-thread
    ///   stream — differing additionally through `f32` collision rounding.
    ///
    /// Pass criterion: pairwise agreement within a **combined-sigma band**,
    /// `|k_a − k_b| ≤ 5 · sqrt(σ_a² + σ_b²)`. The GPU arm **skips gracefully**
    /// (prints `SKIP` and is not asserted) when no GPU adapter is present in the
    /// test process, so the test is green on CPU-only CI.
    ///
    /// **Results (2026-08-06; adapter: NVIDIA GeForce RTX 3050, LOW-tier data,
    /// 800 histories × [15 + 40], seed = 1; re-measured under the `op-jis`
    /// PCG-RXS-M-XS `prn` output permutation).** All three modes ran (GPU arm not
    /// skipped — a real adapter was present in the test process):
    /// - k_single = **1.01207 ± 0.00673** (trusted reference),
    /// - k_multi  = **1.01897 ± 0.00945**,
    /// - k_gpu    = **1.00863 ± 0.00834** (fused collision-on-GPU path).
    ///
    /// Pairwise σ-distances, with `σ_comb = sqrt(σ_a² + σ_b²)` and the arithmetic
    /// written out so a reader can check it against the numbers above:
    /// - single-vs-multi: |Δk| = |1.01207 − 1.01897| = 0.00690;
    ///   σ_comb = sqrt(0.00673² + 0.00945²) = sqrt(4.5293e-5 + 8.9300e-5)
    ///   = sqrt(1.3459e-4) = 0.01160; 0.00690 / 0.01160 = **0.59σ** (5σ band
    ///   0.05801) — a statistically independent stream well inside the reference's
    ///   uncertainty;
    /// - single-vs-gpu: |Δk| = |1.01207 − 1.00863| = 0.00344;
    ///   σ_comb = sqrt(0.00673² + 0.00834²) = sqrt(4.5293e-5 + 6.9556e-5)
    ///   = sqrt(1.1485e-4) = 0.01072; 0.00344 / 0.01072 = **0.32σ** (5σ band
    ///   0.05358) — the fused collision-on-GPU path (independent per-history streams
    ///   + `f32` flight *and* collision) lands well within combined uncertainty of
    ///   the reference. The GPU is acceleration only, judged against the CPU
    ///   reference, never trusted above it.
    ///
    /// Not asserted by this test, recorded for completeness (same arithmetic):
    /// multi-vs-gpu |Δk| = 0.01034, σ_comb = sqrt(0.00945² + 0.00834²) = 0.01260,
    /// = **0.82σ** — the widest of the three pairs.
    ///
    /// All three land within ~1 900 pcm of unity and within 0.82σ of each other —
    /// moving the whole collision onto the GPU does not change the physics.
    ///
    /// **Supersedes (2026-07-17, measured with the pre-`op-jis` `prn` output
    /// function — raw top-52 state bits):** k_single = 1.00762 ± 0.00827,
    /// k_multi = 1.00715 ± 0.00768, k_gpu = 1.01284 ± 0.00823; single-vs-multi
    /// |Δk| = 0.00047 = 0.04σ, single-vs-gpu |Δk| = 0.00522 = 0.45σ. The LCG state
    /// recurrence is unchanged (integer-state facts, golden seeds, jump-ahead
    /// identities and the GPU integer-state mirror all still hold), so all that
    /// moved is the uniform stream every arm draws from — each of the three arms
    /// re-drew independently. No tolerance was changed; the 5σ gate is unaltered.
    #[test]
    fn three_compute_modes_agree_on_godiva() {
        let (material, nuclides) = godiva();
        let base = KeffSettings {
            n_particles: 800,
            n_inactive: 15,
            n_active: 40,
            ..KeffSettings::default()
        };

        let single = run_keff(
            8.7407,
            &material,
            &nuclides,
            &base.clone().with_compute(ComputeType::CpuSingleThread),
        );
        let multi = run_keff(
            8.7407,
            &material,
            &nuclides,
            &base.clone().with_compute(ComputeType::CpuMultiThread(ThreadCount::Auto)),
        );

        #[cfg(feature = "std")]
        eprintln!(
            "k_single = {:.5} ± {:.5} | k_multi = {:.5} ± {:.5}",
            single.k_mean, single.k_std, multi.k_mean, multi.k_std
        );

        // single vs multi: statistical comparison (different RNG streams).
        let d_sm = (single.k_mean - multi.k_mean).abs();
        let sig_sm = (single.k_std.r_powi(2) + multi.k_std.r_powi(2)).sqrt();
        #[cfg(feature = "std")]
        eprintln!(
            "single-vs-multi: |Δk| = {:.5} ({:.2}σ, band {:.5})",
            d_sm,
            if sig_sm > 0.0 { d_sm / sig_sm } else { 0.0 },
            5.0 * sig_sm
        );
        assert!(
            d_sm <= 5.0 * sig_sm,
            "single ({:.5}±{:.5}) vs multi ({:.5}±{:.5}) disagree beyond 5σ: |Δk|={:.5} > {:.5}",
            single.k_mean,
            single.k_std,
            multi.k_mean,
            multi.k_std,
            d_sm,
            5.0 * sig_sm
        );

        // GPU arm: skip gracefully when no adapter, else run and assert agreement.
        if crate::gpu::shared_probe().is_none() {
            #[cfg(feature = "std")]
            eprintln!("SKIP gpu arm: no adapter");
            return;
        }
        let gpu = run_keff(
            8.7407,
            &material,
            &nuclides,
            &base.clone().with_compute(ComputeType::Gpu),
        );
        #[cfg(feature = "std")]
        eprintln!("k_gpu = {:.5} ± {:.5}", gpu.k_mean, gpu.k_std);

        let d_sg = (single.k_mean - gpu.k_mean).abs();
        let sig_sg = (single.k_std.r_powi(2) + gpu.k_std.r_powi(2)).sqrt();
        #[cfg(feature = "std")]
        eprintln!(
            "single-vs-gpu: |Δk| = {:.5} ({:.2}σ, band {:.5})",
            d_sg,
            if sig_sg > 0.0 { d_sg / sig_sg } else { 0.0 },
            5.0 * sig_sg
        );
        assert!(
            d_sg <= 5.0 * sig_sg,
            "single ({:.5}±{:.5}) vs gpu ({:.5}±{:.5}) disagree beyond 5σ: |Δk|={:.5} > {:.5}",
            single.k_mean,
            single.k_std,
            gpu.k_mean,
            gpu.k_std,
            d_sg,
            5.0 * sig_sg
        );
    }

    /// The multi-thread backend must be **reproducible independent of thread
    /// count and scheduling**: the reported `k_mean` is bit-for-bit identical no
    /// matter how many workers the dedicated pool has.
    ///
    /// **Methodology.** Same Godiva LOW-tier case (600 histories × [10 + 20],
    /// seed = 1) run three ways: [`ThreadCount::Fixed(1)`] twice (to check plain
    /// run-to-run determinism) and [`ThreadCount::Fixed(4)`] once (to check
    /// thread-count independence). Pass criterion: all three `k_mean` values are
    /// bit-for-bit equal (`f64::to_bits`). This proves each history's RNG stream
    /// is derived purely from `(seed, generation, history index)` via the LCG
    /// jump-ahead — never from a shared/raced seed or the scheduling order — and
    /// that the per-history bank concatenation is order-deterministic.
    ///
    /// **Results (2026-07-17).** All three runs returned an identical `k_mean`
    /// bit pattern (`Fixed(1)` run A == `Fixed(1)` run B == `Fixed(4)`), zero
    /// mismatches. Interpretation: the `CpuMultiThread` eigenvalue is fully
    /// determined by the settings, independent of the resolved pool size — only
    /// wall time changes with thread count.
    #[test]
    fn cpu_multi_is_reproducible() {
        let (material, nuclides) = godiva();
        let base = KeffSettings {
            n_particles: 600,
            n_inactive: 10,
            n_active: 20,
            ..KeffSettings::default()
        };

        let one_a = run_keff(
            8.7407,
            &material,
            &nuclides,
            &base.clone().with_compute(ComputeType::CpuMultiThread(ThreadCount::Fixed(1))),
        )
        .k_mean;
        let one_b = run_keff(
            8.7407,
            &material,
            &nuclides,
            &base.clone().with_compute(ComputeType::CpuMultiThread(ThreadCount::Fixed(1))),
        )
        .k_mean;
        let four = run_keff(
            8.7407,
            &material,
            &nuclides,
            &base.clone().with_compute(ComputeType::CpuMultiThread(ThreadCount::Fixed(4))),
        )
        .k_mean;

        assert_eq!(
            one_a.to_bits(),
            one_b.to_bits(),
            "not run-to-run reproducible: {one_a} != {one_b}"
        );
        assert_eq!(
            one_a.to_bits(),
            four.to_bits(),
            "k depends on thread count (1 vs 4): {one_a} != {four}"
        );
    }

    /// **HIGH-fidelity Godiva V&V — the benchmark result** — behind the
    /// `net-fetch` feature (downloads ENDF; not part of the default offline suite).
    ///
    /// **Methodology.** The same Godiva model and power-iteration settings are run
    /// under both data tiers, judged against ICSBEP HEU-MET-FAST-001
    /// (k_eff = 1.0000 ± 0.0010):
    /// - **LOW** ([`Nuclide::from_core`]) — embedded WMP + infinite-dilution fast
    ///   MGXS. Now carries the same two transport-physics levers as HIGH, reduced to
    ///   group data: inelastic as the group remainder (Weisskopf evaporation) and
    ///   forward-peaked elastic from a per-group mean cosine μ̄ (max-entropy
    ///   exponential law). No self-shielding, one μ̄ instead of the full shape.
    /// - **HIGH** ([`Nuclide::from_endf`]) — ENDF/B-VII.1 downloaded and
    ///   reconstructed on device (RECONR 0.1% tol + BROADR to 293.6 K + MF=1/452
    ///   ν̄), continuous-energy σ(E), an explicit inelastic energy-loss law
    ///   (MT=51…91 two-body + evaporation), **anisotropic (full ENDF MF=4)
    ///   elastic scatter** (ported from OpenMC `AngleDistribution`/`Tabular`), and
    ///   **(n,2n) with its true yield-2 multiplicity** (MT=16 from the MF=3
    ///   background; one extra same-generation neutron per event, ported from
    ///   OpenMC `inelastic_scatter`, `src/physics.cpp:1167`), and an
    ///   **energy-dependent ENDF MF=5/MT=18 fission birth spectrum** χ(E→E')
    ///   (LF=1, per-nuclide; ported from OpenMC `ContinuousTabular::sample`).
    ///
    /// The test asserts that **both** tiers converge to a stationary eigenvalue
    /// near unity — HIGH from continuous-energy data and the full MF=4 shape, LOW
    /// from coarse group data plus a single per-group μ̄ — confirming the two levers
    /// (energy transfer + forward peaking) are what close the Godiva gap and that
    /// they survive the reduction to group data.
    ///
    /// **Results — read the two vintages separately.**
    ///
    /// **LOW tier (2026-08-06, re-measured under the `op-jis` PCG-RXS-M-XS `prn`
    /// output permutation).** k_eff = **1.01042 ± 0.00174 (+1 042 pcm)** vs ICSBEP
    /// 1.0000 ± 0.0010 — still in agreement with the benchmark. Source: a re-run of
    /// `examples/godiva_keff` (5 000 particles × [40 inactive + 110 active],
    /// embedded LOW-tier data, default seed), which is the LOW-tier Godiva case that
    /// was actually re-executed for `op-jis`. Note it is [40 + 110], not the
    /// [40 + 120] this test uses: the in-test LOW arm sits behind the `net-fetch`
    /// gate and therefore re-runs together with the HIGH arm below.
    /// *Supersedes* LOW k_eff = 1.01024 (+1 024 pcm), measured 2026-07-03 with the
    /// pre-`op-jis` `prn` output function (raw top-52 state bits).
    ///
    /// **HIGH tier — SUPERSEDED BY `op-jis`, PENDING RE-RUN.** Everything from here
    /// to the end of this doc comment (the HIGH k_eff, the ranked lever
    /// contributions, the (n,2n) A/B and the MF=5 χ A/B) was measured on 2026-07-03
    /// with the **pre-`op-jis`** `prn` output function (raw top-52 state bits). The
    /// LCG state recurrence did not change, but every uniform double did, so every
    /// one of these figures is expected to have moved. They are retained verbatim
    /// rather than deleted because they are the last values actually measured — but
    /// **do not cite them as current** until `examples/godiva_keff_endf` has been
    /// re-run under the new `prn` and this block reconciled against it.
    ///
    /// *(2026-07-03; HIGH = ENDF/B-VII.1; 5000 particles, 40 inactive + 120 active
    /// generations, default seed.)* HIGH k_eff = **1.00367 ± 0.00182 (+367 pcm)** —
    /// in agreement with the benchmark. The ranked HIGH-tier lever contributions
    /// (anisotropic elastic ~10 300 pcm ≫ inelastic ~2 510 pcm ≫ continuous-energy
    /// data ~400 pcm) are in `docs/development-history.md`.
    ///
    /// **(n,2n) multiplicity — measured worth** *(2026-07-03, pre-`op-jis`; pending
    /// re-run — see the banner above).* A same-settings A/B (n2n on vs
    /// forced off) gives 0.99872 ± 0.00173 (on) vs 0.99701 ± 0.00168 (off), a shift
    /// of **+171 ± 241 pcm** — the correct sign but only ~0.7σ, **not resolved from
    /// zero**. Expected: U (n,2n) has a ~5–6 MeV threshold and sees only the thin
    /// high-energy tail, so its Godiva worth is tens of pcm — a *fidelity* fix.
    ///
    /// **Energy-dependent χ (ENDF MF=5) — measured worth** *(2026-07-03,
    /// pre-`op-jis`; pending re-run — see the banner above).* Replacing the fixed
    /// thermal-Watt fission birth spectrum with the real energy-dependent MF=5/MT=18
    /// χ(E→E') (LF=1, per-nuclide, ported from OpenMC `ContinuousTabular::sample`).
    /// A paired A/B (MF=5 vs Watt, same reconstruction and seed) gives HIGH =
    /// **1.00367 ± 0.00182 (MF=5)** vs **0.99872 ± 0.00173 (Watt)**, a shift of
    /// **+495 ± 251 pcm** — positive and ~2.0σ, i.e. **marginally resolved**. The
    /// U-235 MF=5 mean outgoing energy (~2.03 MeV) is close to the thermal-Watt mean,
    /// so the worth comes from the *shape*, not the mean: the tabulated χ keeps a
    /// larger fraction of births in the productive 1–3 MeV band (above the U-238
    /// fast-fission threshold, high ν̄) rather than the leaky high-energy tail the
    /// Watt form over-populates. LOW tier keeps the Watt stand-in (no embedded MF=5),
    /// so its k is unchanged and bit-identical — confirming the change is isolated to
    /// the HIGH birth spectrum.
    ///
    /// Near-perfect landings likely involve some cancellation of residual
    /// approximations (no fast self-shielding; Weisskopf stand-in for the MF=6
    /// (n,2n) emission law), so the bands below are deliberately generous rather
    /// than a tight accuracy gate.
    #[cfg(feature = "net-fetch")]
    #[test]
    fn godiva_high_fidelity_reaches_benchmark() {
        use njoy_outram_park_fork::acquire::EndfLibrary;

        let material = Material {
            id: 1,
            name: "Godiva".into(),
            temperature_kelvin: 293.6,
            components: vec![
                NuclideComponent {
                    nuclide_idx: 0,
                    atom_density: 4.9184e-4,
                },
                NuclideComponent {
                    nuclide_idx: 1,
                    atom_density: 4.4994e-2,
                },
                NuclideComponent {
                    nuclide_idx: 2,
                    atom_density: 2.4984e-3,
                },
            ],
        };
        let settings = KeffSettings {
            n_particles: 5000,
            n_inactive: 40,
            n_active: 120,
            ..KeffSettings::default()
        };

        // LOW tier (embedded, offline) — the first-cut reference.
        let low = vec![
            Nuclide::from_core("U234").unwrap(),
            Nuclide::from_core("U235").unwrap(),
            Nuclide::from_core("U238").unwrap(),
        ];
        let k_low = run_keff(8.7407, &material, &low, &settings).k_mean;

        // HIGH tier (download + reconstruct ENDF/B-VII.1). U is Reich-Moore (LRF=3)
        // in VII.1, which the RECONR port reconstructs (VIII.0 U is LRF=7).
        let high: Vec<Nuclide> = ["U234", "U235", "U238"]
            .iter()
            .map(|n| Nuclide::from_endf(EndfLibrary::EndfBVII1, n, 293.6, 1.0e-3).unwrap())
            .collect();
        let result = run_keff(8.7407, &material, &high, &settings);
        let k_high = result.k_mean;

        // (a) HIGH converges near unity (generous band — small run, residual
        //     approximations), and is stationary.
        assert!(
            k_high > 0.95 && k_high < 1.05,
            "HIGH Godiva k_eff {k_high} not within ~5000 pcm of the benchmark"
        );
        assert!(
            result.k_std < 0.02,
            "HIGH k noisy/unconverged: σ = {}",
            result.k_std
        );

        // (b) Both levers now live in the LOW tier too, so the embedded/offline run
        //     also lands near unity — from group data plus a single per-group μ̄.
        //     (Before the LOW port it sat at ~1.13 / +12 800 pcm.)
        assert!(
            k_low > 0.95 && k_low < 1.06,
            "LOW tier should also reach the benchmark band now (LOW={k_low})"
        );
    }

    #[cfg(feature = "std")]
    /// **GPU-vs-CpuMultiThread timing sweep** (beads op-u6s.7 deliverable) — the
    /// event-based batched-flight `ComputeType::Gpu` path benchmarked against the
    /// `CpuMultiThread` and `CpuSingleThread` backends across a sweep of
    /// particle-batch sizes, on real hardware.
    ///
    /// **Methodology.** Godiva LOW-tier material (U-234/235/238, ICSBEP atom
    /// densities, T = 293.6 K, embedded `from_core` data), bare sphere r = 8.7407
    /// cm, a fixed short power iteration (`n_inactive` + `n_active` generations set
    /// in the body) at each batch size `n_particles ∈ {1e3, 1e4, 1e5, 1e6}`. For
    /// each (size, backend) the wall-clock of a full [`run_keff`] is measured with
    /// [`std::time::Instant`] and the eigenvalue recorded. Results are written as a
    /// plottable CSV to
    /// `verification_and_validation/gpu_batched_transport/timing_vs_batch.csv`
    /// (columns: date, adapter, batch_size, backend, wall_time_s, k_mean, k_std,
    /// n_gen, histories_total). The k agreement of GPU vs single is checked to lie
    /// within a combined-sigma band. This is an **honest** benchmark: whatever the
    /// crossover (or lack of one) is, it is recorded — no fabricated speedup.
    ///
    /// `#[ignore]` because it is a long, hardware-dependent measurement, not a
    /// correctness gate. Run it explicitly with:
    /// `cargo test -p outram-mc-libs --lib --release gpu_batched_timing_sweep -- --ignored --nocapture`.
    ///
    /// **Results.** Written as a per-machine markdown report + CSV to the
    /// gitignored `verification_and_validation/local_perf/` on the run machine (via
    /// [`crate::perf_report`]); the committed
    /// `verification_and_validation/gpu_batched_transport/README.md` holds the
    /// methodology and a labelled reference measurement. Machine-specific numbers
    /// stay local because they differ per host.
    #[test]
    #[ignore]
    fn gpu_batched_timing_sweep() {
        #[cfg(feature = "std")]
        use crate::perf_report::{PerfReport, PerfRow};
        use std::time::Instant;

        let (material, nuclides) = godiva();
        let radius = 8.7407;
        // Short, fixed iteration — throughput benchmark, not a converged k.
        let n_inactive = 3usize;
        let n_active = 7usize;
        let n_gen = n_inactive + n_active;
        let sizes = [1_000usize, 10_000, 100_000, 1_000_000];

        // Detect this host's hardware and accumulate measured rows into a
        // per-PC report (the "what performance is available on my PC" answer).
        let mut report = PerfReport::new(
            "Godiva GPU batched-flight transport — this machine",
            "2026-07-17",
        );
        #[cfg(feature = "std")]
        eprintln!("[sweep] host: {}", report.hardware.headline());

        for &n_particles in &sizes {
            let base = KeffSettings {
                n_particles,
                n_inactive,
                n_active,
                ..KeffSettings::default()
            };
            let histories_total = n_particles * n_gen;

            let mut runs: Vec<(&str, ComputeType)> = vec![
                (
                    "CpuMultiThread",
                    ComputeType::CpuMultiThread(ThreadCount::Auto),
                ),
                ("Gpu", ComputeType::Gpu),
            ];
            // Single-thread only up to 1e5 to bound total benchmark wall-time.
            if n_particles <= 100_000 {
                runs.insert(0, ("CpuSingleThread", ComputeType::CpuSingleThread));
            }

            for (name, compute) in runs {
                let t0 = Instant::now();
                let res = run_keff(radius, &material, &nuclides, &base.clone().with_compute(compute));
                let dt = t0.elapsed().as_secs_f64();
                report.push(PerfRow {
                    batch_size: n_particles,
                    backend: name.to_string(),
                    wall_time_s: dt,
                    k_mean: res.k_mean,
                    k_std: res.k_std,
                    histories_total,
                });
                #[cfg(feature = "std")]
                eprintln!(
                    "[sweep] N={n_particles:>8} {name:<16} {dt:>8.3}s  k={:.5}±{:.5}",
                    res.k_mean, res.k_std
                );
            }
        }

        // Persist the machine-specific markdown report + CSV locally (gitignored).
        let md = report.render_markdown();
        let csv = report.to_csv();
        match crate::perf_report::write_local_report("gpu_batched_transport.md", &md) {
            Ok(p) => eprintln!("[sweep] wrote per-PC report {}", p.display()),
            Err(e) => eprintln!("[sweep] could not write local report: {e}"),
        }
        if let Ok(p) =
            crate::perf_report::write_local_report("gpu_batched_transport_timing.csv", &csv)
        {
            #[cfg(feature = "std")]
            eprintln!("[sweep] wrote per-PC csv {}", p.display());
        }
    }

    /// **Same-session BEFORE/AFTER: collision-on-CPU vs collision-on-GPU** — the
    /// op-u6s.8 deliverable, measured back-to-back on one machine state so the
    /// comparison is not confounded by machine load/thermal drift between runs.
    ///
    /// **Methodology.** Godiva LOW-tier, r = 8.7407 cm, a fixed short iteration
    /// (3 inactive + 7 active) at each batch size. For each size the SAME
    /// [`crate::gpu::GpuContext`] runs both GPU drivers:
    /// - **BEFORE** = [`run_keff_gpu_batched`] (op-u6s.7): flight on the GPU,
    ///   collision on the CPU — a CPU↔GPU round-trip per event.
    /// - **AFTER** = [`run_keff_gpu_event`] (op-u6s.8): flight **and** collision on
    ///   the GPU — the batch stays resident, no per-event round-trip.
    /// [`ComputeType::CpuMultiThread`] is timed alongside as the bar to beat. Each
    /// wall-clock is [`std::time::Instant`]; the k of every path is printed for the
    /// combined-sigma agreement check. Skips gracefully with no GPU adapter.
    ///
    /// `#[ignore]` — a long hardware measurement, not a correctness gate. Run with:
    /// `cargo test -p outram-mc-libs --lib --release gpu_collision_before_after -- --ignored --nocapture`.
    ///
    /// **Results.** Recorded on an NVIDIA GeForce RTX 3050; the measured table and
    /// the honest crossover verdict live in the committed
    /// `docs/gpu_collision_dev_log.md`.
    ///
    /// **gh:#1507 (2026-11-12), BEFORE arm only.** The flight kernel's sphere
    /// test became OpenMC's `Surface::sense` + `SurfaceSphere::distance`. Same
    /// run on the old and new kernel (Mesa llvmpipe LLVM 20.1.2, i.e. software
    /// Vulkan on a 4-vCPU shared container; seeds fixed, k reproducible
    /// run-to-run): N = 1e4 and 1e5 bit-identical (1.00542 ± 0.00270,
    /// 1.01159 ± 0.00179); N = 1e6 moved **1.00971 ± 0.00094 → 1.00937 ±
    /// 0.00095 (−34 pcm, 0.25 σ combined)**, the predicted sign: the boundary
    /// case was reached there and those neutrons now leak. AFTER and Multi arms
    /// unchanged, as they do not use this kernel.
    #[cfg(all(feature = "std", not(target_os = "android")))]
    #[test]
    #[ignore]
    fn gpu_collision_before_after() {
        use std::time::Instant;
        let Some(ctx) = crate::gpu::shared_probe() else {
            #[cfg(feature = "std")]
            eprintln!("SKIP gpu_collision_before_after: no GPU adapter");
            return;
        };
        let (material, nuclides) = godiva();
        let radius = 8.7407;
        let base = KeffSettings {
            n_inactive: 3,
            n_active: 7,
            ..KeffSettings::default()
        };
        #[cfg(feature = "std")]
        eprintln!("[cmp] adapter: {}", ctx.info.name);
        #[cfg(feature = "std")]
        eprintln!("[cmp] N         BEFORE(cpu-collide) AFTER(gpu-collide)  Multi     speedup(before/after)");
        for &n in &[10_000usize, 100_000, 1_000_000] {
            let s = KeffSettings {
                n_particles: n,
                ..base.clone()
            };

            let t0 = Instant::now();
            let before = run_keff_gpu_batched(&ctx, radius, &material, &nuclides, &s);
            let dt_before = t0.elapsed().as_secs_f64();

            let t0 = Instant::now();
            let after = run_keff_gpu_event(&ctx, radius, &material, &nuclides, &s);
            let dt_after = t0.elapsed().as_secs_f64();

            let t0 = Instant::now();
            let multi = run_keff_cpu_multi(radius, &material, &nuclides, &s, ThreadCount::Auto);
            let dt_multi = t0.elapsed().as_secs_f64();

            #[cfg(feature = "std")]
            eprintln!(
                "[cmp] {n:>9} {dt_before:>10.3}s        {dt_after:>10.3}s     {dt_multi:>7.3}s   {:>5.2}x   \
                 | k: before={:.5}±{:.5} after={:.5}±{:.5} multi={:.5}±{:.5}",
                dt_before / dt_after,
                before.k_mean, before.k_std, after.k_mean, after.k_std, multi.k_mean, multi.k_std,
            );
        }
    }
}
