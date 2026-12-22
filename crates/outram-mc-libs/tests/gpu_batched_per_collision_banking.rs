//! gh:#1513: the GPU batched-flight driver ([`run_keff_gpu_batched`], host-side
//! collision `collide_batched` in `physics/keff.rs`) banks fission sites PER
//! COLLISION by default, as OpenMC `sample_neutron_reaction` ->
//! `create_fission_sites` (`src/physics.cpp:119-123, 172-189`, `8f79d9d0`) and
//! the CPU drivers do. ~~The legacy bank-at-fission order stays reachable under
//! `OUTRAM_MC_LEGACY_FISSION_BANKING=1`~~ **CHANGED 2026-12-22 (gh:#2150):**
//! the at-fission order is deleted from the CPU drivers, its replacement being
//! bit-identical to OpenMC on the bank tests.
//!
//! # Methodology
//! Godiva (bare HEU sphere, R = 8.7407 cm, LOW-tier `from_core` U-234/235/238 at
//! the ICSBEP atom densities), `n_particles = 2000`, 10 inactive + 50 active
//! generations, seed 12345, through [`run_keff_gpu_batched`] (flight in WGSL on
//! the adapter `gpu::probe` returns; collision on the CPU in f64). On Mesa
//! llvmpipe the result is pinned bit for bit (`k_mean`, `k_std`, a fold of
//! every `k_gen`); the f32 flight is adapter-specific, so elsewhere it is only
//! printed.
//!
//! # Results
//! 2026-11-13, rustc 1.99.1 release, Mesa llvmpipe (LLVM 20.1.2), Intel Xeon
//! @ 2.80 GHz, 4 logical cores: k = 1.00987 +/- 0.00374. Against the
//! at-fission order it then replaced (1.00974 +/- 0.00445): +12 pcm,
//! +0.02 sigma.

#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

use outram_mc_libs::material::material::{Material, NuclideComponent};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::keff::{KeffResult, KeffSettings};

const RADIUS: f64 = 8.7407;

/// Per-collision default on develop `87473ff8a` (and `e1aa4acf9`), llvmpipe.
const NEW: (u64, u64, u64) = (0x3ff0_286a_f67e_6426, 0x3f6e_9d25_32aa_4b55, 0x23a8_ef27_f6ac_2e0d);

fn godiva() -> (Material, Vec<Nuclide>) {
    let nuclides = vec![
        Nuclide::from_core("U234").unwrap(),
        Nuclide::from_core("U235").unwrap(),
        Nuclide::from_core("U238").unwrap(),
    ];
    let material = Material {
        id: 1,
        name: "Godiva".into(),
        temperature_kelvin: 293.6,
        components: vec![
            NuclideComponent { nuclide_idx: 0, atom_density: 4.9184e-4 },
            NuclideComponent { nuclide_idx: 1, atom_density: 4.4994e-2 },
            NuclideComponent { nuclide_idx: 2, atom_density: 2.4984e-3 },
        ],
    };
    (material, nuclides)
}

fn settings() -> KeffSettings {
    KeffSettings { n_particles: 2000, n_inactive: 10, n_active: 50, seed: 12345, ..KeffSettings::default() }
}

/// `(k_mean, k_std, fold of every k_gen)` as bits; the fold is order-sensitive.
fn fingerprint(r: &KeffResult) -> (u64, u64, u64) {
    let fold = r
        .k_by_generation
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, k| (h ^ k.to_bits()).wrapping_mul(0x0100_0000_01b3));
    (r.k_mean.to_bits(), r.k_std.to_bits(), fold)
}

#[cfg(not(target_os = "android"))]
#[test]
fn batched_driver_banks_per_collision() {
    use outram_mc_libs::physics::keff::run_keff_gpu_batched;

    let Some(ctx) = outram_mc_libs::gpu::shared_probe() else {
        eprintln!("SKIP batched_driver_banks_per_collision: no GPU adapter");
        return;
    };
    let adapter = ctx.info.name.clone();
    let (material, nuclides) = godiva();
    let r = run_keff_gpu_batched(&ctx, RADIUS, &material, &nuclides, &settings());
    let f = fingerprint(&r);
    println!(
        "adapter: {adapter}; k = {:.5} +/- {:.5}  bits ({:#018x}, {:#018x}, {:#018x})",
        r.k_mean, r.k_std, f.0, f.1, f.2
    );
    if adapter.contains("llvmpipe") {
        assert_eq!(f, NEW, "pin");
    } else {
        eprintln!("bit pins recorded on llvmpipe only");
    }
}
