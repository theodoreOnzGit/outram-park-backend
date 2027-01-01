// Reads reference files or the deck work directory: needs `std` (gh:#1592).
#![cfg(feature = "std")]

// SPDX-License-Identifier: AGPL-3.0-only
//! **GROUPR with several materials (card 10) and an input GENDF (`ngout1`),
//! whole decks against NJOY2016.80** (gh:#1370).
//!
//! # Methodology
//!
//! No upstream deck uses card 10 or `ngout1`. So decks of our own are run by the
//! NJOY2016.80 binary (`NJOY2016_ROOT/build/njoy`) and by [`run_deck`] on the same
//! tape: ENDF/B-VIII.0 H-2 (MAT 128, NJOY2016's `tests/resources`) and Li-6 (MAT
//! 325, `reference-data/endf/`), joined in the test into one tape (H-2 through
//! its MEND, then Li-6 after its label). `NG3` adds C-12 (MAT 625) after them.
//! Each deck runs MODER, RECONR on every material (`err = 0.005`), then GROUPRs
//! at 0 K with LANL-30 (`ign = 3`), `iwt = 3`, `lord = 1` and one sigma-zero.
//!
//! - `MM1`: MAT 128 with `3/ 6 2/`, card 10 MAT 325 with `3/ 6 2/`, then `0/`; the
//!   GENDF on text unit 24.
//! - `NG` (`MM1`'s deck plus two GROUPRs on `ngout1 = 24`): unit 25 replaces MAT
//!   325 with `3 1/ 3 2/` (label 120 copies 128, skips 325's block; `totend` copies
//!   the TEND); unit 26 replaces MAT 128 (label 120 backs up at 325, which `totend`
//!   copies).
//! - `NGB`: `NG`'s first two GROUPRs with blocked-binary GENDFs (`-24`, `-25`),
//!   then MODER to text units 34 and 35.
//! - `NG3` (`iaddmt = 1`): unit 24 holds 128 and 625; the second GROUPR runs 128
//!   (`3 1/`) and card 10 `-325` (`3 2/ 3 102/`). Label 120 backs up at 625, so the
//!   "add" copies **625's** head and sections around 325's new ones: upstream's own
//!   defined result for a material that is not on `ngout1`.
//!
//! The first version of these decks used Be-9 (MAT 425) as the second material.
//! Be-9 alone, with no card 10, differs from NJOY2016 in MF=6 MT=2
//! ([`be9_alone_control`]): first 39 lines, from the AWR `getdis` takes (MF=4's,
//! now followed), and then ~~6 lines in the 7th figure, still open~~ **CORRECTED
//! 2026-11-24:** 6 lines from `alpha` and `thresh`, which keep `getsig`'s MF=3 AWR;
//! now identical (see the test).
//!
//! Pass criterion: every compared unit identical line for line, compared as
//! strings, and the deck runs to its `stop`. A case skips with a message when the
//! NJOY clone or a tape is absent.
//!
//! Refusals (no comparison; NJOY2016 run on both, 2026-11-14): a negative first
//! `matb` with `ngout1 = 0` makes NJOY2016 loop forever (label 170 reads `nendf`'s
//! label as a head), and with `ngout1 /= 0` stop in `findf`; a card-10 `-matb` that
//! is on `ngout1` makes label 120 skip it and the head copy run off the TEND
//! ("Fortran runtime error: End of file").
//!
//! # Prediction (posted on gh:#1370 before the first run)
//!
//! Every compared unit identical; the negative-first-`matb` deck refused.
//!
//! # Results (2026-11-14, NJOY2016.80, release; compared as strings)
//!
//! - `MM1` unit 24: identical, 1062 lines.
//! - `NG` units 24, 25, 26: identical, 1062, 455 and 877 lines.
//! - `NGB` units 34, 35: identical, 1062 and 455 lines.
//! - `NG3` units 24, 25: identical, 716 and 470 lines.
//! - Ablations: label 410 skipping instead of copying makes `NG3` unit 25 differ in
//!   387 of 470 lines. Resetting `nsh` on copied END lines makes `NG` units 25 and 26
//!   differ in 310 and 733 lines, and `NG3` unit 25 in 369; `NGB`, which is binary,
//!   is unchanged.
//! - `PB` (F-19, explicit `mfd = 21` and `25`): identical, 235 lines, on the first
//!   run. NJOY's GENDF holds MF=21 MT 28 and 103 (36 and 44 lines) and MF=25 MT 22
//!   and 107 (70 and 53). Ablation: with `mfd = 21` selecting the neutron
//!   (`zad = 1`), the run stops in `getmf6` ("desired particle not found"; MT 103 has
//!   only a proton subsection).
//!
//! Record: deck-driver README §35b; predictions and results on gh:#1370.

use std::path::{Path, PathBuf};

use njoy_outram_park_fork::deck::{run_deck, DeckOptions};

mod common;

fn njoy_root() -> PathBuf {
    std::env::var("NJOY2016_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("upstream_source/NJOY2016"))
}

/// The line numbers (0-based) where `a` and `b` differ, as strings.
fn differing(a: &str, b: &str) -> Vec<usize> {
    let (al, bl): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    (0..al.len().max(bl.len())).filter(|&i| al.get(i) != bl.get(i)).collect()
}

/// The tapes joined into one ENDF tape: the first through its MEND, each later
/// one after its label. `None` if one is missing.
fn joined(paths: &[PathBuf]) -> Option<String> {
    let mut out = String::new();
    for (k, p) in paths.iter().enumerate() {
        let t = std::fs::read_to_string(p).ok()?;
        let lines: Vec<&str> = t.lines().collect();
        let body = &lines[usize::from(k > 0)..lines.len() - 1];
        for l in body {
            out.push_str(l);
            out.push('\n');
        }
    }
    let last = std::fs::read_to_string(paths.last()?).ok()?;
    out.push_str(last.lines().last()?);
    out.push('\n');
    Some(out)
}

fn resource(name: &str) -> PathBuf {
    njoy_root().join("tests/resources").join(name)
}

fn reference(name: &str) -> PathBuf {
    njoy_outram_park_fork::reference_data::reference_endf(name).unwrap_or_else(|| PathBuf::from(name))
}

/// H-2 + Be-9 (the control's tape).
fn h2_be9() -> Vec<PathBuf> {
    vec![resource("n-001_H_002-ENDF8.0.endf"), resource("n-004_Be_009-ENDF8.0.endf")]
}

/// H-2 + Li-6.
fn h2_li6() -> Vec<PathBuf> {
    vec![resource("n-001_H_002-ENDF8.0.endf"), reference("n-003_Li_006-ENDF8.0.endf")]
}

const RECONR_BE: &str = "moder\n20 -21/\nreconr\n-21 -22/\n'h2 be9'/\n128 0/\n0.005/\n425 0/\n0.005/\n0/\n";
const RECONR2: &str = "moder\n20 -21/\nreconr\n-21 -22/\n'h2 li6'/\n128 0/\n0.005/\n325 0/\n0.005/\n0/\n";

/// GROUPR's cards from card 2 on for one material at 0 K (`matb` signed).
fn g2(matb: i32, title: &str) -> String {
    format!("{matb} 3 0 3 1 1 1 1/\n'{title}'/\n0.0/\n1.0e10/\n")
}

/// Run `deck` on `tape` in NJOY2016.80 and here and compare `units` line for line.
/// Returns `(lines, differing)` per unit; `None`: skipped.
fn run_both(tag: &str, deck: &str, tape: &[PathBuf], units: &[i32]) -> Option<Vec<(usize, usize)>> {
    let root = njoy_root();
    let bin = root.join("build/njoy");
    if !bin.exists() {
        eprintln!("skip: {} not present (set NJOY2016_ROOT)", bin.display());
        return None;
    }
    let Some(text) = joined(tape) else {
        eprintln!("skip: a tape of {tape:?} is not present");
        return None;
    };
    let tmp = std::env::temp_dir().join(format!("njoy_deck_gm_{tag}_{}", std::process::id()));
    let (ours, theirs) = (tmp.join("ours"), tmp.join("njoy"));
    for d in [&ours, &theirs] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("tape20"), &text).unwrap();
    }
    std::fs::write(theirs.join("deck"), deck).unwrap();
    let (ok, date) = common::run_njoy_dated(&bin, &theirs);
    assert!(ok, "NJOY2016 binary failed on {tag}");
    let run = run_deck(deck, &DeckOptions { workdir: Some(ours.clone()), parse_only: false, run_date: Some(date.clone()), ..DeckOptions::default() }).unwrap();
    assert_eq!(run.blocked, None, "{tag} must run to its end");
    let mut out = Vec::new();
    for &n in units {
        let read = |d: &Path| std::fs::read_to_string(d.join(format!("tape{n}"))).unwrap_or_default();
        let (a, b) = (read(&ours), read(&theirs));
        let d = differing(&a, &b);
        println!("{tag} unit {n}: {} differing lines of {}", d.len(), b.lines().count());
        for &i in d.iter().take(6) {
            println!("  line {}\n  ours: {:?}\n  njoy: {:?}", i + 1, a.lines().nth(i), b.lines().nth(i));
        }
        assert!(!b.is_empty(), "{tag}: NJOY2016 wrote no unit {n}");
        out.push((b.lines().count(), d.len()));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Some(out)
}

fn assert_identical(tag: &str, r: Option<Vec<(usize, usize)>>) {
    if let Some(v) = r {
        assert!(v.iter().all(|&(_, d)| d == 0), "{tag}: differs from NJOY2016.80: {v:?}");
    }
}

fn mm1_cards() -> String {
    format!("{RECONR2}groupr\n-21 -22 0 24/\n{}3/\n6 2/\n0/\n325/\n3/\n6 2/\n0/\n0/\n", g2(128, "two mats"))
}

/// `MM1`: two materials in one GROUPR run (card 10).
#[test]
fn mm1_groupr_two_materials() {
    let deck = format!("{}stop\n", mm1_cards());
    assert_identical("mm1", run_both("mm1", &deck, &h2_li6(), &[24]));
}

/// `NG`: replace the second, then the first, material of an input GENDF.
#[test]
fn ng_groupr_input_gendf_replaces_a_material() {
    let deck = format!(
        "{}groupr\n-21 -22 24 25/\n{}3 1/\n3 2/\n0/\n0/\ngroupr\n-21 -22 24 26/\n{}3 1/\n3 2/\n0/\n0/\nstop\n",
        mm1_cards(),
        g2(325, "replace 325"),
        g2(128, "replace 128")
    );
    assert_identical("ng", run_both("ng", &deck, &h2_li6(), &[24, 25, 26]));
}

/// `NGB`: `NG`'s first replacement on blocked-binary GENDFs, then MODER to text.
#[test]
fn ngb_groupr_input_gendf_binary() {
    let deck = format!(
        "{RECONR2}groupr\n-21 -22 0 -24/\n{}3/\n6 2/\n0/\n325/\n3/\n6 2/\n0/\n0/\n\
         groupr\n-21 -22 -24 -25/\n{}3 1/\n3 2/\n0/\n0/\nmoder\n-24 34/\nmoder\n-25 35/\nstop\n",
        g2(128, "two mats"),
        g2(325, "replace 325")
    );
    assert_identical("ngb", run_both("ngb", &deck, &h2_li6(), &[34, 35]));
}

/// `NG3`: `iaddmt = 1` on a material that is not on `ngout1` (H-2, Li-6, C-12).
#[test]
fn ng3_groupr_add_to_a_material_not_on_ngout1() {
    let tapes = vec![resource("n-001_H_002-ENDF8.0.endf"), reference("n-003_Li_006-ENDF8.0.endf"), reference("n-006_C_012-ENDF8.0.endf")];
    let deck = format!(
        "moder\n20 -21/\nreconr\n-21 -22/\n'h2 li6 c12'/\n128 0/\n0.005/\n325 0/\n0.005/\n625 0/\n0.005/\n0/\n\
         groupr\n-21 -22 0 24/\n{}3/\n6 2/\n0/\n625/\n3/\n6 2/\n0/\n0/\n\
         groupr\n-21 -22 24 25/\n{}3 1/\n0/\n-325/\n3 2/\n3 102/\n0/\n0/\nstop\n",
        g2(128, "two mats"),
        g2(128, "add 325")
    );
    assert_identical("ng3", run_both("ng3", &deck, &tapes, &[24, 25]));
}

/// A negative first `matb` with `ngout1 = 0`: refused by name (NJOY2016 never
/// returns from label 170 on it, so it is not run there).
#[test]
fn negative_first_matb_without_ngout1_is_refused() {
    let deck = format!("{RECONR2}groupr\n-21 -22 0 24/\n{}3 1/\n0/\nstop\n", g2(-128, "auto"));
    let Some(text) = joined(&h2_li6()) else { return };
    let dir = std::env::temp_dir().join(format!("njoy_deck_gm_auto_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tape20"), text).unwrap();
    let run = run_deck(&deck, &DeckOptions { workdir: Some(dir.clone()), parse_only: false, run_date: None, ..DeckOptions::default() }).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (_, msg) = run.blocked.expect("must be refused");
    assert!(msg.contains("does not terminate"), "{msg}");
}

/// `PB`: explicit `mfd = 21` and `25` (proton and alpha production matrices from
/// MF=6, `getff` label 800, written as MF=21 and MF=25) on F-19 ENDF/B-VIII.0 (MAT
/// 925): protons on MT 28 and 103, alphas on MT 22 and 107, all LAW = 1 (gh:#1370).
#[test]
fn pb_groupr_charged_particle_production_from_mf6() {
    let deck = "moder\n20 -21/\nreconr\n-21 -22/\n'f19'/\n925 0/\n0.005/\n0/\n\
                groupr\n-21 -22 0 24/\n925 3 0 3 1 1 1 1/\n'f19 charged'/\n0.0/\n1.0e10/\n\
                3 103/\n21 103/\n21 28/\n25 22/\n25 107/\n0/\n0/\nstop\n";
    assert_identical("pb", run_both("pb", deck, &[reference("n-009_F_019-ENDF8.0.endf")], &[24]));
}

/// Control, Be-9 (MAT 425) alone in its GROUPR (`3/`, `6 2/`, LANL-30, `lord = 1`).
///
/// ~~`#[ignore]`d pending the cause.~~ **CORRECTED 2026-11-14 (maintainer: never
/// ignore a failing gate):** the open residual was **pinned** at exactly 6
/// differing lines on unit 24 (MF=6 MT=2, 7th figure), cause unknown.
///
/// **CORRECTED 2026-11-24 (gh:#1370): cause found, pin tightened to 0.**
///
/// - **Method.** A scratch NJOY2016 build (`ab27c64`, gfortran `-O3`, the shared
///   `build2` untouched) printed `getdis`'s `e`, `ng`, `iglo`, `nld`, `nl` and every
///   `ff(il, ig)` at label 465, before the seven-decimal rounding, at `%.17e`. The
///   port printed the same at the same point. Matched by energy, the two runs agreed
///   in every value where both called `getdis`, but each made 8 994 calls with about
///   six energies apart in each of 10 clusters, at 0.2383, 0.649, 1.771, 4.797,
///   13.04, 35.43, 96.25 eV and on up: `egn(iech)/alpha`, the critical energies
///   `ech`. Ours were 1.0e-6 relative above NJOY's.
/// - **Cause.** Upstream's `getsig(e = 0)` sets `thresh` and `alpha` from the MF=3
///   head's AWR (`groupr.f90:6717`, `:6751-6752`, 8.934780 for Be-9). `getff(e = 0)`
///   runs after it (`:746-749`), so `getfle` overwrites the module `awr` with the
///   MF=4 head's (`:9711-9713`, 8.934760) only for `awr2`, the cosine edges and the
///   critical-energy formulas. The port's `TwoBodyFeed::new` took all of them from
///   the AWR it was given, MF=4's since 2026-11-14. The panel therefore called
///   `getdis` at slightly different energies near each `ech`, and the 7-decimal
///   rounding of `ff` there turned that into 6 printed words. It was a port defect,
///   not round-off.
/// - **Fix.** `TwoBodyFeed::with_getsig_awr(MF=3 AWR)`, in the MF=6 two-body, the
///   MT=251-253 ratio and the `mfd = 31-36` paths.
/// - **Prediction** (written after the critical energies were seen to differ, before
///   the fixed code was run): the `getdis` energies and `ff` bit-identical to NJOY's,
///   and unit 24 identical.
/// - **Result (2026-11-24, NJOY2016.80):** 8 994 `getdis` calls on both sides, the
///   same energies, every `ff` value bit-identical; unit 24 identical, 395 of 395
///   lines.
///
/// A tripwire: if the count leaves 0, a change has moved the MF=3/MF=4 AWR split.
#[test]
fn be9_alone_control() {
    let deck = format!("{RECONR_BE}groupr\n-21 -22 0 24/\n{}3/\n6 2/\n0/\n0/\nstop\n", g2(425, "be only"));
    let Some(r) = run_both("be1", &deck, &h2_be9(), &[24]) else { return };
    let diffs: Vec<usize> = r.iter().map(|&(_, d)| d).collect();
    assert_eq!(diffs, vec![0], "be1: Be-9 differs from NJOY2016.80 again: {r:?}");
}

/// `CP1`: GROUPR `mfd = 31-36` through `mfchk2` (gh:#1370, 2026-11-24), on O-16
/// ENDF/B-VIII.0 (MAT 825), whose MT 600-603, 650-669, 700-709 and 800-803 give the
/// outgoing light particle's angles in MF=4 (LCT = 2) and have no MF=6. `conver`'s
/// `mf4r` lists (`groupr.f90:11023-11147`) make card 9's `21 600` (proton, MF=4
/// isotropic), `25 800` (alpha, MF=4 Legendre) and `26 2`, `26 600`, `26 800` (the
/// residual, `parts`' `law = 4` cosine flip with `aprime = awr` or `awr + 1 -
/// aprime`) into `mfd = 31, 35, 36`; `getdis` runs with `mft = 4` and that `aprime`
/// (`:9429`, `:9480`, `:9621-9656`), and each section is written as MF = `mfd - 10`.
///
/// Prediction (gh:#1370, before the first run): unit 24 identical line for line.
/// Results: deck-driver README §40.
#[test]
fn cp1_groupr_charged_and_residual_production_from_mf4() {
    let deck = "moder\n20 -21/\nreconr\n-21 -22/\n'o16'/\n825 0/\n0.005/\n0/\n\
                groupr\n-21 -22 0 24/\n825 3 0 3 1 1 1 1/\n'o16 mf4 charged'/\n0.0/\n1.0e10/\n\
                3 600/\n21 600/\n25 800/\n26 2/\n26 600/\n26 800/\n0/\n0/\nstop\n";
    assert_identical("cp1", run_both("cp1", deck, &[reference("n-008_O_016-ENDF8.0.endf")], &[24]));
}

/// `AU`: GROUPR's automatic charged-particle cards `21/`, `25/`, `26/` (`nextr`,
/// `groupr.f90:1218-1290`): each particle's MF=6 list `mf6p` as `mfd = 21-26`
/// (`getmf6`), then its MF=4 list `mf4r` as `mfd = 31-36` (`getdis`), on O-16 and
/// F-19 ENDF/B-VIII.0 (gh:#1370, 2026-11-24). O-16's `26/` walks MF=6 MT 16, 22,
/// 28, 91, 108 and MF=4 MT 2, 51-57, 600-603, 650-652, 700, 800-803.
///
/// **Not predicted in advance:** these two decks were first run through the
/// `njoy-deck` binary while the code was being written, before a prediction was
/// recorded; both were identical then (O-16 909 lines, F-19 1 525). This test pins
/// that.
#[test]
fn au_groupr_automatic_charged_particle_lists() {
    for (tag, mat, tape) in [("auo", 825, "n-008_O_016-ENDF8.0.endf"), ("auf", 925, "n-009_F_019-ENDF8.0.endf")] {
        let deck = format!(
            "moder\n20 -21/\nreconr\n-21 -22/\n'{tag}'/\n{mat} 0/\n0.005/\n0/\n\
             groupr\n-21 -22 0 24/\n{mat} 3 0 3 1 1 1 1/\n'{tag} auto charged'/\n0.0/\n1.0e10/\n\
             21/\n25/\n26/\n0/\n0/\nstop\n"
        );
        assert_identical(tag, run_both(tag, &deck, &[reference(tape)], &[24]));
    }
}
