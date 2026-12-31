// SPDX-License-Identifier: AGPL-3.0-only
//! Whole-deck ACE byte parity against NJOY2016.80 (gh:#2249).
//!
//! # Methodology
//! Each case runs OpenMC 0.16.0's `make_ace` neutron deck
//! (RECONR, BROADR, HEATR local, HEATR non-local, GASPR, PURR, ACER; 293.6 K,
//! tolerance 0.001), with the ACER card asking for a Type-2 table so that no
//! digit is rounded away, through [`run_deck`] on one ENDF/B-VIII.0 tape. The
//! ACE bytes are compared with those NJOY2016.80 (`ab27c641`, gfortran 13.3,
//! Release) wrote for the same deck and tape, through their length and FNV-1a
//! 64. No tolerance. The reference was generated on 2026-12-31 and the run date
//! is fixed to it.
//!
//! # Results (2026-12-31, x86_64 Linux)
//! All sixteen tables are byte-identical. Each tape is here because it differed
//! before a fix:
//!
//! | tape | what was wrong in the port |
//! |---|---|
//! | n-1, H-3, He-4 | ACER's threshold for a tabulated-on-the-union-grid section |
//! | O-18 | BROADR's `awr` (MF=3/MT=2, `broadr.f90:439-444`) |
//! | Ar-37 | RECONR's same-energy tolerance below 1 eV |
//! | Ne-22 | PURR's `dmin = 100000` cap (`purr.f90:1864`) |
//! | B-11 | `izap` surviving from the first HEATR run into the second |
//! | Mo-92 | GASPR's MT=203-207 appended to the evaluation's own, not replacing them |
//! | Ag-118m1 | `unionx` zeroes a section's first value above the bottom of the grid (`acefc.f90:1800`) |
//! | Rh-103 | the header AWR is the MF=12 LO=2 section's (`acefc.f90:4175`, `:4948`) |
//! | Nd-144 | PURR's `rann` multiplies by the reciprocal of 2^31-1 |
//! | Nd-150 | `emerge`'s start rule for a redundant sum depends on the order of its parts |
//! | Hf-182 | MT=3 rebuilt as a sum, and kept, where MF=12/MT=3 exists |
//! | Pt-192 | PURR's `intr2` extrapolates below a sequence's first energy |
//! | Pb-206 | a repeated MT=1 energy is nudged down on BROADR's union grid (`broadr.f90:483`) |
//! | Pu-245 | MT=456 is delayed-neutron data only when MT=455 is present |
//!
//! The whole library is swept by
//! `verification_and_validation/ace_library_parity/`.

// The pins are exact bytes, and were taken on this platform.
#![cfg(all(feature = "long-tests", target_os = "linux", target_arch = "x86_64"))]

use njoy_outram_park_fork::deck::{run_deck, DeckOptions};
use njoy_outram_park_fork::reference_data::reference_endf_or_skip;

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn deck(mat: i32) -> String {
    format!(
        "reconr /\n20 21\n'pendf'/\n{mat} 2/\n0.001/\n'material'/\n'parity'/\n0/\n\
         broadr /\n20 21 22\n{mat} 1 0 0 0. /\n0.001/\n293.6\n0/\n\
         heatr /\n20 22 23 /\n{mat} 4 0 0 1 0 0/\n302 318 402 444 /\n\
         heatr /\n20 22 24 /\n{mat} 4 0 0 0 0 0/\n302 318 402 444 /\n\
         gaspr /\n20 24 25 /\n\
         purr /\n20 25 26 /\n{mat} 1 1 20 64 /\n293.6\n1.e10\n0/\n\
         acer /\n20 26 0 27 28\n1 0 2 .01 /\n'parity'/\n{mat} 293.6\n1 1 1/\n/\nstop\n"
    )
}

fn check(tape: &str, mat: i32, length: usize, hash: u64) {
    let Some(source) = reference_endf_or_skip(tape, "ACE deck parity") else {
        return;
    };
    let work = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => panic!("no work directory: {e}"),
    };
    if let Err(e) = std::fs::copy(&source, work.path().join("tape20")) {
        panic!("cannot copy {} into the work directory: {e}", source.display());
    }
    let options = DeckOptions {
        workdir: Some(work.path().to_path_buf()),
        parse_only: false,
        run_date: Some("12/31/26".into()),
    };
    match run_deck(&deck(mat), &options) {
        Ok(run) => assert_eq!(run.blocked, None, "{tape}: a module did not run"),
        Err(e) => panic!("{tape}: the deck failed: {e}"),
    }
    let ace = match std::fs::read(work.path().join("tape27")) {
        Ok(b) => b,
        Err(e) => panic!("{tape}: no ACE table was written: {e}"),
    };
    assert_eq!((ace.len(), fnv1a(&ace)), (length, hash), "{tape}: ACE table differs from NJOY2016.80's");
}

#[test]
fn free_neutron() {
    check("n-000_n_001-ENDF8.0.endf", 25, 38676, 0xe0b8_db6d_b11a_66c0);
}

#[test]
fn h3() {
    check("n-001_H_003-ENDF8.0.endf", 131, 142_900, 0xab6b_9f44_e170_8756);
}

#[test]
fn he4() {
    check("n-002_He_004-ENDF8.0.endf", 228, 146_876, 0xcd3e_2259_93c6_b53e);
}

#[test]
fn b11() {
    check("n-005_B_011-ENDF8.0.endf", 528, 1_481_292, 0x537a_d6db_d473_c450);
}

#[test]
fn o18() {
    check("n-008_O_018-ENDF8.0.endf", 831, 87308, 0xe73a_a911_6c4e_f646);
}

#[test]
fn ne22() {
    check("n-010_Ne_022-ENDF8.0.endf", 1031, 2_108_500, 0x2331_c99f_8c7a_e236);
}

#[test]
fn ar37() {
    check("n-018_Ar_037-ENDF8.0.endf", 1828, 3_492_732, 0x3617_487b_9e5f_cabe);
}

#[test]
fn mo92() {
    check("n-042_Mo_092-ENDF8.0.endf", 4225, 2_465_068, 0x6a8c_3574_9c4d_6d8a);
}

#[test]
fn rh103() {
    check("n-045_Rh_103-ENDF8.0.endf", 4525, 4_506_204, 0x7538_4b8c_f24b_d54c);
}

#[test]
fn ag118m1() {
    check("n-047_Ag_118m1-ENDF8.0.endf", 4759, 1_540_876, 0x61b6_4332_1c1a_cc02);
}

#[test]
fn nd144() {
    check("n-060_Nd_144-ENDF8.0.endf", 6031, 3_502_348, 0x3b84_26d0_3f89_8172);
}

#[test]
fn nd150() {
    check("n-060_Nd_150-ENDF8.0.endf", 6049, 3_509_628, 0x4ec9_5076_19a9_4bc9);
}

#[test]
fn hf182() {
    check("n-072_Hf_182-ENDF8.0.endf", 7249, 833_052, 0xb20b_b721_7a95_710a);
}

#[test]
fn pt192() {
    check("n-078_Pt_192-ENDF8.0.endf", 7831, 9_693_756, 0x70de_c896_8919_1d1e);
}

#[test]
fn pb206() {
    check("n-082_Pb_206-ENDF8.0.endf", 8231, 10_449_460, 0x54e3_5105_f967_2cc3);
}

#[test]
fn pu245() {
    check("n-094_Pu_245-ENDF8.0.endf", 9455, 2_574_348, 0x38b4_f1da_bf1a_459a);
}
