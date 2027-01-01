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
use njoy_outram_park_fork::endf::tape::Tape;
use njoy_outram_park_fork::heatr::HeatrIzapCarry;
use njoy_outram_park_fork::process::{cross_sections, CrossSectionSettings, NuclearCrossSections};
use uom::si::f64::ThermodynamicTemperature as Temperature;
use uom::si::thermodynamic_temperature::kelvin;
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
        // Bit parity needs NJOY2016.80's `izap` carry-over (B-11, gh:#2250).
        heatr_izap_carry: HeatrIzapCarry::Njoy201680Bug,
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

// ── The typed route runs the same pipeline (gh:#2250) ────────────────────
//
// Methodology: the same evaluation goes through `run_deck` (pinned above to
// NJOY2016.80), `NuclearCrossSections::from_deck` with the same deck, and
// `process::cross_sections` with `openmc_make_ace()` and no deck at all; the Type 2 bytes are
// compared (the typed table takes the deck's comment and date first, which
// are card text, not data). Pass: equal in every byte. B-11 also checks both
// `HeatrIzapCarry` variants.

/// The deck's table from `run_deck`, or `None` when the tape is absent.
fn deck_table(source: &std::path::Path, mat: i32, carry: HeatrIzapCarry) -> Vec<u8> {
    let work = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => panic!("no work directory: {e}"),
    };
    if let Err(e) = std::fs::copy(source, work.path().join("tape20")) {
        panic!("cannot copy {}: {e}", source.display());
    }
    let options = DeckOptions {
        workdir: Some(work.path().to_path_buf()),
        run_date: Some("12/31/26".into()),
        heatr_izap_carry: carry,
        ..DeckOptions::default()
    };
    match run_deck(&deck(mat), &options) {
        Ok(run) => assert_eq!(run.blocked, None),
        Err(e) => panic!("the deck failed: {e}"),
    }
    match std::fs::read(work.path().join("tape27")) {
        Ok(b) => b,
        Err(e) => panic!("no ACE table: {e}"),
    }
}

fn typed_routes_equal_the_deck(file: &str, mat: i32, carry: HeatrIzapCarry) {
    let Some(source) = reference_endf_or_skip(file, "typed route parity") else {
        return;
    };
    let expected = deck_table(&source, mat, carry);
    let endf = match std::fs::File::open(&source).map_err(Into::into).and_then(Tape::read) {
        Ok(t) => t,
        Err(e) => panic!("{file}: {e}"),
    };

    let options = DeckOptions { run_date: Some("12/31/26".into()), heatr_izap_carry: carry, ..DeckOptions::default() };
    let from_deck = match NuclearCrossSections::from_deck(&deck(mat), &endf, &options) {
        Ok(x) => x,
        Err(e) => panic!("{file}: from_deck: {e}"),
    };
    assert_eq!(from_deck.settings.heatr_izap_carry, carry);
    assert!(from_deck.settings.gaspr && from_deck.settings.heatr);
    let mut table = match from_deck.to_ace() {
        Ok(t) => t,
        Err(e) => panic!("{file}: to_ace: {e}"),
    };
    let (comment, date) = (table.comment.clone(), table.date.clone());
    match table.to_type2_bytes() {
        Ok(b) => assert!(b == expected, "{file}: from_deck differs from run_deck"),
        Err(e) => panic!("{file}: {e}"),
    }

    let settings = CrossSectionSettings::default().openmc_make_ace().with_ace_suffix(1).with_heatr_izap_carry(carry);
    let typed = match cross_sections(&endf, Temperature::new::<kelvin>(293.6), &settings) {
        Ok(x) => x,
        Err(e) => panic!("{file}: cross_sections: {e}"),
    };
    table = match typed.to_ace() {
        Ok(t) => t,
        Err(e) => panic!("{file}: to_ace: {e}"),
    };
    table.comment = comment;
    table.date = date;
    match table.to_type2_bytes() {
        Ok(b) => assert!(b == expected, "{file}: cross_sections differs from run_deck"),
        Err(e) => panic!("{file}: {e}"),
    }
}

#[test]
fn typed_routes_equal_the_deck_on_o18_awr() {
    // O-18's MF=1 and MF=3/MT=2 AWR differ; the deck broadens with MF=3's.
    typed_routes_equal_the_deck("n-008_O_018-ENDF8.0.endf", 831, HeatrIzapCarry::Clean);
}

#[test]
fn typed_routes_equal_the_deck_on_b11_clean() {
    typed_routes_equal_the_deck("n-005_B_011-ENDF8.0.endf", 528, HeatrIzapCarry::Clean);
}

#[test]
fn typed_routes_equal_the_deck_on_b11_with_njoys_carry() {
    typed_routes_equal_the_deck("n-005_B_011-ENDF8.0.endf", 528, HeatrIzapCarry::Njoy201680Bug);
}

/// The default is not NJOY2016.80 on B-11: its MT=316 heating changes with
/// the carry-over, and nothing changes the table's size.
#[test]
fn b11_izap_variants_differ() {
    let Some(source) = reference_endf_or_skip("n-005_B_011-ENDF8.0.endf", "izap variants") else {
        return;
    };
    assert_eq!(HeatrIzapCarry::default(), HeatrIzapCarry::Clean);
    let clean = deck_table(&source, 528, HeatrIzapCarry::Clean);
    let upstream = deck_table(&source, 528, HeatrIzapCarry::Njoy201680Bug);
    assert_eq!(clean.len(), upstream.len());
    let differing = clean.chunks(8).zip(upstream.chunks(8)).filter(|(a, b)| a != b).count();
    println!("B-11: {differing} 8-byte words differ between the izap variants, FNV clean {:#x}", fnv1a(&clean));
    assert!(differing > 0);
}

/// OpenMC's `make_ace` deck for two temperatures (gh:#2255): one RECONR,
/// BROADR, HEATR, GASPR and PURR run over both, then one ACER card each.
fn two_temperature_deck(mat: i32) -> String {
    let acer = |t: &str, unit: i32| {
        format!("acer /\n20 26 0 {unit} {}\n1 0 2 .01 /\n'parity'/\n{mat} {t}\n1 1 1/\n/\n", unit + 1)
    };
    format!(
        "reconr /\n20 21\n'pendf'/\n{mat} 2/\n0.001/\n'material'/\n'parity'/\n0/\n\
         broadr /\n20 21 22\n{mat} 2 0 0 0. /\n0.001/\n293.6 900.0\n0/\n\
         heatr /\n20 22 23 /\n{mat} 4 0 0 1 0 0/\n302 318 402 444 /\n\
         heatr /\n20 22 24 /\n{mat} 4 0 0 0 0 0/\n302 318 402 444 /\n\
         gaspr /\n20 24 25 /\n\
         purr /\n20 25 26 /\n{mat} 2 1 20 64 /\n293.6 900.0\n1.e10\n0/\n\
         {}{}stop\n",
        acer("293.6", 27),
        acer("900.0", 29)
    )
}

/// Both tables of a two-temperature deck on Zn-70 (`LSSF = 1`), against the
/// ones NJOY2016.80 wrote for the same deck and tape on 2027-01-01. The
/// second is the one the port refused before gh:#2255, and it needs HEATR's
/// and GASPR's sections of the second temperature block.
#[test]
fn zn70_two_temperatures() {
    let Some(source) = reference_endf_or_skip("n-030_Zn_070-ENDF8.0.endf", "ACE deck parity") else {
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
        run_date: Some("01/01/27".into()),
        heatr_izap_carry: HeatrIzapCarry::Njoy201680Bug,
    };
    match run_deck(&two_temperature_deck(3043), &options) {
        Ok(run) => assert_eq!(run.blocked, None, "a module did not run"),
        Err(e) => panic!("the deck failed: {e}"),
    }
    for (unit, length, hash) in [
        ("tape27", 2_072_636, 0xcaae_17d4_c3e2_dfd9_u64),
        ("tape29", 2_002_108, 0x1faa_02ed_f79a_59a0),
    ] {
        let ace = match std::fs::read(work.path().join(unit)) {
            Ok(b) => b,
            Err(e) => panic!("{unit}: no ACE table was written: {e}"),
        };
        assert_eq!((ace.len(), fnv1a(&ace)), (length, hash), "{unit}: differs from NJOY2016.80's");
    }
}
