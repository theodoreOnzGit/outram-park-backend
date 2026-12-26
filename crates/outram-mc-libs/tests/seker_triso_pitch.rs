// SPDX-License-Identifier: AGPL-3.0-only

//! The fuel zone's TRISO pitch (moved with the builder code, 2026-12-26).

#[path = "../examples/common/seker_layer_model.rs"]
mod seker;

use outram_mc_libs::geometry::triso_particle::TrisoRadii;
use outram_mc_libs::outrammc::assembly::prelude::*;
use std::f64::consts::PI;
use seker::*;

/// 2026-12-18: [`triso_pitch_cm`] gives a pitch whose cubes hold
/// [`PARTICLES_PER_PEBBLE`] whole particles in the fuel zone: the
/// estimate `(4/3 pi (R - r_opyc)^3 / N)^(1/3)` (sphere a particle centre
/// may reach, shared among N cubes) must agree within 3 %, and the pitch
/// must clear a particle's diameter. Neither number is fitted.
#[cfg(feature = "std")]
#[test]
fn the_triso_pitch_fits_the_particle_count_in_the_zone() {
    // The data are not read here; a model only needs a data set to exist.
    let data = match NuclearData::workspace_reference() {
        Ok(d) => d,
        Err(e) => panic!("the workspace's ENDF tapes are tracked in the repository: {e:?}"),
    };
    let layer = build(data, &materials(T_K), &FuelBall::Triso, &fuel_flags(0.57), T_K);
    let pitch = match triso_pitch_cm(&materials(T_K), &layer.components) {
        Ok(p) => p,
        Err(e) => panic!("the pitch must be found: {e:?}"),
    };
    let r_reach = FUEL_ZONE_R_CM - TrisoRadii::HTR10.opyc;
    let estimate = (4.0 / 3.0 * PI * r_reach.powi(3) / PARTICLES_PER_PEBBLE as f64).cbrt();
    assert!((pitch / estimate - 1.0).abs() < 0.03, "pitch {pitch} cm, estimate {estimate} cm");
    assert!(pitch > 2.0 * TrisoRadii::HTR10.opyc, "pitch {pitch} cm");
}
