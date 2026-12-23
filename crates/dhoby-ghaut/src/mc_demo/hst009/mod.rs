//! The `hst009` rung: ICSBEP HEU-SOL-THERM-009 case 1, a sphere of highly
//! enriched uranium oxyfluoride solution in a thin aluminium tank, reflected
//! by water (gh:#859). One of the four benchmark cases the acceptance tests
//! run; here the reader watches it and runs its `k_eff` in the browser, on
//! data this tab processed.
//!
//! **Nothing is retyped here.** Geometry, materials and tapes are
//! [`outram_mc_libs::vv::hst009`], the model the recorded result (route 4 of
//! the five-route study) and the acceptance check were measured on, with
//! that model's stated approximations (the tank's Cu and Zn omitted, O-17
//! folded into O-16). ~~U-236 is deferred by the maintainer (2026-10-14)~~
//! **CHANGED 2026-10-15 (gh:#875):** U-236 is in the model. The rung's machinery is
//! [`crate::mc_demo::csgrung`].

#[cfg(not(target_arch = "wasm32"))]
pub mod render;

use crate::mc_demo::anim::Spectrum;
use crate::mc_demo::csgrung::{self, CsgCase};
use crate::mc_demo::engine::Tier;
use crate::mc_demo::keff::{KeffConfig, Reference};
use crate::mc_demo::rungs::{McRung, RungInfo};
use crate::web_demo::view::View;
use egui::{Color32, Rect, Sense, Stroke, Vec2};
use outram_mc_libs::vv::hst009 as model;

/// The case, its nuclides and tapes: `nee_soon::mc_rungs::hst009` (moved
/// 2026-11-25, gh:#1742), the type `table.rs` names.
pub use nee_soon::mc_rungs::hst009::{Hst009, JOBS};

const SOLUTION: Color32 = Color32::from_rgb(214, 170, 60);
const TANK: Color32 = Color32::from_rgb(170, 170, 176);
const WATER: Color32 = Color32::from_rgb(28, 62, 112);

/// The recorded tracks the page ships (`--bake-tracks hst009`).
const RECORDED_TRACKS: &[u8] = include_bytes!("data/tracks.bin.z");

impl CsgCase for Hst009 {
    fn reference() -> Option<Reference> {
        <Hst009 as McRung>::reference()
    }
}

impl McRung for Hst009 {
    const INFO: RungInfo = RungInfo {
        name: "hst009",
        title: "HEU-SOL-THERM-009: a uranium solution in water",
        lesson: "tutorials/monte-carlo/benchmarks.html",
        spectrum: Spectrum::Thermal,
    };
    type Builder = csgrung::Builder<Hst009>;

    fn jobs() -> &'static [(&'static str, &'static str)] {
        &JOBS
    }
    /// 0.001 for every mode (gh:#876 item 3), so Watch and Run share one
    /// load.
    fn tier(_requested: Tier) -> Tier {
        Tier::Exact
    }
    /// Native seconds per job, i9-13900K, one thread, shared machine: the
    /// uranium tapes as the Godiva rung measured them, the light nuclides and
    /// the thermal law as the LCT-008 rung did at tolerance 0.01; F-19 was
    /// not measured and is a guess, and so is U-236 (2026-10-15: U-234's
    /// weight, a uranium tape of similar size). Progress-bar weights only.
    fn job_weights(tier: Tier) -> Vec<f64> {
        match tier {
            Tier::Exact => vec![1.6, 29.5, 31.1, 1.0, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 1.0, 1.6, 16.2],
            // Never asked: this rung always processes at 0.001 (`tier`).
            Tier::NoData => Vec::new(),
        }
    }
    fn half_extent() -> f64 {
        model::R_REFLECTOR
    }
    /// The three concentric spheres, cut through the centre.
    fn draw(painter: &egui::Painter, rect: Rect, view: &View) {
        let s = view.scale as f32;
        let o = view.to_screen(rect, 0.0, 0.0);
        painter.circle_filled(o, model::R_REFLECTOR as f32 * s, WATER);
        painter.circle_filled(o, model::R_TANK as f32 * s, TANK);
        painter.circle_filled(o, model::R_SOLUTION as f32 * s, SOLUTION);
        painter.circle_stroke(o, model::R_REFLECTOR as f32 * s, Stroke::new(1.5, bugis::Ink::of_ctx(painter.ctx()).accent(3)));
        painter.text(
            o + Vec2::new(0.0, -(model::R_REFLECTOR as f32) * s - 6.0),
            egui::Align2::CENTER_BOTTOM,
            format!("solution r = {} cm · Al tank to {} cm · water to {} cm · vacuum outside", model::R_SOLUTION, model::R_TANK, model::R_REFLECTOR),
            egui::FontId::proportional(12.0),
            bugis::Ink::of_ctx(painter.ctx()).accent(3),
        );
    }
    fn notes() -> &'static [&'static str] {
        &[
            "Model: ICSBEP HEU-SOL-THERM-009 case 1: a sphere of highly enriched uranium oxyfluoride (UO₂F₂) solution, r = 11.5177 cm, in a 1100-aluminium tank 0.1587 cm thick, reflected by water to r = 35 cm, 293.6 K. The numbers are outram-mc-libs' `vv::hst009`, the model the recorded result was measured on.",
            "Two stated approximations, as in the record: O-17 is folded into O-16, and the tank's copper and zinc are omitted. U-236 (0.5 % of the uranium) has been in the model since 2026-10-15, and the recorded results quoted below include it (it is worth −167 ± 38 pcm).",
            "Data: ENDF/B-VIII.0, twelve nuclides, processed in this browser by OUTRAM PARK's NJOY port. Hydrogen uses the H in H₂O S(α,β) thermal-scattering law, in the solution and in the reflector. Run k_eff and Watch both use NJOY's tolerance 0.001 (as the record), one load cached for both.",
            "Run k_eff is true Monte Carlo on a pool of workers (since 2026-10-16, gh:#907): outram-mc-libs' `outrammc::Model::run` power iteration taken apart by `transport_csg::distributed`. Each generation's histories are shared among the workers and added up in history order, so k is the same bit for bit whatever their number, and is what `outrammc::Model::run` (the driver of the recorded five-route results) gives for the same seed and data. Each worker holds its own copy of the processed data (read from this browser's cache). Before 2026-10-16 this ran the single-thread `CsgPowerIteration` in one worker.",
            "The benchmark k is 0.9990 ± 0.0043 (430 pcm), not 1. On this data the case sits inside that band: OpenMC on NJOY2016 data gives +224 ± 29 pcm from the benchmark k and outram-mc +172 ± 21 pcm (32 seeds each, 2026-10-15).",
            "Watch, one neutron at a time, is an illustration: each track is one real history (a one-particle fixed-source run), chained by hand. Tracks are 3D, drawn projected onto the plane of the picture.",
            "Watch, whole generations, is the real power iteration started from the centre of the solution, to show the source spreading.",
            "The Shannon entropy of the fission source is on a 5 × 5 × 5 mesh over the solution's bounding box, so at most 6.97 bits. A CSG run reports no leaked / captured / fissioned counts (the sphere-only iteration of the Godiva rung does).",
            "During Run k_eff the neutrons drawn on the geometry are real histories born at sites of the run's present fission source. They are run in addition to the run's own neutrons and are not counted in k.",
            "Education and research only. Not for reactor operation, licensing or safety decisions.",
        ]
    }
    /// **The recorded result's own settings**, 5000 neutrons × [40 inactive
    /// + 120 active], seed 1: one seed of the 32 the record pools.
    fn run_default() -> Option<KeffConfig> {
        Some(KeffConfig { n_particles: 5000, n_inactive: 40, n_active: 120, seed: 1, point_source: false, want_sites: false })
    }
    fn watch_generations() -> Option<KeffConfig> {
        Some(KeffConfig { n_particles: 1000, n_inactive: 15, n_active: 15, seed: 1, point_source: true, want_sites: true })
    }
    /// Route 4 of the five-route study (outram-mc on the Rust NJOY port,
    /// ENDF read directly), read from the committed campaign summary.
    fn reference() -> Option<Reference> {
        crate::mc_demo::keff::five_route_reference(
            "hst009",
            "five-route study route 4, 32 seeds x 5000 x [40+120], 2026-10-15, at 50911476b7, with U-236",
            crate::mc_demo::keff::ROUTE1_LABEL_32X5000,
            5000.0 * 120.0,
            ("ICSBEP HEU-SOL-THERM-009 case 1 benchmark k, as tabulated by van der Marck (2006)", model::BENCHMARK_K, model::BENCHMARK_SIGMA),
        )
    }
    fn loading_note(_tier: Tier) -> Option<&'static str> {
        Some("Thirteen tapes, including the water's thermal-scattering law: allow a few minutes in a browser, longer on a phone. Later visits read the processed data from this browser's cache.")
    }
    fn legend(ui: &mut egui::Ui) {
        ui.strong("Materials");
        for (c, name) in [(SOLUTION, "UO₂F₂ solution, highly enriched"), (TANK, "1100 aluminium tank"), (WATER, "Water reflector")] {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, c);
                ui.label(name);
            });
        }
    }
    /// Run k_eff on a worker pool (gh:#907). **250 MB per worker is an
    /// ESTIMATE** (the solution, tank and water nuclides and the H in H2O law), not yet measured in a browser; it only sizes
    /// the pool. Replace it with the measured `wasm_memory_mb` (gh:#907).
    fn run_pool_mb() -> Option<f64> {
        Some(250.0)
    }
    fn recorded_tracks() -> Option<&'static [u8]> {
        Some(RECORDED_TRACKS)
    }
}
