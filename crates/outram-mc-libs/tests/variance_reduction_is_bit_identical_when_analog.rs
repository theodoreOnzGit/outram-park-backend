// SPDX-License-Identifier: AGPL-3.0-only

//! **The regression pin for GitHub #258** — adding variance reduction must not
//! move a single bit of an analog run.
//!
//! # Why this shape, and why a recorded number rather than a self-comparison
//!
//! #258 threads a statistical weight and a variance-reduction configuration
//! through `transport_history`, which is the routine every recorded V&V number
//! in this crate was measured with — the Godiva `+16 ± 11 pcm`, the `op-tm9f`
//! and `op-og56` ablations, the ICSBEP residuals. If that threading perturbed
//! the RNG stream by so much as one extra draw, every one of those numbers
//! would silently become unreproducible, and nothing else in the suite would
//! notice: a shifted stream gives a *different but equally plausible* `k`.
//!
//! Comparing the new code against itself cannot detect that. So the reference
//! below was measured on the **parent commit** `9b861a861`, before any of #258
//! existed, and is hard-coded here to all 17 significant figures. The test is
//! an exact `f64` equality, not a tolerance — a tolerance would hide exactly
//! the failure this exists to catch.
//!
//! # Methodology
//!
//! Bare HEU sphere at Godiva's critical radius (8.7407 cm), U-235 + U-238 from
//! `reference-data/endf/` at 293.6 K, 2000 histories × [15 inactive + 40
//! active], seed 20260922, single-thread CPU backend, analog settings
//! (`KeffSettings::default()`'s `variance_reduction`).
//!
//! # Results
//!
//! Recorded 2026-09-22 on `9b861a861`:
//!
//! | quantity | value |
//! |---|---|
//! | `k_mean` | `9.91850110380556260e-1` |
//! | `k_std` | `4.20512201888097875e-3` |
//! | first generation | `9.34800339898639976e-1` |
//! | last generation | `9.65455778325547076e-1` |
//!
//! Reproduced bit-for-bit on the #258 tree, and on every later commit up to
//! and including `fa807985f`.
//!
//! ## Re-recorded 2026-09-27: the data moved, not the analog path
//!
//! The pin fingerprints the data as well as the RNG stream. U-235 and U-238
//! come from `reference-data/endf/` through this workspace's own
//! RECONR/BROADR/PURR, and the unresolved-range probability tables are applied
//! by default. So a correction to the data processing moves it, just as an
//! extra RNG draw would. The test was not in the per-commit suite that
//! #325 ran, and was found red on 2026-09-27.
//!
//! **Bisected** over the 220 commits `27d919bad..9cde16109` (restricted to
//! commits touching `njoy-outram-park-fork`, `outram-mc-libs` or the
//! manifests). The first commit giving the new value is `3f141992e`
//! ("write the ACE UNR block, and fix the PURR energy grid it exposed",
//! #325). Its parent `fa807985f` reproduces the table above bit for bit.
//! `3f141992e` changes **no file under `crates/outram-mc-libs/src`**. It moves
//! PURR's unresolved-range energy grid onto NJOY's (`unresr.f90` `rdunf2`:
//! U-235 goes from 14 to 19 energies, U-238's endpoints shift in the 7th
//! figure), so U-235's and U-238's self-shielding factors change and every
//! history that reaches the unresolved range afterwards diverges.
//! Consistent with that, the **first generation is unchanged to the bit**;
//! the streams split later.
//!
//! Recorded on `3f141992e`, and reproduced bit for bit on `9cde16109` and on
//! the #349 `SpeedTier` tree, both at the default `Fast` tier and with the
//! nuclides forced to `Standard`:
//!
//! | quantity | ~~`9b861a861`~~ superseded | from `3f141992e` |
//! |---|---|---|
//! | `k_mean` | ~~`9.91850110380556260e-1`~~ | `9.95570887535907723e-1` |
//! | `k_std` | ~~`4.20512201888097875e-3`~~ | `4.30366582278130655e-3` |
//! | first generation | `9.34800339898639976e-1` | `9.34800339898639976e-1` (unchanged) |
//! | last generation | ~~`9.65455778325547076e-1`~~ | `1.00505888346187144e0` |
//!
//! ## Re-recorded 2026-09-29: URR sampling now follows OpenMC (GitHub #365 audit)
//!
//! Found red after `UrrProbabilityTables::sample` started interpolating
//! between table energies and `Nuclide::xs_at_energy_urr` started rebuilding
//! the total from its partials, both as OpenMC's `calculate_urr_xs` does
//! (verified bit-equal against it in `tests/urr_sampling_vs_openmc.rs`). The
//! same suite was green on the tree immediately before that change, and
//! nothing else in the change touches the ENDF route or the history loop.
//! This is a change in how the unresolved-range data is *applied*, the same
//! class as the #325 re-record above. As then, the **first generation is
//! unchanged to the bit**; the streams split at the first unresolved-range
//! collision.
//!
//! | quantity | from `3f141992e` (superseded) | from the #365 URR change |
//! |---|---|---|
//! | `k_mean` | ~~`9.95570887535907723e-1`~~ | `9.87846147443726119e-1` |
//! | `k_std` | ~~`4.30366582278130655e-3`~~ | `4.45222639842739534e-3` |
//! | first generation | `9.34800339898639976e-1` | `9.34800339898639976e-1` (unchanged) |
//! | last generation | ~~`1.00505888346187144e0`~~ | `1.01397122631396086e0` |
//!
//! The 772 pcm move of this single 2000-history run is one draw's worth of
//! re-randomisation (its `k_std` is 445 pcm and generations are correlated);
//! the 32-seed measurement of the change is `+29 ± 33 pcm` on Godiva, route 4.
//!
//! ## Re-recorded 2026-09-29 (later): delayed-neutron spectra (GitHub #365 audit)
//!
//! Delayed neutrons are now born from their MF=5/455 spectra, which costs one
//! extra uniform per fission, so the stream splits at the first fission and
//! the **first generation moves too**. The cause is proved, not inferred: with
//! the nuclides built through `without_delayed_spectra()` the test reproduces
//! the previous row below **bit for bit**, all four values.
//!
//! | quantity | URR change (superseded) | delayed spectra |
//! |---|---|---|
//! | `k_mean` | ~~`9.87846147443726119e-1`~~ | `9.80966055782988677e-1` |
//! | `k_std` | ~~`4.45222639842739534e-3`~~ | `3.94301558460743561e-3` |
//! | first generation | ~~`9.34800339898639976e-1`~~ | `8.90099543330054144e-1` |
//! | last generation | ~~`1.01397122631396086e0`~~ | `9.88192314096006386e-1` |
//!
//! One 2000-history draw; the 32-seed measurement of the change on Godiva's
//! ENDF route is `+87 ± 37 pcm`.
//!
//! ## Re-recorded 2026-09-29 (later still): correlated angle laws as OpenMC (GitHub #365 audit)
//!
//! Three changes came in together:
//! - the continuum cosine row is now the **nearer** cdf edge of the `E'` bin,
//!   as OpenMC's `CorrelatedAngleEnergy` picks it;
//! - the row's cosine inverse is now OpenMC's quadratic `Tabular::sample`;
//! - Kalbach-Mann `r` and `a` are interpolated.
//!
//! This reaches the ENDF route through the linearised MF=6 Legendre rows of
//! U-235 and U-238 MT=91/16. **No variate is added or removed**, so the first
//! generation moves only in its ninth digit, as the cosines of its continuum
//! collisions shift. The cause is proved, not inferred: with those three
//! changes reverted in place (row `k` always, linear-cdf inverse, no `r`/`a`
//! interpolation), the test reproduces the previous row below **bit for bit**,
//! all four values. The same build carries the interpolation-region port,
//! which is therefore bit-neutral here, as it must be on lin-lin tables.
//!
//! | quantity | delayed spectra (superseded) | correlated angles |
//! |---|---|---|
//! | `k_mean` | ~~`9.80966055782988677e-1`~~ | `9.92702845023975877e-1` |
//! | `k_std` | ~~`3.94301558460743561e-3`~~ | `5.09258853928865312e-3` |
//! | first generation | ~~`8.90099543330054144e-1`~~ | `8.90099531919115061e-1` |
//! | last generation | ~~`9.88192314096006386e-1`~~ | `9.89550193757308016e-1` |
//!
//! This is one 2000-history draw, so the 1174 pcm move is re-randomisation, not
//! the worth of the change. The worth is measured by paired ensembles and
//! recorded in
//! `verification_and_validation/ace_route_physics/correlated_angle_2026-09-29.md`.
//!
//! ## Re-recorded 2026-09-29 (evening): URR band per energy and DBRC as OpenMC (GitHub #407)
//!
//! The URR band now comes from its own stream (`STREAM_URR_PTABLE`, one band
//! per nuclide and energy serving the flight, the nuclide choice and the
//! reaction). The collision no longer draws `prn(seed)` for it, so the
//! transport stream shifts at the first unresolved-range collision. The first
//! generation moves too. DBRC now follows OpenMC's gate and window. **Cause
//! proved:** with `physics/transport_csg.rs` and `physics/scatter.rs` put back
//! to their previous versions (everything else as it now is), the test
//! reproduces the previous row **bit for bit**, all four values.
//!
//! | quantity | correlated angles (superseded) | #407 URR + DBRC |
//! |---|---|---|
//! | `k_mean` | ~~`9.92702845023975877e-1`~~ | `9.89128190214768388e-1` |
//! | `k_std` | ~~`5.09258853928865312e-3`~~ | `5.49770408934844787e-3` |
//! | first generation | ~~`8.90099531919115061e-1`~~ | `9.35484563494561105e-1` |
//! | last generation | ~~`9.89550193757308016e-1`~~ | `9.82661289061869225e-1` |
//!
//! It is one 2000-history draw. The paired worth is on #407.
//!
//! ## Re-recorded 2026-09-30: fission-source combing (GitHub #460)
//!
//! The next generation's source is now drawn by OpenMC's uniform comb
//! (`synchronize_bank`), one variate per generation, instead of `n`
//! independent draws with replacement. That is a transport change, and a
//! deliberate one. The first generation is unchanged, as it must be: the
//! comb acts only between generations. **Cause proved:** with only
//! `transport_csg.rs`'s `resample` put back to the with-replacement draw
//! (the #313, #461 and #463 changes of the same day left in place), the
//! test reproduces the previous row **bit for bit**, all four values.
//!
//! | quantity | #407 URR + DBRC (superseded) | #460 comb |
//! |---|---|---|
//! | `k_mean` | ~~`9.89128190214768388e-1`~~ | `9.88088405842273865e-1` |
//! | `k_std` | ~~`5.49770408934844787e-3`~~ | `3.74932273347360848e-3` |
//! | first generation | `9.35484563494561105e-1` | `9.35484563494561105e-1` (unchanged) |
//! | last generation | ~~`9.82661289061869225e-1`~~ | `1.00328075246550052e0` |
//!
//! The smaller `k_std` is one draw and is not evidence of lower variance.
//!
//! ## Re-recorded 2026-10-18: route 4's data now come from njoy's `process` (GitHub #931)
//!
//! `Nuclide::from_endf_file` now builds its data with `process`. PURR runs at
//! 20 bands / 64 ladders / 10 000 samples after HEATR, where it ran at
//! 20 / 16 / 2000 without HEATR. That is a data change, not a transport
//! change. As with #325, the **first generation is unchanged to the bit**,
//! and the streams split at the first unresolved-range collision.
//!
//! **Cause proved:** with `heu()` building the nuclides through
//! `Nuclide::process_evaluation_pre_931` + `from_processed` (everything else
//! as it now is), the test reproduces the previous row **bit for bit**, all
//! four values (2026-10-18, release, i9-13900K, 67.7 s).
//!
//! | quantity | #460 comb (superseded) | #931 `process` data |
//! |---|---|---|
//! | `k_mean` | ~~`9.88088405842273865e-1`~~ | `9.87289394503252482e-1` |
//! | `k_std` | ~~`3.74932273347360848e-3`~~ | `4.03421054981321567e-3` |
//! | first generation | `9.35484563494561105e-1` | `9.35484563494561105e-1` (unchanged) |
//! | last generation | ~~`1.00328075246550052e0`~~ | `9.83194544269015980e-1` |
//!
//! This is one 2000-history draw. The paired worth on Godiva's route 4 is
//! −0.2 ± 11 pcm over 512 seeds
//! (`verification_and_validation/route4_process_931/README.md`).
//!
//! **What this means for the next failure.** An analog-path regression and a
//! data correction look the same to this test. When it fails, bisect before
//! re-recording, and re-record only when the first bad commit changes data
//! and not transport. The test prints all four values, so re-recording takes
//! one run.
//!
//! The `k` itself is **not** a
//! physics claim — 55 active generations of 2000 histories on a bare sphere is
//! far too noisy to say anything about Godiva, and this file makes no such
//! claim. It is a fingerprint of the RNG stream.
//!
//! # What this does NOT pin
//!
//! That survival biasing is *correct*. It pins only that leaving it off
//! changes nothing. The estimator's unbiasedness is measured separately by
//! `examples/variance_reduction_ablation.rs`.

#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

#[path = "common/named_material.rs"]
mod named_material;
use outram_mc_libs::outrammc as openmc;
use named_material::named_material_in;
use petir::mathf::RealMath;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::BoundaryType;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::keff::{ComputeType, KeffSettings};
use outram_mc_libs::physics::transport_csg::{SourceBox};
use outram_mc_libs::physics::variance_reduction::VarianceReduction;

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

const R_FUEL: f64 = 8.7407;
const TEMP: f64 = 293.6;

/// The pre-#258 analog path on the data as of #931 (`process`, 2026-10-18;
/// re-recorded, see the module docs). Exact, not
/// approximate. The values measured on `9b861a861` itself are kept in the
/// module docs; see "Re-recorded 2026-09-27" there for why these differ.
/// **RE-PINNED 2026-11-09 (gh:#1311; maintainer: resonance scattering on,
/// with upstream's default method RVS).** The resonance-scattering sampler
/// went from DBRC to RVS. Both sample the same 0 K-corrected distribution,
/// but they draw different random numbers, so every history that scatters
/// off a resonant nuclide below 1 keV takes another RNG path. The pin
/// therefore moved, and nothing about the analog path did:
/// - the first generation is still bit-identical (9.354845634945611e-1);
/// - this test passes unchanged on develop without RVS (checked the same
///   day, 2026-11-09, on `484b7f007`);
/// - the new k differs from the old by +565 pcm against a combined σ of
///   620 pcm (0.9σ), i.e. a re-draw.
///
/// The values before, measured with DBRC: k_mean
/// 9.872_893_945_032_524_82e-1, k_std 4.034_210_549_813_215_67e-3, first
/// generation 9.354_845_634_945_611_05e-1, last 9.831_945_442_690_159_80e-1.
// Re-pinned 2026-11-11 (gh:#1386): the OpenMC-faithful collision kernels are the
// transport default. Before: k_mean 0.992937 (k_std 4.69e-3), first generation
// 0.935485, last 0.979643. After: k_mean 0.999782 (k_std 4.41e-3), first 0.911470,
// last 1.061531: +685 pcm, 1.07 sigma (quadrature of the two k_std), so
// re-pinned. The old values were not re-measured under the legacy switch here.
// Re-pinned again 2026-11-11 (gh:#1386, #1444 a, b: OpenMC scatter() reaction
// order + single-cutoff level pick, CSG default). Before: k_mean 0.999782 (k_std
// 4.41e-3), first 0.911470, last 1.061531. After: k_mean 0.994679 (k_std 4.92e-3),
// first 0.947756, last 0.957608: -510 pcm, 0.77 sigma (quadrature of the two
// k_std), so re-pinned. OUTRAM_MC_LEGACY_REACTION_ORDER=1 reproduces the old values.
// Re-pinned again 2026-11-11 (gh:#1386, #1444 d: OpenMC sample_fission_neutron
// order). Before: k_mean 0.994679 (k_std 4.92e-3), first 0.947756, last 0.957608.
// After: k_mean 0.987865 (k_std 4.52e-3), first 0.889782, last 0.954621: -681 pcm,
// 1.02 sigma (quadrature of the two k_std), so re-pinned, not a finding.
// Verified 2026-11-11: the (d) pin above passed (6.3 min) before (c) landed.
// Re-pinned again 2026-11-11 (gh:#1386, #1444 c: OpenMC per-collision
// create_fission_sites banking). Before: k_mean 0.987865 (k_std 4.52e-3), first
// 0.889782, last 0.954621. After: k_mean 0.994298 (k_std 3.73e-3), first 0.910957,
// last 1.014228: +643 pcm, 1.10 sigma (quadrature of the two k_std), so
// re-pinned, not a finding. OUTRAM_MC_LEGACY_FISSION_BANKING=1 reproduces the old
// values (verified 2026-11-11, 5.9 min, passes against the previous pin).
// Re-pinned again 2026-11-14 (gh:#463 items 5, 6, 7, 11: nu_fission as the
// interpolated product nu(E_i) sigma_f(E_i), grid extrapolation, S(a,b) cutoff
// and S(a,b) total, all as OpenMC; this test uses only item 5, a bare U sphere).
// Before: k_mean 0.994298 (k_std 3.73e-3), first 0.910957051, last 1.014228.
// After: k_mean 0.986678 (k_std 3.08e-3), first 0.910960078, last 0.996303:
// -762 pcm, 1.57 sigma (quadrature of the two k_std), so re-pinned, not a
// finding. The first generation moves in the sixth digit (nu_fission shifts by
// ~1e-5 relative) and the streams split from there, exactly as at #931.
// OUTRAM_MC_LEGACY_XS_DETAILS=1 reproduces the old four values bit for bit
// (verified 2026-11-14, 305 s). The worth is priced by a paired ensemble in
// the issue: Godiva +125 +- 38 (new) vs +65 +- 31 (legacy), 16 seeds, +60 +- 49 pcm.
// Re-pinned 2026-12-19 (46cc01d9f, maintainer direction: OpenMC seeding is the
// default and only seeding; the track-parity commits bcc63cfc0 / 5694a3c2f do
// not move it, checked by reverting their src/ diff). Before: k_mean 0.986678
// (k_std 3.08e-3), first 0.910960, last 0.996303. After: k_mean 0.992911 (k_std
// 4.40e-3), first 0.892160, last 0.918299: +623 pcm, 1.16 sigma (quadrature of
// the two k_std), so re-pinned, not a finding. No legacy switch: the old seeding
// was deleted, not kept behind a flag.
// RE-PINNED 2026-12-20 (gh:#2150, maintainer: OpenMC's banking keff and
// estimators by default): mean 0.992911 +/- 4.40e-3 -> 0.995547 +/- 2.87e-3
// (+264 pcm, 0.5 sigma in quadrature), first generation 0.892160 -> 0.893387
// (now the track-length estimate, not the collision production), last
// 0.918299 -> 0.966106. Sites are banked with OpenMC's keff, so the walk
// diverges from the second generation; the std is OpenMC's formula.
// RE-PINNED 2026-12-21 (gh:#2154): OpenMC's cross-section method (tabulated
// columns, `(1-f) y0 + f y1`), round-off: k_mean 9.95546980216596267e-1 ->
// ...596489e-1 (2.2e-16 relative), k_std 2.86980666237898275e-3 ->
// ...237699866e-3 (6.9e-13), last generation 9.66105983559179649e-1 ->
// ...179538e-1 (1.1e-16); the first generation did not move. Inside the
// 1e-9 direct bound.
// RE-PINNED 2026-12-24: the initial source's energy became Watt (OpenMC's
// default) instead of 2 MeV (cc6ff987d; maintainer: tests do not use the
// 2 MeV source). Mean 0.995547 -> 0.991431 (-412 pcm, 1.0 sigma in
// quadrature). Checked: with `source_energy_ev: Some(2.0e6)` this build gives
// 0.9955469802166068, the old pin to 4e-13, so the source energy is the cause.
const K_MEAN_PRE_258: f64 = 9.914_314_898_002_516_42e-1;
const K_STD_PRE_258: f64 = 2.926_582_883_966_607_87e-3;
const K_GEN_FIRST_PRE_258: f64 = 8.829_107_645_839_567_86e-1;
const K_GEN_LAST_PRE_258: f64 = 9.627_446_423_185_613_83e-1;

fn heu() -> Option<Vec<Nuclide>> {
    let base =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference-data/endf");
    let load = |name: &str, f: &str| -> Option<Nuclide> {
        let p = base.join(f);
        p.exists().then_some(())?;
        Nuclide::from_endf_file(&p, name, uom::si::f64::ThermodynamicTemperature::new::<uom::si::thermodynamic_temperature::kelvin>(TEMP), 1.0e-3).ok()
    };
    Some(vec![
        load("U235", "n-092_U_235-ENDF8.0.endf")?,
        load("U238", "n-092_U_238.endf")?,
    ])
}

fn model() -> (Geometry, Vec<Material>) {
    let geom = outram_mc_libs::vv::one_sphere(R_FUEL, BoundaryType::Vacuum, true, Some(TEMP));
    let mats = vec![named_material_in(&["U235", "U238"], 1, "HEU", &[("U235", 4.4994e-2), ("U238", 2.4984e-3)], TEMP)];
    (geom, mats)
}

fn settings() -> KeffSettings {
    KeffSettings {
        temperature_k: TEMP,
        compute: ComputeType::CpuSingleThread,
        // The pins were recorded with the source restricted to fissionable
        // material, the default until 2026-12-23 (now OpenMC's: unrestricted).
        source_only_fissionable: true,
        ..KeffSettings::new(2000, 15, 40).seed(20260922)
    }
}

fn source() -> SourceBox {
    SourceBox {
        lower: Position::new(-R_FUEL, -R_FUEL, -R_FUEL),
        upper: Position::new(R_FUEL, R_FUEL, R_FUEL),
    }
}

/// **THE PIN.** An analog run on the #258 tree must reproduce the pre-#258
/// eigenvalue to the last bit.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "reconstructs U-235 and U-238 from ENDF (~2 min); runs by default"
)]
fn the_analog_path_is_bit_identical_to_the_pre_258_build() {
    let Some(nucs) = heu() else {
        eprintln!("SKIP: ENDF tapes not in this checkout");
        return;
    };
    let (geom, mats) = model();
    let st = settings();
    assert!(
        st.variance_reduction.is_analog(),
        "KeffSettings::default() must be analog; if this changed it is a \
         maintainer decision and every recorded V&V number needs re-measuring"
    );

    let r = match model_new(outram_mc_libs::vv::one_sphere_geometry(R_FUEL, BoundaryType::Vacuum, Some(&mats[0]), Some(TEMP)), &nucs, source(), &st).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    println!("k_mean = {:.17e} (recorded {K_MEAN_PRE_258:.17e})", r.k_mean);
    println!("k_std = {:.17e} (recorded {K_STD_PRE_258:.17e})", r.k_std);
    println!("first generation = {:.17e} (recorded {K_GEN_FIRST_PRE_258:.17e})", r.k_by_generation[0]);
    println!(
        "last generation = {:.17e} (recorded {K_GEN_LAST_PRE_258:.17e})",
        r.k_by_generation.last().unwrap()
    );

    assert_eq!(
        r.k_mean, K_MEAN_PRE_258,
        "the analog eigenvalue moved. #258 threads a weight and a \
         variance-reduction config through the history loop; if the analog \
         path now consumes the RNG stream differently, every recorded V&V \
         number in this crate is unreproducible and none of them would say so."
    );
    assert_eq!(r.k_std, K_STD_PRE_258, "the per-generation spread moved");
    assert_eq!(r.k_by_generation[0], K_GEN_FIRST_PRE_258);
    assert_eq!(
        *r.k_by_generation.last().unwrap(),
        K_GEN_LAST_PRE_258,
        "the last generation moved: the streams diverge somewhere after the start"
    );
    assert_eq!(r.k_by_generation.len(), 55);
}

/// Turning survival biasing on must actually change the run — otherwise the
/// wiring is dead and the ablation below would be comparing a thing to itself.
///
/// This asserts only that the two differ, **not** which is right; unbiasedness
/// is a separate, statistical question measured by the ablation example.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "reconstructs U-235 and U-238 from ENDF (~4 min); runs by default"
)]
fn survival_biasing_is_actually_reachable_from_settings() {
    let Some(nucs) = heu() else {
        eprintln!("SKIP: ENDF tapes not in this checkout");
        return;
    };
    let (geom, mats) = model();

    let analog = match model_new(outram_mc_libs::vv::one_sphere_geometry(R_FUEL, BoundaryType::Vacuum, Some(&mats[0]), Some(TEMP)), &nucs, source(), &settings()).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let biased_settings = KeffSettings {
        variance_reduction: VarianceReduction {
            survival_biasing: true,
            ..VarianceReduction::default()
        },
        ..settings()
    };
    assert!(!biased_settings.variance_reduction.is_analog());
    let biased = match model_new(outram_mc_libs::vv::one_sphere_geometry(R_FUEL, BoundaryType::Vacuum, Some(&mats[0]), Some(TEMP)), &nucs, source(), &biased_settings).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };

    println!(
        "analog k = {:.6} +/- {:.6}; survival-biased k = {:.6} +/- {:.6}",
        analog.k_mean, analog.k_std, biased.k_mean, biased.k_std
    );
    assert_ne!(
        analog.k_mean, biased.k_mean,
        "survival biasing changed nothing at all — the setting is not wired to \
         the transport kernel, and the ablation would be measuring noise"
    );
    // A sanity bound, deliberately loose: the two are different ESTIMATORS of
    // the same eigenvalue, so they must land in the same neighbourhood. This
    // is not the unbiasedness measurement.
    let sigma = (analog.k_std.r_powi(2) + biased.k_std.r_powi(2)).sqrt();
    let dev = (analog.k_mean - biased.k_mean).abs() / sigma;
    println!("difference = {:+.0} pcm ({dev:.2} sigma)", 1.0e5 * (biased.k_mean - analog.k_mean));
    assert!(
        dev < 5.0,
        "survival biasing moved k by {dev:.2} sigma. The two estimators must \
         agree within statistics; a resolved difference is a BIAS, not a \
         variance saving."
    );
}
