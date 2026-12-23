// SPDX-License-Identifier: AGPL-3.0-only

//! **ICSBEP code-to-code suite**: the `mit-crpg/benchmarks` models on
//! outram-mc against OpenMC v0.16.0, both reading the same ENDF/B-VIII.0 HDF5
//! library. Method, settings, how to run it and results:
//! `verification_and_validation/icsbep/openmc_suite/README.md`.
//!
//! Every test is `#[ignore]`d and the target needs the `icsbep-suite` feature,
//! so no ordinary test run builds or starts it.

mod model;
mod parity;
mod run;

mod full;
mod heu;
mod ieu;
mod leu;
mod other;
mod pu;
