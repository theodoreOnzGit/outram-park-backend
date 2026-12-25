// SPDX-License-Identifier: AGPL-3.0-only
//! **OpenMC-compatible particle seeding** (gh:#1386, section 2 item 1).
//!
//! Port of the seed layout of OpenMC `8f79d9d0` (MIT): `init_particle_seeds`
//! (`src/random_lcg.cpp`, in PETIR as
//! [`petir::rng::lcg::init_particle_seeds`]) and `overall_generation`,
//! `compute_particle_id`, `compute_transport_seed` (`src/simulation.cpp`
//! lines 784, 790, 800). OpenMC gives particle number `id` of the whole run
//! [`N_STREAMS`] seeds, `seeds[i] = future_seed(id * stride, master_seed + i)`:
//! one stream each for tracking, source, URR probability tables and volume.
//!
//! # Which seeding runs by default
//!
//! ~~**`SeedingMode::Outram` is the default and is unchanged**: one stream per
//! history, `future_seed(hist * HIST_STRIDE, future_seed(gen * GEN_STRIDE,
//! seed))`. Reasons: the maintainer's 2026-08-06 decision (statistical
//! correctness, not particle-for-particle parity; see this crate's AGENTS.md,
//! "RNG goal"), and every recorded k-eff and bit-identity pin was measured with
//! it, so flipping the default would re-pin all of them for no change of
//! physics. `SeedingMode::OpenMc` is the named alternative, chosen with
//! `KeffSettings::with_seeding`, for the one-history differential of #1386
//! prio 2.~~ **CHANGED 2026-12-19** (maintainer: "Settings default shld be
//! openmc, we shouldn't need settings::openmc to run it. So delete that enum
//! option, make it the default"): OpenMC's layout is the only one
//! ([`OpenMcSeeding`]), in every driver that used to read the mode. It is the
//! old `SeedingMode::OpenMc` bit for bit; every number measured on the old
//! default moved and was re-pinned with its old value recorded.
//!
//! # What the OpenMC layout does and does not do (written as `SeedingMode::OpenMc`)
//!
//! Every random stream of OpenMC's run has its OpenMC seed in this mode
//! (extended 2026-11-11, gh:#1386 task 3):
//!
//! | OpenMC stream | what draws from it | in the OpenMC layout |
//! |---|---|---|
//! | `STREAM_TRACKING` (0) | every transport draw of a history, **including the delayed-group draw** | the history's tracking seed; the delayed group is sampled from it (it used a separate jump-ahead sub-stream in `Outram` mode) |
//! | `STREAM_SOURCE` (1) | `initialize_source`: the external source of generation 1 | [`OpenMcRunLayout::source_seed`] per source particle (`sample_box_source_openmc`) |
//! | `STREAM_URR_PTABLE` (2) | URR probability-table bands | the history's URR seed (as before) |
//! | `STREAM_VOLUME` (3) | `volume_calc` | `geometry::volume_calc` has always used `init_seed(i, STREAM_VOLUME, seed)` |
//! | tracking, at `init_seed(total_gen + overall_generation, STREAM_TRACKING)` | `synchronize_bank`'s uniform comb | [`OpenMcRunLayout::bank_comb_seed`] and [`comb_resample_openmc`] |
//!
//! All three CSG k-eigenvalue drivers (`outrammc::Model::run`,
//! `outrammc::Model::run*`, `CsgPowerIteration::new/step/step_par`) read the mode
//! (the sequential driver and the iteration object since 2026-11-11; before
//! that only the parallel drivers did). **Extended 2026-11-11 (gh:#1386, #1456
//! task 4):** the sphere drivers of `physics::keff` (`PowerIteration`,
//! `run_keff_cpu_multi`, `run_keff_gpu_inner`, the batched and event GPU
//! drivers) and `FixedSource` read the mode too. In the sphere drivers a history
//! starts from OpenMC's tracking seed and URR seed, the first-generation source
//! particle `i` is sampled by the port's sphere sampler on OpenMC's
//! `STREAM_SOURCE` seed of `i` (the stream is OpenMC's, the sampler is not: a
//! volume sphere source is not the box source), and the bank is combed with
//! `synchronize_bank`'s comb. In `FixedSource`, particle `p` of batch `b` has its
//! source sampled from `STREAM_SOURCE`, its transport and fission progeny from
//! `STREAM_TRACKING`, its URR bands from `STREAM_URR_PTABLE`. **The GPU batched
//! drivers take the seed LAYOUT only**: the WGSL flight kernel advances the raw
//! LCG state and reads the top 24 bits, with no PCG output permutation, so its
//! variates are not OpenMC's values (`batched_flight.wgsl`, "DOCUMENTED
//! DIVERGENCE"); a draw-for-draw comparison is a CPU matter.
//!
//! **Collision kernels (2026-11-11):** transport now uses the OpenMC-faithful
//! kernels by DEFAULT (`physics::scatter::ScatterKernels::OpenMc`): `rotate_angle`,
//! the CM-to-lab block, `LevelInelastic`, `elastic_scatter` with
//! `sample_target_velocity` (CXS, RVS, DBRC; target velocity drawn before the CM
//! cosine) and OpenMC's two-draw reaction ladder (absorption check, then
//! `scatter()`'s `prn * (total - absorption)`). What still differs from OpenMC's
//! consumption order: ~~the port picks the reaction GROUP with its ladder (absorb,
//! inelastic levels + MT91, (n,2n), (n,3n), MT5, other, elastic last) where OpenMC
//! walks elastic then the inelastic reactions in MT order; a discrete level is
//! then chosen with one more draw (`Nuclide::sample_inelastic`) where OpenMC
//! reuses the `scatter()` cutoff;~~ **CORRECTED 2026-11-11 (gh:#1386, #1444 a, b)**
//! -- the reaction-group order and the single-cutoff level pick are now the
//! default (`physics::scatter::ReactionOrder::OpenMc`, `classify_reaction`;
//! legacy via `OUTRAM_MC_LEGACY_REACTION_ORDER=1`), in the CSG driver, the three
//! `physics/keff.rs` sphere sites and `pebble_beds/keff_delta.rs`, verified 1600/1600
//! by `tests/reaction_walk_vs_openmc_code_to_code.rs`; ~~fission neutrons draw direction before energy and isotropically with no `rotate_angle`~~ **CORRECTED 2026-11-11 (gh:#1386, #1444 d)** -- `Nuclide::sample_fission_neutron_openmc` follows `sample_fission_neutron` (`prn<beta`, group, time draw, `mu` then `E'`, `rotate_angle`), the default in the CSG and sphere drivers (legacy via `OUTRAM_MC_LEGACY_FISSION_NEUTRON_ORDER=1`; pinned by `tests/fission_neutron_order_openmc.rs` (replay) and, ~~not yet a compiled-upstream differential~~ **CORRECTED 2026-11-11**, by the compiled-upstream differential `tests/fission_neutron_vs_openmc_code_to_code.rs`); ~~still differing: a fissionable nuclide banks fission sites only
//! at a fission event where OpenMC's `create_fission_sites` runs at EVERY
//! collision (weight `nu_t = wgt/k * nu * sigma_f/sigma_t`) (item c, not done). The
//! first track divergence on a one-nuclide non-fissile sphere is therefore the
//! level pick and the ladder order; on a fissionable one, the per-collision
//! fission banking.~~ **CORRECTED 2026-11-11 (gh:#1386, #1444 c)** -- `create_fission_sites`
//! at every collision with `fission > 0` (`nu_t = wgt/k * nu_sigma_f/sigma_t`, one `prn`
//! before the reaction draw) is the default in the CSG driver and the sphere drivers
//! (`physics::scatter::FissionBanking::PerCollision`; legacy bank-at-fission via
//! `OUTRAM_MC_LEGACY_FISSION_BANKING=1`); paired Godiva
//! `tests/godiva_fission_banking_paired.rs` +600 pcm, +1.99 sigma. ~~Not done: the GPU
//! `collide_batched` path still banks at fission.~~ **CORRECTED 2026-11-13 (gh:#1513)**
//! -- the GPU batched driver's host-side `collide_batched` has banked per collision
//! since `e83cea6a2` (2026-11-11), the fused kernel since gh:#1444 (e); verified by
//! `tests/gpu_batched_per_collision_banking.rs` (legacy arm bit-identical to the
//! pre-`e83cea6a2` run). The streams are OpenMC's; the consumption order is closer,
//! not identical.
//!
//! Indexing: OpenMC's `current_batch` and `current_gen` start at 1 and
//! `index_source` at 1. With `gen_per_batch = 1` (this crate's generation
//! loop) generation `g` (0-based) is batch `g + 1`, so the transport seed of
//! history `i` (0-based) is `g * n_particles + (i + 1)` on a single rank.
//!
//! **CHANGED 2026-12-22 (gh:#2150):** the legacy orders, kernels and environment
//! switches named above are deleted; OpenMC's are the only ones.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
pub use petir::rng::lcg::{
    future_seed_coefficients, init_particle_seeds, DEFAULT_STRIDE, N_STREAMS, STREAM_SOURCE,
    STREAM_TRACKING, STREAM_URR_PTABLE, STREAM_VOLUME,
};

/// OpenMC's per-particle seed layout, the only one (**CHANGED 2026-12-19**,
/// maintainer: "Settings default shld be openmc ... delete that enum option,
/// make it the default"). ~~`enum SeedingMode { Outram (default), OpenMc {
/// total_gen } }`~~: the crate's own one-stream-per-history layout
/// (`future_seed(hist * HIST_STRIDE, future_seed(gen * GEN_STRIDE, seed))`)
/// is gone from every driver that read the mode, and each history starts
/// from [`init_particle_seeds`] at its OpenMC transport seed, exactly as
/// `SeedingMode::OpenMc` did (bit-identical to it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OpenMcSeeding {
    /// OpenMC `simulation::total_gen` (generations of earlier runs; 0 for a
    /// fresh run, the default).
    pub total_gen: i64,
    /// `settings.stride` (`prn_stride`); `None` is OpenMC's 152 917.
    pub stride: Option<u64>,
}

/// The pieces of OpenMC's run state that fix a particle's seeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenMcRunLayout {
    /// `openmc_get_seed()` (`master_seed`).
    pub master_seed: i64,
    /// `openmc_get_stride()` (`prn_stride`).
    pub stride: u64,
    /// `settings::n_particles`.
    pub n_particles: i64,
    /// `settings::gen_per_batch`.
    pub gen_per_batch: i64,
    /// `simulation::total_gen`.
    pub total_gen: i64,
    /// `simulation::work_index[mpi::rank]` (0 on a single rank).
    pub rank_work_index: i64,
    /// `settings::use_shared_secondary_bank`.
    pub shared_secondary_bank: bool,
    /// `simulation::simulation_tracks_completed`.
    pub simulation_tracks_completed: i64,
}

impl OpenMcRunLayout {
    /// A fresh single-rank run: `total_gen = 0`, default stride, no shared bank.
    pub fn single_rank(master_seed: i64, n_particles: i64, gen_per_batch: i64) -> Self {
        Self {
            master_seed,
            stride: DEFAULT_STRIDE,
            n_particles,
            gen_per_batch,
            total_gen: 0,
            rank_work_index: 0,
            shared_secondary_bank: false,
            simulation_tracks_completed: 0,
        }
    }

    /// `overall_generation()` (`simulation.cpp:784`): `gen_per_batch *
    /// (current_batch - 1) + current_gen`, both 1-based.
    pub fn overall_generation(&self, current_batch: i64, current_gen: i64) -> i64 {
        self.gen_per_batch * (current_batch - 1) + current_gen
    }

    /// `compute_particle_id(index_source)` (`simulation.cpp:790`);
    /// `index_source` is 1-based.
    pub fn compute_particle_id(&self, index_source: i64) -> i64 {
        if self.shared_secondary_bank {
            self.rank_work_index + index_source + self.simulation_tracks_completed
        } else {
            self.rank_work_index + index_source
        }
    }

    /// `compute_transport_seed(particle_id)` (`simulation.cpp:800`).
    pub fn compute_transport_seed(
        &self,
        particle_id: i64,
        current_batch: i64,
        current_gen: i64,
    ) -> i64 {
        if self.shared_secondary_bank {
            particle_id
        } else {
            (self.total_gen + self.overall_generation(current_batch, current_gen) - 1)
                * self.n_particles
                + particle_id
        }
    }

    /// The [`N_STREAMS`] seeds of the particle at `index_source` in
    /// (`current_batch`, `current_gen`): `init_particle_seeds(
    /// compute_transport_seed(compute_particle_id(index_source)))`, as
    /// `initialize_particle_track` does (`simulation.cpp:744`).
    pub fn particle_seeds(
        &self,
        current_batch: i64,
        current_gen: i64,
        index_source: i64,
    ) -> [u64; N_STREAMS] {
        let id = self.compute_particle_id(index_source);
        let tseed = self.compute_transport_seed(id, current_batch, current_gen);
        init_particle_seeds(tseed, self.master_seed, self.stride)
    }

    /// The streams of a track whose transport seed is its id, as under
    /// OpenMC's shared secondary bank (`compute_transport_seed`,
    /// `src/simulation.cpp:800-809`).
    pub fn track_seeds(&self, id: i64) -> [u64; N_STREAMS] {
        init_particle_seeds(id, self.master_seed, self.stride)
    }

    /// The seed `initialize_source` gives the `i`-th source particle of this
    /// rank (0-based) when it samples the external source:
    /// `init_seed(total_gen * n_particles + work_index + i + 1, STREAM_SOURCE)`
    /// (`src/eigenvalue.cpp` / `src/source.cpp`), which is stream
    /// [`STREAM_SOURCE`] of [`init_particle_seeds`] at that id.
    pub fn source_seed(&self, i: i64) -> u64 {
        let id = self.total_gen * self.n_particles + self.rank_work_index + i + 1;
        init_particle_seeds(id, self.master_seed, self.stride)[STREAM_SOURCE]
    }

    /// The seed `synchronize_bank` combs the fission bank with after batch
    /// `current_batch` (1-based), generation `current_gen` (1-based):
    /// `init_seed(total_gen + overall_generation(), STREAM_TRACKING)`
    /// (`src/eigenvalue.cpp:150-151`).
    pub fn bank_comb_seed(&self, current_batch: i64, current_gen: i64) -> u64 {
        let id = self.total_gen + self.overall_generation(current_batch, current_gen);
        init_particle_seeds(id, self.master_seed, self.stride)[STREAM_TRACKING]
    }
}

/// `synchronize_bank`'s uniform comb (`src/eigenvalue.cpp:153-175`) on a single
/// rank: `n` sites from `bank`, teeth `total / n` apart from one offset
/// `prn(seed) * total / n`, the tooth position **accumulated by repeated
/// addition** (`tooth += teeth_distance`) as upstream does.
/// [`crate::physics::fission::comb_resample`] computes `offset + i * teeth`
/// instead; the two agree except where an accumulated rounding error moves a
/// tooth across an integer, so this one is the bit-exact version. Needs a bank
/// in OpenMC's order (sorted by parent, then progeny).
pub fn comb_resample_openmc<T: Copy>(bank: &[T], n: usize, seed: &mut u64) -> Vec<T> {
    let total = bank.len();
    if total == 0 || n == 0 {
        return Vec::new();
    }
    // Comb specification
    let teeth_distance = total as f64 / n as f64;
    let teeth_offset = crate::rng::lcg::prn(seed) * teeth_distance;
    // First and last hitting tooth (start = 0 on a single rank)
    let end = total as f64;
    let tooth_start = ((0.0 - teeth_offset) / teeth_distance).ceil() as i64;
    let tooth_end = ((end - teeth_offset) / teeth_distance).floor() as i64 + 1;
    let mut tooth = tooth_start as f64 * teeth_distance + teeth_offset;
    let mut out = Vec::with_capacity(n + 1);
    for _ in tooth_start..tooth_end {
        // upstream indexes `fission_bank[floor(tooth) - start]` unchecked; a
        // tooth exactly at `total` (offset 0) is clamped to the last site.
        let idx = (tooth.floor() as usize).min(total - 1);
        out.push(bank[idx]);
        // Next tooth
        tooth += teeth_distance;
    }
    out
}

impl OpenMcSeeding {
    /// The `(tracking, URR)` start seeds of history `hist_idx` (0-based) of
    /// generation `generation` (0-based). `n_particles` is the generation's
    /// source size. Always `Some` since 2026-12-19; it stays an `Option`
    /// because the kovan-reviewed `transport_generation_par` matches on it
    /// (closed to modification).
    pub(crate) fn openmc_history_seeds(
        &self,
        run_seed: u64,
        n_particles: usize,
        generation: usize,
        hist_idx: usize,
    ) -> Option<(u64, u64)> {
        let layout = self.layout(run_seed, n_particles);
        let s = layout.particle_seeds(generation as i64 + 1, 1, hist_idx as i64 + 1);
        Some((s[STREAM_TRACKING], s[STREAM_URR_PTABLE]))
    }

    /// The single-rank OpenMC run layout of a run with master seed `seed` and
    /// `n_particles` per generation, at this `total_gen`.
    pub fn layout(&self, seed: u64, n_particles: usize) -> OpenMcRunLayout {
        let mut layout = OpenMcRunLayout::single_rank(seed as i64, n_particles as i64, 1);
        layout.total_gen = self.total_gen;
        layout.stride = self.stride.unwrap_or(layout.stride);
        layout
    }
}

#[cfg(test)]
mod history_seed_tests {
    use super::*;

    /// `OpenMcSeeding::openmc_history_seeds` is exactly OpenMC's layout:
    /// history `h` (0-based) of generation `g` (0-based) with `n` particles has
    /// the `STREAM_TRACKING` and `STREAM_URR_PTABLE` seeds of
    /// `init_particle_seeds((total_gen + g) * n + h + 1, master_seed)` (gh:#1386;
    /// reached by every driver). Pass criterion: bit identity.
    #[test]
    fn openmc_history_seeds_are_init_particle_seeds_of_the_transport_seed() {
        let n = 13usize;
        for total_gen in [0i64, 5] {
            let mode = OpenMcSeeding { total_gen, stride: None };
            assert_eq!(mode.layout(20261111, n).total_gen, total_gen);
            for g in 0..4usize {
                for h in 0..n {
                    let id = (total_gen + g as i64) * n as i64 + h as i64 + 1;
                    let want = init_particle_seeds(id, 20261111, DEFAULT_STRIDE);
                    let got = mode.openmc_history_seeds(20261111, n, g, h).unwrap();
                    assert_eq!(got, (want[STREAM_TRACKING], want[STREAM_URR_PTABLE]));
                }
            }
        }
    }
}
