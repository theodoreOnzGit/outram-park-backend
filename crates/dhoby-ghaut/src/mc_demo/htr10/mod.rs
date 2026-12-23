//! The `htr10` rung: TRISO particles inside pebbles inside the HTR-10 core
//! (rung 5 of the Monte Carlo ladder, gh:#528; lesson
//! `tutorials/monte-carlo/triso.html`). Watch mode, with no neutron tracks:
//!
//! - **geometry**: a zoom ladder core → bed → pebble → TRISO → kernel, each
//!   view a live slice of the core `nee_soon` assembles for the recorded runs
//!   ([`crate::mc_demo::raster`], [`model::core`]);
//! - **layers**: the recorded k against loading height for N = 10–20 layers,
//!   read with a slider, beside the bed at that N, against RMC and MCNP
//!   ([`crate::mc_demo::sweep`]);
//! - ~~**control rods** (its own tab)~~ **CHANGED 2026-10-25** (maintainer:
//!   "change the number of stacks and control rod position under the same
//!   tab"): the rods are set in the **whole core** tab beside the bed's N,
//!   with k and entropy in its bottom dock and the views below in its right
//!   dock (`?view=rods` still opens it). **Control rods** (since 2026-10-23,
//!   gh:#1025, [`rods`]): the ten rods,
//!   synced or one by one, drawn in a side slice through the selected rod and a
//!   top slice; the recorded native k against rod position (all ten, and rod 3
//!   "S3" alone) shown only for a setting on a recorded curve; any setting or a
//!   whole worth curve for any rod run live on the core's worker pool;
//! - **fuel-zone k∞**: a real, streamed power iteration of the record's fuel-zone
//!   cube with the kernels resolved or homogenised (#549's `kinf_case`), the
//!   double-heterogeneity worth by hand.
//!
//! ~~**No neutron tracks and no k_eff of the core in the browser**: the recorded
//! runs took 2379–4137 s of transport for 1.4 M histories on 5 threads (about
//! 8.5–14.8 ms of CPU per history, gh:#528), i.e. hours on one browser thread,
//! and tracks through the core would need every core material's data. The
//! layers view shows the recorded results instead.~~ **CORRECTED 2026-10-08
//! (gh:#786):** the **whole core** view ([`core`]) loads every core
//! material's data on a pool of Web Workers (67–128 s measured on 2–4
//! workers of a desktop) and runs k_eff of the core at the reader's
//! statistics, by default 1000 × [5 + 20] (75–150 s), with its neutrons
//! drawn. The record's statistics are a preset (gh:#876 item 5); at a
//! desktop's rate they take hours, so the layers view keeps the recorded
//! results.
//! Measurements: `verification_and_validation/htr10_full_core_web/`.

pub mod core;
pub mod model;
pub mod rods;
#[cfg(not(target_arch = "wasm32"))]
pub mod render;

use crate::mc_demo::anim::Spectrum;
use crate::mc_demo::engine::Tier;
use crate::mc_demo::history::History;
use crate::mc_demo::keff::{Generation, KeffConfig, KinfCase, KinfGeneration, LineStyle, RecordedCurve};
use crate::mc_demo::raster::{Basis, Preset, RasterInfo, RasterReq};
use crate::mc_demo::rungs::{LoadedRung, McRung, RungBuilder, RungInfo};
use crate::mc_demo::sweep::{Hue, RecordedSweep, SweepCurve, SweepPoint};
use crate::web_demo::view::View;
use egui::{Color32, Rect};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::pebble_beds::keff_delta::{DeltaDomain, DeltaPowerIteration};
use outram_mc_libs::physics::keff::KeffSettings;

/// The marker type `table.rs` names.
pub struct Htr10;

/// The 2026-10-07 k-vs-height table (both libraries, N = 10–20, 10 000 ×
/// [5 + 135] per point on the bounded delta-tracking majorant of #589), read
/// at build time.
///
/// ~~`SEKER_CSV` = the 2026-10-01 record (shown faded, superseded) and
/// `SEKER_CSV_BOUNDED` = the 2026-10-05 re-measurement at 5 points, 10 000 ×
/// [5 + 20]~~ **CORRECTED 2026-10-07** (gh:#782): the 2026-10-07 record
/// re-measures all 22 points at full statistics and supersedes both, so the
/// demo shows it alone. Both older records stay in `nee_soon`'s V&V folder.
const SEKER_CSV: &str = include_str!("../../../../nee_soon/verification_and_validation/htr10_seker_2026_10_07_10k/results_table.csv");

/// The fuel-zone record, quoted from
/// `crates/outram-mc-libs/verification_and_validation/tutorial_rung5/README.md`
/// (2026-10-05, `c5a6ca4ae`): 10 000 × [50 + 200], seed 1, single thread.
pub const RECORD_HOM: (f64, f64) = (1.44684, 0.00090);
pub const RECORD_HET: (f64, f64) = (1.57136, 0.00088);

/// The plane the ladder's x-y steps cut: through a TRISO particle of the fuel
/// pebble centred at the origin at N = 12, as located on the assembled
/// geometry by `nee_soon`'s `htr10_geometry_images` (2026-10-05:
/// pebble (0, 0, 0), particle (0.0254, 0.0722, 0.1385)); pinned by
/// `the_ladder_lands_on_a_kernel`.
pub const LADDER_Z: f64 = 0.1385;
pub const PARTICLE_XY: [f64; 2] = [0.0254, 0.0722];
/// N of the ladder's core (Şeker's critical row, 123.576 cm).
pub const LADDER_N: f64 = 12.0;

fn colour(c: outram_mc_libs::geometry::plot::Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

impl McRung for Htr10 {
    const INFO: RungInfo = RungInfo {
        name: "htr10",
        title: "HTR-10: pebbles, TRISO, kernels",
        lesson: "tutorials/monte-carlo/triso.html",
        spectrum: Spectrum::Thermal,
    };
    type Builder = model::DataBuilder;

    /// Every tape (published once by `--prepare-web-data`); a Watch load
    /// processes none ([`McRung::jobs_for`]).
    fn jobs() -> &'static [(&'static str, &'static str)] {
        &model::JOBS
    }
    fn jobs_for(tier: Tier) -> &'static [(&'static str, &'static str)] {
        match tier {
            Tier::NoData => &[],
            Tier::Exact => &model::JOBS,
        }
    }
    /// The geometry and the recorded sweep need no data (a `NoData` load
    /// processes none); the fuel-zone k∞ processes at NJOY's tolerance, like the
    /// record.
    fn tier(requested: Tier) -> Tier {
        requested
    }
    /// Rough native seconds per tape at tolerance 0.001 (progress bar only):
    /// U-235 and U-238 about 70 s each (#528), the rest small.
    fn job_weights(tier: Tier) -> Vec<f64> {
        match tier {
            Tier::NoData => Vec::new(),
            Tier::Exact => vec![70.0, 70.0, 10.0, 3.0, 2.0, 2.0, 2.0, 5.0],
        }
    }
    fn half_extent() -> f64 {
        200.0
    }
    /// The picture is the live slice ([`crate::mc_demo::raster`]); nothing static.
    fn draw(_painter: &egui::Painter, _rect: Rect, _view: &View) {}
    fn notes() -> &'static [&'static str] {
        &[
            "Geometry: the HTR-10 core exactly as nee_soon assembles it for the recorded runs (assemble_explicit_triso, 14 rings, N Şeker layers): every slice is the material Geometry::locate finds at each pixel, drawn in this tab's worker. Nothing is re-modelled for the picture.",
            "Layers: recorded results only (ENDF/B-VIII.0 and VII.0: 10 000 × [5 + 135] per point, all 22 points measured 2026-10-07 on the bounded delta-tracking majorant, #589) against RMC (Li, Yu & Wei 2014) and MCNP (Şeker & Çolak 2003). Nothing is computed in this tab. All 22 points are within ±1000 pcm of RMC, 19 of 22 within ±500; the 6 points at N = 10–12 sit 3 to 8σ low. The earlier record (2026-10-01), measured on a majorant under-bound 14× at 661 eV, read 233 ± 45 pcm (VIII.0) and 310 ± 44 pcm (VII.0) higher on average; it is superseded and not shown.",
            "Fuel-zone k∞: a real single-threaded power iteration in this tab's worker, on ENDF/B-VIII.0 processed here at NJOY's tolerance, with delta tracking. A fuel-zone cube, not the reactor.",
            "Control rods (since 2026-10-23, gh:#1025): move all ten together or each alone; the recorded native k against rod position is shown only when your setting lies on a recorded curve (all ten equal, or rod 3 \"S3\" alone); anything else can be run live on the whole-core worker pool, at lower statistics.",
            "Whole core (since 2026-10-08, gh:#786): every core material's data processed on a pool of Web Workers, then k_eff of the whole core at the statistics you set, with its neutrons drawn (σ about 1000 pcm at the default 1000 neutrons per generation). The recorded settings (10 000 × [5 + 135], seed 20260917) are one tap away; the time-left line says how long they take on your device.",
            "Education and research only. Not for reactor operation, licensing or safety decisions.",
        ]
    }
    fn loading_note(tier: Tier) -> Option<&'static str> {
        (tier == Tier::Exact).then_some(
            "The fuel-zone k∞ processes eight tapes at NJOY's tolerance 0.001, as the record did: several minutes in a browser. The geometry and layers views need none.",
        )
    }
    fn has_tracks() -> bool {
        false
    }
    /// The liberties toggle: lattice bed beside the DEM bed (gh:#787).
    fn beds() -> bool {
        true
    }
    /// The whole core, live on a worker pool (gh:#786, [`core`]).
    fn core_pool() -> bool {
        true
    }
    fn raster_info() -> Option<RasterInfo> {
        let palette = nee_soon::htr10_rmc::plots::palette().into_iter().map(|(c, n)| (colour(c), n)).collect();
        let xy = |label, centre, half| Preset { label, basis: Basis::Xy, centre, depth: LADDER_Z, half };
        Some(RasterInfo {
            palette,
            ladder: vec![
                Preset { label: "core (side)", basis: Basis::Xz, centre: [0.0, -15.0], depth: 0.0, half: 200.0 },
                xy("bed (plan)", [0.0, 0.0], 95.0),
                xy("pebble", [0.0, 0.0], 3.3),
                xy("TRISO", PARTICLE_XY, 0.12),
                xy("kernel", PARTICLE_XY, 0.035),
            ],
            source: "nee_soon assemble_explicit_triso(14, N, 0): the recorded runs' geometry, sliced by Geometry::locate",
            start: 2,
            param: LADDER_N,
        })
    }
    fn sweep() -> Option<RecordedSweep> {
        use nee_soon::htr10_rmc::{MCNP_TABLE3_KEFF_VS_HEIGHT, MCNP_TABLE4_KEFF_VS_HEIGHT, RMC_KEFF_VS_HEIGHT};
        let n_of = |h: f64| ((h - 6.0) / 9.798).round();
        let lit = |label: &str, colour, pts: &[(f64, f64)]| SweepCurve {
            label: label.into(),
            style: LineStyle::Published,
            colour,
            points: pts.iter().map(|&(h, k)| SweepPoint { x: h, k, sigma: 0.0, tag: Some(n_of(h)), detail: String::new() }).collect(),
        };
        let ours = |csv: &str, lib: &str, colour, label: String, when: &str| {
            let mut rows = csv.lines();
            let head: Vec<&str> = rows.next().unwrap_or("").split(',').collect();
            let col = |n: &str| head.iter().position(|h| *h == n).unwrap_or(usize::MAX);
            let (c_lib, c_n, c_b, c_r, c_k, c_s, c_rmc, c_d, c_ns) =
                (col("library"), col("N"), col("built_height_cm"), col("ref_height_cm"), col("k"), col("sigma"), col("rmc"), col("d_rmc_pcm"), col("n_sigma_rmc"));
            let points = rows
                .filter_map(|l| {
                    let f: Vec<&str> = l.split(',').collect();
                    let num = |i: usize| f.get(i).and_then(|v| v.trim().parse::<f64>().ok());
                    (f.get(c_lib).copied() == Some(lib)).then_some(())?;
                    let (n, b, r, k, s) = (num(c_n)?, num(c_b)?, num(c_r)?, num(c_k)?, num(c_s)?);
                    Some(SweepPoint {
                        x: r,
                        k,
                        sigma: s,
                        tag: Some(n),
                        detail: format!(
                            "{lib} {when}: k = {k:.5} ± {s:.5}, RMC {:.5}: {:+.0} pcm ({:+.1}σ); N = {n}, built bed {b:.1} cm, compared at {r:.1} cm (same ball count)",
                            num(c_rmc).unwrap_or(f64::NAN),
                            num(c_d).unwrap_or(f64::NAN),
                            num(c_ns).unwrap_or(f64::NAN)
                        ),
                    })
                })
                .collect();
            SweepCurve { label, style: LineStyle::Ours, colour, points }
        };
        Some(RecordedSweep {
            title: "k_eff against loading height",
            param: "layers N",
            range: (10.0, 20.0),
            default: LADDER_N,
            x_label: "height (cm); ours at the height with the same ball count",
            curves: {
                let mut c = vec![
                lit("RMC (Li, Yu & Wei 2014): the reference", Hue::Reference, RMC_KEFF_VS_HEIGHT),
                lit("MCNP vacuum (Şeker & Çolak 2003; Li 2014 Table 3): a gauge", Hue::Gauge, MCNP_TABLE3_KEFF_VS_HEIGHT),
                lit("MCNP helium (Şeker & Çolak 2003; Li 2014 Table 4): a gauge", Hue::Accent(2), MCNP_TABLE4_KEFF_VS_HEIGHT),
                ours(SEKER_CSV, "VIII.0", Hue::Accent(0), "ours, ENDF/B-VIII.0 (2026-10-07, at dbb9e26eb1), ±1σ".into(), "(2026-10-07, at dbb9e26eb1)"),
                ours(SEKER_CSV, "VII.0", Hue::Accent(1), "ours, ENDF/B-VII.0 (2026-10-07, at dbb9e26eb1), ±1σ".into(), "(2026-10-07, at dbb9e26eb1)"),
                ];
                // A library absent from the table has no curve.
                c.retain(|c| !c.points.is_empty());
                c
            },
            notes: vec![
                "Our points: the 2026-10-07 record (nee_soon htr10_seker_2026_10_07_10k), 10 000 × [5 + 135] per point (σ about 100 pcm), one seed per point, on the bounded delta-tracking majorant (#589). It supersedes the 2026-10-01 record (majorant under-bound 14× at 661 eV; about 230–310 pcm too high on average) and the 2026-10-05 re-measurement of 5 points at [5 + 20].",
                "Pebbles on Şeker & Çolak (2003)'s regular 13-ball lattice cell, not the real random bed. The references use the same lattice, so the comparison is like for like with them, not with the reactor.",
                "Every pebble whole: balls crossing the wall are rejected (gh:#472), so the built height (9.798 N + 6 cm) holds fewer balls than Şeker's; points are compared at equal ball count, by interpolation.",
                "TRISO particles on a lattice inside each fuel pebble, not randomly packed.",
                "Helium at an assumed atmospheric pressure (Şeker & Çolak 2003 p.267), 300.15 K.",
                "The VII.0 arm uses VIII.0 tapes for helium and the rod metals (no VII.0 tapes in the checkout).",
                "The references quote no uncertainty; MCNP is ENDF/B-VI on an independent model, a gauge only.",
                "No k exists for a random (DEM) bed of this core; none is shown or implied.",
            ],
        })
    }
    /// The fuel-zone cube: kernels homogenised (0) or resolved (1).
    /// Defaults 1000 × [20 + 60]. Measured 2026-10-05 in headless Chromium
    /// (2 shared cores, 2.1 GHz Xeon, software rendering): data 283 s, then
    /// 97–124 s per case (43–50 s majorant and source, 54–75 s transport);
    /// resolved 1.5696 ± 0.0050, homogenised 1.4430 ± 0.0049, worth
    /// −12 653 ± 706 pcm (record −12 452 ± 126). Natively the same digits.
    /// The fuel-zone `k_inf` runs on a pool of workers (gh:#908). One
    /// worker's memory: an ESTIMATE (eight tapes at 0.001, two majorants),
    /// NOT measured (gh:#907's open item).
    fn kinf_pool_mb() -> Option<f64> {
        Some(400.0)
    }
    fn kinf_case() -> Option<KinfCase> {
        Some(KinfCase {
            title: "fuel-zone k∞: kernels resolved or smeared",
            tab: "Fuel zone only: k∞",
            param: ("kernels", ""),
            range: (0.0, 1.0),
            default: 1.0,
            choices: vec![(0.0, "homogenised"), (1.0, "resolved")],
            marks: Vec::new(),
            cfg: KeffConfig { n_particles: 1000, n_inactive: 20, n_active: 60, seed: 1, point_source: false, want_sites: false },
            // The record: 10 000 × [50 + 200], the library's default seed 1
            // (`outram-mc-libs/examples/htr10_fuel_zone_kinf.rs`).
            record_cfg: KeffConfig { n_particles: 10_000, n_inactive: 50, n_active: 200, seed: 1, point_source: false, want_sites: false },
            curves: vec![RecordedCurve {
                label: "ours, recorded 2026-10-05 at c5a6ca4ae (10 000 × [50 + 200])".into(),
                style: LineStyle::Ours,
                points: vec![(0.0, RECORD_HOM.0, RECORD_HOM.1), (1.0, RECORD_HET.0, RECORD_HET.1)],
            }],
            notes: vec![
                "The record's fuel zone (htr10_fuel_zone_kinf.rs): a 2 cm reflective cube of HTR-10 fuel-zone material, 1018 RSA-packed UO₂ kernels (r = 0.025 cm, IAEA-TECDOC-1382 Table 4-38 densities) in graphite matrix, against the SAME atoms smeared uniformly. Coatings are not resolved (smeared into the matrix), as in the record.",
                "Delta (Woodcock) tracking with the library's Majorant::bounding (a bound by construction since #585), ENDF/B-VIII.0 processed in this tab at NJOY's tolerance 0.001, graphite S(α,β) (30 % porosity law), 293.15 K. A real power iteration on a pool of this tab's workers (since 2026-10-16, gh:#908): outram-mc-libs' pebble_beds::keff_delta::distributed, which is run_keff_delta_par_in bit for bit whatever the number of workers.",
                "Recorded: resolved 1.57136 ± 0.00088, homogenised 1.44684 ± 0.00090, so smearing the kernels costs −12 452 ± 126 pcm (2026-10-05, c5a6ca4ae). That is the double-heterogeneity worth: lumps (the kernels) shield themselves, as rung 3's lumps did.",
                "Your ± is the spread of one run's active generations, which understates the true σ. This is k∞ of a fuel-zone cube, not the reactor.",
            ],
        })
    }
}

impl RungBuilder for model::DataBuilder {
    type Loaded = Loaded;
    fn new(tier: Tier) -> Self {
        model::DataBuilder::new(tier)
    }
    fn step(&mut self, bytes: &[u8], store: &mut crate::mc_demo::processed_cache::DataStore) -> Result<(), String> {
        model::DataBuilder::step(self, bytes, store)
    }
    fn prime(_tier: Tier, index: usize, bytes: &[u8], store: &mut crate::mc_demo::processed_cache::DataStore) -> Result<(), String> {
        model::DataBuilder::make(index, bytes, store).map(|_| ())
    }
    fn finish(self) -> Result<Loaded, String> {
        Ok(Loaded { core: None, fuel: model::DataBuilder::finish(self)?, run: None, pool_resolved: true })
    }
}

/// A fuel-zone run in progress.
pub struct FuelRun {
    pub resolved: bool,
    pub it: DeltaPowerIteration,
    pub total: usize,
}

pub struct Loaded {
    /// The core at the layer count and rod insertions last asked for.
    pub core: Option<(usize, nee_soon::htr10_rmc::core_model::AssembledCore, [f64; crate::mc_demo::raster::RODS])>,
    pub fuel: Option<model::FuelZone>,
    pub run: Option<FuelRun>,
    /// The arm a pooled `k_inf` run transports ([`LoadedRung::pool_arm`]):
    /// kernels resolved (`true`) or smeared.
    pub pool_resolved: bool,
}

/// The fuel zone's entropy mesh for a pooled run: the reflective cube, 4³.
fn fuel_mesh() -> outram_mc_libs::tally::mesh::RegularMesh {
    let h = model::HALF_CM;
    outram_mc_libs::tally::mesh::RegularMesh { lower_left: [-h; 3], upper_right: [h; 3], dimension: [4; 3] }
}

/// The run settings of the fuel-zone `k_inf`, serial or pooled (one
/// function, so the two cannot drift apart).
fn fuel_settings(cfg: KeffConfig) -> KeffSettings {
    KeffSettings { temperature_k: model::TEMP_K, ..KeffSettings::new(cfg.n_particles, cfg.n_inactive, cfg.n_active).seed(cfg.seed) }
}

impl LoadedRung for Loaded {
    /// No tracks on this rung (`has_tracks` is false); never asked for.
    fn run_next(&mut self) -> History {
        History::from_track(0, Position::ZERO, 0.0, false, Default::default())
    }
    fn keff_start(&mut self, _cfg: KeffConfig) -> Result<Vec<[f32; 2]>, String> {
        Err("the HTR-10 rung has no k_eff mode".into())
    }
    fn keff_step(&mut self) -> Option<Generation> {
        None
    }
    fn keff_finished(&self) -> bool {
        true
    }
    fn raster(&mut self, req: &RasterReq) -> Result<Vec<u8>, String> {
        // The parameter is the core view's bed code (gh:#786): N layers of
        // the lattice, or 0 for the DEM random bed.
        // Since gh:#1025 the request also carries each control rod's
        // insertion, so the slice is the core with the rods where the page
        // has them.
        let code = req.param.round() as usize;
        let n = if core::random_bed::is_dem(code) { code } else { code.clamp(10, 20) };
        let rods = req.rods;
        // The reader's pour (gh:#1244) is keyed by its version too, so a new
        // pour redraws.
        let key = if n == core::random_bed::USER_POUR { (1 << 20) + core::random_bed::poured_version() as usize } else { n };
        if self.core.as_ref().is_none_or(|c| c.0 != key || c.2.map(f64::to_bits) != rods.map(f64::to_bits)) {
            let built = if rods == crate::mc_demo::raster::NO_RODS && !core::random_bed::is_dem(n) {
                model::core(n)
            } else {
                core::random_bed::build_core_with(n, &rods)?
            };
            self.core = Some((key, built, rods));
        }
        let (_, core, _) = self.core.as_ref().expect("built above");
        Ok(crate::mc_demo::raster::raster(&core.geometry, req))
    }
    /// Start the fuel-zone cube with the kernels resolved (`param` 1) or
    /// homogenised (0): builds the arm's majorant on first use, then samples
    /// the initial source as `run_keff_delta_seq_in` does.
    fn kinf_start(&mut self, param: f64, cfg: KeffConfig) -> Result<(), String> {
        let fuel = self.fuel.as_mut().ok_or("the fuel-zone data are not loaded")?;
        let resolved = param > 0.5;
        let settings = fuel_settings(cfg);
        let (mats, _, nucs, packed) = fuel.arm(resolved);
        let domain = DeltaDomain::Cube { half: model::HALF_CM };
        let it = if resolved {
            let q = |p: Position| Some(if packed.is_inside_kernel(p) { 0usize } else { 1usize });
            DeltaPowerIteration::new(domain, mats, nucs, &q, &settings)
        } else {
            DeltaPowerIteration::new(domain, mats, nucs, &|_p: Position| Some(0usize), &settings)
        };
        self.run = Some(FuelRun { resolved, it, total: cfg.n_inactive + cfg.n_active });
        Ok(())
    }
    fn kinf_step(&mut self) -> Option<KinfGeneration> {
        let run = self.run.as_mut()?;
        let fuel = self.fuel.as_mut()?;
        let (mats, maj, nucs, packed) = fuel.arm(run.resolved);
        let g = if run.resolved {
            let q = |p: Position| Some(if packed.is_inside_kernel(p) { 0usize } else { 1usize });
            run.it.step(mats, nucs, maj, &q)?
        } else {
            run.it.step(mats, nucs, maj, &|_p: Position| Some(0usize))?
        };
        let (mean, sem) = g.k_mean.unwrap_or((f64::NAN, f64::NAN));
        Some(KinfGeneration { param: if run.resolved { 1.0 } else { 0.0 }, index: g.index, total: run.total, active: g.active, k: g.k, mean, sem })
    }
    /// The fuel-zone `k_inf` on a pool of workers (gh:#908): its arm, then
    /// `pebble_beds::keff_delta::distributed`, which reproduces
    /// `run_keff_delta_par_in` bit for bit (not the serial
    /// `DeltaPowerIteration` above, whose single stream differs).
    fn pool_arm(&mut self, param: f64) -> Result<(), String> {
        let fuel = self.fuel.as_mut().ok_or("the fuel-zone data are not loaded")?;
        self.pool_resolved = param > 0.5;
        fuel.arm(self.pool_resolved); // builds the arm's majorant once
        Ok(())
    }
    fn pool_source(&mut self, cfg: KeffConfig) -> Option<Result<crate::mc_demo::rungs::PoolSource, String>> {
        use outram_mc_libs::pebble_beds::keff_delta::distributed::initial_source;
        let resolved = self.pool_resolved;
        let fuel = self.fuel.as_mut()?;
        let (mats, _, nucs, packed) = fuel.arm(resolved);
        let domain = DeltaDomain::Cube { half: model::HALF_CM };
        let s = fuel_settings(cfg);
        let (sites, seed) = if resolved {
            initial_source(domain, mats, nucs, &|p: Position| Some(if packed.is_inside_kernel(p) { 0usize } else { 1usize }), &s)
        } else {
            initial_source(domain, mats, nucs, &|_p: Position| Some(0usize), &s)
        };
        Some(Ok(crate::mc_demo::rungs::PoolSource { sites, seed, mesh: fuel_mesh() }))
    }
    fn pool_chunk(&mut self, _cfg: KeffConfig, chunk: &[f64]) -> Option<Result<Vec<f64>, String>> {
        use outram_mc_libs::pebble_beds::keff_delta::distributed::transport_chunk;
        use outram_mc_libs::physics::transport_csg::distributed::GenerationChunk;
        let resolved = self.pool_resolved;
        let fuel = self.fuel.as_mut()?;
        let c = match GenerationChunk::from_f64s(chunk) {
            Ok(c) => c,
            Err(e) => return Some(Err(e)),
        };
        let (mats, maj, nucs, packed) = fuel.arm(resolved);
        let domain = DeltaDomain::Cube { half: model::HALF_CM };
        let r = if resolved {
            transport_chunk(domain, mats, nucs, maj, &|p: Position| Some(if packed.is_inside_kernel(p) { 0usize } else { 1usize }), &c)
        } else {
            transport_chunk(domain, mats, nucs, maj, &|_p: Position| Some(0usize), &c)
        };
        Some(Ok(r.to_f64s()))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use outram_mc_libs::geometry::cell::SurfaceToken;
    use outram_mc_libs::geometry::position::Direction;

    /// **Methodology (gh:#908).** The fuel-zone `k_inf`, resolved arm, 500
    /// neutrons × [2 + 4], seed 3, on a pool of 1 and of 2 native workers
    /// (each loading the eight tapes, `PoolArm` then the pool's run), against
    /// outram-mc-libs' `run_keff_delta_par_in` on the same data. Pass: every
    /// generation's `k` is the same `f64` in all three. Opt-in: three native
    /// loads of eight tapes at 0.001. **Result (2026-10-16, i9-13900K, 203
    /// s):** 1 and 2 workers equal `run_keff_delta_par_in` bit for bit in
    /// all 6 generations (mean 1.535 ± 0.035 at this harness size, not a
    /// result).
    #[test]
    #[ignore = "processes the eight fuel-zone tapes three times (minutes); run with --ignored"]
    fn the_pooled_kinf_is_run_keff_delta_par_in_bit_for_bit() {
        use outram_mc_libs::physics::compute::ThreadCount;
        let cfg = KeffConfig { n_particles: 500, n_inactive: 2, n_active: 4, seed: 3, point_source: false, want_sites: false };
        let pooled = |n: usize| -> Vec<f64> {
            let ctx = egui::Context::default();
            let plan = crate::web_demo::pool::Plan { workers: n, reason: "test".into() };
            let mut p = crate::mc_demo::benchpool::BenchPool::start(&ctx, plan, crate::mc_demo::table::Rung::Htr10, Tier::Exact).expect("start");
            let (mut ks, mut started) = (Vec::new(), false);
            let t0 = std::time::Instant::now();
            loop {
                for note in p.pump() {
                    match note {
                        crate::mc_demo::htr10::core::pool::Note::Generation(g) => ks.push(g.gen.k),
                        crate::mc_demo::htr10::core::pool::Note::RunDone => {
                            p.terminate();
                            return ks;
                        }
                    }
                }
                if !started && p.state.is_some() {
                    p.set_arm(1.0);
                    p.state.as_mut().expect("ready").start_run(cfg, 0.0).expect("start the run");
                    started = true;
                }
                assert!(p.failed().is_none(), "{:?}", p.failed());
                assert!(t0.elapsed().as_secs() < 1800, "the pooled run did not finish");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let mut l = match crate::mc_demo::load_native(crate::mc_demo::table::Rung::Htr10, Tier::Exact, |_, _| {}).expect("load") {
            crate::mc_demo::table::Loaded::Htr10(l) => l,
            _ => unreachable!(),
        };
        let fuel = l.fuel.as_mut().expect("fuel zone");
        let (mats, maj, nucs, packed) = fuel.arm(true);
        let q = |p: Position| Some(if packed.is_inside_kernel(p) { 0usize } else { 1usize });
        let reference = outram_mc_libs::pebble_beds::keff_delta::run_keff_delta_in(DeltaDomain::Cube { half: model::HALF_CM }, mats, nucs, maj, q, &outram_mc_libs::physics::keff::KeffSettings { compute: outram_mc_libs::physics::compute::ComputeType::CpuMultiThread(ThreadCount::Fixed(1)), ..fuel_settings(cfg).clone() });
        let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        for n in [1, 2] {
            assert_eq!(bits(&pooled(n)), bits(&reference.k_by_generation), "{n} workers");
        }
        eprintln!("  pooled fuel-zone k_inf by generation: {:?} (mean {:.5} ± {:.5})", reference.k_by_generation, reference.k_mean, reference.k_std);
    }

    /// The ladder's x-y plane runs through a kernel of the fuel pebble at the
    /// origin of the N = 12 core: the TRISO and kernel steps show fuel.
    #[test]
    fn the_ladder_lands_on_a_kernel() {
        let core = model::core(LADDER_N as usize);
        let p = Position::new(PARTICLE_XY[0], PARTICLE_XY[1], LADDER_Z);
        let m = core.geometry.locate(p, Direction::new(0.0, 0.0, 1.0), SurfaceToken::NONE).and_then(|l| l.material);
        assert_eq!(m, Some(nee_soon::htr10_rmc::core_model::mat::KERNEL));
        // A raster of the kernel step has kernel at its centre.
        let mut l = Loaded { core: None, fuel: None, run: None, pool_resolved: true };
        let req = RasterReq { id: 1, basis: Basis::Xy, centre: PARTICLE_XY, depth: LADDER_Z, width: [0.07, 0.07], px: [21, 21], param: LADDER_N, rods: crate::mc_demo::raster::NO_RODS };
        let map = l.raster(&req).unwrap();
        assert_eq!(map.len(), 441);
        assert_eq!(map[10 * 21 + 10] as usize, nee_soon::htr10_rmc::core_model::mat::KERNEL);
    }

    /// The sweep reads every recorded row of the 2026-10-07 record (gh:#782;
    /// 11 points per library, each with its N) and the three reference
    /// curves, and nothing from the superseded 2026-10-01 / 2026-10-05
    /// records. Pinned on the record's VII.0 N = 12 row (k = 0.996470).
    #[test]
    fn the_sweep_reads_the_record() {
        let s = Htr10::sweep().unwrap();
        let ours: Vec<_> = s.curves.iter().filter(|c| c.style == LineStyle::Ours).collect();
        assert_eq!(s.curves.len() - ours.len(), 3);
        assert_eq!(ours.len(), 2);
        for c in &ours {
            assert_eq!(c.points.len(), 11, "{}", c.label);
            assert!(c.points.iter().all(|p| p.sigma > 0.0 && p.tag.is_some()), "{}", c.label);
            assert!(c.label.contains("2026-10-07"), "{}", c.label);
        }
        let d12 = s.details(12.0);
        assert!(d12.iter().any(|d| d.contains("VII.0 (2026-10-07, at dbb9e26eb1): k = 0.99647")), "{d12:?}");
        assert!(d12.iter().all(|d| !d.contains("superseded")), "{d12:?}");
    }

    /// The fuel-zone case natively at the slider's defaults, both arms, on
    /// tolerance-0.001 data: prints the timings quoted on gh:#528 and checks
    /// each arm is within 5 of its own sigma of the record (a harness check:
    /// other settings and stream). Opt-in (processes 8 tapes, minutes).
    #[test]
    #[ignore = "processes 8 ENDF tapes (minutes); run with --ignored"]
    fn the_fuel_zone_case_runs_both_arms() {
        let mut b = model::DataBuilder::new(Tier::Exact);
        let t = std::time::Instant::now();
        for (label, tape) in model::JOBS {
            let raw = std::fs::read(njoy_outram_park_fork::reference_data::reference_endf(tape).expect("tape")).expect("read");
            let t1 = std::time::Instant::now();
            b.step(&crate::mc_demo::tapes::strip_covariances(&raw), &mut crate::mc_demo::processed_cache::DataStore::off()).expect("step");
            eprintln!("  {label:<16} {:6.1} s", t1.elapsed().as_secs_f64());
        }
        let mut l = Loaded { core: None, fuel: b.finish().expect("finish"), run: None, pool_resolved: true };
        eprintln!("  data {:.1} s", t.elapsed().as_secs_f64());
        let cfg = Htr10::kinf_case().unwrap().cfg;
        for (arm, rec) in [(1.0, RECORD_HET), (0.0, RECORD_HOM)] {
            let t = std::time::Instant::now();
            l.kinf_start(arm, cfg).expect("start");
            let t_start = t.elapsed().as_secs_f64();
            // The majorant must bound Sigma_t on this rung's data (#585):
            // Majorant::audit over 2 M log energies plus every breakpoint.
            {
                let fuel = l.fuel.as_mut().unwrap();
                let (mats, maj, nucs, _) = fuel.arm(arm > 0.5);
                let a = maj.audit(mats, nucs, 1.0e-5, 2.0e7, 2_000_000);
                eprintln!("  arm {arm}: majorant audit worst Sigma_t/Sigma_maj = {:.4} at {:.4e} eV (material {}, {} energies)", a.worst_ratio, a.energy_ev, a.material, a.energies_checked);
                assert!(a.worst_ratio <= 1.0, "under-bound majorant: {}", a.worst_ratio);
            }
            let t = std::time::Instant::now();
            let mut last = None;
            while let Some(g) = l.kinf_step() {
                last = Some(g);
            }
            let g = last.unwrap();
            eprintln!(
                "  arm {arm}: majorant + source {t_start:.1} s, transport {:.1} s, {} x [{} + {}]: k_inf = {:.5} +/- {:.5} (record {:.5} +/- {:.5})",
                t.elapsed().as_secs_f64(), cfg.n_particles, cfg.n_inactive, cfg.n_active, g.mean, g.sem, rec.0, rec.1
            );
            assert!((g.mean - rec.0).abs() < 5.0 * g.sem, "arm {arm}");
        }
    }
}
