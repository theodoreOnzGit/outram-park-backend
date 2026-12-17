//! # outram-park-digital-twin-engine
//!
//! Reusable visualization framework for OUTRAM PARK digital twins.
//!
//! Provides visual process objects (Pipe, Pump, Valve, HeatExchanger, Steam
//! Generator, Turbine, Condenser, Cooling Tower, Reactor Vessel,
//! Instrumentation) whose rendering derives directly from physics state:
//! cell count drives displayed cells, temperature drives cell colour, mass
//! flow drives tracer direction, residence time drives tracer travel time.
//!
//! ## Design philosophy
//!
//! Avoid separating physics and rendering unnecessarily. Each visual
//! component bundles physics state (from [`tampines`]/[`nee_soon`]),
//! its visual representation, and its animation logic together, rather than
//! maintaining a physics model and a separate rendering model that must be
//! kept in sync by hand.
//!
//! ## What it composes
//!
//! | Piece | Provided by | Role |
//! |---|---|---|
//! | Thermal-hydraulic physics | [`tampines`] | Component state (temperature, pressure, flow, quality, ...) to visualize |
//! | Reactor-vessel / instrumentation | [`nee_soon`] | Neutronics/kinetics state to visualize |
//! | Process control | [`chem_eng_real_time_process_control_simulator`] | Controller state (setpoints, PID output) to visualize |
//!
//! ## What belongs here / what does not
//!
//! - **Belongs here:** visual process object wrappers, colour-map functions,
//!   tracer/animation logic, the `eframe::App` threading/locking scaffold
//!   reusable across digital-twin GUI applications.
//! - **Does NOT belong here:** any new physics -- if a visualization needs a
//!   physical quantity `tampines`/`nee_soon` don't yet expose, add it there,
//!   not here. ~~The one maintainer-directed exception is~~ The
//!   maintainer-directed exceptions are [`htr10`] (bead
//!   `op-jyyp`, 2026-08-11): the HTR-10 simulator rewrite's *cited* design
//!   constants and packed-bed reference correlations, kept here with their
//!   V&V unit tests so the example rewrite and its tests share one
//!   provenance-checked source; and, **added 2026-11-10** (gh:#1317,
//!   gh:#1330), [`msre`]: cited MSRE data and a stepping model for web
//!   simulations built from the `outram-park` metacrate; and, also
//!   2026-11-10 (gh:#1331), [`ebr2`]: cited EBR-II SHRT-17 / SHRT-45R data
//!   and a lumped stepping model, for the same purpose.
//!
//! ## Android / portability
//!
//! This crate makes **no Android-portability claim** -- unlike the rest of
//! the workspace, GUI dependencies (`egui`/`eframe`/`egui_plot`/`egui_extras`)
//! are real dependencies here, not confined to `examples/`, since this
//! crate's entire purpose is presentation.
//!
//! ## Status
//!
//! The four modules below are implemented: [`color_maps`] and [`app_scaffold`]
//! are ports of already-working code, [`components`] wraps the physics types
//! it visualizes, and [`animation`] carries the tracer kinematics. The one
//! deliberate stand-in is [`components::InstrumentationVisual`], which stays a
//! label/value placeholder because `nee_soon` exposes no instrumentation
//! readout type to wrap yet.
//!
//! **MOVED 2026-11-02 (gh:#1112):** [`animation`], [`ascii`], [`color_maps`],
//! [`app_scaffold`] and the widget library in [`components`] (all but
//! [`components::excursion`]) now live in `bugis`, the workspace's central
//! GUI crate, and are re-exported here at their old paths.
//!
//! Per `RESPONSIBLE_USE.md`, everything here is **untrusted draft material
//! until human-reviewed** — see the crate README's bookkeeping-status block for
//! the maintainer sign-off state. The example simulators are **offline
//! demonstrations only**.
//!
//! See the workspace's beads issue tracker for the live module plan.

#![forbid(unsafe_code)]

// `animation` is pure `uom` (trait contracts + travel-time math), so it stays
// buildable on Android. The remaining modules depend on the GUI stack
// (`egui`/`eframe`/`egui_plot`/`egui_extras`), which is Android-hostile, so
// they compile only off Android -- matching the target-gated GUI dependencies
// in `Cargo.toml`. On Android the library reduces to `animation`, which keeps
// `cargo check --target aarch64-linux-android` clean (see workspace CLAUDE.md
// Android-portability rule). Desktop builds are unchanged.
//
// MOVED 2026-11-02 (gh:#1112): `animation` now lives, byte for byte, in
// `bugis::animation` (feature `animation`); this re-export keeps every
// `outram_park_digital_twin_engine::animation::…` path working. The kovan
// review records stay in `src/animation/`.
pub use bugis::animation;
// `ciet_opcua` is the CIET Educational Simulator v2 half of the OPC-UA
// interface -- plant state, node map, identity strings -- shared by the two CIET
// v2 binaries. It is deliberately GUI-free and physics-free, and like
// `opcua_core` below it builds on Android/Termux with no target gate: the
// headless Termux build of the simulator serves OPC-UA exactly as the desktop
// one does.
/// ~~Not built for wasm~~ **CHANGED 2026-10-17 (gh:#924):** on wasm only
/// its `state` submodule is built (plain data, no networking), for the CIET
/// browser demo; the OPC-UA / mDNS / networking parts stay off wasm, having
/// no browser equivalent (see the wasm target table in Cargo.toml). Android
/// keeps all of it. Beads op-okqo.3, op-eeqw.2.
pub mod ciet_opcua;
// `opcua_core` is the reactor-agnostic OPC-UA server layer `ciet_opcua` is built
// on: transport, server thread, PKI, mDNS discovery and address-space
// construction, parameterised by whichever simulator is being served. GUI-free
// like `ciet_opcua`, and buildable on Android/Termux for the same reason. Named
// `opcua_core` rather than `opcua` so it cannot shadow the `opcua` crate in a
// `use` path.
/// Not built for wasm: this module's OPC-UA / mDNS / networking stack has no
/// browser equivalent (see the wasm target table in Cargo.toml). Android keeps
/// it. Beads op-okqo.3, op-eeqw.2.
#[cfg(not(target_arch = "wasm32"))]
pub mod opcua_core;
// `htr10` is GUI-free cited-constant + correlation data for the HTR-10
// pebble-bed simulator rewrite (bead op-jyyp), so like `animation` it builds
// on Android with no target gate. NOT VALIDATED -- its tests reproduce
// published numbers; they do not validate a simulator.
pub mod htr10;
// `ebr2` is GUI-free cited EBR-II benchmark data (SHRT-17 / SHRT-45R) plus
// a lumped stepping model for web simulations, by maintainer direction
// (gh:#1331). Not target-gated; builds for wasm32. NOT VALIDATED.
pub mod ebr2;
// `msre` is the MSRE in one place: cited plant data, a GUI-free stepping
// model a web demo runs in a worker, and re-exports of the workspace's MSRE
// V&V pieces (gh:#1330). A maintainer-directed exception to the "no new
// physics" rule (gh:#1317), like `htr10`. NOT VALIDATED.
pub mod msre;
/// High-fidelity → low-fidelity model mapping (epic gh:#1177): closure
/// extraction from CFD into 1-D models. Infrastructure; the physics is
/// the models' own crates'.
pub mod multifidelity;
/// The multifidelity digital twin template (epic gh:#1743, core gh:#1744):
/// one generic struct wiring a plant to its control volumes, multiphysics
/// and Monte Carlo pages. Infrastructure; no physics of its own.
pub mod twin;
#[cfg(not(target_os = "android"))]
/// Convenience re-exports: `use outram_park_digital_twin_engine::prelude::*;`
pub mod prelude;

// (2026-11-02: the `ascii` doc line that sat above `prelude` here, and so
// documented `prelude`, moved down to the item it describes.)
/// Render 2-D schematic geometry to a character grid, so a diagram can be
/// checked by a test or an agent instead of only by eye. See the module docs.
///
/// MOVED 2026-11-02 (gh:#1112): `ascii` now lives, byte for byte, in
/// `bugis::ascii` (feature `ascii`); this re-export keeps the old paths. The
/// kovan review records stay in `src/ascii/`.
pub use bugis::ascii;

/// Drive a simulator with no GUI, no window and no thread -- required of every
/// egui simulator in this workspace. See the module docs and gh #150.
pub mod headless;

/// The two ways a simulator runs, headless (logs) or GUI (does not)
/// (maintainer, 2026-12-01). See the module docs.
pub mod run_mode;

/// A live CSV trend log for a headless run, one row per interval of
/// simulated time (maintainer, 2026-12-01). See the module docs. No file
/// system in a browser, so not on `wasm32`.
#[cfg(not(target_arch = "wasm32"))]
pub mod trend_log;

// MOVED 2026-11-02 (gh:#1112): `app_scaffold` now lives in
// `bugis::app_scaffold` (feature `app_scaffold`); this re-export keeps the old
// paths. Ungated, as the module was (see the Android note in CLAUDE.md, gh
// #239). The kovan review records stay in `src/app_scaffold/`.
pub use bugis::app_scaffold;
// MOVED 2026-11-02 (gh:#1112): the `Color32` colour-map wrappers now live in
// `bugis::colour_maps::color32`, with the widget library that calls them; this
// re-export keeps `color_maps::…` paths. The kovan review records stay in
// `src/color_maps/`.
#[cfg(not(target_os = "android"))]
pub use bugis::colour_maps::color32 as color_maps;
#[cfg(not(target_os = "android"))]
pub mod components;
