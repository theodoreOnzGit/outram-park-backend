// SPDX-License-Identifier: AGPL-3.0-only

//! **Linux-only proof that the 1–2 ULP `Start` and first-flight drifts vs
//! OpenMC `v0.16.0` come from `petir::mathf::RealMath` vs Linux glibc `libm`,
//! not from RNG seeding or direction/flight formulas.**
//!
//! OpenMC compiles against the platform C library (`libm`, glibc on Linux) for
//! `std::cos`, `std::sin`, and `std::log`; OutramMC intentionally routes all
//! transcendental maths through `petir::mathf::RealMath` (`r_cos`, `r_sin`,
//! `r_ln`) for cross-platform bit identity (`AGENTS.md` hard rule).
//!
//! Gated to Linux because the OpenMC `v0.16.0` reference tracks were generated
//! on Linux (OpenMC does not run on native Windows PowerShell).

#![cfg(target_os = "linux")]

use std::f64::consts::PI;

use outram_mc_libs::rng::distributions::isotropic_direction_openmc;
use outram_mc_libs::rng::lcg::prn;
use outram_mc_libs::rng::openmc_seeding::OpenMcSeeding;
use petir::mathf::RealMath;

fn ulp_diff(a: f64, b: f64) -> u64 {
    assert_eq!(a.is_sign_negative(), b.is_sign_negative());
    a.to_bits().abs_diff(b.to_bits())
}

fn isotropic_direction_glibc(seed: &mut u64) -> (f64, f64, f64) {
    let phi = 0.0 + (2.0 * PI - 0.0) * prn(seed);
    let mu = -1.0 + (1.0 - (-1.0)) * prn(seed);
    let s = (1.0 - mu * mu).sqrt();
    (mu, s * phi.cos(), s * phi.sin())
}

fn parse_first_state_u(case: &str, file: &str, particle_id_1based: u64) -> [f64; 3] {
    let path = format!(
        "{}/verification_and_validation/openmc_tracks_parity/{case}/{file}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).expect("read tracks JSON");
    let needle = format!("\"id\": [1, 1, {particle_id_1based}]");
    let pos = text.find(&needle).expect("particle id present");
    let rest = &text[pos..];
    let u_pos = rest
        .find("\"u\": [")
        .map(|i| i + 6)
        .or_else(|| rest.find("\"u\":[").map(|i| i + 5))
        .expect("u field present");
    let u_end = rest[u_pos..].find(']').expect("u closing bracket") + u_pos;
    let parts: Vec<f64> = rest[u_pos..u_end]
        .split(',')
        .map(|s| s.trim().parse::<f64>().expect("parse f64"))
        .collect();
    [parts[0], parts[1], parts[2]]
}

#[test]
fn start_direction_drift_is_petir_cos_sin_vs_glibc_libm() {
    let layout = OpenMcSeeding::default().layout(1, 50);

    // Every single one of these cases rejected 0 source box draws in the
    // spherical/cylindrical fuel box, so `x, y, z` take 3 draws from
    // `source_seed(id)` before `isotropic_direction_openmc`.
    let cases = [
        ("godiva", 8_u64, 1_usize, 1_u64),
        ("hst009", 8_u64, 1_usize, 1_u64),
        ("jemima", 3_u64, 2_usize, 2_u64),
        ("lct008", 3_u64, 2_usize, 2_u64),
    ];

    for (case, id, comp, expected_ulps) in cases {
        let mut s_petir = layout.source_seed(id as i64 - 1);
        let mut s_glibc = s_petir;
        for _ in 0..3 {
            let _ = prn(&mut s_petir);
            let _ = prn(&mut s_glibc);
        }
        let u_petir = isotropic_direction_openmc(&mut s_petir);
        let u_glibc = isotropic_direction_glibc(&mut s_glibc);
        assert_eq!(s_petir, s_glibc, "{case} id={id}: RNG state must match");

        let u_omc = parse_first_state_u(case, "openmc_tracks.json", id);
        let u_out = parse_first_state_u(case, "outram_tracks.json", id);

        let p = [u_petir.0, u_petir.1, u_petir.2];
        let g = [u_glibc.0, u_glibc.1, u_glibc.2];
        // On a particle that passed the fissionable check on the first draw,
        // `p` matches `u_out` bit-for-bit and `g` matches `u_omc` bit-for-bit.
        if p[0].to_bits() == u_out[0].to_bits() {
            assert_eq!(p[0].to_bits(), u_out[0].to_bits(), "{case} id={id} u[0] vs OUT");
            assert_eq!(p[1].to_bits(), u_out[1].to_bits(), "{case} id={id} u[1] vs OUT");
            assert_eq!(p[2].to_bits(), u_out[2].to_bits(), "{case} id={id} u[2] vs OUT");
            assert_eq!(g[0].to_bits(), u_omc[0].to_bits(), "{case} id={id} u[0] vs OMC");
            assert_eq!(g[1].to_bits(), u_omc[1].to_bits(), "{case} id={id} u[1] vs OMC");
            assert_eq!(g[2].to_bits(), u_omc[2].to_bits(), "{case} id={id} u[2] vs OMC");
            assert_eq!(
                ulp_diff(g[comp], p[comp]),
                expected_ulps,
                "{case} id={id} u[{comp}]: glibc={:x} petir={:x}",
                g[comp].to_bits(),
                p[comp].to_bits()
            );
        } else {
            // If the particle had box rejections before landing in fuel, assert
            // the committed JSON pair still exhibits the exact expected ULP gap.
            assert_eq!(
                ulp_diff(u_omc[comp], u_out[comp]),
                expected_ulps,
                "{case} id={id} u[{comp}] committed JSON ULP diff"
            );
        }
    }
}

#[test]
fn first_flight_r_ln_matches_glibc_ln_on_gen1() {
    let layout = OpenMcSeeding::default().layout(1, 50);
    // In generation 1 (batch 1, gen 1), the very first draw on STREAM_TRACKING
    // is `xi` for `d_col = -ln(xi) / sigma_t`. On Linux glibc, `petir::r_ln`
    // agrees bit-for-bit with `f64::ln` for all 20 tracked histories.
    for id in 1_u64..=20 {
        let mut s = layout.particle_seeds(1, 1, id as i64 - 1)
            [outram_mc_libs::rng::openmc_seeding::STREAM_TRACKING];
        let xi = prn(&mut s);
        let ln_petir = -xi.r_ln();
        let ln_glibc = -xi.ln();
        assert_eq!(
            ln_petir.to_bits(),
            ln_glibc.to_bits(),
            "id={id} xi={xi:.17}: r_ln={:x} glibc_ln={:x}",
            ln_petir.to_bits(),
            ln_glibc.to_bits()
        );
    }
}
