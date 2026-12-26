// SPDX-License-Identifier: AGPL-3.0-only

//! **Particle restart** — run one history again from its source site
//! (`openmc -r`, `run_particle_restart`, `src/particle_restart.cpp`, OpenMC
//! v0.16.0, MIT). GitHub #271, gh:#2234.
//!
//! The record is a [`LostParticle`]: what OpenMC's particle restart file
//! holds. As upstream, the history's random streams come from its batch,
//! generation and id, no tally is scored and `keff` is 1. **No fission site is
//! made**, whatever the original run mode: upstream's run mode here is
//! "particle", which `sample_neutron_reaction` (`src/physics.cpp`) banks
//! fission neutrons for in neither branch.
//!
//! Not ported: reading OpenMC's restart file.
//!
//! ~~`ParticleRestart`: three integers rebuilding a history's stream~~
//! **REMOVED 2026-12-26** (gh:#2234): its strides were the seed layout from
//! before OpenMC's seeding became the only one, so it replayed a stream no
//! driver uses; nothing called it.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::geometry::geometry::Geometry;
use crate::material::material::{Material, XsCache};
use crate::material::nuclide::Nuclide;
use crate::physics::delta_tracking::Majorant;
use crate::physics::keff::KeffSettings;
use crate::physics::lost::LostParticle;
use crate::physics::track_output::TrackRecorder;
use crate::physics::transport_csg::{transport_history_vr_urr, DeltaTallyEstimator, Site};
use crate::physics::variance_reduction::VarianceReduction;
use crate::rng::openmc_seeding::{STREAM_TRACKING, STREAM_URR_PTABLE};

/// What the run the particle came from was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RestartRun {
    /// `run_mode = "eigenvalue"`.
    Eigenvalue,
    /// `run_mode = "fixed source"`.
    FixedSource {
        /// `settings.shared_secondary_bank`: the secondaries are then left in
        /// the shared bank, not run.
        shared_secondaries: bool,
    },
}

/// Transport `particle` and its secondaries, recording them on `tracks`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_particle_restart(
    geom: &Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    majorants: &[Majorant],
    settings: &KeffSettings,
    run: RestartRun,
    max_secondaries: usize,
    particle: &LostParticle,
    tracks: &mut TrackRecorder,
) {
    // Cell temperatures are the default (GitHub #313).
    let bound = crate::material::cell_temperature::with_cell_temperatures(geom, materials);
    let (geom, materials): (&Geometry, &[Material]) = match &bound {
        Some((g, m)) => (g, m.as_slice()),
        None => (geom, materials),
    };
    // `compute_transport_seed(p.id())`.
    let layout = settings.seeding.layout(settings.seed, settings.n_particles);
    let per_batch = match run {
        RestartRun::Eigenvalue => settings.generations_per_batch.max(1),
        RestartRun::FixedSource { .. } => 1,
    };
    let overall = (particle.batch.max(1) - 1) * per_batch + particle.generation.max(1);
    let seeds = match run {
        RestartRun::FixedSource { shared_secondaries: true } => layout.track_seeds(particle.id as i64),
        _ => layout.particle_seeds(overall as i64, 1, particle.id as i64),
    };
    let mut seed = seeds[STREAM_TRACKING];
    let mut urr = seeds[STREAM_URR_PTABLE];
    let vr = VarianceReduction {
        fixed_source: matches!(run, RestartRun::FixedSource { .. }),
        bank_secondaries: true,
        create_fission_neutrons: false,
        ufs_mesh: None,
        ..settings.variance_reduction.clone()
    };
    let mut xs = XsCache::default();
    let mut bank = vec![Site { wgt: particle.wgt, time: particle.time, ..Site::new(particle.r, particle.u, particle.e) }];
    let mut secondaries = 0usize;
    let mut first = true;
    while let Some(site) = bank.pop() {
        let mut next: Vec<Site> = Vec::new();
        let outcome = transport_history_vr_urr(
            site,
            geom,
            materials,
            nuclides,
            majorants,
            1.0,
            &mut next,
            &mut seed,
            None,
            &mut [],
            &[],
            &mut [],
            None,
            &VarianceReduction { weight_window_at_birth: first && vr.weight_window_at_birth, ..vr.clone() },
            DeltaTallyEstimator::default(),
            Some(tracks),
            None,
            None,
            site.wgt,
            Some(urr),
            Some(&mut xs),
            &mut crate::physics::tracking_trace::no_trace,
            settings.two_body_cap,
            usize::MAX,
        );
        first = false;
        urr = outcome.urr_seed;
        if run != (RestartRun::FixedSource { shared_secondaries: true }) {
            for s in next {
                if secondaries < max_secondaries {
                    bank.push(s);
                    secondaries += 1;
                }
            }
        }
    }
    tracks.finish();
}
