//! # `htgr_sim_v1` -- HTGR educational simulator (~~scaffold~~ demo)
//!
//! **Status: ~~scaffold~~ **CHANGED 2026-09-28** (maintainer: "no longer a
//! scaffold, but a demo") — demo.** A demo here means an **offline
//! demonstration** for education and research, per `RESPONSIBLE_USE.md`: it
//! runs end to end on real workspace physics, but it is **not validated** and
//! is not an operational, licensing or safety tool. "Demo" claims no V&V
//! beyond what each module's own doc comments record.
//!
//! A first-cut interactive simulator for a **helium-cooled, graphite-moderated
//! pebble-bed High-Temperature Gas-cooled Reactor (HTGR)**, built on the
//! `outram-park-digital-twin-engine` crate's reusable widgets and app scaffold
//! from the start -- deliberately **not** re-deriving local widget/threading
//! boilerplate the way the older `fhr_sim_v2` example did.
//!
//! The plant is laid out as an HTR-10-style machine: a pebble bed in one
//! pressure vessel, a once-through helical-coil steam generator with the
//! helium circulator above it in a second pressure vessel beside it, and a hot
//! gas duct cross-vessel between the two. See [`app::schematic`] for what that
//! arrangement is and where it comes from.
//!
//! ## Read this first (2026-09-29)
//!
//! - One delayed-neutron fraction everywhere, `beta_eff = 7.26e-3` (gh:#387).
//! - **The delayed-neutron precursors start EMPTY** and fill over the first
//!   minutes (within 1 % of equilibrium after 245 s at 10 MW); from a cold
//!   start at 0 $ the power first drops, so early-transient numbers are not
//!   plant behaviour. See `physics::kinetics`' "Read this first".
//! - Decay heat starts at equilibrium (conservative).
//! - Rod worth vs feedback reference: demo-grade (gh:#408).
//! - Reactor building not credited (conservative): leak straight to the stack
//!   (gh:#409).
//!
//! ## What this is (and is not)
//!
//! ~~This is a **scaffold**: a working, compiling skeleton~~ **CHANGED
//! 2026-09-28** — this is a **demo** (see the status note above): a working
//! simulator with the real
//! cross-crate structure wired up (engine widgets, engine app scaffold,
//! `teh-o-prke` prompt kinetics, `tampines-steam-tables` steam properties). It
//! is **not** a validated HTGR model -- several thermal-hydraulic correlations
//! are first-cut placeholders, ~~and the delayed-neutron kinetics is a local
//! stand-in for the forthcoming `teh_o_prke::DelayedNeutronLayer`~~
//! (**CORRECTED 2026-09-28** — `physics::kinetics` uses
//! `teh_o_prke::delayed_neutron_layer::DelayedNeutronLayer` itself). See the
//! module docs (`app`, `physics`) and beads `op-wqk.9.1`..`op-wqk.9.4` for the
//! exact real-vs-placeholder breakdown. Per this workspace's data policy, all
//! parameters are round, order-of-magnitude illustrative numbers, not any
//! specific licensed design. Not for operational, licensing, or safety use.
//!
//! ## Module map
//!
//! - [`app`] -- the `eframe::App`, panels, schematic, and shared state, all
//!   built on `outram_park_digital_twin_engine::app_scaffold` +
//!   `::components`.
//! - [`physics`] -- the HTGR plant model: reactor kinetics, helium primary
//!   loop, steam secondary loop.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// GUI (egui/eframe) example -- out of scope for Android, whose windowing stack
// is absent and whose `android-activity` glue this crate does not provide. The
// real entry point and its egui-using modules are gated off Android and
// replaced by an empty `main`, so the example target still builds (to a no-op)
// there and `cargo check --examples --target aarch64-linux-android` stays clean.
#[cfg(target_os = "android")]
fn main() {}

#[cfg(not(target_os = "android"))]
mod app;
/// The Fault tree tab's model: the DRAFT SB-LOCA tree read and quantified
/// by `raffles::scram` (gh:#1719, #1720). GUI-free.
#[cfg(not(target_os = "android"))]
mod fault_tree;
#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
mod headless;
#[cfg(not(target_os = "android"))]
mod physics;
#[cfg(not(target_os = "android"))]
mod runtime;
/// HTR-10 on the multifidelity twin template (gh:#1750). Native only.
#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
mod twin;
/// The browser platform layer: the canvas, the physics Web Worker and the
/// messages between them (gh:#986). No model lives here.
#[cfg(all(not(target_os = "android"), target_arch = "wasm32"))]
mod web;

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
use app::HtgrSimApp;

/// Launch the HTGR simulator window.
#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
fn main() -> eframe::Result<()> {
    env_logger::init(); // `RUST_LOG=debug` for logs.

    // Headless mode: run the plant with no GUI and print a CSV trace.
    //
    //     cargo run --release --example htgr_sim_v1 -- --headless [steps] [sample_every]
    //
    // Exists so the physics can be run and observed without eframe -- for
    // recording the pre-refactor reference baseline (bead op-fbou) and for
    // regression tests. See `headless`.
    let args: Vec<String> = std::env::args().collect();

    // The Map tab's static "Bounding air ingress" table (#453) as CSV; no
    // plant is run (a bounding case, not a transient, #420).
    //
    //     cargo run --release --example htgr_sim_v1 -- --bounding-air-ingress
    if args.iter().any(|a| a == "--bounding-air-ingress") {
        headless::print_bounding_air_ingress();
        return Ok(());
    }

    // The control-volume list (gh:#1718) as CSV: id, name, volume,
    // neighbours and the live state, after an optional number of steps.
    //
    //     cargo run --release --example htgr_sim_v1 -- --dump-cvs [steps]
    if args.iter().any(|a| a == "--dump-cvs") {
        let steps = args[1..].iter().filter_map(|a| a.parse().ok()).next().unwrap_or(0);
        print!("{}", headless::dump_cvs(steps));
        return Ok(());
    }

    // The multifidelity twin template (gh:#1750): `--coefficients` runs the
    // poured-bed Monte Carlo case (gh:#1739's five runs, hours) and sends it
    // to the plant; `--twin` opens the template's app (TwinApp) on it.
    //
    //     cargo run --release --example htgr_sim_v1 -- --coefficients
    //     cargo run --release --example htgr_sim_v1 -- --twin
    if args.iter().any(|a| a == "--coefficients") {
        match twin::coefficient_report() {
            Ok(text) => print!("{text}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--twin") {
        return twin::gui();
    }

    // The engine's two modes (maintainer, 2026-12-01): headless writes the
    // live trend log, the GUI does not.
    let mode = outram_park_digital_twin_engine::run_mode::RunMode::from_args(&args);
    if mode == outram_park_digital_twin_engine::run_mode::RunMode::Headless {
        // `--dlofc-at <s>` / `--dlofc-scram-at <s>` start a DLOFC partway
        // through, `--lofc-at <s>` the pressurised LOFC without scram; their
        // values are not step counts.
        let nums: Vec<usize> = args[1..]
            .iter()
            .enumerate()
            .filter(|(i, a)| {
                !a.starts_with("--")
                    && !matches!(args[*i].as_str(), "--dlofc-at" | "--dlofc-scram-at" | "--lofc-at" | "--break-area-m2")
            })
            .filter_map(|(_, a)| a.parse().ok())
            .collect();
        let cfg = headless::HeadlessConfig {
            steps: nums.first().copied().unwrap_or(600),
            sample_every: nums.get(1).copied().unwrap_or(60),
            ..Default::default()
        };
        eprintln!(
            "htgr_sim_v1 headless: {} steps, sampling every {}",
            cfg.steps, cfg.sample_every
        );
        let trend = outram_park_digital_twin_engine::trend_log::TrendLog::for_mode(
            mode,
            "htgr_sim_v1",
            &app::state::HtgrSnapshot::TREND_COLUMNS,
            1.0,
        );
        // `--tier rz` runs the R-Z core tier (gh:#2033); the default is the
        // one-node bed.
        let tier = match headless::tier_from_args(&args) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("htgr_sim_v1 headless: {e}");
                return Ok(());
            }
        };
        eprintln!("htgr_sim_v1 headless: core tier {tier}");
        // `--held-pressure` (the gh:#1721 ablation) and `--break-area-m2 <a>`.
        let options = match headless::PlantOptions::from_args(&args) {
            Ok(o) => o,
            Err(e) => {
                eprintln!("htgr_sim_v1 headless: {e}");
                return Ok(());
            }
        };
        let trip = match headless::TripAt::from_args(&args) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("htgr_sim_v1 headless: {e}");
                return Ok(());
            }
        };
        headless::run_and_print(&cfg, trip, trend, tier, options);
        return Ok(());
    }

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1600.0, 900.0]),
        ..Default::default()
    };

    eframe::run_native(
        "HTGR Simulator v1.1 (demo, not validated) -- OUTRAM PARK",
        native_options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(HtgrSimApp::new(cc)))
        }),
    )
}

/// In the browser the same module starts twice: once on the page, which
/// draws the egui widgets, and once in a Web Worker, which steps the plant.
/// [`web::start`] tells them apart by whether a `window` exists.
///
/// There is no headless mode and no command line here; both are the native
/// binary's, and `--headless` remains the way to get a CSV trace.
#[cfg(all(not(target_os = "android"), target_arch = "wasm32"))]
fn main() {
    web::start();
}
