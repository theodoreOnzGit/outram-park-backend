//! **Bit-identity gate for moving outram-mc's generic statistics into RAFFLES**
//! (GitHub issue #500, 2026-10-02).
//!
//! # Methodology
//!
//! The move relocates pure arithmetic — the sample mean and standard error of
//! the active-generation eigenvalues (four former copies, in `physics::keff`,
//! `physics::transport_csg`, `physics::physics_mg` and
//! `pebble_beds::keff_delta`), Shannon entropy over mesh counts, seed pooling,
//! the trigger's running-sum statistics, tally error propagation, and the
//! generic samplers (`uniform`, `sample_normal`, `sample_exp`). None of it may
//! change a single bit of any result.
//!
//! Each case below runs a fixed-seed calculation through the ordinary public
//! API and folds every output `f64` (`to_bits`) into a 64-bit FNV-1a
//! fingerprint, which is pinned. The pinned values were printed by THIS FILE
//! on the commit before the move (`STATS_FP_PRINT=1 cargo test --release -p
//! outram-mc-libs --test stats_move_fingerprints -- --nocapture`), then the
//! move was made and the file re-run unchanged. A fingerprint is a hash, so a
//! mismatch says only that something moved; rerun with `STATS_FP_PRINT=1` and
//! diff the printed bits to see what.
//!
//! **Re-pinned 2026-12-29 (gh:#2234)**, cause found by bisect: windowed
//! multipole follows OpenMC's arithmetic (`ea5398b11`, `6b09ba91d`, gh:#2201).
//! `godiva_csg_entropy_trigger` `0x962eeb37d82c7b99` -> `0x4837a9843e7af1c8`,
//! `fhr_explicit_triso_delta` `0xe186e24459260ba4` -> `0x6a11cd23f13c4cea`,
//! `csg_nested_lattice_keff` `0xfac75bd9801a38eb` -> `0x572c0c9dc596aa09`.
//!
//! | case | exercises |
//! |---|---|
//! | Godiva, `run_keff` | `keff.rs` mean/stderr |
//! | Godiva, `outrammc::Model::run` + entropy mesh + k trigger | `transport_csg.rs` mean/stderr, Shannon entropy, trigger statistics |
//! | two-group MG sphere, `run_keff_mg` | `physics_mg.rs` mean/stderr |
//! | FHR explicit-TRISO pebble (`examples/fhr_pebble_quickstart.rs`), `run_keff_delta_in` | `keff_delta.rs` mean/stderr, a TRISO delta-tracking case |
//! | pure statistics on fixed data | `pooled`, `bin_uncertainty`, `predict_batches`, `DerivedTally`, samplers |
//!
//! # Results
//!
//! Measured 2026-10-02 on the commit before the move (outram-mc-libs with the
//! LCG already in PETIR), single host (x86_64 Linux, glibc):
//!
//! | case | fingerprint | k (bits) |
//! |---|---|---|
//! | `godiva_run_keff` | ~~`0xe78387f55e2fa2fd`~~ **`0xb525169aa6d32f38`, re-pinned 2026-10-05 (#527)** | ~~`0x3ff00f0eaccb9f03 +/- 0x3f737285e6855dbd`~~ `0x3ff02b99706b5644 +/- 0x3f75eea63987d4a7` |
//! | `godiva_csg_entropy_trigger` (trigger stopped at 33 of 40 generations; 33 entropy values) | `0x0f90e5295c6cbcae` | `0x3ff067ac7ac2dc28 +/- 0x3f83ff11d76e40a5` |
//! | `mg_sphere` | `0xcafa58c94439199d` | `0x3fe5281b4e81b4e6 +/- 0x3f7a2fd2977f13b2` |
//! | `fhr_explicit_triso_delta` | ~~`0x86e84b60e8278ec3`~~ **`0x235271e5059e6adf` (host B), re-pinned 2026-10-05 on top of #589 (#578)** | ~~`0x3fface4d94cf76ff +/- 0x3f833745b17635e5`~~ `0x3ff8831d4ac636a2 +/- 0x3f863a2cdc785702` |
//! | `pure_statistics` | `0xf67085fed4325815` | — |
//! | `shannon_entropy` | `0x5c785611104f059b` | `H = 0x4012bef1a747a582` |
//!
//! After the move: identical, all six.
//!
//! **Re-pinned 2026-10-05, `godiva_run_keff` only (GitHub #527).** The
//! bare-sphere initial source now draws the flight direction independently
//! of the position's direction (it had aimed every first-generation neutron
//! radially outward). That adds one isotropic draw per source site, so the
//! whole random stream shifts: `k` went 1.00368 ± 0.00475 → 1.01064 ±
//! 0.00535 at these settings (1500 × [20 + 40], embedded LOW-tier data), a
//! +696 pcm move at 1.0 σ of the combined single-run σ, as a reshuffled stream
//! should give. The pooled check that the active `k` did not move is in
//! `examples/godiva_keff_ensemble.rs` (2026-10-05, #527). The other pins do
//! not go through that source and did not move with this change.
//!
//! **Added 2026-10-02 for GitHub issue #486** (CSG description, navigation
//! kernel and tally-mesh description move to `outram-blender`), pinned on
//! `40b6ba9fca` before that move:
//!
//! | case | fingerprint | detail |
//! |---|---|---|
//! | `csg_nested_lattice_navigation` | `0xa10fb6daad87f539` | 3104 of 4000 random points located; 17220 flight events with `cross_surface_in_frame` |
//! | `csg_nested_lattice_keff` | `0x509ddd7ff08feef7` (host A); **`0xa9f3504144099ed2` (host B), added 2026-10-05 (#578)** | host A `k = 0x3ffb9180edbe43e9 +/- 0x3f8b269ad03f0271`; host B `k = 0x3ffb4f3f5b277128 +/- 0x3f91395450009c13` |
//! | `tally_meshes` | `0x574737c051c52969` | four meshes: bins, volumes, surface crossings |
//!
//! **Platform caveat.** `sample_normal` calls the platform `cos` unless the
//! `deterministic-math` feature is on, and the transport drivers call the
//! platform `cos`/`sin` too, so a different libm (macOS, Windows) can give
//! different bits. These pins are a same-host before/after gate; if they fail
//! on another platform with no code change, re-pin there rather than read it
//! as a regression.
//!
//! **Two hosts disagree on the thermal cases (GitHub #578, 2026-10-05).** On
//! an Intel Xeon @ 2.10 GHz (Ubuntu glibc 2.39, AVX-512/FMA; "host B") two
//! cases have never reproduced the pins printed on the maintainer's desktop
//! ("host A", where every pin above was printed):
//!
//! - `csg_nested_lattice_keff` gives `k = 1.70685 +/- 0.01682` against host
//!   A's `1.72302 +/- 0.01326` (-1618 pcm, 0.76 combined sigma).
//! - `fhr_explicit_triso_delta` gives `k = 1.68081 +/- 0.00802` against
//!   `1.67537 +/- 0.00938` (+545 pcm, 0.44 combined sigma).
//!
//! **No commit moved them.** `git bisect run` on host B from `40b6ba9fca` to
//! `848f83f12` (7 steps, one skipped) returned `c2b5000db`, the commit that
//! *added* the CSG case, as "first bad": host B's `k` bits are identical at
//! `c2b5000db`, `3a91e12f1`, `185a67c63`, `ca0e50e23`, `7bd019715`,
//! `eb5ee78b6`, `499c7b287`, `848f83f12` and `1e9ee8b25`. The FHR case gives
//! host B's bits at `785fcd1ce` (the commit that pinned it), `40b6ba9fca`,
//! `848f83f12` and `1e9ee8b25` (after #585, which does not touch
//! `Majorant::from_materials`).
//!
//! **The cause is the platform libm.** Same binary, same host, with glibc's
//! FMA/AVX2 libm variants masked (`GLIBC_TUNABLES=glibc.cpu.hwcaps=-FMA`) gives
//! a third pair of values (CSG `k = 1.72991 +/- 0.01128`, FHR `1.69594 +/-
//! 0.00968`), and also moves `csg_nested_lattice_navigation` and
//! `pure_statistics`; with `-AVX512F` alone nothing changes. The libm calls
//! that are still platform-routed (`cos`, `sin`, `atan2` through `mathf`, and
//! direct `f64::exp`/`cos` calls such as the WMP Faddeeva evaluation in
//! `njoy-outram-park-fork`) differ in the last ulp between glibc builds and
//! CPU-dispatched variants, and a Monte Carlo history amplifies one ulp into
//! a different random walk. Which call first diverges between host A and
//! host B was not isolated; these two are the only continuous-energy cases
//! moderated at 900 K, so most of their collisions are thermal, a regime the
//! fast Godiva cases barely visit. All three `k` values agree with each other
//! within their sigmas.
//!
//! ~~So `csg_nested_lattice_keff` now accepts each named host's pin
//! (`check_hosts`); a third host adds its own line rather than replacing
//! one.~~ **SUPERSEDED 2026-10-20 (gh:#985):** see the re-pin below;
//! `check_hosts` is gone and every case has one pin.
//!
//! **`fhr_explicit_triso_delta` re-pinned 2026-10-05 on top of `b208cecc7`
//! (#589), for two causes.** (1) The host dependence above. (2) #589 made
//! `Majorant::from_materials` add every nuclide's breakpoints: this case's
//! 150-point log-grid majorant was 97x under `Sigma_t` at 20.9 eV in the
//! kernel (#589's audit), and `classify_collision` clamps `p_real` at 1, so
//! the old run under-collided in the U-238 resonances. On host B, `k` went
//! 1.68081 +/- 0.00802 -> **1.53201 +/- 0.01085** (-14880 pcm, 11 combined
//! sigma), the sign #589 predicted. Swapping in the ablation
//! `from_materials_without_breakpoints` gave back host B's pre-#589 bits
//! exactly (`k = 0x3ffae49b6a9aea9d`; that ablation was removed 2026-11-26 (gh:#1819),
//! so the swap needs a build at `625e964655` or earlier), so #589 is the only mover on top of
//! the libm difference. #585 (`Majorant::bounding`) did not move it: the bits
//! were unchanged from `785fcd1ce` to `1e9ee8b25`. Host A's pre-#589 pin is
//! superseded; ~~its post-#589 value has not been measured; host A adds its
//! own line to the list~~ **its post-#589 pin was added 2026-10-07 (#784):
//! `0x1fb06c36a096d760`, `k = 1.52292 +/- 0.01056`, the same bits at
//! `8df5cde5f` and with #784's tracking observers.**

//!
//! # Re-pinned once, 2026-10-20: every transcendental on PETIR (gh:#985)
//!
//! gh:#985 routed every `exp`/`ln`/`powf`/trig call in the workspace through
//! `petir::mathf::RealMath` (ARM optimized-routines ports for exp/ln/powf,
//! `libm` for the rest), including `njoy-outram-park-fork`'s WMP evaluation
//! and `raffles`' `sample_normal`. That is a ROUTING change, not a physics
//! change: the platform libm is no longer called, so the bits are meant to
//! be the same on every host and the host lists of #578 are retired.
//! Measured on host A (i9-13900K, Arch, glibc 2.44), release, on the gh:#985 branch
//! merged with develop `8ad7795d6`:
//!
//! | case | old pin(s) | new pin | k |
//! |---|---|---|---|
//! | `fhr_explicit_triso_delta` | host B `0x235271e5059e6adf`, host A `0x1fb06c36a096d760` | `0x1d7c42860b929df3` | 1.52292 +/- 0.01056 (host A) -> **1.52541 +/- 0.00847** |
//! | `csg_nested_lattice_keff` | host A `0x509ddd7ff08feef7`, host B `0xa9f3504144099ed2` | `0x9a0a134b77cc8def` | 1.72302 +/- 0.01326 (host A) -> **1.73360 +/- 0.01313** |
//! | `csg_nested_lattice_navigation` | `0xa10fb6daad87f539` | `0x713ceb92878a0977` | 3104 of 4000 located, 17220 events (unchanged counts) |
//! | `pure_statistics` | `0xf67085fed4325815` | `0x758b0a252eb4c876` | — (`sample_normal`'s cos) |
//! | `godiva_run_keff`, `godiva_csg_entropy_trigger`, `mg_sphere`, `shannon_entropy`, `tally_meshes` | unchanged | unchanged | unchanged |
//!
//! Both `k` moves are inside one combined sigma (+249 pcm, 0.18 sigma;
//! +1058 pcm, 0.57 sigma), as a reshuffled random stream should give.
//! **Not yet measured:** whether a second host reproduces these bits. That is
//! the point of the change; if one does not, the cause is a remaining
//! platform call, to be found and routed, not a host line to add.

//! # Re-pinned 2026-11-11 (latest): OpenMC `scatter()` reaction order and single-cutoff level pick (gh:#1386, #1444 a, b)
//!
//! Cause: `physics::scatter::ReactionOrder::OpenMc` is the CSG collision default.
//! Control: `OUTRAM_MC_LEGACY_REACTION_ORDER=1` reproduces both previous pins
//! (2 passed, 2026-11-11). sigma = quadrature of the two standard errors.
//!
//! | case | old pin -> new pin | old k | new k | sigma |
//! |---|---|---|---|---|
//! | `godiva_csg_entropy_trigger` | `0xbe7e011c738c0da1` -> `0xf767ab315e51ecef` | 0.97710 +/- 0.00960 (13 gens) | 0.99831 +/- 0.00966 (39 gens) | 1.56 |
//! | `csg_nested_lattice_keff` | `0xab5ac3e0eb072bf8` -> `0xc79b620923731abe` | 1.72835 +/- 0.01486 | 1.71604 +/- 0.01213 | 0.64 |
//! | `godiva_run_keff` (sphere driver, wired) | `0x60ece10b8fc3777e` -> `0x37740397665ba80b` | 1.01140 +/- 0.00568 | 1.01485 +/- 0.00533 | 0.44 |
//! | `fhr_explicit_triso_delta` (sphere driver, wired) | `0x173834441cc42ed4` -> `0x127cc36551eda56c` | 1.52732 +/- 0.00833 | 1.53753 +/- 0.00859 | 0.85 |
//!
//! None exceeds 3 sigma: re-pinned, not a finding. Legacy control for the sphere
//! rows: `OUTRAM_MC_LEGACY_REACTION_ORDER=1` reproduces `godiva_run_keff`,
//! `fhr_explicit_triso_delta` and the three `keff_delta_*` pins (2 + 3 passed).
//!
//! # Re-pinned 2026-11-11 (later): OpenMC-faithful collision kernels are the transport default (gh:#1386, #1444, #1456)
//!
//! `physics::scatter::ScatterKernels::OpenMc` (level inelastic, CM-to-lab,
//! `rotate_angle`, `elastic_scatter` + `sample_target_velocity`, OpenMC's two-draw
//! reaction ladder) replaced the older kernels in transport (maintainer decision
//! 2026-11-11); the old ones remain as `ScatterKernels::Legacy`. **Control:** with
//! `OUTRAM_MC_LEGACY_SCATTER_KERNELS=1` every pin of this file reproduces its
//! previous value exactly, so only the kernels moved them. Unmoved: `mg_sphere`,
//! `pure_statistics`, `shannon_entropy`, `tally_meshes`,
//! `csg_nested_lattice_navigation` (no collision kernel). Measured on this machine
//! (Intel Xeon, 4 vCPU shared, rustc 1.99.1, release); sigma = difference over the
//! quadrature of the two printed standard errors:
//!
//! | case | old fingerprint -> new | old k | new k | sigma |
//! |---|---|---|---|---|
//! | `godiva_run_keff` | `0xb525169aa6d32f38` -> `0x60ece10b8fc3777e` | 1.01064 +/- 0.00535 | 1.01140 +/- 0.00568 | +0.10 (+75 pcm) |
//! | `fhr_explicit_triso_delta` | `0x1d7c42860b929df3` -> `0x173834441cc42ed4` | 1.52541 +/- 0.00847 | 1.52732 +/- 0.00833 | +0.16 (+191 pcm) |
//! | `csg_nested_lattice_keff` | `0x20e5b4eeeede18f1` -> `0xab5ac3e0eb072bf8` | 1.72835 +/- 0.01486 | 1.69980 +/- 0.01402 | -1.40 (-2855 pcm) |
//! | `godiva_csg_entropy_trigger` | `0x0f90e5295c6cbcae` -> `0xbe7e011c738c0da1` | 1.02531 +/- 0.00976 (33 gens) | 0.97710 +/- 0.00960 (13 gens) | -3.52 (-4821 pcm), 3-generation error, resolved below |
//!
//! **`godiva_csg_entropy_trigger` exceeded 3 sigma; RESOLVED 2026-11-11 (gh:#1457).**
//! The case stops on a k trigger: old stop 33 generations (23 active), new stop 13
//! (3 active), so the printed standard error came from three values. ~~What was NOT
//! done: a paired run without the trigger under both kernel sets.~~ **Done:**
//! `tests/godiva_csg_kernel_sets_paired.rs` runs the same model with no trigger,
//! 100 active generations, 3 seeds, both kernel sets: d = +113, +264, +297 pcm
//! (+0.19, +0.44, +0.58 sigma), mean +225 pcm = +0.69 sigma. The -3.5 sigma was
//! the 3-generation standard error. The pin below stays (it pins bits, and the
//! bits are the OpenMC-kernel ones); it is not evidence of a physics shift.
//!
//! # Re-pinned 2026-11-11: surface and lattice distances follow OpenMC `8f79d9d0` (gh:#1442, #1443, #701, #1386)
//!
//! The surface `distance` routines and `RectLattice::distance` are now
//! line-by-line ports of OpenMC's (bit-identical to a compiled OpenMC in
//! `surface_distance_vs_openmc_code_to_code.rs` and
//! `lattice_distance_vs_openmc_code_to_code.rs`); the old ones differed in the
//! last bits (cylinder `a = u^2 + v^2` against `1 - u_axis^2`) and in the
//! coincidence band. A re-measurement, not a tuning: the new bits are the
//! upstream-faithful ones. Intel Xeon (4 vCPU, shared), rustc 1.99.1, release.
//!
//! | case | old pin | new pin | detail |
//! |---|---|---|---|
//! | `csg_nested_lattice_navigation` | `0x713ceb92878a0977` | `0x8c30242091a4ade8` | counts unchanged (3104 of 4000 located, 17220 events); the hash includes `s.distance` of every surface |
//! | `csg_nested_lattice_keff` | `0x9a0a134b77cc8def` | `0x8931164ebf355c38` | k 1.73360 +/- 0.01313 -> **1.72559 +/- 0.01517** (-801 pcm, 0.4 combined sigma) |
//! | `godiva_run_keff`, `godiva_csg_entropy_trigger`, `mg_sphere`, `shannon_entropy`, `tally_meshes`, `pure_statistics`, `fhr_explicit_triso_delta` | unchanged | unchanged | spheres and planes only: already bit-identical |
//!
//! # Re-pinned again, 2026-11-11: virtual crossings of a union (gh:#1387, OpenMC #3934)
//!
//! `Cell::distance_to_boundary` now follows `Region::distance` of OpenMC
//! `8f79d9d0`: a complex region (union or complement) skips a surface whose
//! crossing does not change membership (`03b036aa6`, "Fix virtual surface
//! crossing", #3934), and the nearest-surface search keeps the first of two
//! surfaces within `FP_PRECISION` of each other. The nested-lattice model's
//! coolant-only universe is the cell `-5 | +5` ("everywhere"), whose pebble
//! sphere (5) is a virtual crossing in exactly upstream's sense: the old rule
//! stopped the flight there, the faithful one does not. A re-measurement, not a
//! tuning; the old values are the pre-#3934 behaviour. The counts are unchanged
//! (3104 of 4000 located, 17220 events) because they do not see the distance.
//! **Attribution is by construction, not by an A/B run**: the coolant cell is the
//! only union in this model, and two surfaces within 1e-14 of each other along a
//! random ray have probability ~0, so the `FP_PRECISION` rule cannot be what moved it.
//!
//! | case | old pin | new pin | detail |
//! |---|---|---|---|
//! | `csg_nested_lattice_navigation` | `0x8c30242091a4ade8` | `0x652daec672ff2e60` | counts unchanged; the hash includes `hit.distance` of every located point and flight event |
//! | `csg_nested_lattice_keff` | `0x8931164ebf355c38` | `0x20e5b4eeeede18f1` | k 1.72559 +/- 0.01517 -> **1.72835 +/- 0.01486** (+276 pcm, 0.1 combined sigma) |
//!
// The deprecated port of OpenMC's mesh-surface raytrace (gh:#1715) is used here
// on purpose: it is the code-to-code oracle these tests pin or compare against.
#![allow(deprecated)]

#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

#[path = "common/named_material.rs"]
mod named_material;
use named_material::named_material_in;
use outram_mc_libs::outrammc as openmc;
use outram_mc_libs::geometry::cell::{inside, outside};
use petir::mathf::RealMath;
use outram_mc_libs::geometry::cell::Cell;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::{BoundaryType, SurfaceKind};
use outram_mc_libs::geometry::universe::Universe;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::keff::{KeffResult, KeffSettings};
use outram_mc_libs::physics::physics_mg::{Mgxs, MgxsLibrary};
use outram_mc_libs::physics::transport_csg::{SourceBox};
use outram_mc_libs::tally::mesh::RegularMesh;
use outram_mc_libs::geometry::crossing::GeometryExt;
use outram_mc_libs::tally::mesh::MeshKindExt;
use outram_mc_libs::tally::mesh::RegularMeshExt;
#[cfg(feature = "std")]
use njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide_selected;

/// FNV-1a over a stream of `f64` bit patterns.
struct Fp(u64);

impl Fp {
    fn new() -> Self {
        Fp(0xcbf2_9ce4_8422_2325)
    }
    fn f(&mut self, x: f64) {
        for b in x.to_bits().to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn fs(&mut self, xs: &[f64]) {
        for &x in xs {
            self.f(x);
        }
    }
    fn keff(&mut self, r: &KeffResult) {
        self.f(r.k_mean);
        self.f(r.k_std);
        self.fs(&r.k_by_generation);
        self.fs(&r.entropy);
    }
}

/// Print with `STATS_FP_PRINT=1`; otherwise assert against the pinned value.
fn check(name: &str, got: u64, pinned: u64, detail: &str) {
    if std::env::var("STATS_FP_PRINT").is_ok() {
        eprintln!("FINGERPRINT {name} = {got:#018x}   ({detail})");
        return;
    }
    assert_eq!(got, pinned, "{name} moved: {detail}");
}

/// `Model::new` with the nuclides numbered as `nuclides` lists them.
fn model_new(
    geometry: openmc::Geometry,
    nuclides: &[outram_mc_libs::material::nuclide::Nuclide],
    source: outram_mc_libs::physics::transport_csg::SourceBox,
    settings: &outram_mc_libs::physics::keff::KeffSettings,
) -> openmc::Model {
    let names: Vec<&str> = nuclides.iter().map(|n| n.name.as_str()).collect();
    openmc::Model::new(geometry.nuclide_order(&names), openmc::Settings::from_keff(settings, source))
}

fn godiva() -> (Material, Vec<Nuclide>) {
    let nuclides = vec![
        Nuclide::from_core("U234").unwrap(),
        Nuclide::from_core("U235").unwrap(),
        Nuclide::from_core("U238").unwrap(),
    ];
    let material = named_material_in(&["U234", "U235", "U238"], 1, "Godiva", &[("U234", 4.9184e-4), ("U235", 4.4994e-2), ("U238", 2.4984e-3)], 293.6);
    (material, nuclides)
}

fn sphere(r_cm: f64, fill: &openmc::Material) -> openmc::Geometry {
    outram_mc_libs::vv::one_sphere_geometry(r_cm, BoundaryType::Vacuum, Some(fill), Some(293.6))
}

#[test]
fn godiva_run_keff_is_bit_identical() {
    let (material, nuclides) = godiva();
    let settings = KeffSettings::new(1500, 20, 40);
    let r = outram_mc_libs::outrammc::BareSphere::new(8.7407, &material, &settings).run(&nuclides);
    let mut fp = Fp::new();
    fp.keff(&r);
    check(
        "godiva_run_keff",
        fp.0,
        // Re-pinned 2026-10-05 for gh:#527 (independent source direction);
        // was 0xe78387f55e2fa2fd.
        // Re-pinned again 2026-11-11 (gh:#1386, OpenMC reaction order, sphere driver):
        // was 0x60ece10b8fc3777e (k 1.01140 +/- 0.00568), now k 1.01485 +/- 0.00533, 0.44 sigma.
        // Re-pinned 2026-11-11 (gh:#1386, #1444 d, fission-neutron order): was 0x37740397665ba80b (k 1.01485 +/- 0.00533), now k 1.01955 +/- 0.00565, 0.61 sigma. Legacy switch reproduces the old pin.
                // Re-pinned 2026-11-11 (gh:#1386, #1444 c): was 0xf3e61ecd4157f9b6 (k 1.01955 +/- 0.00565), now k 1.00581 +/- 0.00373, -2.03 sigma (< 3, not resolved; banking at every collision changes the stream). Legacy switch reproduces the old pin (to verify).
        // Re-pinned 2026-12-19 (46cc01d9f (maintainer direction: OpenMC seeding is the default and only seeding)): was 0xa321f4c29fbe1d08 (k 1.00581 +/- 0.00373),
        // now k 1.01060 +/- 0.00363, +0.92 sigma. The track-parity commits bcc63cfc0 /
        // 5694a3c2f do not move it (checked by reverting their src/ diff).
        // Re-pinned 2026-12-23, was 0x32383ff37c2253ec.
        // gh:#2201: the absorption variate is drawn only when the absorption cross section is above zero, as OpenMC does (`src/physics.cpp:146`)
        // (it is exactly zero at some collisions here). k = 0x3ff01c72aad761a8.
        0x70e11887aacd5339,
        &format!(
            "k = {:#018x} +/- {:#018x}",
            r.k_mean.to_bits(),
            r.k_std.to_bits()
        ),
    );
}

#[test]
fn godiva_csg_with_entropy_and_trigger_is_bit_identical() {
    use outram_mc_libs::tally::trigger::{Trigger, TriggerMetric};
    let (material, nuclides) = godiva();
    let mesh = RegularMesh {
        lower_left: [-8.7407; 3],
        upper_right: [8.7407; 3],
        dimension: [4, 4, 4],
    };
    let settings = KeffSettings {
        n_particles: 600,
        n_inactive: 10,
        n_active: 30,
        // Loose enough to stop early, so the trigger statistics decide the
        // generation count and therefore every bit after it.
        keff_trigger: Some(Trigger {
            metric: TriggerMetric::StandardDeviation,
            threshold: 0.01,
            ignore_zeros: false,
        }),
        ..KeffSettings::default()
    };
    let src = SourceBox {
        lower: Position::new(-3.0, -3.0, -3.0),
        upper: Position::new(3.0, 3.0, 3.0),
    };
    let r = match model_new(sphere(8.7407, &material), &nuclides, src, &settings).entropy_mesh(Some(&mesh)).run(&nuclides) { Ok(r) => r, Err(e) => panic!("{e}") };
    let mut fp = Fp::new();
    fp.keff(&r);
    check(
        "godiva_csg_entropy_trigger",
        fp.0,
        // Re-pinned 2026-11-11 (gh:#1386, OpenMC reaction order): was 0xbe7e011c738c0da1
        // (k 0.97710 +/- 0.00960, 13 generations), now k 0.99831 +/- 0.00966 (39 generations), 1.56 sigma.
        // Re-pinned 2026-11-11 (gh:#1386, #1444 d, fission-neutron order): was 0xf767ab315e51ecef (k 0.99831 +/- 0.00966, 39 gen), now k 0.98928 +/- 0.00668, 12 gen, 0.77 sigma. OUTRAM_MC_LEGACY_FISSION_NEUTRON_ORDER=1 reproduces the old pin.
                // Re-pinned 2026-11-11 (gh:#1386, #1444 c, per-collision fission banking): was 0xae082ec044405b9b (k 0.98928 +/- 0.00668, 12 gen), now k 1.00635 +/- 0.00963, 32 gen, +1.46 sigma. OUTRAM_MC_LEGACY_FISSION_BANKING=1 reproduces the old pin (to verify).
        // Re-pinned 2026-12-19 (46cc01d9f (maintainer direction: OpenMC seeding is the default and only seeding)): was 0xf991663cc22824ef (k 1.00635 +/- 0.00963, 32 gen),
        // now k 1.01959 +/- 0.00989, 30 gen, +0.96 sigma. Not moved by bcc63cfc0 / 5694a3c2f.
        // RE-PINNED 2026-12-20 (gh:#2150, OpenMC banking keff and k): was
        // 0xbf56b9379776a240; now k = 0x3ff028f86b17662c +/- 0x3f8249734597f3ad.
        // Re-pinned 2026-12-23, was 0xdc137567a167c475.
        // gh:#2201. Two causes: cc6ff987d (the case passes at its parent),
        // and the absorption variate is drawn only when the absorption cross section is above zero, as OpenMC does (`src/physics.cpp:146`).
        // k = 0x3ff05a93f01a6323 +/- 0x3f83cdcf59353ad0, 30 generations.
        // RE-PINNED 2026-12-24 (cc6ff987d, the initial source is now OpenMC's Watt
        // spectrum, not 2 MeV; NOT rounding): was 0xdc137567a167c475, now 0x962eeb37d82c7b99.
        // Restoring 2 MeV reproduced the old value.
        // Re-pinned 2026-12-29 (gh:#2234), was 0x962eeb37d82c7b99: windowed multipole
        // follows OpenMC (ea5398b11, 6b09ba91d).
        0x4837a9843e7af1c8,
        &format!(
            "k = {:#018x} +/- {:#018x}, {} generations, {} entropy values",
            r.k_mean.to_bits(),
            r.k_std.to_bits(),
            r.k_by_generation.len(),
            r.entropy.len()
        ),
    );
}

#[test]
fn two_group_mg_sphere_is_bit_identical() {
    let xs = Mgxs::new(
        "2g-fuel",
        vec![0.080, 0.180],
        vec![0.010, 0.080],
        vec![0.0032, 0.040],
        vec![0.008, 0.100],
        vec![1.0, 0.0],
        vec![0.050, 0.020, 0.000, 0.100],
    );
    let lib = MgxsLibrary::new(vec![xs]);
    let settings = outram_mc_libs::outrammc::Settings::eigenvalue(800, 40, 10).seed(7);
    let src = SourceBox {
        lower: Position::new(-10.0, -10.0, -10.0),
        upper: Position::new(10.0, 10.0, 10.0),
    };
    let r = openmc::Model::new(sphere(40.0, &openmc::Material::new("mg")), openmc::Settings::eigenvalue(1, 1, 0)).with_settings(settings.clone().source(src)).run_mg(&lib);
    let mut fp = Fp::new();
    fp.keff(&r);
    check(
        "mg_sphere",
        fp.0,
        // Re-pinned (GitHub #259 diagnosis): the MG driver now resamples the bank by the comb
        // instead of with replacement, so its random stream moved. Was 0xcafa58c94439199d,
        // k = 0.66115 +/- 0.00639; now k = 0.65646 +/- 0.00676 (single seed, 800 histories:
        // -0.7 sigma of the run's own k_std, as a stream change gives).
        0xf4e640eec4a8087b,
        &format!(
            "k = {:#018x} +/- {:#018x}",
            r.k_mean.to_bits(),
            r.k_std.to_bits()
        ),
    );
}

/// `examples/fhr_pebble_quickstart.rs`, explicit-TRISO arm, verbatim inputs.
#[test]
fn fhr_explicit_triso_delta_is_bit_identical() {
    use outram_mc_libs::pebble_beds::crp_packing::pack_spheres_crp;
    use outram_mc_libs::pebble_beds::delta_tracking::Majorant;
    use outram_mc_libs::pebble_beds::fhr_pebble::{ExplicitTrisoPebble, TrisoMaterials, TrisoSpec};
    use outram_mc_libs::pebble_beds::keff_delta::{run_keff_delta_in, DeltaDomain};
    use outram_mc_libs::pebble_beds::sphere_packing::PackedSpheres;

    const TEMP_K: f64 = 900.0;
    let nuclides = vec![
        Nuclide::from_core("U235").unwrap(),
        Nuclide::from_core("U238").unwrap(),
        Nuclide::from_core("O16").unwrap(),
        Nuclide::from_core("C0").unwrap(),
        Nuclide::from_core("Si28").unwrap(),
        Nuclide::from_core("F19").unwrap(),
        Nuclide::from_core("Li7").unwrap(),
        Nuclide::from_core("Be9").unwrap(),
    ];
    let names = ["U235", "U238", "O16", "C0", "Si28", "F19", "Li7", "Be9"];
    let mat = |id: i32, name: &str, composition: &[(&str, f64)]| named_material_in(&names, id, name, composition, TEMP_K);
    let materials = vec![
        mat(1, "fuel kernel", &[("U235", 0.00467), ("U238", 0.01880), ("O16", 0.04695)]),
        mat(2, "buffer", &[("C0", 0.0501)]),
        mat(3, "IPyC", &[("C0", 0.0953)]),
        mat(4, "SiC", &[("Si28", 0.0481), ("C0", 0.0481)]),
        mat(5, "OPyC", &[("C0", 0.0938)]),
        mat(6, "graphite", &[("C0", 0.0852)]),
        mat(7, "FLiBe", &[("Li7", 0.0236), ("F19", 0.0472), ("Be9", 0.0118)]),
    ];
    let spec = TrisoSpec {
        kernel: 0.08,
        buffer: 0.10,
        ipyc: 0.11,
        sic: 0.12,
        opyc: 0.13,
        packing_fraction: 0.30,
    };
    const R_FUEL_ZONE: f64 = 0.5;
    const R_PEBBLE: f64 = 0.6;
    const R_ROOT: f64 = 1.0;
    let pack_half = R_FUEL_ZONE + spec.opyc;
    let spheres =
        pack_spheres_crp(spec.opyc, pack_half, spec.packing_fraction, 20_260_911).unwrap();
    let packed = PackedSpheres::from_spheres(spheres, pack_half, spec.opyc);
    let pebble = ExplicitTrisoPebble::new(
        packed,
        spec,
        TrisoMaterials {
            kernel: 0,
            buffer: 1,
            ipyc: 2,
            sic: 3,
            opyc: 4,
            matrix: 5,
        },
        5,
        6,
        R_FUEL_ZONE,
        R_PEBBLE,
    );
    let (e_min, e_max, n_grid): (f64, f64, usize) = (1.0e-4, 2.0e7, 150);
    let ratio = (e_max / e_min).r_powf(1.0 / (n_grid as f64 - 1.0));
    let grid: Vec<f64> = (0..n_grid as i32).map(|i| e_min * ratio.r_powi(i)).collect();
    let majorant = Majorant::from_materials(&materials, &nuclides, &grid, 0.05);
    let settings = KeffSettings { temperature_k: TEMP_K, ..KeffSettings::new(500, 15, 35) };
    let r = run_keff_delta_in(
        DeltaDomain::Sphere { radius: R_ROOT },
        &materials,
        &nuclides,
        &majorant,
        |p: Position| pebble.material_at(p),
        &settings,
    );
    let mut fp = Fp::new();
    fp.keff(&r);
    check(
        "fhr_explicit_triso_delta",
        fp.0,
        // Re-pinned 2026-10-20 (gh:#985): every transcendental on PETIR, one
        // pin for every host. Was host B 0x235271e5059e6adf, host A
        // 0x1fb06c36a096d760 (#578).
        // Re-pinned again 2026-11-11 (gh:#1386, OpenMC reaction order, sphere driver):
        // was 0x173834441cc42ed4 (k 1.52732 +/- 0.00833), now k 1.53753 +/- 0.00859, 0.85 sigma.
        // Re-pinned 2026-11-11 (gh:#1386, #1444 d, fission-neutron order): was 0x127cc36551eda56c (k 1.53753 +/- 0.00859), now k 1.53072 +/- 0.00739, 0.60 sigma. Legacy switch reproduces the old pin.
                // Re-pinned 2026-11-11 (gh:#1386, #1444 c): was 0x929a8bdd1db4f844 (k 1.53072 +/- 0.00739), now k 1.54155 +/- 0.00604, +1.13 sigma. Legacy switch reproduces the old pin (to verify).
        // Re-pinned 2026-12-23, was 0x6280ad5b7b0d0c9f.
        // gh:#2201: the absorption variate is drawn only when the absorption cross section is above zero, as OpenMC does (`src/physics.cpp:146`)
        // (exactly zero thousands of times here). k = 0x3ff86e1ab4d81437.
        // Re-pinned 2026-12-29 (gh:#2234), was 0xe186e24459260ba4: windowed multipole
        // follows OpenMC (ea5398b11, 6b09ba91d).
        0x6a11cd23f13c4cea,
        &format!(
            "k = {:#018x} +/- {:#018x}",
            r.k_mean.to_bits(),
            r.k_std.to_bits()
        ),
    );
}

#[test]
fn pure_statistics_are_bit_identical() {
    use outram_mc_libs::rng::distributions::{sample_exp, sample_normal, uniform};
    use outram_mc_libs::tally::arithmetic::DerivedTally;
    use outram_mc_libs::tally::trigger::{bin_uncertainty, predict_batches, BinStats};
    use outram_mc_libs::vv::pooled;

    let data = [1.013, 0.998, 1.0071, 1.0022, 0.9954, 1.0103, 1.0005];
    let mut fp = Fp::new();

    let (m, sd, sem) = pooled(&data);
    fp.fs(&[m, sd, sem]);

    let stats = BinStats {
        sum: data.iter().sum(),
        sum_sq: data.iter().map(|x| x * x).sum(),
    };
    let (bm, bsd, brel) = bin_uncertainty(stats, data.len()).unwrap();
    fp.fs(&[bm, bsd, brel]);
    fp.f(predict_batches(120, 20, 1.7).unwrap() as f64);

    let a = DerivedTally::new(vec![4.0, 9.0, 0.0], vec![0.2, 0.3, 0.0]);
    let b = DerivedTally::new(vec![1.3, 2.7, 5.0], vec![0.11, 0.15, 0.4]);
    for d in [
        a.add(&b),
        a.sub(&b),
        a.mul(&b),
        a.div(&b),
        a.scalar_mul(-2.5),
    ] {
        fp.fs(&d.values);
        fp.fs(&d.std_devs);
    }
    let (s, ss) = b.sum();
    fp.fs(&[s, ss]);

    let mut seed = 0x5eed_u64;
    for _ in 0..1000 {
        fp.f(uniform(&mut seed, -2.0, 3.0));
        fp.f(sample_normal(&mut seed));
        fp.f(sample_exp(&mut seed, 2.5));
    }
    fp.f(seed as f64);

    check(
        "pure_statistics",
        fp.0,
        // Re-pinned 2026-10-20 (gh:#985): sample_normal's cos is PETIR's.
        // Was 0xf67085fed4325815.
        0x758b0a252eb4c876,
        "pooled, trigger stats, DerivedTally, samplers",
    );
}

#[test]
fn shannon_entropy_is_bit_identical() {
    use outram_mc_libs::geometry::position::Direction;
    use outram_mc_libs::particle::bank::BankSite;
    let mesh = RegularMesh {
        lower_left: [-1.0; 3],
        upper_right: [1.0; 3],
        dimension: [3, 3, 3],
    };
    let mut seed = 99_u64;
    let sites: Vec<BankSite> = (0..500)
        .map(|_| {
            let mut c = || 2.4 * outram_mc_libs::rng::lcg::prn(&mut seed) - 1.2;
            BankSite {
                r: Position::new(c(), c(), c()),
                u: Direction::new(0.0, 0.0, 1.0),
                e: 1.0e6,
                wgt: 1.0,
                seed: 0,
            }
        })
        .collect();
    let h = mesh.shannon_entropy(&sites).unwrap();
    let mut fp = Fp::new();
    fp.f(h);
    check(
        "shannon_entropy",
        fp.0,
        0x5c785611104f059b,
        &format!("H = {:#018x}", h.to_bits()),
    );
}

// ════════════════════════════════════════════════════════════════════════
// GitHub issue #486 (2026-10-02): the CSG description, the pure navigation
// kernel and the tally-mesh description move to `outram-blender`. The cases
// below pin a nested hex -> pebble -> rect-lattice TRISO model through every
// moved kernel (surface evaluate/distance/normal/sense, `Cell::contains`,
// `Universe::find_cell`, `Geometry::locate` / `distance_to_boundary`, lattice
// indices and distances), through the transport-state work that stays in
// outram-mc (`cross_surface_in_frame`, reflection off a cylinder and two
// planes), through a k-eigenvalue run on the same model, through the TRISO
// particle builder and through all four tally meshes. Pinned on `40b6ba9fca`
// (before the move), by the same print-then-pin method as the cases above.
// ════════════════════════════════════════════════════════════════════════

/// Deterministic 64-bit stream for the probes (splitmix64), independent of the
/// crate's own RNG so a change there cannot hide a change here.
struct Probe(u64);

impl Probe {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
    fn direction(&mut self) -> outram_mc_libs::geometry::position::Direction {
        let mu = self.range(-1.0, 1.0);
        let phi = self.range(0.0, std::f64::consts::TAU);
        let s = (1.0 - mu * mu).sqrt();
        outram_mc_libs::geometry::position::Direction::new(s * phi.r_cos(), s * phi.r_sin(), mu)
    }
}

/// Hex lattice (3 rings, pitch 2 cm, Y orientation) of "pebbles" (sphere
/// r = 0.8) each holding a 2x2x2 rect lattice of five-shell TRISO particles,
/// inside a reflective cylinder r = 3.6 cm between reflective planes z = +/-1.
/// Material indices: 0 kernel, 1..=4 coatings, 5 matrix, 6 coolant.
fn hex_pebble_triso_geometry() -> Geometry {
    use outram_mc_libs::geometry::cell::CellFill;
    use outram_mc_libs::geometry::lattice::{HexLattice, HexOrientation, Lattice, RectLattice};
    use outram_mc_libs::geometry::triso_particle::{
        build_triso_particle, TrisoMaterials, TrisoRadii,
    };

    // TRISO universe first: surfaces 0..5, cells 0..6, universe index 0.
    let triso = build_triso_particle(
        Position::ZERO,
        TrisoRadii {
            kernel: 0.025,
            buffer: 0.035,
            ipyc: 0.039,
            sic: 0.0425,
            opyc: 0.0465,
        },
        TrisoMaterials {
            kernel: 0,
            buffer: 1,
            ipyc: 2,
            sic: 3,
            opyc: 4,
            matrix: 5,
        },
        900.0,
        5,
        0,
        0,
    );
    let mut surfaces = triso.surfaces.clone();
    let mut cells = triso.cells.clone();
    let mut universes = vec![triso.universe.clone()];


    // 5: pebble sphere; 6: root cylinder; 7, 8: z planes.
    surfaces.push(SurfaceKind::sphere(0.0, 0.0, 0.0, 0.8, BoundaryType::Transmissive));
    surfaces.push(SurfaceKind::z_cylinder(0.0, 0.0, 3.6, BoundaryType::Reflective));
    surfaces.push(SurfaceKind::z_plane(-1.0, BoundaryType::Reflective));
    surfaces.push(SurfaceKind::z_plane(1.0, BoundaryType::Reflective));

    // Universe index 1: pebble = TRISO rect lattice inside the sphere,
    // coolant outside.
    let c_pebble = cells.len();
    cells.push(Cell::fill(21, inside(5).tokens(), CellFill::Lattice(1), Position::ZERO));
    cells.push(Cell::material(22, outside(5).tokens(), 6, 900.0));
    universes.push(Universe::new(1, vec![c_pebble, c_pebble + 1]));
    // Universe index 2: coolant only (the hex lattice's outer universe),
    // written `-5 | +5`. ~~An empty region contains nothing~~ **CORRECTED
    // 2026-12-23**: an empty region is all space (gh:#504); the form is kept
    // because the pins below were taken with it.
    let c_cool = cells.len();
    cells.push(Cell::material(
        23,
        (inside(5) | outside(5)).tokens(),
        6,
        900.0,
    ));
    universes.push(Universe::new(2, vec![c_cool]));
    // Universe index 3: root.
    let c_root = cells.len();
    cells.push(Cell::fill(
        24,
        (inside(6) & outside(7) & inside(8)).tokens(),
        CellFill::Lattice(0),
        Position::ZERO,
    ));
    universes.push(Universe::new(3, vec![c_root]));

    // Hex rings outer -> inner: 12, 6, 1 tiles; pebbles mixed with coolant.
    let ring = |n: usize, k: usize| -> Vec<usize> {
        (0..n).map(|i| if (i + k) % 3 == 0 { 2 } else { 1 }).collect()
    };
    let hex = HexLattice::from_rings(
        0,
        HexOrientation::Y,
        Position::ZERO,
        2.0,
        &[ring(12, 0), ring(6, 1), vec![1]],
        Some(2),
    );
    let triso_lattice = RectLattice::new(1, [2, 2, 2], Position::new(-0.4, -0.4, -0.4), [0.4, 0.4, 0.4], vec![0; 8]).outer(0);

    Geometry::new(surfaces, cells, universes, vec![Lattice::Hex(hex), Lattice::Rect(triso_lattice)], 3)
}

/// [`hex_pebble_triso_geometry`] written with `openmc`'s surfaces, universes
/// and lattices, for the `openmc.Model` runs. The navigation pins use the
/// index-based form, whose cell and universe numbering they record.
fn hex_pebble_triso_deck() -> openmc::Geometry {
    // Placeholders that only fix which material index a cell holds.
    let materials: Vec<openmc::Material> = (0..7).map(|_| openmc::Material::new("")).collect();
    let t = openmc::at_kelvin(900.0);
    let cell = |id, m: usize, region| openmc::Cell::new(&materials[m], region).id(id).temperature(t);
    // Surfaces are numbered in the order they are made here.
    let layers = [0.025, 0.035, 0.039, 0.0425, 0.0465].map(|r| openmc::Surface::from(SurfaceKind::sphere(0.0, 0.0, 0.0, r, BoundaryType::Transmissive)));
    let pebble = openmc::Surface::from(SurfaceKind::sphere(0.0, 0.0, 0.0, 0.8, BoundaryType::Transmissive));
    let wall = openmc::Surface::from(SurfaceKind::z_cylinder(0.0, 0.0, 3.6, BoundaryType::Reflective));
    let bottom = openmc::Surface::from(SurfaceKind::z_plane(-1.0, BoundaryType::Reflective));
    let top = openmc::Surface::from(SurfaceKind::z_plane(1.0, BoundaryType::Reflective));
    let mut shells = vec![cell(11, 0, -&layers[0])];
    for i in 1..layers.len() {
        shells.push(cell(11 + i as i32, i, !&layers[i - 1] & -&layers[i]));
    }
    shells.push(cell(16, 5, !&layers[4]));
    let triso = openmc::Universe::new(shells).id(10);
    let particles = openmc::RectLattice::from_cm([-0.4; 3], [0.4; 3], vec![vec![vec![triso.clone(); 2]; 2]; 2]).outer(&triso);
    let ball = openmc::Universe::new(vec![openmc::Cell::new(&particles, -&pebble).id(21), cell(22, 6, !&pebble)]).id(1);
    let coolant = openmc::Universe::new(vec![cell(23, 6, -&pebble | !&pebble)]).id(2);
    let ring = |n: usize, k: usize| -> Vec<openmc::Universe> {
        (0..n).map(|i| if (i + k) % 3 == 0 { coolant.clone() } else { ball.clone() }).collect()
    };
    let hex = openmc::HexLattice::from_cm([0.0; 3], 2.0, vec![ring(12, 0), ring(6, 1), vec![ball.clone()]])
        .outer(&coolant);
    let all: Vec<&openmc::Material> = materials.iter().collect();
    openmc::Geometry::new(vec![openmc::Cell::new(&hex, -&wall & !&bottom & -&top).id(24)]).materials(&all)
}

/// `openmc.Model(geometry, settings)` with `materials`.
fn model_of(materials: &[Material], source: SourceBox, settings: &KeffSettings) -> openmc::Model {
    let mut model = openmc::Model::new(hex_pebble_triso_deck(), openmc::Settings::from_keff(settings, source));
    model.materials = materials.to_vec();
    model
}

/// Pure navigation kernel plus the surface-crossing walk (#486).
#[test]
fn csg_nested_lattice_navigation_is_bit_identical() {
    use outram_mc_libs::geometry::cell::SurfaceToken;
    use outram_mc_libs::geometry::geometry::Crossing;
    use outram_mc_libs::geometry::position::stream;

    let geom = hex_pebble_triso_geometry();
    let mut p = Probe(0x486);
    let mut fp = Fp::new();
    let mut n_located = 0usize;

    // (1) Point location and boundary distance from random points.
    for _ in 0..4000 {
        let r = Position::new(p.range(-3.6, 3.6), p.range(-3.6, 3.6), p.range(-1.0, 1.0));
        let u = p.direction();
        match geom.locate(r, u, SurfaceToken::NONE) {
            Some(path) => {
                n_located += 1;
                fp.f(path.levels.len() as f64);
                fp.f(path.material.map_or(-1.0, |m| m as f64));
                for c in &path.levels {
                    fp.f(c.cell as f64);
                    fp.fs(&[c.r.x, c.r.y, c.r.z, c.offset.x, c.offset.y, c.offset.z]);
                    fp.fs(&c.lattice_index.map(f64::from));
                }
                let hit = geom.distance_to_boundary(&path);
                fp.f(hit.distance);
                fp.f(hit.coord_level as f64);
                fp.f(match hit.crossing {
                    Crossing::Surface(i) => i as f64,
                    Crossing::Lattice => -2.0,
                    Crossing::None => -3.0,
                });
            }
            None => fp.f(-7.0),
        }
    }

    // (2) Surface kernels on every surface.
    for _ in 0..500 {
        let r = Position::new(p.range(-4.0, 4.0), p.range(-4.0, 4.0), p.range(-1.5, 1.5));
        let u = p.direction();
        for s in &geom.surfaces {
            let n = s.normal(r);
            fp.fs(&[s.evaluate(r), s.distance(r, u, false), n.u, n.v, n.w]);
            fp.f(if s.sense(r, u) { 1.0 } else { 0.0 });
        }
    }

    // (3) Flights: locate, distance, cross (outram-mc's transport-state work)
    // and re-locate, up to 60 events per history, as the CSG transport loop
    // does.
    const NUDGE: f64 = 1.0e-8;
    let mut seed = 0x486_u64;
    let mut n_events = 0usize;
    for _ in 0..300 {
        let mut r = Position::new(p.range(-3.0, 3.0), p.range(-3.0, 3.0), p.range(-0.9, 0.9));
        let mut u = p.direction();
        let mut on = SurfaceToken::NONE;
        for _ in 0..60 {
            let Some(path) = geom.locate(r, u, on) else {
                fp.f(-9.0);
                break;
            };
            let hit = geom.distance_to_boundary(&path);
            fp.f(hit.distance);
            fp.f(path.material.map_or(-1.0, |m| m as f64));
            n_events += 1;
            match hit.crossing {
                Crossing::Surface(i) => {
                    let r_hit = stream(r, u, hit.distance);
                    let x = geom.cross_surface_in_frame(
                        i,
                        &path,
                        hit.coord_level,
                        r_hit,
                        u,
                        &mut seed,
                    );
                    fp.fs(&[x.r.x, x.r.y, x.r.z, x.u.u, x.u.v, x.u.w]);
                    if !x.alive {
                        break;
                    }
                    r = x.r;
                    u = x.u;
                    on = x.on_surface;
                }
                Crossing::Lattice => {
                    r = stream(stream(r, u, hit.distance), u, NUDGE);
                    on = SurfaceToken::NONE;
                }
                Crossing::None => break,
            }
        }
    }

    check(
        "csg_nested_lattice_navigation",
        fp.0,
        // Re-pinned 2026-11-11 (gh:#1442, #1443, #701): surface `distance` and
        // `RectLattice::distance` follow OpenMC 8f79d9d0 bit for bit. Was
        // 0x713ceb92878a0977 (2026-10-20, gh:#985), 0xa10fb6daad87f539 before.
        // Re-pinned again 2026-11-11 (gh:#1387, OpenMC #3934, virtual
        // crossings of the `-5 | +5` coolant cell): was 0x8c30242091a4ade8.
        // Re-pinned 2026-12-19 (bcc63cfc0, OpenMC track parity gap 2: a transmissive
        // crossing keeps r exact, no nudge, as OpenMC Particle::cross_surface): was
        // 0x652daec672ff2e60. Counts unchanged (3104 located, 17220 events). Not moved
        // by the seeding change 46cc01d9f (checked by reverting bcc63cfc0's src/ diff).
        // Re-pinned 2026-12-22 (gh:#2150, same changes; counts unchanged): was
        // 0xc3e434458ce15f99.
        // Re-pinned 2026-12-23, was 0x3731b877212f7a8a.
        // gh:#2201: a hex lattice distance takes x, y from the level above, as OpenMC calls it (`src/geometry.cpp:449-458`);
        // this case has no collisions.
        0xce7130bdcc2d3c93,
        &format!("{n_located} of 4000 points located, {n_events} flight events"),
    );
}

/// OpenMC v0.16.0's generation `k` (bit patterns) for this model.
const NESTED_LATTICE_OPENMC_K: [u64; 24] = [
    0x3ffd80e9a0b25f61,
    0x3ffcb8eddfd5c263,
    0x3ffa2fcdd7240057,
    0x3ffbf255cf175e68,
    0x3ff83dfcba638af3,
    0x3ffbaab69c7b5121,
    0x3ffe4a18053427ff,
    0x3ffc999479e7700d,
    0x3ffb1f6f6ca411d6,
    0x3ffd0c9a7e055b61,
    0x3ffa3ede406305ea,
    0x3ffb1e4f5388e25b,
    0x3ffc496229afc984,
    0x3ffbcab5a925fcf1,
    0x3ffb3c44c0bb6d89,
    0x3ffa52777d453fa0,
    0x3ffe8d58116d644d,
    0x3ffab2ba402fad8a,
    0x3ffc47ea5d7770e0,
    0x3ffae49f09afcbd2,
    0x3ffbeeedad84f4c0,
    0x3ffb739c862d7b9c,
    0x3ffa1d15912231c0,
    0x3ff8effd8d9caba6,
];

/// **The nested-lattice model against OpenMC itself** (gh:#2201; maintainer,
/// 2026-12-23: the nested-lattice pin follows OpenMC).
///
/// Methodology: [`hex_pebble_triso_geometry`] with the materials, source box
/// and settings of the fingerprint test above, but on the openmc.org
/// ENDF/B-VIII.0 HDF5 library with C12 for natural carbon, run by both codes
/// (400 x 8 inactive + 16 active, seed 1, one thread). OpenMC v0.16.0
/// `617d35a` with PETIR's maths shim; deck:
/// `verification_and_validation/nested_lattice_vs_openmc/`. Pass: every
/// generation's `k` bit for bit.
///
/// Run with `OUTRAM_ICSBEP_XS=<endfb-viii.0-hdf5> cargo test --release -p
/// outram-mc-libs --test stats_move_fingerprints -- --ignored`.
#[cfg(feature = "std")]
#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn csg_nested_lattice_matches_openmc() {
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => std::path::PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let nuclides: Vec<Nuclide> = ["U235", "U238", "O16", "C12", "Si28"]
        .iter()
        .map(|name| {
            let path = library.join("neutron").join(format!("{name}.h5"));
            let read = match read_nuclide_selected(&path, Some("900K"), &["0K"]) {
                Ok(read) => read,
                Err(_) => match read_nuclide_selected(&path, Some("900K"), &[]) {
                    Ok(read) => read,
                    Err(e) => panic!("{}: {e}", path.display()),
                },
            };
            match Nuclide::from_hdf5(&read, name) {
                Ok(built) => built,
                Err(e) => panic!("{name}: {e}"),
            }
        })
        .collect();
    // Atom percents with no density are OpenMC's `set_density('sum')`.
    let names = ["U235", "U238", "O16", "C12", "Si28"];
    let mat = |id: i32, parts: &[(&str, f64)]| {
        let written = parts.iter().fold(openmc::Material::new(&format!("m{id}")).id(id), |m, &(n, a)| m.add_nuclide(n, a));
        match written.bind_names(&names) {
            Ok(mut bound) => {
                bound.temperature_kelvin = 900.0;
                bound
            }
            Err(e) => panic!("m{id}: {e}"),
        }
    };
    let materials = vec![
        mat(1, &[("U235", 0.0047), ("U238", 0.0188), ("O16", 0.047)]),
        mat(2, &[("C12", 0.0501)]),
        mat(3, &[("C12", 0.0953)]),
        mat(4, &[("Si28", 0.0481), ("C12", 0.0481)]),
        mat(5, &[("C12", 0.0938)]),
        mat(6, &[("C12", 0.0852)]),
        mat(7, &[("C12", 0.0050)]),
    ];
    // The deck restricts its source to fissionable material, which is not the
    // default on either side.
    let settings = KeffSettings {
        temperature_k: 900.0,
        source_only_fissionable: true,
        ..KeffSettings::new(400, 8, 16)
    };
    let src = SourceBox {
        lower: Position::new(-2.0, -2.0, -0.8),
        upper: Position::new(2.0, 2.0, 0.8),
    };
    let r = match model_of(&materials, src, &settings).run(&nuclides) { Ok(r) => r, Err(e) => panic!("{e}") };
    let ours: Vec<u64> = r.k_by_generation.iter().map(|k| k.to_bits()).collect();
    assert_eq!(ours, NESTED_LATTICE_OPENMC_K, "k by generation");
}

/// k-eigenvalue transport through the nested hex/rect lattice model (#486).
#[test]
fn csg_nested_lattice_keff_is_bit_identical() {
    let nuclides = vec![
        Nuclide::from_core("U235").unwrap(),
        Nuclide::from_core("U238").unwrap(),
        Nuclide::from_core("O16").unwrap(),
        Nuclide::from_core("C0").unwrap(),
        Nuclide::from_core("Si28").unwrap(),
    ];
    let mat = |id: i32, composition: &[(&str, f64)]| named_material_in(&["U235", "U238", "O16", "C0", "Si28"], id, &format!("m{id}"), composition, 900.0);
    let materials = vec![
        mat(1, &[("U235", 0.0047), ("U238", 0.0188), ("O16", 0.047)]),
        mat(2, &[("C0", 0.0501)]),
        mat(3, &[("C0", 0.0953)]),
        mat(4, &[("Si28", 0.0481), ("C0", 0.0481)]),
        mat(5, &[("C0", 0.0938)]),
        mat(6, &[("C0", 0.0852)]),
        mat(7, &[("C0", 0.0050)]),
    ];
    let settings = KeffSettings { temperature_k: 900.0, ..KeffSettings::new(400, 8, 16) };
    let src = SourceBox {
        lower: Position::new(-2.0, -2.0, -0.8),
        upper: Position::new(2.0, 2.0, 0.8),
    };
    let r = match model_of(&materials, src, &settings).run(&nuclides) { Ok(r) => r, Err(e) => panic!("{e}") };
    let mut fp = Fp::new();
    fp.keff(&r);
    check(
        "csg_nested_lattice_keff",
        fp.0,
        // Re-pinned 2026-11-11 (gh:#1442, #1443, #701): surface and lattice
        // distances follow OpenMC 8f79d9d0 bit for bit. Was 0x9a0a134b77cc8def
        // (2026-10-20, gh:#985; k 1.73360 +/- 0.01313), before that host A
        // 0x509ddd7ff08feef7, host B 0xa9f3504144099ed2 (#578). Re-pinned
        // again 2026-11-11 (gh:#1387, OpenMC #3934): was 0x8931164ebf355c38
        // (k 1.72559 +/- 0.01517), now k 1.72835 +/- 0.01486.
        // Re-pinned 2026-11-11 (gh:#1386, OpenMC reaction order): was 0xab5ac3e0eb072bf8
        // (k 1.72835 +/- 0.01486), now k 1.71604 +/- 0.01213, 0.64 sigma.
                // Re-pinned 2026-11-11 (gh:#1386, #1444 d, fission-neutron order): was 0xc79b620923731abe (k 1.71604 +/- 0.01213), now k 1.72254 +/- 0.01595, 0.32 sigma. Legacy switch reproduces the old pin.
                        // Re-pinned 2026-11-11 (gh:#1386, #1444 c): was 0x216a856800b43331 (k 1.72254 +/- 0.01595), now k 1.71589 +/- 0.01110, -0.34 sigma. Legacy switch reproduces the old pin (to verify).
        // Re-pinned 2026-11-20 (gh:#698, OpenMC geometry.cpp:480-518): a lower
        // coordinate level now beats a higher one only by FP_REL_PRECISION (1e-5)
        // relative, and a surface wins within a level only if shorter than the
        // lattice distance by FP_COINCIDENT (was 1e-14 and a surface-preferred
        // 1e-9 cm tie): was 0xee7a5a97dd810edc (k 1.71589 +/- 0.01110), now
        // k 1.71762 +/- 0.01223, +0.16 sigma. Cause isolated: restoring the old
        // tie rule alone (keeping the token-level change) reproduces the old pin,
        // so the surface-token level change moves nothing in this model.
        // Re-pinned 2026-12-19, two causes separated by applying only the first:
        // 46cc01d9f (maintainer direction: OpenMC seeding is the default and only seeding) took 0x6d6dd00f56e17f8e (k 1.71762 +/- 0.01223) to
        // 0xd537a1c3c04e5187 (k 1.71305 +/- 0.00863); bcc63cfc0 / 5694a3c2f (no nudge on a
        // transmissive crossing; S(a,b) draw) then to k 1.71557 +/- 0.00761, -0.14 sigma
        // from the old pin.
        // RE-PINNED 2026-12-20 (gh:#2150, OpenMC banking keff and k): was
        // 0xb28f89cc90e963f5; now k = 0x3ffb355d280db5f8 +/- 0x3f92f8919b40e9a7.
        // RE-PINNED 2026-12-22 (gh:#2150, OpenMC reflective wall, reflection and
        // tile crossing): was 0x386271b30b4ab1be (k 1.70053 +/- 0.01853), now
        // k 1.75466 +/- 0.02533, +1.7 sigma.
        // Re-pinned 2026-12-23, was 0x1e9672e293568ad0.
        // gh:#2201. k = 0x3ffb1e2886e0cd51. Causes: d137de204 (first bad commit by
        // bisect: k is again divided by n_particles, while the source box then gave
        // 383 of 400 sites); the source retry limit is now OpenMC's 10^6, which gives
        // 400; a hex lattice distance takes x, y from the level above, as OpenMC calls it (`src/geometry.cpp:449-458`);
        // and the absorption variate is drawn only when the absorption cross section is above zero, as OpenMC does (`src/physics.cpp:146`).
        // The same model on the HDF5 library now matches OpenMC bit for bit
        // (`csg_nested_lattice_matches_openmc` below).
        // RE-PINNED 2026-12-23 (maintainer: `k_normalisation` defaults to
        // OpenMC's `n_particles`; NOT rounding): was 0x1e9672e293568ad0
        // (k 1.75466 +/- 0.02533), now k 1.71364 +/- 0.01878. In this model the
        // fissile volume is so small that the box source gives up on 17 of 400
        // sites, so the first generation's source weight is 383, not 400, and
        // the two normalisations differ there. `KNormalisation::SourceWeight`
        // reproduces the old pin (checked). OpenMC would refuse such a source.
        // RE-PINNED 2026-12-24 (cc6ff987d, the initial source is now OpenMC's Watt
        // spectrum, not 2 MeV; NOT rounding): was 0xdf49d28700e598c1, now 0x19097c5329882d0e.
        // Restoring 2 MeV reproduced the old value.
        // RE-PINNED 2026-12-24 (maintainer: source defaults as OpenMC, so
        // `source_only_fissionable` is now false and no site is lost; NOT
        // rounding): was 0x19097c5329882d0e, now 0x5cc6344f31a84758, k 1.7364.
        // RE-PINNED 2026-12-24 on merging `0b457a2b9` (gh:#2201; NOT rounding):
        // was 0x5cc6344f31a84758, now 0xfac75bd9801a38eb, k = 0x3ffc019942d7a4ae.
        // No absorption variate when the cross section is zero, and the hex
        // lattice distance as OpenMC calls it; undoing both returns the old pin.
        // Re-pinned 2026-12-29 (gh:#2234), was 0xfac75bd9801a38eb: windowed multipole
        // follows OpenMC (ea5398b11, 6b09ba91d).
        0x572c0c9dc596aa09,
        &format!(
            "k = {:#018x} +/- {:#018x}",
            r.k_mean.to_bits(),
            r.k_std.to_bits()
        ),
    );
}

/// All four tally meshes: bin lookup, volumes and surface crossings (#486).
#[test]
fn tally_meshes_are_bit_identical() {
    use outram_mc_libs::tally::mesh::{CylindricalMesh, MeshKind, RectilinearMesh, SphericalMesh};
    let regular = RegularMesh {
        lower_left: [-2.0, -1.5, -1.0],
        upper_right: [2.0, 1.5, 1.0],
        dimension: [5, 4, 3],
    };
    let meshes = [
        MeshKind::Regular(regular.clone()),
        MeshKind::Rectilinear(RectilinearMesh {
            grid: [
                vec![-2.0, -0.5, 0.1, 2.0],
                vec![-1.5, 0.0, 1.5],
                vec![-1.0, -0.2, 0.3, 1.0],
            ],
        }),
        MeshKind::Cylindrical(CylindricalMesh {
            r_grid: vec![0.0, 0.5, 1.2, 2.0],
            phi_grid: vec![0.0, 2.0, 4.0, std::f64::consts::TAU],
            z_grid: vec![-1.0, 0.0, 1.0],
            origin: Position::new(0.1, -0.2, 0.0),
        }),
        MeshKind::Spherical(SphericalMesh {
            r_grid: vec![0.0, 0.7, 1.4, 2.1],
            theta_grid: vec![0.0, 1.0, std::f64::consts::PI],
            phi_grid: vec![0.0, 3.0, std::f64::consts::TAU],
            origin: Position::new(0.0, 0.0, 0.1),
        }),
    ];
    let mut p = Probe(0x4860e5);
    let mut fp = Fp::new();
    for m in &meshes {
        fp.f(m.n_bins() as f64);
        for b in 0..m.n_bins() {
            fp.f(m.bin_volume(b).unwrap_or(-1.0));
        }
        for _ in 0..3000 {
            let r = Position::new(p.range(-2.5, 2.5), p.range(-2.0, 2.0), p.range(-1.5, 1.5));
            fp.f(m.bin(r).map_or(-1.0, |b| b as f64));
        }
    }
    fp.f(regular.n_surface_bins() as f64);
    for _ in 0..2000 {
        let r0 = Position::new(p.range(-2.5, 2.5), p.range(-2.0, 2.0), p.range(-1.5, 1.5));
        let r1 = Position::new(p.range(-2.5, 2.5), p.range(-2.0, 2.0), p.range(-1.5, 1.5));
        fp.f(regular.get_bin(r0).map_or(-1.0, |b| b as f64));
        for b in regular.surface_bins_crossed(r0, r1) {
            fp.f(b as f64);
        }
    }
    check(
        "tally_meshes",
        fp.0,
        0x574737c051c52969,
        "four meshes: bins, volumes, surface crossings",
    );
}
