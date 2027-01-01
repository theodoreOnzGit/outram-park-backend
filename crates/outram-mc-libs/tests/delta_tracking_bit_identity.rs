//! **Bit-identity gate for every delta-tracking path** (gh:#599 audit, 2026-10-06).
//!
//! # Why this exists
//!
//! The delta-tracking code was refactored for readability (one module,
//! `physics::delta_tracking`, holding the majorant, the flight loop, the
//! tentative-collision scoring hook and the hand-off to surface tracking).
//! A readability refactor must not move a single bit of any answer. The
//! crate's existing fingerprint gate (`stats_move_fingerprints.rs`) covers the
//! explicit-TRISO `keff_delta` run but **not the hybrid CSG driver**, its
//! tally estimators, the parallel and progress paths, or the flight
//! primitives. This file covers all of them on one small model.
//!
//! # Methodology
//!
//! A reflective sphere, radius 5 cm, holding three concentric zones (fuel
//! r < 2, graphite 2 < r < 3, dilute "gas" graphite 3 < r < 5), LOW-tier
//! (`Nuclide::from_core`) U-235, U-238 and C. Every output `f64` is folded,
//! bit pattern by bit pattern, into a 64-bit FNV-1a hash:
//!
//! - hybrid CSG, single thread: no tally; a flux/total tally by cell ×
//!   material × 2 groups with the tentative-collision estimator; the same
//!   tally with the real-collision ablation; the progress-callback entry
//!   point; the multi-thread path (2 threads) with the tally;
//! - `run_keff_delta_in`, `run_keff_delta_in` (2 threads) and
//!   `DeltaPowerIteration` on the same zones;
//! - the primitives: `Majorant::from_materials` / `bounding` / `at`,
//!   `track_to_collision`, `bounded_delta_flight_visiting` (with the visitor's
//!   arguments folded in).
//!
//! The pins were taken on the code BEFORE the refactor, so a pass after it is
//! the evidence that the refactor is behaviour-preserving. Print the values
//! with `DELTA_FP_PRINT=1`.
//!
//! # Results (2026-10-06, snrsi-arch-desktop, release)
//!
//! Recorded in the pins below; the `k` values are printed by the test. The
//! ~~pins are a per-host bit-identity gate: like `stats_move_fingerprints`
//! (GitHub #578), a host with a different libm may produce different bits,
//! in which case add that host's pin rather than loosening the comparison.~~
//! **SUPERSEDED 2026-10-20 (gh:#985):** the platform libm is no longer
//! called, so one pin holds for every host; see below.
//!
//! # Re-pinned 2026-12-29 (newest, gh:#2234)
//!
//! Causes, found by bisect: windowed multipole follows OpenMC's arithmetic
//! (`ea5398b11`, `6b09ba91d`, gh:#2201) for every row; the `hybrid_*` rows
//! also moved earlier with `9b496b75a` (gh:#722, delta flights stop only at
//! the delta region's boundary).
//!
//! | fingerprint | before | now | k now |
//! |---|---|---|---|
//! | `surface_seq` | `0xff6465d7c36acf5e` | `0xd75188c2ec8e0651` | 1.28649 +/- 0.05748 |
//! | `hybrid_seq_no_tally` | `0xaf1c61e16ab89cd7` | `0x85c7ce660525c049` | 1.24073 +/- 0.00840 |
//! | `hybrid_seq_tentative` | `0x4b5449da523205ca` | `0xf24b2faef41b0fec` | same |
//! | `hybrid_seq_real` | `0x9256c4d3e56a38e4` | `0xaac896fb4ca9eb98` | same |
//! | `hybrid_seq_progress` | `0x5907a640a3b75e98` | `0x5beb689e8fcffcbc` | same |
//! | `hybrid_par2_tentative` | `0x0a93d4e0a92e7a77` | `0x09013ca66723f316` | same |
//! | `keff_delta_seq` | `0xaf3379320693227b` | `0x6c38d2e29a19794b` | 1.28258 +/- 0.01386 |
//! | `keff_delta_stepping` | `0xd0ab3f0482c70cd5` | `0xca08f5bb97e47e2a` | per generation |
//! | `keff_delta_par2` | `0x41ecc8654a0929ad` | `0x3edbb335e1d196ab` | 1.29738 +/- 0.03342 |
//! | `majorants` | `0xfe3bbd1a38537529` | `0x85540f7977432c38` | |
//! | `bounded_delta_flight_visiting` | `0xdbb25d2f8227a29b` | `0xd760554a806fd3d8` | |
//! | `track_to_collision` | `0xcdc41b8f380244cf` | `0xcf5b54a311837df6` | |
//!
//! # Re-pinned 2026-12-19: OpenMC seeding is the only seeding, and two track-parity fixes
//!
//! Two changes moved the surface and hybrid pins; the `keff_delta_*` pins and
//! the primitives did not move (the delta drivers keep their own seed layout).
//! The causes were separated by running this file with only the first change
//! applied (the second's `src/` diff reverted in the working tree).
//!
//! 1. `46cc01d9f`, maintainer direction "Settings default shld be openmc ...
//!    make it the default": `SeedingMode::Outram` was deleted and every CSG
//!    history takes OpenMC's stream seeds.
//! 2. `bcc63cfc0` / `5694a3c2f` (OpenMC track parity): no nudge on a
//!    transmissive crossing, and the S(alpha,beta) elastic/inelastic draw.
//!
//! **Re-pinned 2026-12-23 (gh:#2201):** the CSG drivers' initial source now
//! samples as OpenMC does (Watt spectrum, was a fixed 2 MeV; `cc6ff987d`), so
//! the surface and hybrid rows walk differently. Cause checked by commit: the
//! rows pass at its parent and give these values at it. `surface_seq` k
//! 1.28114 +/- 0.04103; hybrid rows 1.29792 +/- 0.01736, virtual 1422770. The
//! plain `keff_delta` rows, with their own source, did not move. Old -> new:
//! `0x3cfb55ea2965c247` -> `0x3a24cbe19840aa68`
//! `0xfec34c32099e3cb1` -> `0x070f808b5bf3d049`
//! `0x24d3e3cf6da443a2` -> `0x626d9ca8966b09c9`
//! `0x004c109365b460a7` -> `0xf1f9b168a5893400`
//! `0xf38075bcfc57630b` -> `0x3eec53baef4f8b55`
//! `0xabf3f6d1d1fa2de3` -> `0x90e33a350c9da4df`
//!
//! **Re-pinned 2026-12-22 (gh:#2150):** the reflective wall leaves the particle
//! on the surface and reflects as OpenMC does, and the extra-neutron channel
//! draws as OpenMC does. `surface_seq` k 1.34271 +/- 0.02423 -> 1.30425 +/-
//! 0.04499 (-0.75 sigma); the hybrid rows k 1.27339 +/- 0.02187 -> 1.26537 +/-
//! 0.01988 (-0.27 sigma), virtual 1469651 -> 1550877. Unchanged by the deletion
//! of the legacy paths the same day. Old -> new:
//! `0x7b2b157c0e4d9d09` -> `0x3cfb55ea2965c247`
//! `0x35ebcd2d1c8d193d` -> `0xfec34c32099e3cb1`
//! `0xff212a16143a0d26` -> `0x24d3e3cf6da443a2`
//! `0x5c185fb0a1a2eab7` -> `0x004c109365b460a7`
//! `0x603da6ddf7d3ff78` -> `0xf38075bcfc57630b`
//! `0x6b8e965192dc219b` -> `0xabf3f6d1d1fa2de3`
//!
//! **Re-pinned 2026-12-20 (gh:#2150):** `surface_seq` `0x5de2f79b5dcab258` ->
//! `0x7b2b157c0e4d9d09` (k 1.32526 +/- 0.00893 -> 1.34271 +/- 0.02423): the CSG
//! surface driver now banks with OpenMC's `keff` and reports OpenMC's
//! track-length k and mean/std. ~~The hybrid rows did not move (their driver
//! keeps the collision k).~~ **CORRECTED 2026-12-20:** they moved too: the
//! hybrid driver banks with OpenMC's `keff` (its k stays the collision
//! production, a flight being delta-tracked), so its sites moved. Every
//! hybrid arm now gives k 1.27339 +/- 0.02187 (was 1.28407 +/- 0.01018,
//! 0.4 sigma combined), virtual collisions 1469651. New pins:
//! `hybrid_seq_no_tally` `0x35ebcd2d1c8d193d`, `hybrid_seq_tentative`
//! `0xff212a16143a0d26`, `hybrid_seq_real` `0x5c185fb0a1a2eab7`,
//! `hybrid_seq_progress` `0x603da6ddf7d3ff78`, `hybrid_par2_tentative`
//! `0x6b8e965192dc219b` (old ones in the table below).
//!
//! | case | old fingerprint | after 1 | after 1 + 2 (pinned) | k after 1 + 2 |
//! |---|---|---|---|---|
//! | `surface_seq` | `0x7f9ee278550f7236` | `0xf53e4f6d6bf95e59` (k 1.30398 +/- 0.02828) | `0x5de2f79b5dcab258` | 1.32526 +/- 0.00893 |
//! | `hybrid_seq_no_tally` | `0xc9ca9a8fade9bdd5` | `0x79e211f8430eab7a` | `0x8677bc974e6ca651` | 1.28407 +/- 0.01018 |
//! | `hybrid_seq_tentative` | `0x2946054aab671fbb` | `0x430f99c9bf8ac593` | `0x6c3dc2548b948e1e` | same |
//! | `hybrid_seq_real` | `0x38cf020c76255f04` | `0x425935474c4967a3` | `0x1e27822c4ceef3ea` | same |
//! | `hybrid_seq_progress` | `0xb20c19e8457361d5` | `0x758b1347db662fbc` | `0x81f735568328565e` | same |
//! | `hybrid_par2_tentative` | `0xf1fd8ce399f7dd4c` | `0x3cc20a3e5ca9396b` | `0x68dffdb8256b106b` | same |
//!
//! After 1 the hybrid k was 1.26995 +/- 0.01022 on every hybrid arm. The old
//! k were 1.25813 +/- 0.02596 (surface) and 1.28180 +/- 0.01475 (hybrid
//! sequential), so the surface arm moved 2.4 sigma and the hybrid 0.1 sigma
//! (sigma combined, same seed, an overestimate as below). The two-thread
//! hybrid arm now gives the sequential k bit for bit, which the old seeding
//! did not: under OpenMC seeding a history's stream does not depend on the
//! thread that runs it.
//!
//! # Re-pinned 2026-11-11 (newest until 2026-12-19): per-collision fission banking (gh:#1386, #1444 item c)
//!
//! Fission sites are banked at every collision (OpenMC `create_fission_sites`)
//! in the sphere and `keff_delta` drivers since 2235f1684; that commit
//! re-pinned `stats_move_fingerprints` but not this file, so these pins were
//! stale from then until this re-pin. Control:
//! `OUTRAM_MC_LEGACY_FISSION_BANKING=1` reproduces every previous pin (checked
//! 2026-11-11, 3/3 tests pass). sigma as below (same seeds, an overestimate).
//!
//! | case | old k | new k | sigma | old -> new fingerprint |
//! |---|---|---|---|---|
//! | `keff_delta_seq` | 1.27714 +/- 0.03527 | 1.30319 +/- 0.01568 | 0.67 | `0x433df03ca859ac7d` -> `0xd3e9cdbaf0546418` |
//! | `surface_seq` | 1.25533 +/- 0.01498 | 1.25813 +/- 0.02596 | 0.09 | `0xa6ad64b16c46ade1` -> `0x7f9ee278550f7236` |
//! | `keff_delta_par2` | 1.27067 +/- 0.02744 | 1.29604 +/- 0.01025 | 0.87 | `0x9f563d5ced6f1398` -> `0x923f6d6241772f9a` |
//! | `hybrid_seq_*` (4 pins, one k) | 1.32016 +/- 0.02617 | 1.28180 +/- 0.01475 | 1.28 | -> `0xc9ca9a8fade9bdd5`, `0x2946054aab671fbb`, `0x38cf020c76255f04`, `0xb20c19e8457361d5` |
//! | `hybrid_par2_tentative` | 1.32530 +/- 0.01627 | 1.25160 +/- 0.02114 | 2.76 | `0x21fce7d5ea3faf47` -> `0x5b8d4e1880b21e77` |
//! | `keff_delta_stepping` | (per-generation k) | | | `0xf3435ca8ecec41ae` -> `0xfea9a4f2bd1caaf4` |
//!
//! None exceeds 3 sigma; `hybrid_par2_tentative` is the largest at 2.76 (one
//! short run, 2 threads), and it moves back toward the other cases' 1.25-1.30,
//! undoing most of its +1.87 sigma move at the previous re-pin. Re-pinned, not
//! a finding. Unmoved: `majorants`, `bounded_delta_flight_visiting`,
//! `track_to_collision`.
//!
//! # Re-pinned 2026-11-11 (previous): OpenMC `sample_fission_neutron` order (gh:#1386, #1444 item d)
//!
//! Fission neutrons are drawn in OpenMC's order (delayed-group choice and time
//! draw, then `mu` and `E'`, then `rotate_angle(u, mu)`;
//! `Nuclide::sample_fission_neutron_openmc`) in the CSG and sphere drivers.
//! Control: `OUTRAM_MC_LEGACY_FISSION_NEUTRON_ORDER=1` reproduces every previous
//! pin (surface_seq, keff_delta_seq, keff_delta_par2 and the 5 hybrid pins,
//! 2026-11-11). sigma = |old-new| over the quadrature of the two standard errors
//! (same seeds, so correlated: an overestimate).
//!
//! | case | old k | new k | sigma | old -> new fingerprint |
//! |---|---|---|---|---|
//! | `keff_delta_seq` | 1.26562 +/- 0.03210 | 1.27714 +/- 0.03527 | 0.24 | `0x97e986a6c3e751c4` -> `0x433df03ca859ac7d` |
//! | `surface_seq` | 1.31480 +/- 0.02377 | 1.25533 +/- 0.01497 | 2.12 | `0x70a3fc7b0653f8ad` -> `0xa6ad64b16c46ade1` |
//! | `keff_delta_par2` | 1.25708 +/- 0.01259 | 1.27067 +/- 0.02744 | 0.45 | `0x149277ecca97e03c` -> `0x9f563d5ced6f1398` |
//! | `hybrid_seq_*` (4 pins, one k) | 1.22848 +/- 0.02420 | 1.32016 +/- 0.02617 | 2.57 | `0x9d6a..` -> `0x4664cb360ba0dcac`; `0x75c6..` -> `0xbfa540cebde5736d`; `0xd8a6..` -> `0x4a7158f3dba7ec4f`; `0xb3e8..` -> `0x9a5f4d7319c36c6c` |
//! | `hybrid_par2_tentative` | 1.27927 +/- 0.01850 | 1.32530 +/- 0.01627 | 1.87 | `0x086fd9d726390639` -> `0x21fce7d5ea3faf47` |
//! | `keff_delta_stepping` | (per-generation k) | | | `0x7096c1a6ca43d768` -> `0xf3435ca8ecec41ae` |
//!
//! None exceeds 3 sigma (`hybrid_seq` is the largest at 2.57, one sample of
//! 55 generations x 1000 histories; the other three fission-order-sensitive
//! cases move by under 2.2): re-pinned, not a finding.
//!
//! # Re-pinned 2026-11-11 (latest): OpenMC `scatter()` reaction order and single-cutoff level pick (gh:#1386, #1444 items a, b)
//!
//! `physics::scatter::ReactionOrder::OpenMc` is the CSG collision default: the
//! scattering reactions are walked elastic, MT5, (n,2n), (n,3n), other, levels
//! against one cutoff, and the discrete level reuses that cutoff (no extra
//! draw). Control: `OUTRAM_MC_LEGACY_REACTION_ORDER=1` reproduces every previous
//! pin (3 passed, 2026-11-11). The sphere drivers (`keff_delta_*`) are wired to
//! it too (step 2, same day). Cause of the move: OpenMC reaction order (#1386);
//! sigma = old-new over the quadrature of the two standard errors.
//!
//! | case | old k | new k | sigma | old -> new fingerprint |
//! |---|---|---|---|---|
//! | `surface_seq` | 1.29102 +/- 0.04422 | 1.31480 +/- 0.02377 | 0.47 | `0x421af953c2c86352` -> `0xa6ad64b16c46ade1` |
//! | `hybrid_seq_*` (4 pins, one k) | 1.28224 +/- 0.02684 | 1.22848 +/- 0.02420 | 1.49 | `0x612a86565c772cf0` -> `0x4664cb360ba0dcac`; `0x98379999342903ee` -> `0x75c6be0e87920854`; `0x8522bc2194983adc` -> `0xd8a66a7d2479eeb4`; `0x59f808f27651cb38` -> `0x9a5f4d7319c36c6c` |
//! | `hybrid_par2_tentative` | 1.26183 +/- 0.01395 | 1.27927 +/- 0.01850 | 0.75 | `0x43e85d46f7bdb5d1` -> `0x21fce7d5ea3faf47` |
//! | `keff_delta_seq` | 1.24358 +/- 0.03208 | 1.26562 +/- 0.03210 | 0.49 | `0xa24251ff7a0c4d8c` -> `0x433df03ca859ac7d` |
//! | `keff_delta_par2` | 1.23575 +/- 0.00783 | 1.25708 +/- 0.01259 | 1.44 | `0xd05b9af98b9744f5` -> `0x9f563d5ced6f1398` |
//! | `keff_delta_stepping` | per-generation k | | | `0x2a764f3378416ab5` -> `0xf3435ca8ecec41ae` |
//!
//! None exceeds 3 sigma: re-pinned, not a finding. (The three `keff_delta_*`
//! rows moved when the sphere drivers were wired, `keff.rs` and `keff_delta.rs`.)
//!
//! # Re-pinned 2026-11-11 (later): the OpenMC-faithful collision kernels are the transport default (gh:#1386, #1444, #1456)
//!
//! Maintainer decision 2026-11-11: `physics::scatter::ScatterKernels::OpenMc`
//! (level inelastic, CM-to-lab, `rotate_angle`, `elastic_scatter` with the
//! target-velocity samplers, OpenMC's two-draw reaction ladder) replaces the older
//! kernels in transport; the old ones are `ScatterKernels::Legacy`
//! (`Nuclide::with_legacy_scatter_kernels` or `OUTRAM_MC_LEGACY_SCATTER_KERNELS=1`).
//! Control: with the legacy switch on, every fingerprint below reproduces the
//! previous pin exactly (so only the kernels moved them). Same streams, same
//! distributions, a different last bit and draw order, so `k` moves only by path
//! divergence. Measured on this machine (Intel Xeon, 4 vCPU shared, rustc 1.99.1,
//! release). sigma = old-new difference over the quadrature of the two printed
//! standard errors:
//!
//! | case | old k | new k | sigma |
//! |---|---|---|---|
//! | `surface_seq` | 1.31841 +/- 0.02358 | 1.29102 +/- 0.04422 | 0.55 |
//! | `hybrid_seq_*` (4 pins, one k) | 1.29572 +/- 0.02027 | 1.28224 +/- 0.02684 | 0.40 |
//! | `hybrid_par2_tentative` | 1.29103 +/- 0.02417 | 1.26183 +/- 0.01395 | 1.05 |
//! | `keff_delta_seq` | 1.24412 +/- 0.01350 | 1.24358 +/- 0.03208 | 0.02 |
//! | `keff_delta_par2` | 1.23920 +/- 0.02256 | 1.23575 +/- 0.00783 | 0.14 |
//! | `keff_delta_stepping` | per-generation k (fingerprint only) | | |
//!
//! Fingerprints old -> new: `surface_seq` `0x41960ccb3770903b` -> `0x421af953c2c86352`;
//! `hybrid_seq_no_tally` `0xacc3c32c58981f20` -> `0x612a86565c772cf0`;
//! `hybrid_seq_tentative` `0xe85b3aec28389b6f` -> `0x98379999342903ee`;
//! `hybrid_seq_real` `0xc30aa4bbdf19a23a` -> `0x8522bc2194983adc`;
//! `hybrid_seq_progress` `0x8b4986730a5f5879` -> `0x59f808f27651cb38`;
//! `hybrid_par2_tentative` `0xbb38c221486406cf` -> `0x43e85d46f7bdb5d1`;
//! `keff_delta_seq` `0xaf4c3a642ab7abfa` -> `0xa24251ff7a0c4d8c`;
//! `keff_delta_stepping` `0x72fc9deaaff62ecc` -> `0x2a764f3378416ab5`;
//! `keff_delta_par2` `0x4e48c6737f2d2a7b` -> `0xd05b9af98b9744f5`.
//! None exceeds ~1 sigma: re-pinned, not a finding. Unmoved: `majorants`,
//! `bounded_delta_flight_visiting`, `track_to_collision` (no collision kernel).
//!
//! # Re-pinned 2026-11-11: surface and lattice distances follow OpenMC `8f79d9d0` (gh:#1442, #1443, #701, #1386)
//!
//! The surface `distance` routines (planes, sphere, cylinders, cones, quadric,
//! tori) and `RectLattice::distance` were rewritten as line-by-line ports of
//! OpenMC's `surface.cpp` / `lattice.cpp` and are now bit-identical to a
//! compiled OpenMC (`surface_distance_vs_openmc_code_to_code.rs`,
//! `lattice_distance_vs_openmc_code_to_code.rs`). The old routines differed
//! from upstream in the last bits (e.g. cylinders: `a = u^2 + v^2` against
//! upstream's `a = 1 - u_axis^2`) and in the coincidence band (`1e-14` / `1e-10`
//! against `FP_COINCIDENT = 1e-12`). A re-measurement, not a tuning: no input
//! was changed to reach a number, and the new bits are the upstream-faithful
//! ones. Measured on this machine (Intel Xeon, 4 vCPU shared, rustc 1.99.1,
//! release); the random streams are unchanged, so `k` moves only by the
//! path divergence a last-bit distance change causes. Pins that did NOT move:
//! `keff_delta_seq`, `keff_delta_stepping`, `keff_delta_par2`, `majorants`,
//! `bounded_delta_flight_visiting`, `track_to_collision` (pebble spheres and
//! planes: already bit-identical to upstream).
//!
//! | case | old | new | k (new) |
//! |---|---|---|---|
//! | `surface_seq` | `0xced442c206c401d6` | `0x41960ccb3770903b` | 1.31841 +/- 0.02358 (old k not recorded) |
//! | `hybrid_seq_no_tally` | `0x26fa1f95baf5d18f` | `0xacc3c32c58981f20` | 1.29572 +/- 0.02027 |
//! | `hybrid_seq_tentative` | `0x156e5ccf26d1bdfd` | `0xe85b3aec28389b6f` | 1.29572 +/- 0.02027 |
//! | `hybrid_seq_real` | `0x99da6a61ef5d2918` | `0xc30aa4bbdf19a23a` | 1.29572 +/- 0.02027 |
//! | `hybrid_seq_progress` | `0x795ccb20e19aebe1` | `0x8b4986730a5f5879` | 1.29572 +/- 0.02027 |
//! | `hybrid_par2_tentative` | `0x06b91807b471d659` | `0xbb38c221486406cf` | 1.29103 +/- 0.02417 |
//!
//! The old `k` of these cases was not recorded when they were pinned (the
//! pins hold fingerprints), so the size of the move cannot be stated.

//! # Re-pinned once, 2026-10-20: every transcendental on PETIR (gh:#985)
//!
//! gh:#985 routed every `exp`/`ln`/`powf`/trig call in the workspace through
//! `petir::mathf::RealMath`. That is a ROUTING change, not a physics change.
//! All twelve pins moved; old -> new, measured on host A (i9-13900K, Arch,
//! glibc 2.44), release, on the gh:#985 branch merged with develop
//! `8ad7795d6`:
//!
//! | case | old | new |
//! |---|---|---|
//! | `surface_seq` | `0xed6204ee28305a13` | `0xced442c206c401d6` |
//! | `hybrid_seq_no_tally` | `0xcddf64bd65c085f8` | `0x26fa1f95baf5d18f` |
//! | `hybrid_seq_tentative` | `0xebed4b21c8bb7584` | `0x156e5ccf26d1bdfd` |
//! | `hybrid_seq_real` | `0x642918b8289a2a7e` | `0x99da6a61ef5d2918` |
//! | `hybrid_seq_progress` | `0xae10287ccab10de5` | `0x795ccb20e19aebe1` |
//! | `hybrid_par2_tentative` | `0xb9eec0916b3bc703` | `0x06b91807b471d659` |
//! | `keff_delta_seq` | `0x488141d4cd3e5d19` | `0xaf4c3a642ab7abfa` |
//! | `keff_delta_stepping` | `0x5d5cd38cab27ce55` | `0x72fc9deaaff62ecc` |
//! | `keff_delta_par2` | `0x1cd08047447a42ce` | `0x4e48c6737f2d2a7b` |
//! | `majorants` | `0x04de1a0907930f6a` | `0xfe3bbd1a38537529` |
//! | `bounded_delta_flight_visiting` | `0xc87fe60e12b07a66` | `0xdbb25d2f8227a29b` |
//! | `track_to_collision` | `0xc89edf9971c39ad4` | `0xcdc41b8f380244cf` |
//!
//! New `k` values (single short runs, so their sigmas are large): surface
//! 1.34204 +/- 0.05157; hybrid sequential 1.30424 +/- 0.01652 (1 429 461
//! virtual collisions, the same bits for the no-tally, tentative, real and
//! progress paths, as before); hybrid 2 threads 1.26248 +/- 0.03154;
//! `keff_delta` sequential 1.24412 +/- 0.01350, 2 threads 1.23920 +/- 0.02256.
//!
//! **`majorants` moved too**, although the earlier partial conversion (mc-libs'
//! six functions only, recorded on gh:#985) left it at `0x04de1a0907930f6a`.
//! It has no trig of its own; its cross sections come from the embedded WMP
//! data, whose evaluation in `njoy-outram-park-fork` (Faddeeva, `exp`/`cos`/
//! `sin`) was routed to PETIR later in gh:#985. Attributed, not isolated.
//! **Not yet measured:** a second host. If one gives different bits, the
//! cause is a remaining platform call, not a reason to add a host pin.
//!
//! # Re-pinned 2026-12-24: no absorption draw when the cross section is zero (gh:#2201)
//!
//! `scatter_ladder_xi` now draws the absorption variate only when the
//! absorption cross section is above zero, as OpenMC does (`src/physics.cpp:146`,
//! commit `0b457a2b9`), so the random stream shifts by one draw after such a
//! collision. Cause shown by putting the old draw back: every old pin returns.
//! Over 64 seeds of this file's surface and hybrid runs, old against new:
//! `k` differs by 0.16 and 1.00 standard errors, hybrid virtual collisions by
//! -1.51 (their seed-to-seed sd is about half the mean, so the single-seed jump
//! in the pinned run is chance). The sphere drivers were not studied by seed.
//!
//! | pin | old k | new k | old -> new |
//! |---|---|---|---|
//! | `hybrid_par2_tentative` | 1.29792 +/- 0.01736 | 1.28898 +/- 0.02143 | `0x90e33a350c9da4df` -> `0x0a93d4e0a92e7a77` |
//! | `hybrid_seq_no_tally` | 1.29792 +/- 0.01736 | 1.28898 +/- 0.02143 | `0x070f808b5bf3d049` -> `0xaf1c61e16ab89cd7` |
//! | `hybrid_seq_progress` | 1.29792 +/- 0.01736 | 1.28898 +/- 0.02143 | `0x3eec53baef4f8b55` -> `0x5907a640a3b75e98` |
//! | `hybrid_seq_real` | 1.29792 +/- 0.01736 | 1.28898 +/- 0.02143 | `0xf1f9b168a5893400` -> `0x9256c4d3e56a38e4` |
//! | `hybrid_seq_tentative` | 1.29792 +/- 0.01736 | 1.28898 +/- 0.02143 | `0x626d9ca8966b09c9` -> `0x4b5449da523205ca` |
//! | `keff_delta_par2` | 1.29604 +/- 0.01025 | 1.24988 +/- 0.01538 | `0x923f6d6241772f9a` -> `0x41ecc8654a0929ad` |
//! | `keff_delta_seq` | 1.30319 +/- 0.01568 | 1.28499 +/- 0.01966 | `0xd3e9cdbaf0546418` -> `0xaf3379320693227b` |
//! | `keff_delta_stepping` | per-generation k | per-generation k | `0xfea9a4f2bd1caaf4` -> `0xd0ab3f0482c70cd5` |
//! | `surface_seq` | 1.28114 +/- 0.04103 | 1.31147 +/- 0.04379 | `0x3a24cbe19840aa68` -> `0xff6465d7c36acf5e` |

#[path = "common/named_material.rs"]
mod named_material;
use named_material::named_material_in;
use outram_mc_libs::outrammc as openmc;
use petir::mathf::RealMath;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::{Direction, Position};
use outram_mc_libs::material::material::{Material};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::pebble_beds::delta_tracking::{
    bounded_delta_flight_visiting, track_to_collision, DeltaStep, Majorant,
};
use outram_mc_libs::pebble_beds::keff_delta::{run_keff_delta_in, DeltaDomain, DeltaPowerIteration};
use outram_mc_libs::physics::compute::ThreadCount;
use outram_mc_libs::physics::keff::{ComputeType, KeffResult, KeffSettings};
use outram_mc_libs::physics::transport_csg::{
    DeltaTallyEstimator,
    SourceBox,
};
use outram_mc_libs::rng::distributions::isotropic_direction;
use outram_mc_libs::tally::filter::FilterKind;
use outram_mc_libs::tally::tally::{ScoreType, Tally};

const TEMP: f64 = 293.6;
const R_OUT: f64 = 5.0;
const R_FUEL: f64 = 2.0;
const R_GRAPHITE: f64 = 3.0;

/// FNV-1a over a stream of `f64` bit patterns.
struct Fp(u64);

impl Fp {
    fn new() -> Self {
        Fp(0xcbf2_9ce4_8422_2325)
    }
    fn u(&mut self, x: u64) {
        for b in x.to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn f(&mut self, x: f64) {
        self.u(x.to_bits());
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
        self.u(r.virtual_collisions);
        self.u(r.collisions);
        self.u(r.lost_locate);
        self.u(r.stuck_events);
        self.u(r.leak_vacuum);
        self.u(r.leak_infinity);
        self.u(r.histories);
    }
    fn tally(&mut self, t: &Tally, n: u64) {
        for b in &t.bins {
            self.f(b.mean(n));
            self.f(b.rel_std_dev(n));
        }
    }
}

/// Print with `DELTA_FP_PRINT=1`; otherwise assert against the pinned value.
fn check(name: &str, got: u64, pinned: u64, detail: &str) {
    if std::env::var("DELTA_FP_PRINT").is_ok() {
        eprintln!("FINGERPRINT {name} = {got:#018x}   ({detail})");
        return;
    }
    assert_eq!(
        got, pinned,
        "{name} moved: {detail}; got {got:#018x}, pinned {pinned:#018x}"
    );
}

fn nuclides() -> Vec<Nuclide> {
    ["U235", "U238", "C0"]
        .iter()
        .map(|n| Nuclide::from_core(n).expect("embedded evaluation"))
        .collect()
}

fn materials() -> Vec<Material> {
    vec![
        named_material_in(&["U235", "U238", "C0"], 1, "fuel", &[("U235", 1.0e-3), ("U238", 4.0e-3), ("C0", 5.0e-2)], TEMP),
        named_material_in(&["U235", "U238", "C0"], 2, "graphite", &[("C0", 8.0e-2)], TEMP),
        named_material_in(&["U235", "U238", "C0"], 3, "dilute gas", &[("C0", 1.0e-5)], TEMP),
    ]
}

/// The zone a point is in, for the `keff_delta` drivers.
fn zone(p: Position) -> Option<usize> {
    let r = p.norm();
    Some(if r < R_FUEL {
        0
    } else if r < R_GRAPHITE {
        1
    } else {
        2
    })
}

/// Reflective sphere holding universe 1's three concentric zones. `delta`
/// decides whether the root cell declares delta tracking; otherwise identical.
fn geometry(delta: bool, fills: &[openmc::Material]) -> openmc::Geometry {
    let outer = openmc::Sphere(openmc::cm_exact(R_OUT)).reflective();
    let fuel = openmc::Sphere(openmc::cm_exact(R_FUEL));
    let graphite = openmc::Sphere(openmc::cm_exact(R_GRAPHITE));
    let t = openmc::at_kelvin(TEMP);
    let cell = |i: usize, region| openmc::Cell::new(&fills[i], region).id(10 + i as i32).temperature(t);
    let pebble = openmc::Universe::new(vec![cell(0, -&fuel), cell(1, !&fuel & -&graphite), cell(2, !&graphite)]).id(1);
    // Id 13 so that, in id order, the root comes after the leaves: the cell
    // filters below name the leaves 0, 1, 2 and the root 3.
    let mut root = openmc::Cell::new(&pebble, -&outer).id(13);
    if delta {
        root = root.delta_tracked(0);
    }
    openmc::Geometry::new(vec![root]).materials(&[&fills[0], &fills[1], &fills[2]]).in_id_order()
}

/// `Model::new` with the nuclides numbered as `nucs` lists them.
fn run_model(geometry: openmc::Geometry, nucs: &[Nuclide], source: SourceBox, settings: &KeffSettings) -> openmc::Model {
    let names: Vec<&str> = nucs.iter().map(|n| n.name.as_str()).collect();
    openmc::Model::new(geometry.nuclide_order(&names), openmc::Settings::from_keff(settings, source))
}

fn grid() -> Vec<f64> {
    let (lo, hi) = (1.0e-5_f64, 2.0e7_f64);
    (0..512)
        .map(|i| (lo.r_ln() + (hi.r_ln() - lo.r_ln()) * i as f64 / 511.0).r_exp())
        .collect()
}

fn majorant(mats: &[Material], nucs: &[Nuclide]) -> Majorant {
    Majorant::over_indices(mats, &[0, 1, 2], nucs, &grid(), 0.1)
}

fn settings(compute: ComputeType, est: DeltaTallyEstimator) -> KeffSettings {
    KeffSettings {
        n_particles: 400,
        n_inactive: 3,
        n_active: 5,
        temperature_k: TEMP,
        seed: 20_261_006,
        compute,
        delta_tally_estimator: est,
        // The pins below fingerprint RAW per-batch tally sums; the default became
        // per-source-particle normalisation on 2026-11-20 (gh:#675), which only
        // rescales them, so the explicit ablation keeps these pins meaningful.
        normalise_tallies: false,
        // The pins were recorded with the source restricted to fissionable
        // material, the default until 2026-12-23 (now OpenMC's: unrestricted).
        source_only_fissionable: true,
        ..KeffSettings::default()
    }
}

fn source() -> SourceBox {
    SourceBox {
        lower: Position::new(-R_OUT, -R_OUT, -R_OUT),
        upper: Position::new(R_OUT, R_OUT, R_OUT),
    }
}

/// Flux and total by cell (the three leaf cells) × material × 2 groups.
fn tally() -> Tally {
    let _n = 3 * 3 * 2 * 2;
    Tally::new(599, "zones", vec![
            FilterKind::cell(vec![0, 1, 2]),
            FilterKind::material(vec![0, 1, 2]),
            FilterKind::energy(vec![1.0e-5, 0.625, 2.0e7]),
        ], vec![ScoreType::Flux, ScoreType::Total])
}

fn describe(r: &KeffResult) -> String {
    format!(
        "k = {:.17} +/- {:.17}, virtual {}",
        r.k_mean, r.k_std, r.virtual_collisions
    )
}

#[test]
fn hybrid_csg_paths_are_bit_identical() {
    let nucs = nuclides();
    let mats = materials();
    let maj = majorant(&mats, &nucs);
    let geom = geometry(true, &mats);
    let seq = ComputeType::CpuSingleThread;
    let par = ComputeType::CpuMultiThread(ThreadCount::Fixed(2));
    let n_active = 5_u64;

    // Surface tracking on the identical model: the unbiased reference.
    let surf = match run_model(geometry(false, &mats), &nucs, source(), &settings(seq, DeltaTallyEstimator::default())).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let mut fp = Fp::new();
    fp.keff(&surf);
    check("surface_seq", fp.0, 0xd75188c2ec8e0651, &describe(&surf));

    let a = match run_model(geom.clone(), &nucs, source(), &settings(seq, DeltaTallyEstimator::default())).majorants(std::slice::from_ref(&maj)).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let mut fp = Fp::new();
    fp.keff(&a);
    check("hybrid_seq_no_tally", fp.0, 0x85c7ce660525c049, &describe(&a));

    for (name, est, pin) in [
        (
            "hybrid_seq_tentative",
            DeltaTallyEstimator::TentativeCollision,
            0xf24b2faef41b0fec_u64,
        ),
        (
            "hybrid_seq_real",
            DeltaTallyEstimator::RealCollision,
            0xaac896fb4ca9eb98,
        ),
    ] {
        let mut t = tally();
        let r = match run_model(geom.clone(), &nucs, source(), &settings(seq, est)).majorants(std::slice::from_ref(&maj)).run_tallied(&nucs, Some(&mut t)) { Ok(r) => r, Err(e) => panic!("{e}") };
        let mut fp = Fp::new();
        fp.keff(&r);
        fp.tally(&t, n_active);
        check(name, fp.0, pin, &describe(&r));
    }

    let mut ks = Vec::new();
    let r = match run_model(geom.clone(), &nucs, source(), &settings(seq, DeltaTallyEstimator::default())).majorants(std::slice::from_ref(&maj)).run_with_progress(&nucs, None, |g| ks.push(g.k)) { Ok(r) => r, Err(e) => e.partial };
    let mut fp = Fp::new();
    fp.keff(&r);
    fp.fs(&ks);
    check("hybrid_seq_progress", fp.0, 0x5beb689e8fcffcbc, &describe(&r));

    let mut t = tally();
    let r = match run_model(geom.clone(), &nucs, source(), &settings(par, DeltaTallyEstimator::default())).majorants(std::slice::from_ref(&maj)).run_tallied(&nucs, Some(&mut t)) { Ok(r) => r, Err(e) => panic!("{e}") };
    let mut fp = Fp::new();
    fp.keff(&r);
    fp.tally(&t, n_active);
    // Re-pinned 2026-11-20 (gh:#686): the parallel driver now folds each chunk's
    // per-history tally batches into one chunk vector before the generation
    // reduction, which changes the floating-point ASSOCIATION of the tally sums
    // (chunk subtotals, then chunks in order; thread-count independent). `k`
    // (1.25160 +/- 0.02114), every counter and the sequential pins are unchanged:
    // restoring the old per-history summation alone reproduces
    // 0x5b8d4e1880b21e77. The hash moves only through the tally means/errors.
    check("hybrid_par2_tentative", fp.0, 0x09013ca66723f316, &describe(&r));
}

#[test]
fn keff_delta_paths_are_bit_identical() {
    let nucs = nuclides();
    let mats = materials();
    let maj = majorant(&mats, &nucs);
    let domain = DeltaDomain::Sphere { radius: R_OUT };
    let seq = settings(ComputeType::CpuSingleThread, DeltaTallyEstimator::default());

    let r = run_keff_delta_in(domain, &mats, &nucs, &maj, zone, &outram_mc_libs::physics::keff::KeffSettings { compute: outram_mc_libs::physics::compute::ComputeType::CpuSingleThread, ..seq.clone() });
    let mut fp = Fp::new();
    fp.keff(&r);
    check("keff_delta_seq", fp.0, 0x6c38d2e29a19794b, &describe(&r));

    let mut it = DeltaPowerIteration::new(domain, &mats, &nucs, &zone, &seq);
    let mut fp = Fp::new();
    while let Some(g) = it.step(&mats, &nucs, &maj, &zone) {
        fp.f(g.k);
        if let Some((m, s)) = g.k_mean {
            fp.f(m);
            fp.f(s);
        }
    }
    check("keff_delta_stepping", fp.0, 0xca08f5bb97e47e2a, "per-generation k");

    let r = run_keff_delta_in(domain, &mats, &nucs, &maj, zone, &outram_mc_libs::physics::keff::KeffSettings { compute: outram_mc_libs::physics::compute::ComputeType::CpuMultiThread(ThreadCount::Fixed(2)), ..seq.clone() });
    let mut fp = Fp::new();
    fp.keff(&r);
    check("keff_delta_par2", fp.0, 0x3edbb335e1d196ab, &describe(&r));
}

#[test]
fn delta_primitives_are_bit_identical() {
    let nucs = nuclides();
    let mats = materials();
    let maj = majorant(&mats, &nucs);
    let bounding = Majorant::bounding(&mats, &nucs, 1.0e-5, 2.0e7, 256, 8, 0.05);

    let mut fp = Fp::new();
    fp.u(maj.len() as u64);
    fp.u(bounding.len() as u64);
    for i in 0..2000 {
        let e = 1.0e-7 * (3.0e7_f64 / 1.0e-7).r_powf(i as f64 / 1999.0);
        fp.f(maj.at(e));
        fp.f(bounding.at(e));
    }
    check("majorants", fp.0, 0x85540f7977432c38, "Majorant::at on 2000 energies");

    // Flights from random points in random directions at random energies,
    // through the three zones, bounded by the reflective sphere's radius.
    let mut seed = 20_261_006_u64;
    let mut fp = Fp::new();
    let mut fp_track = Fp::new();
    for _ in 0..2000 {
        let r0 = Position::new(
            -1.5 + 3.0 * outram_mc_libs::rng::lcg::prn(&mut seed),
            -1.5 + 3.0 * outram_mc_libs::rng::lcg::prn(&mut seed),
            -1.5 + 3.0 * outram_mc_libs::rng::lcg::prn(&mut seed),
        );
        let (dx, dy, dz) = isotropic_direction(&mut seed);
        let u = Direction::new(dx, dy, dz);
        let e = 1.0e-3 * (1.0e10_f64).r_powf(outram_mc_libs::rng::lcg::prn(&mut seed));
        let exit = |p: Position, d: Direction| {
            let b = p.x * d.u + p.y * d.v + p.z * d.w;
            let c = p.norm_sqr() - R_OUT * R_OUT;
            -b + (b * b - c).max(0.0).sqrt()
        };
        let mut visits = Vec::new();
        let urr_seed = seed ^ 0x5eed;
        let step = bounded_delta_flight_visiting(
            r0,
            u,
            e,
            &maj,
            &mats,
            &nucs,
            100_000,
            exit,
            zone,
            &mut seed,
            Some(urr_seed),
            |p, m, s| visits.push((p, m, s)),
        );
        for (p, m, s) in visits {
            fp.fs(&[p.x, p.y, p.z, s]);
            fp.u(m as u64);
        }
        match step {
            DeltaStep::Collision {
                position,
                material,
                virtual_collisions,
                ..
            } => {
                fp.u(1);
                fp.fs(&[position.x, position.y, position.z]);
                fp.u(material as u64);
                fp.u(u64::from(virtual_collisions));
            }
            DeltaStep::Exit {
                position,
                virtual_collisions,
                ..
            } => {
                fp.u(2);
                fp.fs(&[position.x, position.y, position.z]);
                fp.u(u64::from(virtual_collisions));
            }
            DeltaStep::Exhausted { virtual_collisions } => {
                fp.u(3);
                fp.u(u64::from(virtual_collisions));
            }
        }
        let flight = track_to_collision(r0, u, e, &maj, 100_000, &mut seed, |p| {
            (p.norm() < R_OUT)
                .then(|| zone(p).map(|m| mats[m].macro_xs_total(e, &nucs)))
                .flatten()
        });
        fp_track.fs(&[
            flight.position.x,
            flight.position.y,
            flight.position.z,
            flight.distance,
        ]);
        fp_track.u(u64::from(flight.virtual_collisions));
        fp_track.u(u64::from(flight.escaped));
    }
    check("bounded_delta_flight_visiting", fp.0, 0xd760554a806fd3d8, "2000 flights");
    check("track_to_collision", fp_track.0, 0xcf5b54a311837df6, "2000 flights");
}

/// **gh:#677: a cell filter on a CONTAINER cell scores the tentative-collision
/// sites inside a delta-tracked region.** The delta root (cell 3) holds the
/// three leaf cells; the tentative-collision score used to carry only the leaf,
/// so a filter on a container level was not matched (before-change value not re-measured). Now it carries the whole coordinate path and
/// cell 3 sees the same flux as cells 0, 1 and 2 together.
///
/// Result (2026-11-20, 400 x (3 + 5), seed 20261006): leaf flux sums
/// 1.193e5 + 2.758e5 + 1.518e6; container 1.9135e6 (equal to round-off).
#[test]
fn a_container_cell_filter_scores_inside_a_delta_region() {
    let nucs = nuclides();
    let mats = materials();
    let maj = majorant(&mats, &nucs);
    let geom = geometry(true, &mats);
    let run = |cells: Vec<usize>, est: DeltaTallyEstimator| {
        let _n = cells.len();
        let mut t = Tally::new(677, "cells", vec![FilterKind::cell(cells)], vec![ScoreType::Flux]);
        match run_model(geom.clone(), &nucs, source(), &settings(ComputeType::CpuSingleThread, est)).majorants(std::slice::from_ref(&maj)).run_tallied(&nucs, Some(&mut t)) { Ok(r) => r, Err(e) => panic!("{e}") };
        t.bins.iter().map(|b| b.sum).collect::<Vec<f64>>()
    };
    for est in [DeltaTallyEstimator::TentativeCollision, DeltaTallyEstimator::RealCollision] {
    let leaves = run(vec![0, 1, 2], est);
    let container = run(vec![3], est);
    println!("{est:?}: leaf sums {leaves:?}, container {container:?}");
    let total: f64 = leaves.iter().sum();
    assert!(container[0] > 0.0, "container cell must score");
    assert!((container[0] - total).abs() <= 1e-9 * total, "container {} vs leaf sum {}", container[0], total);
    }
}
