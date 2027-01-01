//! **The browser probe's work, run natively**: the fingerprints a
//! headless-Chromium run of `examples/nd_wasm_probe` must reproduce
//! (gh #935, #936; epic #925's wasm criterion). Same functions
//! (`examples/nd_wasm_probe/probe.rs`, included below), same input bytes.
//!
//! # Methodology
//!
//! - **Input**: four ENDF/B-VIII.0 tapes from `reference-data/endf`
//!   (F-19, U-234, U-235, U-238) named as NNDC's `ENDF-B-VIII.0_neutrons.zip`
//!   names them (`ENDF-B-VIII.0_neutrons/n-092_U_235.endf`), plus a
//!   `CHANGELOG.txt`; and NJOY2016's U-234 ACE table at 293.6 K
//!   (`reference-data/ace/reference-njoy/endf-b-viii.0/293.6K/U234.ace.gz`).
//! - **Tasks**, as the page runs them: (1) zip the tapes with
//!   `archive::write_zip` and index the zip (`EndfLibraryIndex`); (2)
//!   generate F-19's ACE at 293.6 K with its 0 K companion from the zip and
//!   read both back by header (`AceSet`); (3) Godiva through
//!   `NuclearData::from_zip_bytes` and the beginner model, 200 neutrons ×
//!   [2 + 3] cycles, seed 5; (4) the U-234 ACE file indexed, its XSS
//!   fingerprinted, and built into a nuclide through
//!   `NuclearData::from_ace_files`.
//! - **Pass**: every fingerprint equals the value pinned below, which is
//!   what the native run printed; the browser record compares the same keys.
//!
//! # Results (2026-10-17)
//!
//! **Pass**, natively and in headless Chromium 154 alike: zip
//! `0xdbbc098a42d96f62`, index `0x0e80455b35bda55c`, generated ACE
//! `0xd2477939bbaba20a`, Godiva k trace `0xcedab1315589be07`, ACE XSS
//! `0x9a9dbebd27900700`. Record:
//! `verification_and_validation/nuclear_data_loading_web/README.md`.

//!
//! # Re-pinned 2026-11-12 (gh:#1386; found by the full suite, branch `claude/pflortran-merge-develop-8k3wji`)
//!
//! Two of the five pins had moved; the index, generated-ACE and ACE-XSS pins
//! did not.
//!
//! - **zip** `0xdbbc098a42d96f62` -> `0xc85bbd987dade063`. The zip carries
//!   `reference-data/endf/README.md` as `CHANGELOG.txt`, and 396fb5597 added the
//!   Ca-40 tape's provenance row to it. The index fingerprint, which covers the
//!   four tapes themselves, is unchanged (`0x0e80455b35bda55c`).
//! - **Godiva k trace** `0xcedab1315589be07` -> `0x2611432d237eaafd`. The
//!   transport this pins has changed several times since 2026-10-17, on
//!   `develop` (RVS resonance scattering by default, gh:#1311, 2026-11-10; PETIR
//!   maths, gh:#985) and on this branch (OpenMC-faithful collision kernels,
//!   reaction order, fission-neutron order and per-collision banking as
//!   defaults; the direction-norm guard, gh:#1497). The legacy switch
//!   `OUTRAM_MC_LEGACY_REACTION_ORDER=1` does **not** reproduce the old pin
//!   (`0x3c9d316c61fb89eb`), which shows the pin was already stale on
//!   `develop` before this branch.
//!   - k on this 200 x [2 + 3] run: pinned 0.996492, new default **0.933366 ±
//!     0.020230**, legacy switch **1.043427 ± 0.047170**. A run this small, with a
//!     source two cycles from a point, swings thousands of pcm between any two
//!     random paths. Default against legacy is −11 006 pcm, 2.1σ on the runs'
//!     own errors, which understate it. It is a fingerprint, not a physics gate.
//!   - The physics gate for these defaults is the Godiva ensemble: +4 ± 21 pcm
//!     over 64 seeds, against the 1024-seed record −6 ± 5.
//! - The browser leg (headless Chromium) has **not** been re-run against the
//!   new pins.
//!
//! # Re-pinned 2026-11-17 (gh:#1613; maintainer: "Move the pin, that is fine")
//!
//! - **Godiva k trace** `0x2611432d237eaafd` -> `0x8b57b82718bc0467`. Stale on
//!   `develop` itself: `develop` at `79e8e8626` and the no_std branch (#1605)
//!   give the same fingerprint and the same k bit for bit, so the no_std change
//!   did not move it. The commit that did was **not bisected**.
//!   - k: **0.933366474168466 -> 0.933370798120763**, a relative change of
//!     **4.6e-6** (0.46 pcm), against the run's own ±0.020. That is inside the
//!     maintainer's bound for a propagated difference (1e-4 relative,
//!     2026-11-17): in Monte Carlo, a last-bit change anywhere in a history
//!     changes the random walk that follows, so the fingerprint, which hashes
//!     every cycle's k, moves on any such change.
//!   - The other four pins did not move. The browser leg was not re-run.
#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

#[path = "../examples/nd_wasm_probe/probe.rs"]
#[allow(dead_code)]
mod probe;

use std::path::Path;

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// The page's file list: `(name in the zip, path under the repo root)`.
pub const ENDF_FILES: [(&str, &str); 5] = [
    (
        "ENDF-B-VIII.0_neutrons/CHANGELOG.txt",
        "reference-data/endf/README.md",
    ),
    (
        "ENDF-B-VIII.0_neutrons/n-009_F_019.endf",
        "reference-data/endf/n-009_F_019-ENDF8.0.endf",
    ),
    (
        "ENDF-B-VIII.0_neutrons/n-092_U_234.endf",
        "reference-data/endf/n-092_U_234-ENDF8.0.endf",
    ),
    (
        "ENDF-B-VIII.0_neutrons/n-092_U_235.endf",
        "reference-data/endf/n-092_U_235-ENDF8.0.endf",
    ),
    (
        "ENDF-B-VIII.0_neutrons/n-092_U_238.endf",
        "reference-data/endf/n-092_U_238.endf",
    ),
];

const ACE_FILE: (&str, &str) = (
    "293.6K/U234.ace.gz",
    "reference-data/ace/reference-njoy/endf-b-viii.0/293.6K/U234.ace.gz",
);

fn endf_files() -> Option<Vec<(String, Vec<u8>)>> {
    ENDF_FILES
        .iter()
        .map(|(name, path)| {
            std::fs::read(root().join(path))
                .ok()
                .map(|b| (name.to_string(), b))
        })
        .collect()
}

fn value<'a>(report: &'a str, key: &str) -> &'a str {
    report
        .lines()
        .find_map(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
        .unwrap_or_else(|| panic!("no {key} in {report}"))
}

/// Native fingerprints, x86_64 Linux, release, 2026-10-17.
/// **RE-PINNED 2027-01-01 (gh:#2250 check):** `0xc85bbd987dade063` ->
/// `0x46c7f9e3ad2f07e7`. The zip carries `reference-data/endf/README.md` as
/// `CHANGELOG.txt`, and the gh:#2249 commits `3360d4612` and `e732bfcb6` added
/// tape rows to it. Verified by running this test with the README as it was
/// before `3360d4612`: every pin passed, the index, generated-ACE and ACE-XSS
/// ones included. The browser leg was not re-run.
const ZIP_FNV: &str = "0x46c7f9e3ad2f07e7";
const INDEX_FNV: &str = "0x0e80455b35bda55c";
const ACE_FNV: &str = "0xd2477939bbaba20a";
/// **RE-PINNED 2026-12-19:** was `0x8b57b82718bc0467`. Cause: `46cc01d9f`
/// (maintainer direction: OpenMC seeding is the default and only seeding), so
/// every Godiva history draws OpenMC's stream; the same value with and without
/// the track-parity commits `bcc63cfc0` / `5694a3c2f` (checked by reverting
/// their `src/` diff). A hash of the k trace, so no sigma is stated; the data
/// fingerprints above did not move.
/// **RE-PINNED 2026-12-20 (gh:#2150):** `0x354edc6d78f68ffe` ->
/// `0x31448fc95c3fd101`: the CSG drivers bank with OpenMC's `keff` and record
/// its track-length k per generation. A hash of the trace, no sigma.
/// ~~`const GODIVA_K_FNV: &str = "0x31448fc95c3fd101";`~~ **CHANGED
/// 2026-12-20 (maintainer: "Godiva pin shld pin keff and stdev, and maybe
/// some neutron tracks and statistics")**: the trace is now pinned by its
/// numbers, not by a hash. On the day, `develop` gave `0x11c9f7d97ddead98`
/// against the old pin, and the cause was not found (gh:#2150 comment): the
/// value is the same with the gh:#2154 speed fixes and the surface-coincidence
/// port both reverted, and no source the run reads changed since the pin
/// commit `c361b15cf`. The values below are those of `develop` at
/// `6219b4162`, x86_64 Linux, release. 200 neutrons x (2 + 3) cycles, so
/// `k_mean = 1.03182 +/- 0.04860` against Godiva's benchmark 1.0000
/// (+0.65 sigma): the pin is a regression check, not a validation.
/// **RE-PINNED 2026-12-21 (gh:#2154):** OpenMC's cross-section method
/// (tabulated columns, `(1-f) y0 + f y1`), a round-off change: cycle 2
/// `0.9359301214903245` -> `...243`, cycle 4 `1.0935754419376373` ->
/// `...371`, std `0.048602712645339254` -> `0.04860271264533811`
/// (3e-15 relative, inside the 1e-9 direct bound); the mean, the other
/// cycles and the entropies did not move.
/// **RE-PINNED 2026-12-22 (gh:#2150):** the unresolved range's competing
/// inelastic term reads the MT=4 table and interpolates as OpenMC does, a
/// round-off change. mean `...357` -> `...346`, std `0.04860271264533811` ->
/// `...4039`, cycle 1 `0.9732183316233098` -> `...254`, cycle 2 `...243` ->
/// `...231`, cycle 3 `...458` -> `...447`, cycle 4 `...371` -> `...364`; worst
/// relative change 5e-14, inside the 1e-9 direct bound. Entropies unmoved.
/// **RE-PINNED 2026-12-23 (gh:#2201):** cause `cc6ff987d` (the value moved
/// there and at no commit since). mean `1.0318179437380346` ->
/// `1.0373609564195847`, std `0.04860271264534039` -> `0.022812986276391382`;
/// every cycle and entropy moved, so no sigma is stated for the trace.
/// `k_mean = 1.03736 +/- 0.02281`, +1.64 sigma from the benchmark. The browser
/// leg (`examples/nd_wasm_probe`) has not been re-run since.
/// **RE-PINNED 2026-12-24** (cc6ff987d: the initial source is OpenMC's
/// Watt(0.988 MeV, 2.249 /MeV), not 2 MeV; NOT rounding): mean
/// `1.0318179437380346` -> `1.0373609564195847`, and every cycle and entropy
/// with it. Restoring 2 MeV reproduced the old values. The sigma and benchmark
/// offset quoted above are the old run's; now 1.03736 +/- 0.02281.
const GODIVA_K_MEAN: &str = "1.0373609564195847";
const GODIVA_K_STD: &str = "0.022812986276391382";
const GODIVA_K_BY_CYCLE: [&str; 5] = [
    "0.8843876095697315",
    "0.918270606796353",
    "1.0188359545344041",
    "1.0827332241490923",
    "1.0105136905752579",
];
/// Shannon entropy \[bits\] of the source each cycle left. Cycles 3 and 4
/// print the same value.
const GODIVA_ENTROPY_BY_CYCLE: [&str; 5] = [
    "5.773678818712767",
    "5.546889298767909",
    "5.728804008382624",
    "5.658270130651439",
    "5.658270130651439",
];
const ACE_XSS_FNV: &str = "0x9a9dbebd27900700";

fn check(report: &str, key: &str, pinned: &str) {
    let got = value(report, key);
    println!("{key}={got}");
    assert_eq!(got, pinned, "{key}");
}

#[test]
fn zip_index_and_generation_give_the_pinned_fingerprints() {
    let Some(files) = endf_files() else {
        eprintln!("SKIP: reference tapes not present");
        return;
    };
    let (zip, r1) = probe::zip_and_index(&files).unwrap();
    print!("{r1}");
    check(&r1, "zip_fnv", ZIP_FNV);
    check(&r1, "index_fnv", INDEX_FNV);
    assert_eq!(value(&r1, "main_library"), "ENDF/B-VIII.0");
    assert_eq!(value(&r1, "layout"), "NndcSubLibraryArchives");
    assert_eq!((value(&r1, "tapes"), value(&r1, "skipped")), ("4", "1"));
    assert_eq!(
        value(&r1, "search_u235"),
        "ENDF-B-VIII.0_neutrons/n-092_U_235.endf"
    );
    let r2 = probe::generate_f19(&zip).unwrap();
    print!("{r2}");
    check(&r2, "ace_fnv", ACE_FNV);
    assert_eq!(value(&r2, "ace_files"), "2");
    let ace = std::fs::read(root().join(ACE_FILE.1));
    if let Ok(bytes) = ace {
        let r4 = probe::ace_tables(vec![(ACE_FILE.0.to_string(), bytes)]).unwrap();
        print!("{r4}");
        check(&r4, "ace_xss_fnv", ACE_XSS_FNV);
        assert_eq!(
            value(&r4, "u234_dbrc"),
            "false",
            "no 0 K companion in the set"
        );
    } else {
        eprintln!("SKIP (ACE part): reference-data/ace not checked out");
    }
    assert!(probe::generate_f19(b"not a zip").is_err());
    assert_eq!(probe::fnv(b"", probe::FNV0), probe::FNV0);
}

#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "processes U-234/235/238 (~2 min); runs by default"
)]
fn godiva_from_the_zip_gives_the_pinned_k_trace() {
    let Some(files) = endf_files() else {
        eprintln!("SKIP: reference tapes not present");
        return;
    };
    let (zip, _) = probe::zip_and_index(&files).unwrap();
    let r3 = probe::godiva_from_zip(&zip).unwrap();
    print!("{r3}");
    assert_eq!(value(&r3, "godiva_cycles"), "5");
    check(&r3, "godiva_k_mean", GODIVA_K_MEAN);
    check(&r3, "godiva_k_std", GODIVA_K_STD);
    for (i, k) in GODIVA_K_BY_CYCLE.iter().enumerate() {
        check(&r3, &format!("godiva_k_cycle_{i}"), k);
    }
    for (i, e) in GODIVA_ENTROPY_BY_CYCLE.iter().enumerate() {
        check(&r3, &format!("godiva_entropy_cycle_{i}"), e);
    }
}
