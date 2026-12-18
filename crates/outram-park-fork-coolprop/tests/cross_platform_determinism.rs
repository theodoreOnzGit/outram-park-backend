// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// This file is part of OUTRAM PARK.

//! **Cross-platform determinism harness, Part C (coolprop twin), stage S0 of
//! the HEM/KNP plan** (epic gh:#896, issue gh:#903; design in
//! `crates/tampines/docs/hem-knp-stabilisation/02-petir-coverage-audit.md` §4,
//! item 4). Parts A and B are in
//! `crates/tampines-steam-tables/tests/cross_platform_determinism.rs`, which
//! documents the method in full. This file applies the same method to
//! `outram-park-fork-coolprop`.
//!
//! # What it measures
//!
//! Each routine gets its own FNV-1a-64 hash over the `f64::to_bits()` of its
//! outputs, in a fixed order, so a mismatch names the routine.
//!
//! - **`state_pt` / `state_ph` sweeps for Water (IAPWS-95) and Nitrogen.** The
//!   grid is 24 × 24: `T` is linear over a single-phase-friendly range for
//!   each fluid, and `p` is log-spaced. At each point the harness hashes
//!   `state_pt`'s density, enthalpy, entropy, `c_p`, `c_v` and speed of sound.
//!   It then runs `state_ph` at the enthalpy it just got and hashes the
//!   recovered temperature and density, followed by `viscosity` and
//!   `conductivity`. A flash error is hashed as a fixed NaN, so the *set* of
//!   failing points is part of the fingerprint.
//! - **A 200-step `OPCPFluidArray` (`rhoPimpleFoam`) run.** It reuses the setup
//!   of the crate's `inlet_outlet_bcs_drive_gas_flow_and_outlet_pressure_settles`
//!   test: Nitrogen, 10 cells, 1 m, `dt = 2e-4 s`, PISO-2, an inlet velocity
//!   of 0.5 m/s and an outlet held at 1 bar. ~~It runs once in
//!   `SolverMode::Pimple`, once in `SolverMode::HybridAllMach` at the default
//!   Mach-blend window, and once with the Mach window and density taper forced
//!   open (`n2arr_knp`).~~ **Since 2026-10-16 it runs once (`n2arr_pimple`)**:
//!   the KNP hybrid was retired (gh:#914, decision D7), and the
//!   `n2arr_hybrid_*` and `n2arr_knp_*` runs and their 32 goldens went with
//!   it. The `n2arr_pimple` goldens did not move, which is the check that only
//!   the hybrid was removed (`verification_and_validation/determinism_golden_moves.md`).
//!   The run hashes `p`, `he`, `rho` and `U` after steps 1, 10, 50 and 200.
//!   ~~The default-window hybrid run is bit-identical to Pimple (Ma ≈ 1.4e-3),
//!   so only `n2arr_knp` exercises the KNP flux.~~ The sweeps hash
//!   `state_pt` failures as NaN; there are 2 for Water and 0 for Nitrogen on
//!   this grid.
//!
//! # The goldens are PLATFORM-SPECIFIC (and unchanged by stage S3)
//!
//! As for Parts A and B: `GOLDEN` holds **x86_64-unknown-linux-gnu, release,
//! 2026-10-16** hashes, ~~before any coolprop call site moves to petir~~.
//! **UPDATED 2026-10-16 (stage S3, gh:#903):** the HEM hot path (`eos.rs`,
//! `transport.rs`, `flash.rs`, `vle.rs`, `ancillaries.rs`, `props.rs`) now
//! calls petir `RealMath` (71 `r_exp`, 15 `r_ln`, 131 `r_powf`, 83 `r_powi`,
//! 1 `r_sin`, 1 `r_atan`), gated by `tests/no_platform_libm_on_hot_path.rs`.
//! **All 68 goldens (36 since the 2026-10-16 hybrid removal) were re-run after
//! the migration and none moved**, so the
//! table was not regenerated. The record, including why no bit moved, is
//! `verification_and_validation/determinism_golden_moves.md`. They are
//! asserted only on x86_64 Linux. Every other target prints its hashes and
//! passes. Regenerate with `DETERMINISM_PRINT=1`, and record every legitimate
//! move (old, new, cause) in a `verification_and_validation/` note.
//! `DETERMINISM_DUMP=<sub-hash name>` prints every value of one routine.
//!
//! ```bash
//! cargo test --release -p outram-park-fork-coolprop --test cross_platform_determinism -- --nocapture
//! cargo test --release --target wasm32-wasip1 -p outram-park-fork-coolprop --test cross_platform_determinism --no-run
//! ```
//!
//! # Negative control
//!
//! The audit's prediction for Part C is that the sweeps **differ** between
//! linux-gnu and wasm, because coolprop calls raw `std` `exp`/`ln`/`powf`
//! (audit §2a). That prediction was written down, before the run, in the
//! steam-tables file.
//!
//! **Result (2026-10-16): the prediction MISSED. All 68 sub-hashes are
//! bit-identical** between x86_64-linux (glibc 2.39) and wasm32-wasip1
//! (Node 22 WASI). The steam-tables `std_libm` probe shows why: `exp`, `ln`
//! and `powf` agree on all 500 samples on this pair, and coolprop's hot path
//! is made of exactly those. Only `sin`, `cbrt` and `atan` differ. So on
//! linux-gnu vs wasm this file is a regression pin, **not yet a cross-platform
//! test**: it has no discriminating power here. Windows MSVC and macOS are the
//! discriminating targets, and neither could be run in this container. The
//! 1-ulp mutation test below shows that the hash itself does move.
//!
//! **Re-run after S3 (2026-10-16, same pair, same runner).** No native-vs-wasm
//! prediction was written for this re-run. **Result: all 68 agree.** On this
//! pair that adds no new evidence, for the reason above; the discriminating
//! targets (Windows MSVC, macOS) are still not run.
//!
//! The wasm run was made from a nested git worktree, where Cargo concatenates
//! the two `.cargo/config.toml` `runner` arrays and the runner fails. It was
//! therefore built with `--no-run` and run with
//! `node --no-warnings scripts/wasi-run.mjs <wasm> --nocapture` from the crate
//! directory.

use petir::mathf::RealMath;
use outram_park_fork_coolprop::{conductivity, state_ph, state_pt, viscosity, Fluid, OPCPFluidArray};

use uom::si::area::square_meter;
use uom::si::available_energy::joule_per_kilogram;
use uom::si::f64::{
    Area, AvailableEnergy, Length, Pressure, ThermodynamicTemperature, Time, Velocity,
};
use uom::si::length::meter;
use uom::si::pressure::pascal;
use uom::si::thermodynamic_temperature::kelvin;
use uom::si::time::second;
use uom::si::velocity::meter_per_second;

/// FNV-1a 64-bit over the little-endian bytes of each value's bit pattern.
struct Fnv {
    h: u64,
    n: usize,
    dump: bool,
}

impl Fnv {
    fn new(name: &str) -> Self {
        let dump = std::env::var("DETERMINISM_DUMP").map(|v| v == name).unwrap_or(false);
        Fnv { h: 0xcbf2_9ce4_8422_2325, n: 0, dump }
    }
    fn push(&mut self, x: f64) {
        if self.dump {
            println!("  [{:6}] {:#018x} {:e}", self.n, x.to_bits(), x);
        }
        for b in x.to_bits().to_le_bytes() {
            self.h ^= u64::from(b);
            self.h = self.h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.n += 1;
    }
}

/// Native golden hashes, `(sub-hash name, value count, hash)`.
/// **2026-12-18 (gh:#1362):** `n2arr_pimple_*` regenerated (13 of 16; `p_1`, `rho_1`, `U_1`
/// unchanged): `outram-foam-basic-lib`'s
/// `gauss_seidel` became upstream's smoothSolver/GaussSeidel (`psii /= diag`); worst
/// 3.7e-15 relative on p, he, rho after 200 steps (rounding). Recorded in
/// `verification_and_validation/determinism_golden_moves.md`.
/// x86_64-unknown-linux-gnu, release, 2026-10-16. Recorded pre-migration and
/// re-measured unchanged after stage S3 (see the module docs).
const GOLDEN: &[(&str, usize, u64)] = &[
    // GOLDEN-TABLE-START
    // Moved 2026-11-16 (gh:#1607): all 16 `n2arr_pimple_*`; the array now runs on
    // outram-foam-basic-lib's upstream-order operators (gh:#1489) instead of a
    // pre-#1489 copy. Round-off throughout (<= 4e-15 in p after 200 steps); see
    // verification_and_validation/determinism_golden_moves.md.
    // Moved 2026-11-13 (gh:#1349, see verification_and_validation/determinism_golden_moves.md):
    // the (p,T) flash now returns the stable root. Old values are recorded there.
    ("water_rho", 576, 0x2de937f8790d710f),
    ("water_h", 576, 0xab533980a99a3fda),
    ("water_s", 576, 0x21c709fe15ebef7c),
    ("water_cp", 576, 0xc5ffcdead2b06f53),
    ("water_cv", 576, 0x3045d60112ec1f19),
    ("water_w", 576, 0x5ee2a302f6a1859c),
    ("water_ph_T", 576, 0x18c000295ee0ce8f),
    ("water_ph_rho", 576, 0x52ce3f4783b91511),
    ("water_mu", 576, 0x1d4a89dc69b3cd9f),
    ("water_lambda", 576, 0x22e98ce7194cc716),
    ("n2_rho", 576, 0x481d4fb0073282e7),
    ("n2_h", 576, 0xe8d8c748b265d0b3),
    ("n2_s", 576, 0xb5e50825b228b9f9),
    ("n2_cp", 576, 0x1d8b220ebe7a5af2),
    ("n2_cv", 576, 0x20d219003ad16b82),
    ("n2_w", 576, 0xc0076ee751bcaece),
    ("n2_ph_T", 576, 0xe0e905eaa751439a),
    ("n2_ph_rho", 576, 0x7f2368e5d71930d4),
    ("n2_mu", 576, 0xed714122666e0ff9),
    ("n2_lambda", 576, 0x04250425065a4e64),
    ("n2arr_pimple_p_1", 10, 0x7c50d8200128cc80),
    ("n2arr_pimple_he_1", 10, 0x584d257c77e2a429),
    ("n2arr_pimple_rho_1", 10, 0x55b0f68131619c9e),
    ("n2arr_pimple_U_1", 30, 0x252ede2f3e3d5ebe),
    ("n2arr_pimple_p_10", 10, 0xdca0b49b045e37b9),
    ("n2arr_pimple_he_10", 10, 0x565b3623787fbbc9),
    ("n2arr_pimple_rho_10", 10, 0xdb93add14d2e8796),
    ("n2arr_pimple_U_10", 30, 0xa49bff4720ae96e4),
    ("n2arr_pimple_p_50", 10, 0xfd2891936b0baa4d),
    ("n2arr_pimple_he_50", 10, 0xd1383db63161e6cc),
    ("n2arr_pimple_rho_50", 10, 0xb5fe131b258db09c),
    ("n2arr_pimple_U_50", 30, 0xae1afe8dcc49dc21),
    ("n2arr_pimple_p_200", 10, 0xed308b4a199916f4),
    ("n2arr_pimple_he_200", 10, 0xd2c4b219d2efa3f3),
    ("n2arr_pimple_rho_200", 10, 0x1796e2c49f113d47),
    ("n2arr_pimple_U_200", 30, 0x26bd81e44d0d0877),
    // GOLDEN-TABLE-END
];

fn report(results: &[(String, usize, u64)]) {
    let print = std::env::var("DETERMINISM_PRINT").is_ok();
    let native = cfg!(all(target_arch = "x86_64", target_os = "linux"));
    for (name, n, h) in results {
        if print || !native {
            println!("    (\"{name}\", {n}, {h:#018x}),");
        }
    }
    if !native {
        println!("(not x86_64-linux: hashes printed, not asserted -- see module docs)");
        return;
    }
    let mut mismatches = Vec::new();
    for (name, n, h) in results {
        match GOLDEN.iter().find(|(g, _, _)| g == name) {
            Some((_, gn, gh)) if gn == n && gh == h => {}
            Some((_, gn, gh)) => {
                mismatches.push(format!("{name}: golden ({gn}, {gh:#018x}) vs now ({n}, {h:#018x})"))
            }
            None => mismatches.push(format!("{name}: no golden recorded")),
        }
    }
    assert!(
        mismatches.is_empty(),
        "determinism goldens moved on x86_64-linux:\n  {}\nIf the move is intended, \
         regenerate with DETERMINISM_PRINT=1 and record the cause.",
        mismatches.join("\n  ")
    );
}

// ─────────────────────────────────────────────────────────────────────────────
//  Property sweeps
// ─────────────────────────────────────────────────────────────────────────────

const NT: usize = 24;
const NPR: usize = 24;

/// `(t_lo, t_hi, p_lo, p_hi)` per fluid, in K and Pa.
fn ranges(fluid: Fluid) -> (f64, f64, f64, f64) {
    match fluid {
        Fluid::Water => (280.0, 1000.0, 1.0e4, 5.0e7),
        _ => (80.0, 1000.0, 1.0e4, 5.0e7),
    }
}

fn fluid_sweep(fluid: Fluid, tag: &str) -> Vec<(String, usize, u64)> {
    let names = ["rho", "h", "s", "cp", "cv", "w", "ph_T", "ph_rho", "mu", "lambda"];
    let mut hs: Vec<Fnv> = names.iter().map(|n| Fnv::new(&format!("{tag}_{n}"))).collect();
    let (t_lo, t_hi, p_lo, p_hi) = ranges(fluid);
    let (lp0, lp1) = (p_lo.r_ln(), p_hi.r_ln());
    for i in 0..NT {
        let t = t_lo + (t_hi - t_lo) * i as f64 / (NT - 1) as f64;
        for j in 0..NPR {
            let p = (lp0 + (lp1 - lp0) * j as f64 / (NPR - 1) as f64).r_exp();
            match state_pt(fluid, t, p) {
                Ok(s) => {
                    for (k, v) in [s.density, s.enthalpy, s.entropy, s.cp, s.cv, s.speed_of_sound]
                        .into_iter()
                        .enumerate()
                    {
                        hs[k].push(v);
                    }
                    match state_ph(fluid, p, s.enthalpy) {
                        Ok(b) => {
                            hs[6].push(b.temperature);
                            hs[7].push(b.density);
                        }
                        Err(_) => {
                            hs[6].push(f64::NAN);
                            hs[7].push(f64::NAN);
                        }
                    }
                    hs[8].push(viscosity(fluid, t, s.density).unwrap_or(f64::NAN));
                    hs[9].push(conductivity(fluid, t, s.density).unwrap_or(f64::NAN));
                }
                Err(_) => {
                    for h in hs.iter_mut() {
                        h.push(f64::NAN);
                    }
                }
            }
        }
    }
    names.iter().zip(hs).map(|(n, h)| (format!("{tag}_{n}"), h.n, h.h)).collect()
}

#[test]
fn part_c_water_and_nitrogen_property_sweeps() {
    let mut r = fluid_sweep(Fluid::Water, "water");
    r.extend(fluid_sweep(Fluid::Nitrogen, "n2"));
    report(&r);
}

// ─────────────────────────────────────────────────────────────────────────────
//  200-step rhoPimpleFoam array
// ─────────────────────────────────────────────────────────────────────────────

fn array_slice(tag: &str) -> Vec<(String, usize, u64)> {
    let n = 10;
    let mut arr = OPCPFluidArray::new(
        Fluid::Nitrogen,
        Length::new::<meter>(1.0),
        Area::new::<square_meter>(1.0e-4),
        n as i64,
        Time::new::<second>(2.0e-4),
    )
    .expect("valid 1-D geometry");
    arr.set_piso_algorithm(2);
    let p_out = Pressure::new::<pascal>(1.0e5);
    for c in 0..n {
        arr.p.internal[c] = p_out.get::<pascal>();
    }
    arr.set_temperature_vector(vec![ThermodynamicTemperature::new::<kelvin>(300.0); n]).unwrap();
    let inlet = state_pt(Fluid::Nitrogen, 300.0, 1.0e5).expect("N2 at 300 K, 1 bar is single phase");
    arr.set_inlet_velocity(Velocity::new::<meter_per_second>(0.5));
    arr.set_inlet_enthalpy(AvailableEnergy::new::<joule_per_kilogram>(inlet.enthalpy));
    arr.set_outlet_pressure(p_out);

    let mut out = Vec::new();
    for step in 1..=200 {
        arr.step();
        if [1, 10, 50, 200].contains(&step) {
            let mut hp = Fnv::new(&format!("{tag}_p_{step}"));
            let mut hh = Fnv::new(&format!("{tag}_he_{step}"));
            let mut hr = Fnv::new(&format!("{tag}_rho_{step}"));
            let mut hu = Fnv::new(&format!("{tag}_U_{step}"));
            for c in 0..n {
                hp.push(arr.p.internal[c]);
                hh.push(arr.he.internal[c]);
                hr.push(arr.rho.internal[c]);
                let u = arr.u.internal[c];
                hu.push(u.x);
                hu.push(u.y);
                hu.push(u.z);
            }
            for (k, h) in [("p", hp), ("he", hh), ("rho", hr), ("U", hu)] {
                out.push((format!("{tag}_{k}_{step}"), h.n, h.h));
            }
        }
    }
    out
}

#[test]
fn part_c_rho_pimple_200_steps_pimple() {
    report(&array_slice("n2arr_pimple"));
}

// ~~`part_c_rho_pimple_200_steps_hybrid_knp` and `part_c_rho_pimple_200_steps_knp_forced`~~
// removed 2026-10-16 with the KNP hybrid (module docs).

/// Mutation half of the negative control: a 1-ulp input change moves the hash.
#[test]
fn one_ulp_input_perturbation_moves_the_hash() {
    let a = state_pt(Fluid::Water, 500.0, 1.0e7).unwrap().density;
    let b = state_pt(Fluid::Water, f64::from_bits(500.0_f64.to_bits() + 1), 1.0e7).unwrap().density;
    assert_ne!(a.to_bits(), b.to_bits(), "1-ulp T did not move rho");
    let (mut ha, mut hb) = (Fnv::new(""), Fnv::new(""));
    ha.push(a);
    hb.push(b);
    assert_ne!(ha.h, hb.h);
}
