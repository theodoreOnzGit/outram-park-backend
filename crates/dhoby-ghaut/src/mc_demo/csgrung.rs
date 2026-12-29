//! **A rung whose model is a small CSG geometry** (gh:#859): what the
//! `jemima` and `hst009` rungs share, and the k-eigenvalue run the `lct008`
//! rung uses. Nothing here re-implements transport.
//!
//! A rung describes its case once, as a [`CsgCase`]: its tapes, its
//! materials and geometry (from `outram_mc_libs::vv`, the model the recorded
//! results were measured on), and where a fresh neutron is born. This module
//! then gives it:
//!
//! - **data processing**, one tape per step, through the shared processed-data
//!   cache ([`Builder`], gh:#818);
//! - **Watch, one neutron at a time** ([`Chain`]): each neutron is a call to
//!   outram-mc-libs' `run_fixed_source_traced` with ONE source particle and
//!   `max_secondaries = 0`, exactly as the Godiva and LCT-008 rungs do. After
//!   a fission the next neutron is born at that fission site from the U-235
//!   fission spectrum at the incident energy; after a leak or a capture, at
//!   the case's [`CsgCase::fresh_birth`]. That chaining is the illustration;
//!   each track is one real history;
//! - **Watch, whole generations** ([`Keff`]): outram-mc-libs'
//!   [`CsgPowerIteration`], the single-thread CSG power iteration
//!   `outrammc::Model::run` runs, stepped one generation per request.
//! - **Run k_eff**: ~~the same [`Keff`]~~ **CHANGED 2026-10-16 (gh:#907):**
//!   on a pool of workers ([`crate::mc_demo::benchpool`]), each serving chunks of a
//!   generation through [`pool_source`] and [`pool_chunk`]
//!   (`transport_csg::distributed`, bit for bit `outrammc::Model::run`). The
//!   serial [`Keff`] stays for the headless tools and for a rung without a
//!   pool.
//!
//! **What a CSG run does not report** (and the page therefore does not show):
//! ~~the Shannon entropy of the source and~~ the leaked / captured / fissioned
//! counts, which `CsgPowerIteration` does not tally; the Godiva rung, on the
//! sphere-only `PowerIteration`, has them. **Corrected 2026-10-14 (gh:#859):**
//! the source entropy is reported, from `CsgPowerIteration::source_entropy`
//! on a 5 × 5 × 5 mesh over [`CsgCase::entropy_box`].
//!
//! **Run mode's drawn neutrons.** While a run is going, [`Loaded::run_next`]
//! starts each traced history at a site of the run's present fission source.
//! They are extra one-neutron fixed-source runs, not the run's own histories,
//! and are not counted in `k`.

// Headless output is native-only.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use crate::mc_demo::engine::Tier;
use crate::mc_demo::history::History;
use crate::mc_demo::keff::{console_line, sample_sites, Generation, KeffConfig, Reference, CONSOLE_HEADER};
use crate::mc_demo::rungs::{LoadedRung, RungBuilder};
use crate::mc_demo::tapes::read_tape;
use crate::mc_demo::triso::model::splitmix;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::material_sab::{assign_material_sab, MaterialSab};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::material::thermal::ThermalScattering;
use outram_mc_libs::physics::fixed_source::{FixedSource};
use outram_mc_libs::physics::keff::{GenerationReport, HistoryCounts, KeffSettings};
use outram_mc_libs::physics::track_output::{TrackEvent, TrackRecorder};
use outram_mc_libs::physics::transport_csg::{CsgGenerationReport, CsgPowerIteration, SourceBox};
use outram_mc_libs::tally::mesh::RegularMesh;
use std::marker::PhantomData;

// The model half of a case moved to `nee_soon::mc_rungs` (gh:#1742,
// 2026-11-25): `CsgModel` (temperature, nuclides, thermal law, materials,
// geometry, source and entropy boxes, fresh births) and `ThermalLaw`.
pub use nee_soon::mc_rungs::CsgModel;

/// One case: [`CsgModel`] (the model, in `nee_soon::mc_rungs`) and the
/// recorded result the headless run prints beside its own.
pub trait CsgCase: CsgModel {
    /// The recorded result the headless run prints beside its own.
    fn reference() -> Option<Reference>;
}

// ─── Data ────────────────────────────────────────────────────────────────────

/// Incremental processing of a case's tapes, one per [`RungBuilder::step`].
pub struct Builder<C: CsgCase> {
    tier: Tier,
    nuclides: Vec<Nuclide>,
    law: Option<ThermalScattering>,
    case: PhantomData<C>,
}

impl<C: CsgCase> Builder<C> {
    /// Job `i`'s product: a nuclide (RECONR + BROADR at the case's
    /// temperature, this tier), or the thermal law (THERMR, or LEAPR when it
    /// is generated, with empty `bytes`).
    fn make(tier: Tier, i: usize, bytes: &[u8], store: &mut crate::mc_demo::processed_cache::DataStore) -> Result<crate::mc_demo::rungs::Product, String> {
        use crate::mc_demo::rungs::Product;
        if let Some(&(label, name, _)) = C::nuclides().get(i) {
            let (tape, mat) = read_tape(bytes, label)?;
            return Ok(Product::Nuclide(store.nuclide(bytes, &tape, mat, name, C::TEMPERATURE_K, tier.speed(), label)?));
        }
        match C::thermal() {
            Some(law) if i == C::nuclides().len() && law.tape == crate::mc_demo::tapes::LEAPR_H_IN_H2O => {
                Ok(Product::Law(crate::mc_demo::tapes::leapr_h_in_h2o(store, C::TEMPERATURE_K, law.label)?))
            }
            Some(law) if i == C::nuclides().len() => {
                let (tape, mat) = read_tape(bytes, law.label)?;
                Ok(Product::Law(store.thermal(bytes, &tape, mat, C::TEMPERATURE_K, law.name, law.label)?))
            }
            _ => Err("no job left".into()),
        }
    }
}

impl<C: CsgCase> RungBuilder for Builder<C> {
    type Loaded = Loaded<C>;
    fn new(tier: Tier) -> Self {
        Self { tier, nuclides: Vec::new(), law: None, case: PhantomData }
    }
    /// The next tape: RECONR + BROADR to the case's temperature at this
    /// builder's tier (URR tables and DBRC on, the library default), or
    /// THERMR for the thermal law (LEAPR when the law is generated, with
    /// empty `bytes`). The expensive half comes from `store`
    /// when it holds it (gh:#818).
    fn step(&mut self, bytes: &[u8], store: &mut crate::mc_demo::processed_cache::DataStore) -> Result<(), String> {
        let i = self.nuclides.len() + usize::from(self.law.is_some());
        match Self::make(self.tier, i, bytes, store)? {
            crate::mc_demo::rungs::Product::Nuclide(n) => self.nuclides.push(n),
            crate::mc_demo::rungs::Product::Law(l) => self.law = Some(l),
        }
        Ok(())
    }
    fn prime(tier: Tier, index: usize, bytes: &[u8], store: &mut crate::mc_demo::processed_cache::DataStore) -> Result<(), String> {
        Self::make(tier, index, bytes, store).map(|_| ())
    }
    fn finish(self) -> Result<Loaded<C>, String> {
        let want = C::nuclides().len();
        if self.nuclides.len() != want {
            return Err(format!("{} of {want} nuclides done", self.nuclides.len()));
        }
        let mut nuclides = self.nuclides;
        let mut materials = C::materials();
        if let Some(law) = C::thermal() {
            let s = self.law.ok_or("the thermal scattering law was not processed")?;
            // Per-material S(a,b), as OpenMC does (gh:#462, #1581): the law goes
            // to every material that holds the nuclide. Audited 2026-11-14 for
            // the one case that names a law (hst009): H-1 is in the solution
            // and the water reflector, and the tank holds none.
            let entries = MaterialSab::for_materials_containing(&materials, law.nuclide, 0, &[]);
            (materials, nuclides) = assign_material_sab(&materials, &nuclides, &[s], &entries)?;
        }
        let mut phys = Physics::new::<C>(nuclides);
        phys.materials = materials;
        Ok(Loaded { phys, chain: Chain::new(crate::mc_demo::engine::CHAIN_SEED), keff: None, case: PhantomData })
    }
}

/// `openmc.Model(geometry)` for watched neutrons; [`watch_model`] completes it.
#[must_use]
pub fn watch_base(geometry: outram_mc_libs::outrammc::Geometry) -> outram_mc_libs::outrammc::Model {
    outram_mc_libs::outrammc::Model::new(geometry, outram_mc_libs::outrammc::Settings::fixed_source(1, 1))
}

/// The model one watched neutron runs: `base`'s geometry with `materials`,
/// `settings` and a point `source`.
#[must_use]
pub fn watch_model(base: &outram_mc_libs::outrammc::Model, materials: &[Material], settings: outram_mc_libs::outrammc::Settings, source: FixedSource) -> outram_mc_libs::outrammc::Model {
    let mut model = base.clone().with_settings(settings).with_source(source);
    model.materials = materials.to_vec();
    model
}

/// A case with its data processed and its geometry assembled.
pub struct Physics {
    pub geometry: Geometry,
    /// [`watch_base`] of [`Self::geometry`].
    pub watch: outram_mc_libs::outrammc::Model,
    pub materials: Vec<Material>,
    pub nuclides: Vec<Nuclide>,
    pub source_box: SourceBox,
    pub temperature_k: f64,
}

impl Physics {
    pub fn new<C: CsgCase>(nuclides: Vec<Nuclide>) -> Self {
        Self { geometry: C::geometry(), watch: watch_base(C::openmc_geometry()), materials: C::materials(), nuclides, source_box: C::source_box(), temperature_k: C::TEMPERATURE_K }
    }
}

// ─── Watch: one neutron at a time ────────────────────────────────────────────

pub struct Chain {
    rng: u64,
    next_index: u64,
    pending_fission: Option<(Position, f64)>,
}

impl Chain {
    pub fn new(seed: u64) -> Self {
        Self { rng: seed, next_index: 0, pending_fission: None }
    }

    pub fn run_next<C: CsgCase>(&mut self, phys: &Physics) -> History {
        let u235 = &phys.nuclides[C::N_U235];
        let from_fission = self.pending_fission.is_some();
        let (birth, e_in) = match self.pending_fission.take() {
            Some(site) => site,
            None => (C::fresh_birth(&mut self.rng), C::FRESH_INCIDENT_EV),
        };
        let birth_energy_ev = u235.sample_fission_energy(e_in, &mut self.rng);
        let settings = {  let mut s = outram_mc_libs::outrammc::Settings::fixed_source(1, 1).seed(splitmix(&mut self.rng)); s.max_secondaries = 0; s };
        let mut recorder = TrackRecorder::new(1, C::MAX_STATES);
        watch_model(&phys.watch, &phys.materials, settings.clone(), FixedSource::Point { r: birth, energy_ev: birth_energy_ev }).run_fixed_source_traced(&phys.nuclides, None, Some(&mut recorder), None, None);
        let track = recorder.tracks.into_iter().next().unwrap_or_default();
        let h = History::from_track(self.next_index, birth, birth_energy_ev, from_fission, track);
        self.next_index += 1;
        if h.outcome == Some(TrackEvent::Fission) {
            if let Some(s) = h.track.states.last() {
                self.pending_fission = Some((s.r, s.energy));
            }
        }
        h
    }
}

// ─── Generations: the real power iteration ───────────────────────────────────

/// A k-eigenvalue run in progress on a CSG geometry.
pub struct Keff {
    pub cfg: KeffConfig,
    it: CsgPowerIteration,
    /// The source-entropy mesh, [`ENTROPY_MESH`]³ on the source box unless
    /// [`Self::with_entropy_box`] moved it.
    mesh: RegularMesh,
}

/// Bins per side of the source-entropy mesh, as on the Godiva rung.
pub const ENTROPY_MESH: usize = 5;

fn entropy_mesh(b: SourceBox) -> RegularMesh {
    RegularMesh { lower_left: [b.lower.x, b.lower.y, b.lower.z], upper_right: [b.upper.x, b.upper.y, b.upper.z], dimension: [ENTROPY_MESH; 3] }
}

/// Half-width of the box a Watch "whole generations" run starts in, cm: every
/// neutron at the middle of the source box, to show the source spreading.
const POINT_HALF_WIDTH_CM: f64 = 0.05;

impl Keff {
    /// Sample the initial source as `outrammc::Model::run` does, in `source_box` (or,
    /// for `cfg.point_source`, in a 1 mm box at its centre).
    pub fn new(geometry: &Geometry, materials: &[Material], nuclides: &[Nuclide], source_box: SourceBox, temperature_k: f64, cfg: KeffConfig) -> Self {
        let settings = run_settings(cfg, temperature_k);
        let source = start_box(source_box, cfg);
        Self { cfg, it: CsgPowerIteration::new(geometry, materials, nuclides, source, &settings), mesh: entropy_mesh(source_box) }
    }

    /// Put the source-entropy mesh on `b` ([`CsgCase::entropy_box`]).
    pub fn with_entropy_box(mut self, b: SourceBox) -> Self {
        self.mesh = entropy_mesh(b);
        self
    }

    /// A site of the source the next generation starts from, picked with
    /// `rng`: where Run mode's drawn neutrons are born.
    pub fn source_site(&self, rng: &mut u64) -> Option<Position> {
        let sites = self.it.source_positions();
        (!sites.is_empty()).then(|| sites[(splitmix(rng) % sites.len() as u64) as usize])
    }

    /// The source before the first generation (Watch draws it).
    pub fn initial_sites(&self) -> Vec<[f32; 2]> {
        sample_sites(&self.it.source_positions())
    }

    /// Run one generation. `None` once the run is over.
    pub fn step(&mut self, geometry: &Geometry, materials: &[Material], nuclides: &[Nuclide]) -> Option<Generation> {
        let r = self.it.step(geometry, materials, nuclides)?;
        let sites = if self.cfg.want_sites { sample_sites(&self.it.source_positions()) } else { Vec::new() };
        Some(Generation { report: report(&r, self.cfg.n_particles, self.it.source_entropy(&self.mesh)), sites })
    }

    pub fn finished(&self) -> bool {
        self.it.finished()
    }
}

/// A run's settings: the reader's numbers on the library defaults (URR and
/// DBRC on, analog), at the case's temperature. One function for the serial
/// [`Keff`] and the pooled run, so the two cannot drift apart.
pub fn run_settings(cfg: KeffConfig, temperature_k: f64) -> KeffSettings {
    KeffSettings { temperature_k, ..KeffSettings::new(cfg.n_particles, cfg.n_inactive, cfg.n_active).seed(cfg.seed) }
}

/// Where a run's first generation starts: `source_box`, or for
/// `cfg.point_source` a 1 mm box at its centre.
pub fn start_box(source_box: SourceBox, cfg: KeffConfig) -> SourceBox {
    if !cfg.point_source {
        return source_box;
    }
    let (lo, hi) = (source_box.lower, source_box.upper);
    let c = Position::new(0.5 * (lo.x + hi.x), 0.5 * (lo.y + hi.y), 0.5 * (lo.z + hi.z));
    let d = POINT_HALF_WIDTH_CM;
    SourceBox { lower: Position::new(c.x - d, c.y - d, c.z - d), upper: Position::new(c.x + d, c.y + d, c.z + d) }
}

// ─── Run k_eff on a worker pool (gh:#905, #907) ──────────────────────────────
//
// The page holds `transport_csg::distributed`'s coordinator and deals each
// generation's histories to a pool of workers that each hold the case
// (`htr10/core/pool.rs`' protocol, which the HTR-10 whole core already runs).
// The answer is `outrammc::Model::run`'s, bit for bit, whatever the number of
// workers or chunks: the driver the five-route records were measured with.
// It is NOT bit for bit the serial `CsgPowerIteration` ([`Keff`]), which uses
// one sequential random stream; the two agree statistically.

/// A pool member's answer to "sample the initial source": the library's
/// [`crate::mc_web::pool::csg_source`] (gh:#1572) at this case's start
/// box, entropy mesh and settings.
pub fn pool_source(phys: (&Geometry, &[Material], &[Nuclide]), source_box: SourceBox, entropy_box: SourceBox, temperature_k: f64, cfg: KeffConfig) -> crate::mc_demo::rungs::PoolSource {
    crate::mc_web::pool::csg_source(phys, start_box(source_box, cfg), entropy_mesh(entropy_box), &run_settings(cfg, temperature_k))
}

/// A pool member's answer to "transport this chunk": the library's
/// [`crate::mc_web::pool::csg_chunk`] (gh:#1572; surface tracking, no
/// majorants, tracks thinned to what is drawn) at this case's settings.
pub fn pool_chunk(phys: (&Geometry, &[Material], &[Nuclide]), temperature_k: f64, cfg: KeffConfig, chunk: &[f64]) -> Result<Vec<f64>, String> {
    crate::mc_web::pool::csg_chunk(phys, &run_settings(cfg, temperature_k), chunk)
}

/// A CSG generation as the page's shared [`GenerationReport`]: `entropy` is
/// the Shannon entropy of the source this generation produced
/// (`CsgPowerIteration::source_entropy`); no history counts (module docs);
/// the production is `k` × source neutrons, which is how `k` is defined.
pub fn report(r: &CsgGenerationReport, n_particles: usize, entropy: Option<f64>) -> GenerationReport {
    GenerationReport {
        index: r.index,
        active: r.active,
        k: r.k,
        entropy,
        k_mean: r.k_mean,
        bank_size: r.bank_size,
        production: r.k * n_particles as f64,
        counts: HistoryCounts::default(),
    }
}

/// A headless Run k_eff: the console, then the result against the case's
/// record. Deterministic for a given config and data. Returns `(k, σ)`.
pub fn headless_keff<C: CsgCase>(phys: &Physics, cfg: KeffConfig, mut out: impl FnMut(&str)) -> (f64, f64) {
    let mut k = Keff::new(&phys.geometry, &phys.materials, &phys.nuclides, phys.source_box, phys.temperature_k, cfg).with_entropy_box(C::entropy_box());
    for l in CONSOLE_HEADER {
        out(l);
    }
    let mut last = (f64::NAN, f64::NAN);
    while let Some(g) = k.step(&phys.geometry, &phys.materials, &phys.nuclides) {
        out(&console_line(&g.report));
        if let Some(m) = g.report.k_mean {
            last = m;
        }
    }
    out("");
    out(&format!(
        " k-effective = {:.5} +/- {:.5}   ({:+.0} +/- {:.0} pcm from 1), {}",
        last.0,
        last.1,
        (last.0 - 1.0) * 1e5,
        last.1 * 1e5,
        crate::mc_demo::keff::build_stamp()
    ));
    if let Some(r) = C::reference() {
        for l in crate::mc_demo::keff::reference_lines(&r) {
            out(&l);
        }
    }
    last
}

/// The rung once its data are processed: what the engine serves.
pub struct Loaded<C: CsgCase> {
    pub phys: Physics,
    pub chain: Chain,
    pub keff: Option<Keff>,
    case: PhantomData<C>,
}

impl<C: CsgCase> LoadedRung for Loaded<C> {
    /// While a k-eigenvalue run is going, the neutron is born at a site of
    /// the run's present fission source (Run mode draws these, gh:#859);
    /// otherwise the Watch chain's next history.
    fn run_next(&mut self) -> History {
        if let Some(k) = self.keff.as_ref().filter(|k| !k.finished()) {
            if let Some(r) = k.source_site(&mut self.chain.rng) {
                self.chain.pending_fission = Some((r, C::FRESH_INCIDENT_EV));
            }
        }
        self.chain.run_next::<C>(&self.phys)
    }
    fn keff_start(&mut self, cfg: KeffConfig) -> Result<Vec<[f32; 2]>, String> {
        let p = &self.phys;
        let k = Keff::new(&p.geometry, &p.materials, &p.nuclides, p.source_box, p.temperature_k, cfg).with_entropy_box(C::entropy_box());
        if k.finished() {
            return Err("the initial source is empty: no fissionable material in the source box".into());
        }
        let sites = if cfg.want_sites { k.initial_sites() } else { Vec::new() };
        self.keff = Some(k);
        Ok(sites)
    }
    fn keff_step(&mut self) -> Option<Generation> {
        let p = &self.phys;
        self.keff.as_mut().and_then(|k| k.step(&p.geometry, &p.materials, &p.nuclides))
    }
    fn keff_finished(&self) -> bool {
        self.keff.as_ref().is_none_or(|k| k.finished())
    }
    /// Run k_eff runs on the pool for every case with a Run mode.
    fn pool_source(&mut self, cfg: KeffConfig) -> Option<Result<crate::mc_demo::rungs::PoolSource, String>> {
        let p = &self.phys;
        Some(Ok(pool_source((&p.geometry, &p.materials, &p.nuclides), p.source_box, C::entropy_box(), p.temperature_k, cfg)))
    }
    fn pool_chunk(&mut self, cfg: KeffConfig, chunk: &[f64]) -> Option<Result<Vec<f64>, String>> {
        let p = &self.phys;
        Some(pool_chunk((&p.geometry, &p.materials, &p.nuclides), p.temperature_k, cfg, chunk))
    }
}

/// A uniform point in the sphere of radius `r` about the origin.
// `uniform_in_sphere` and `uniform_in_cylinder` MOVED 2026-11-25 to
// `nee_soon::mc_rungs` (gh:#1742), unchanged, with the cases that use them.

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use nee_soon::mc_rungs::{uniform_in_cylinder, uniform_in_sphere};

    /// The models in `nee_soon::mc_rungs` name the generated water law by the
    /// string the data builder above compares against (gh:#1742).
    #[test]
    fn the_models_name_leapr_as_the_builder_does() {
        assert_eq!(nee_soon::mc_rungs::LEAPR_H_IN_H2O, crate::mc_demo::tapes::LEAPR_H_IN_H2O);
        let law = <crate::mc_demo::hst009::Hst009 as CsgModel>::thermal().expect("the water law");
        assert_eq!(law.tape, crate::mc_demo::tapes::LEAPR_H_IN_H2O);
    }

    /// A CSG generation crosses to the page with its `k`, its running mean
    /// and a production of `k` × source neutrons, with the entropy it is
    /// given and no counts (the CSG iteration tallies none). The fresh-birth
    /// samplers stay inside their regions.
    #[test]
    fn a_csg_generation_is_reported_with_its_entropy_and_no_counts() {
        let r = CsgGenerationReport { index: 7, active: true, k: 1.25, k_mean: Some((1.2, 0.01)), bank_size: 900 };
        let g = report(&r, 800, Some(5.5));
        assert_eq!((g.index, g.active, g.k, g.k_mean, g.bank_size), (7, true, 1.25, Some((1.2, 0.01)), 900));
        assert_eq!(g.production, 1000.0);
        assert!(g.entropy == Some(5.5) && g.counts.tracked == 0);
        assert!(report(&r, 800, None).entropy.is_none());
        let mut rng = 3u64;
        for _ in 0..2000 {
            let p = uniform_in_sphere(&mut rng, 2.0);
            assert!(p.x * p.x + p.y * p.y + p.z * p.z < 4.0);
            let q = uniform_in_cylinder(&mut rng, 3.0, 1.0, 5.0);
            assert!(q.x * q.x + q.y * q.y < 9.0 && q.z > 1.0 && q.z < 5.0);
        }
    }
}
