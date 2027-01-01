// Reads reference files or the deck work directory: needs `std` (gh:#1592).
#![cfg(feature = "std")]

// SPDX-License-Identifier: AGPL-3.0-only
//! **ERRORR `mfcov = 40` and `nstan` from a deck, against NJOY2016.80** (gh:#1371).
//!
//! The `nstan` decks (`N1`, `N2`) are described at [`nstan_deck`]; their results
//! are in the next section's last items.
//!
//! # Methodology (`M40`)
//!
//! No upstream deck runs ERRORR on MF=40. Upstream deck 60 (IRDFF-II Fe) was cut
//! before its ERRORR. Every MF=40 evaluation in the repository or in NJOY2016's
//! `tests/resources` has sections with more than one final state (`NS > 1`).
//! Upstream's `gridd` (`errorr.f90:1184-1191`) and `covcal` (`:1889-1907`) read
//! only the first state's CONT, so NJOY2016.80 stops in `covcal` with "mfcov mt
//! found not equal to input mt" on such a tape. The deck `M40` therefore runs on
//! TENDL-2023 Ar-37 (`tests/resources/n-018_Ar_37-tendl2023.endf`, MAT 1828)
//! edited here, in memory. In both MF=40 sections (MT 11 and 33), `NS` is set to 1
//! and the `LFS = 1` state (4 lines) is deleted. Nothing else changes.
//!
//! The deck:
//! - MODER, then RECONR at 0.01.
//! - GROUPR at 0 K: `ign = 1` (6 groups, 1e-5 eV to 30 MeV, so the MT 11 and 33
//!   thresholds fall inside), `iwt = 2`, card 9 `3 1/ 3 11/ 3 33/ 10/`, binary
//!   GENDF on unit 23.
//! - MODER of the GENDF to text unit 25.
//! - ERRORR `mfcov = 40` on that GENDF, with the same groups, writing unit 24.
//!
//! NJOY2016.80 and [`run_deck`] run the same deck on the same tape. Pass
//! criterion: units 25 and 24 identical line for line, compared as strings, and
//! the deck runs to its `stop`.
//!
//! # Prediction (posted on gh:#1371 before the first run)
//!
//! Unit 24 identical ("35 lines"; it has 32). The unedited tape is refused by name
//! at `errorr::gridd::mf40_final_state` (`NS /= 1`).
//!
//! # Results (2026-11-14, NJOY2016.80, release)
//!
//! - **First run: the prediction missed.** 2 of unit 24's 32 lines differed: the
//!   MF=3 coarse cross sections of MT 11 and 33 (1.05375e-10 against 1.33711e-10).
//!   The GENDF (unit 25, 492 lines) was identical. The cause was a defect older
//!   than MF=40: GROUPR's `10/` writes each nuclide production as a further
//!   MF=3/`mt` section with `C2 = izap`, after the reaction's own. `rdgout` takes
//!   the first match (`errorr.f90:2889-2891`). `mf31::union_group_xs` kept the
//!   last. Fixed to keep the first.
//! - **After the fix:** units 25 (492 lines) and 24 (32 lines) identical.
//! - **Ablation:** with AWR in place of `izap` in the section HEADs and `-11` in
//!   the MF=1 HEAD, 3 of unit 24's 32 lines differ.
//! - The unedited Ar-37 is refused by name, as predicted.
//! - **`nstan`** (prediction posted on gh:#1371 first: unit 27 identical in both):
//!   `N1` (8 654 lines) and `N2` (8 588 lines) identical on the first run. Control:
//!   NJOY's own `N1` and `N2` unit 27 differ in 177 lines, so card 11 reaches the
//!   output. Ablation: without `stand`'s records, 5 981 of `N1`'s 8 654 lines
//!   differ. **Not exercised:** ignoring the windows changes nothing, because the
//!   standard's (U-235 MT 18) covariance is zero in its first bin, the only one
//!   outside MT 102's `LTY = 1` window `[3e4, 2e7)`; `StandardWindow::admits` has a
//!   unit test only.

use std::path::{Path, PathBuf};

use njoy_outram_park_fork::deck::{run_deck, DeckOptions};

mod common;

fn njoy_root() -> PathBuf {
    std::env::var("NJOY2016_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("upstream_source/NJOY2016"))
}

/// Ar-37 with each MF=40 section cut to its first final state: the HEAD's `NS`
/// (columns 45-55) set to 1, and the second state's lines (sequence numbers 6 and
/// up, `LFS = 1`) dropped. Panics if the tape does not have that shape.
fn ar37_one_final_state(tape: &str) -> String {
    let mut out = String::with_capacity(tape.len());
    let mut edited = 0;
    for l in tape.lines() {
        let mf = l.get(70..72).and_then(|x| x.trim().parse::<i32>().ok()).unwrap_or(0);
        let mt = l.get(72..75).and_then(|x| x.trim().parse::<i32>().ok()).unwrap_or(0);
        let ns = l.get(75..80).and_then(|x| x.trim().parse::<i32>().ok()).unwrap_or(0);
        if mf == 40 && mt > 0 {
            if ns == 1 {
                assert_eq!(l[44..55].trim(), "2", "MF=40 MT={mt} HEAD: NS");
                out.push_str(&format!("{}{:11}{}\n", &l[..44], 1, &l[55..]));
                edited += 1;
                continue;
            }
            if ns >= 6 {
                continue;
            }
        }
        out.push_str(l);
        out.push('\n');
    }
    assert_eq!(edited, 2, "Ar-37 has two MF=40 sections");
    out
}

/// The `M40` deck.
const M40: &str = "moder\n20 -21 /\nreconr\n-21 -22 /\n'Ar-37' /\n1828 /\n.01 /\n0 /\n\
groupr\n-21 -22 0 -23 /\n1828 1 0 2 0 1 1 1 /\n'Ar-37' /\n0. /\n1.e10 /\n6 /\n\
1e-5 1e5 1e6 1e7 2.2e7 2.6e7 3e7 /\n3 1 /\n3 11 /\n3 33 /\n10 /\n0 /\n0 /\n\
moder\n-23 25/\nerrorr\n-21 0 -23 24 0 0 /\n1828 1 2 1 1 /\n0 0. /\n0 40 /\n6 /\n1e-5 1e5 1e6 1e7 2.2e7 2.6e7 3e7 /\nstop\n";

/// Run `deck` in NJOY2016.80 and here, with `tape` as unit 20; compare the text
/// units `units` line by line. Returns `(unit, differing lines, NJOY's lines)` per
/// unit, or `None` (skipped).
fn compare(tag: &str, deck: &str, tape: &str, units: &[u32]) -> Option<Vec<(u32, usize, usize)>> {
    compare_on(tag, deck, &[(20, tape.to_string())], units)
}

/// [`compare`] with each `(unit, text)` of `tapes` mounted as `tape<unit>`.
fn compare_on(tag: &str, deck: &str, tapes: &[(u32, String)], units: &[u32]) -> Option<Vec<(u32, usize, usize)>> {
    let bin = njoy_root().join("build/njoy");
    if !bin.exists() {
        eprintln!("skip: {} not present (set NJOY2016_ROOT)", bin.display());
        return None;
    }
    let tmp = std::env::temp_dir().join(format!("njoy_deck_mf40_{tag}_{}", std::process::id()));
    let (ours, theirs) = (tmp.join("ours"), tmp.join("njoy"));
    for d in [&ours, &theirs] {
        std::fs::create_dir_all(d).unwrap();
        for (u, t) in tapes {
            std::fs::write(d.join(format!("tape{u}")), t).unwrap();
        }
    }
    std::fs::write(theirs.join("deck"), deck).unwrap();
    let (ok, date) = common::run_njoy_dated(&bin, &theirs);
    assert!(ok, "NJOY2016 binary failed on {tag}");
    let run = run_deck(deck, &DeckOptions { workdir: Some(ours.clone()), parse_only: false, run_date: Some(date), ..DeckOptions::default() }).unwrap();
    assert_eq!(run.blocked, None, "{tag} must run to its end");
    let mut out = Vec::new();
    for &u in units {
        let read = |d: &Path| std::fs::read_to_string(d.join(format!("tape{u}"))).unwrap_or_default();
        let (a, b) = (read(&ours), read(&theirs));
        let (al, bl): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
        let d: Vec<usize> = (0..al.len().max(bl.len())).filter(|&i| al.get(i) != bl.get(i)).collect();
        println!("{tag} unit {u}: {} differing lines of {}", d.len(), bl.len());
        for &i in d.iter().take(6) {
            println!("  line {}\n  ours: {:?}\n  njoy: {:?}", i + 1, al.get(i), bl.get(i));
        }
        out.push((u, d.len(), bl.len()));
    }
    if std::env::var_os("KEEP_DECK_DIRS").is_none() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    Some(out)
}

fn ar37() -> Option<String> {
    let p = njoy_root().join("tests/resources/n-018_Ar_37-tendl2023.endf");
    match std::fs::read_to_string(&p) {
        Ok(s) => Some(s),
        Err(_) => {
            eprintln!("skip: {} not present", p.display());
            None
        }
    }
}

/// **`M40`: ERRORR `mfcov = 40` from a binary GENDF**, on Ar-37 cut to one final
/// state per MF=40 section. Units 25 (the GENDF as text) and 24 are compared with
/// NJOY2016.80. **Result (2026-11-14): both identical**, after the `rdgout`
/// first-match fix in `mf31::union_group_xs`.
#[test]
fn m40_errorr_mf40_one_final_state() {
    let Some(t) = ar37() else { return };
    let Some(r) = compare("m40", M40, &ar37_one_final_state(&t), &[25, 24]) else { return };
    for (u, d, n) in r {
        assert!(n > 20 && d == 0, "m40 unit {u}: {d} of {n} lines differ");
    }
}

/// **The unedited Ar-37 (`NS = 2`) is refused by name**, where NJOY2016.80 stops in
/// `covcal` ("mfcov mt found not equal to input mt").
#[test]
fn m40_two_final_states_are_refused_by_name() {
    let Some(t) = ar37() else { return };
    let tmp = std::env::temp_dir().join(format!("njoy_deck_mf40_ns2_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("tape20"), t).unwrap();
    let run = run_deck(M40, &DeckOptions { workdir: Some(tmp.clone()), parse_only: false, run_date: None, ..DeckOptions::default() }).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    let (module, why) = run.blocked.expect("NS = 2 must stop the run");
    assert_eq!(module, "errorr");
    assert!(why.contains("NS /= 1"), "refusal names NS: {why}");
}

/// ERRORR with `nstan` on JENDL-3.3 U-235 (MAT 9228), card 11 `card11`: RECONR,
/// BROADR to 300 K, GROUPR (LANL 30, `iwt = 6`) to unit 92, then ERRORR
/// `mfcov = 33` from that GENDF with the same tape mounted again as `nstan = 24`.
fn nstan_deck(card11: &str) -> String {
    format!(
        "reconr\n 22 42 /\n 'u235'/\n 9228 0 0 /\n 0.005 /\n 0 /\n\
         broadr\n 22 42 32 /\n 9228 1 0 0 0 /\n 0.001 /\n 300. /\n 0 /\n\
         groupr\n 22 32 0 92 /\n 9228 3 0 6 1 1 1 0 /\n 'u-235' /\n 300. /\n 1.0e10 /\n 3 /\n 0 /\n 0 /\n\
         errorr\n 22 0 92 27 0 24 /\n 9228 3 6 1 /\n 1 300./\n 0 33 1 1 -1 /\n{card11}stop\n"
    )
}

/// Run an `nstan` deck; `None` when skipped. Returns unit 27's differing lines.
fn nstan_case(tag: &str, card11: &str) -> Option<usize> {
    let p = njoy_root().join("tests/resources/J33U235");
    let Ok(t) = std::fs::read_to_string(&p) else {
        eprintln!("skip: {} not present", p.display());
        return None;
    };
    let r = compare_on(tag, &nstan_deck(card11), &[(22, t.clone()), (24, t)], &[27])?;
    let (_, d, n) = r[0];
    assert!(n > 1000, "{tag}: NJOY's unit 27 has only {n} lines");
    Some(d)
}

/// **`N1`: `nstan` with card 11 `0/`.** U-235's MF=33 MT 102 refers to the
/// standard (9228, 18) with `LTY = 1` (MT1 102) and `LTY = 2` (MT1 18); `grist`
/// and `stand` read it from unit 24. Unit 27 is compared with NJOY2016.80.
#[test]
fn n1_errorr_nstan_u235_fission_standard() {
    if let Some(d) = nstan_case("n1", " 0 /\n") {
        assert_eq!(d, 0, "n1: unit 27 differs from NJOY2016.80");
    }
}

/// **`N2`: card 11 `9228 18 9228 102/`**: the standard redefined to MT 102.
#[test]
fn n2_errorr_nstan_card11_redefines_the_standard() {
    if let Some(d) = nstan_case("n2", " 9228 18 9228 102 /\n 0 /\n") {
        assert_eq!(d, 0, "n2: unit 27 differs from NJOY2016.80");
    }
}

/// The `nstan` decks on the **PENDF route** (`ngout = 0`, gh:#1371, 2026-11-24):
/// [`nstan_deck`]'s RECONR and BROADR, then ERRORR `22 32 0 27 0 24` straight from
/// BROADR's PENDF (`grpav`), with the GROUPR step left out. Upstream's `gridd`
/// (`errorr.f90:1274-1300`) and `covcal` (`:2017-2030`) read the standard the same
/// way on both routes; only the group constants differ (`grpav` against `colaps`,
/// `:1028-1032`).
fn nstan_pendf_deck(card11: &str) -> String {
    format!(
        "reconr\n 22 42 /\n 'u235'/\n 9228 0 0 /\n 0.005 /\n 0 /\n\
         broadr\n 22 42 32 /\n 9228 1 0 0 0 /\n 0.001 /\n 300. /\n 0 /\n\
         errorr\n 22 32 0 27 0 24 /\n 9228 3 6 1 /\n 1 300./\n 0 33 1 1 -1 /\n{card11}stop\n"
    )
}

/// Run a PENDF-route `nstan` deck; `None` when skipped. Returns unit 27's
/// differing lines.
fn nstan_pendf_case(tag: &str, card11: &str) -> Option<usize> {
    let p = njoy_root().join("tests/resources/J33U235");
    let Ok(t) = std::fs::read_to_string(&p) else {
        eprintln!("skip: {} not present", p.display());
        return None;
    };
    let r = compare_on(tag, &nstan_pendf_deck(card11), &[(22, t.clone()), (24, t)], &[27])?;
    let (_, d, n) = r[0];
    assert!(n > 1000, "{tag}: NJOY's unit 27 has only {n} lines");
    Some(d)
}

/// **`N3`, `N4`: `nstan` on the PENDF route** (`mfcov = 33`, `ngout = 0`), card 11
/// `0/` (`N3`) and `9228 18 9228 102/ 0/` (`N4`), on JENDL-3.3 U-235.
///
/// # Prediction (posted on gh:#1371 before the first run, 2026-11-24)
///
/// Unit 27 identical line for line in both decks: the PENDF route
/// (`errorr::mf33::run_mf33_nstan`) shares `gridd`, `covcal` and `grpav` with the
/// gated `N1`/`N2` GENDF route and deck 05's PENDF route, so nothing new is
/// computed.
///
/// # Results (2026-11-24, NJOY2016.80 `ab27c64`, release)
///
/// As predicted, on the first run: `N3` unit 27 identical, 8 654 lines; `N4`
/// identical, 8 588 lines. Before this change the port refused `nstan` on the
/// PENDF route by name; the card-11 control (NJOY's own `N1`/`N2`, 177 lines
/// apart) carries over, since card 11 acts in `gridd`/`covcal`, shared by both
/// routes.
#[test]
fn n3_n4_errorr_nstan_on_the_pendf_route() {
    if let Some(d) = nstan_pendf_case("n3", " 0 /\n") {
        assert_eq!(d, 0, "n3: unit 27 differs from NJOY2016.80");
    }
    if let Some(d) = nstan_pendf_case("n4", " 9228 18 9228 102 /\n 0 /\n") {
        assert_eq!(d, 0, "n4: unit 27 differs from NJOY2016.80");
    }
}

/// [`nstan_deck`] with everything from ERRORR's card 7 on given as `cards`, so
/// card 7's `iread` and cards 8-11 can change (gh:#1371, 2026-11-24).
fn nstan_deck_cards(cards: &str) -> String {
    nstan_deck("").replacen(" 0 33 1 1 -1 /\n", cards, 1)
}

/// [`nstan_pendf_deck`] with everything from ERRORR's card 7 on given as `cards`.
fn nstan_pendf_deck_cards(cards: &str) -> String {
    nstan_pendf_deck("").replacen(" 0 33 1 1 -1 /\n", cards, 1)
}

/// Run `deck` on J33 U-235 (unit 22) with `nstan` (unit 24, J33 U-235 itself when
/// `None`); returns unit 27's differing lines and NJOY's line count, `None` when
/// skipped.
fn j33u235_case(tag: &str, deck: &str, nstan: Option<String>) -> Option<(usize, usize)> {
    let p = njoy_root().join("tests/resources/J33U235");
    let Ok(t) = std::fs::read_to_string(&p) else {
        eprintln!("skip: {} not present", p.display());
        return None;
    };
    let s = nstan.unwrap_or_else(|| t.clone());
    let r = compare_on(tag, deck, &[(22, t), (24, s)], &[27])?;
    let (_, d, n) = r[0];
    assert!(n > 100, "{tag}: NJOY's unit 27 has only {n} lines (a 2-MT card-8a list gives ~170)");
    Some((d, n))
}

/// J33 U-235 as the `nstan` tape of the third-reaction deck `T2`: MF=33 MT 18's
/// third subsection (`MAT1 = 9237, MT1 = 18`, `NC = 0`, `NI = 1`) becomes
/// `MAT1 = 9228, MT1 = 4`, `NC = 1`, with one NC-type sub-subsection `LTY = 3`,
/// `E1 = 1e5, E2 = 1e7`, `MATS = 9228, MTS = 18`, `NEI = 1` (`XMFS = XLFSS = 0`,
/// `E = 1e5`, `WE = 1`). Its NI-type record and everything else stay.
fn j33u235_with_lty3_subsection(tape: &str) -> String {
    let mut out = String::with_capacity(tape.len() + 400);
    let mut edited = 0;
    for l in tape.lines() {
        let tag = l.get(66..75).unwrap_or("");
        if tag == "922833 18" && l[22..33].trim() == "9237" && l[33..44].trim() == "18" {
            let seq = &l[75..];
            let line = |a: String| format!("{a}922833 18{seq}\n");
            let z = "0.000000+0";
            out.push_str(&line(format!(" {z} {z}{:>11}{:>11}{:>11}{:>11}", 9228, 4, 1, 1)));
            out.push_str(&line(format!(" {z} {z}{:>11}{:>11}{:>11}{:>11}", 0, 3, 0, 0)));
            out.push_str(&line(format!(" 1.000000+5 1.000000+7{:>11}{:>11}{:>11}{:>11}", 9228, 18, 4, 1)));
            out.push_str(&line(format!(" {z} {z} 1.000000+5 1.000000+0{:22}", "")));
            edited += 1;
            continue;
        }
        out.push_str(l);
        out.push('\n');
    }
    assert_eq!(edited, 1, "J33U235 MF=33 MT 18 has one (9237, 18) subsection");
    out
}

/// **`NS2`: `nstan` with `iread = 2`** (gh:#1371, 2026-11-24). [`nstan_deck`] with
/// card 7 `2 33 1 1 -1`, card 10 `9228 18/ 0/` and card 11 `0/`. U-235's MT 102
/// has a subsection `(MAT1, MT1) = (9228, 18)`, now kept (`gridd` `:1213-1219`), whose
/// NC-type `LTY = 2` sub-subsection stages the standard from `nstan` (`stand`).
///
/// # Prediction (committed before the first run, 2026-11-24)
///
/// Unit 27 identical. Upstream does nothing different for `iread = 2` with `nstan`.
/// The one new step on this route is `rdsig(9228, 18)` of `matd` itself, which the
/// port gave as zeros (a card-10 pair was looked up only among other materials' records)
/// and now reads from `matd`'s own.
///
/// # Results (2026-11-24, NJOY2016.80 `ab27c64`, release)
///
/// Unit 27 identical, 8 900 lines, first run, as predicted. Control: `N1` (the same
/// deck with `iread = 0`) has 8 654, so card 10 reaches the output. Not ablated: the
/// `rdsig(matd)` lookup on its own. Record: deck-driver README §42.
#[test]
fn ns2_errorr_nstan_with_iread2() {
    let deck = nstan_deck_cards(" 2 33 1 1 -1 /\n 9228 18 /\n 0 /\n 0 /\n");
    if let Some((d, n)) = j33u235_case("ns2", &deck, None) {
        assert_eq!(d, 0, "ns2: {d} of unit 27's {n} lines differ from NJOY2016.80");
    }
}

/// The third-reaction deck: card 10 `9228 18/ 0/`, card 11 `-9228 -18 9228 4/ 0/`.
fn third_reaction_deck() -> String {
    nstan_deck_cards(" 2 33 1 1 -1 /\n 9228 18 /\n 0 /\n -9228 -18 9228 4 /\n 0 /\n")
}

/// **`T1`: card 11's third-reaction mode on held data** (gh:#1371, 2026-11-24).
/// The standard `(9228, 18)`, a card-10 pair, stands for U-235's MT 4
/// (`errorr.f90:283-290`). `gridd`'s `grist` walks every subsection of the
/// standard (`:1670-1675`); `covcal` relabels MT 102's `(9228, 18)` subsection
/// `(9228, 4)`, reads `rdsig(9228, 4)` and sets `kmtb` (`:1999-2008`); then
/// `mats(kmtb)`, `mts(kmtb)` become `(9228, 4)` (`:2386-2390`). J33 U-235's MT 18
/// has no `LTY = 3` sub-subsection, so `ety1`/`ety2` are never set and hold 0
/// (gfortran's static storage), and the `ety` window removes every column of the
/// relabelled matrix (`:2121-2123`).
///
/// # Prediction (committed before the first run, 2026-11-24)
///
/// Unit 27 identical, MT 102's `(9228, 4)` subsection written as a null matrix. If
/// the unset `ety` pair is not 0 in NJOY's build, that subsection differs.
///
/// # Results (2026-11-24, NJOY2016.80 `ab27c64`, release)
///
/// Unit 27 identical, 8 768 lines, first run, as predicted: the port takes the unset
/// `ety1`/`ety2` as 0 and agrees line for line (not inspected further). Record:
/// deck-driver README §42.
#[test]
fn t1_errorr_third_reaction_on_held_data() {
    if let Some((d, n)) = j33u235_case("t1", &third_reaction_deck(), None) {
        assert_eq!(d, 0, "t1: {d} of unit 27's {n} lines differ from NJOY2016.80");
    }
}

/// **`T2`: the third-reaction mode with an `ety` window** (gh:#1371, 2026-11-24).
/// `T1`'s deck with the `nstan` tape edited by [`j33u235_with_lty3_subsection`]:
/// the standard's MT 18 has a later subsection `(9228, 4)` with an `LTY = 3`
/// sub-subsection on `[1e5, 1e7)`, so `grist` sets `ety = (1e5, 1e7)` and merges
/// both energies (`:1612-1628`), and `covcal` keeps the relabelled matrix's
/// columns in that window only. Unit 22 (the evaluation) is J33 U-235 unedited.
/// The edit is synthetic: no held evaluation has such a subsection.
///
/// # Prediction (committed before the first run, 2026-11-24)
///
/// Unit 27 identical, with a non-zero `(9228, 4)` subsection in MT 102. Control:
/// NJOY's unit 27 differs from its `T1` output.
///
/// # Results (2026-11-24, NJOY2016.80 `ab27c64`, release)
///
/// Unit 27 identical, 8 866 lines, first run, as predicted. Control: NJOY's `T1`
/// has 8 768 lines, so the `ety` window and the merged 1e5/1e7 change the output.
/// Record: deck-driver README §42.
#[test]
fn t2_errorr_third_reaction_with_ety_window() {
    let p = njoy_root().join("tests/resources/J33U235");
    let Ok(t) = std::fs::read_to_string(&p) else {
        eprintln!("skip: {} not present", p.display());
        return;
    };
    if let Some((d, n)) = j33u235_case("t2", &third_reaction_deck(), Some(j33u235_with_lty3_subsection(&t))) {
        assert_eq!(d, 0, "t2: {d} of unit 27's {n} lines differ from NJOY2016.80");
    }
}

/// **`NS1`: `nstan` with `iread = 1`, PENDF route** (gh:#1371, 2026-11-24).
/// [`nstan_pendf_deck`] with card 7 `1 33 1 1 -1` and cards 8-8a `2 0/ 18 102/`:
/// `gridd` skips every section not on card 8a and still calls `grist` for MT 102's
/// `LTY = 1` sub-subsection (`:1250-1300`); `covcal` stages the standard through
/// `stand` (`:2017-2030`); MT 102's `(9228, 18)` subsection has `iok = 0`
/// (`MAT1 > 0`, `:1220-1225`).
///
/// # Prediction (committed before the first run, 2026-11-24)
///
/// Unit 27 identical: the port's `gridd` and `covcal` already applied the card-8a
/// skip and the standards independently; only the deck reader refused the pair.
///
/// # Results (2026-11-24, NJOY2016.80 `ab27c64`, release)
///
/// Unit 27 identical, 174 lines (MT 18 and 102 only), as predicted. The first run
/// tripped this file's 1000-line sanity floor, set for whole-material outputs;
/// that floor is 100 for this case. Record: deck-driver README §42.
#[test]
fn ns1_errorr_nstan_with_iread1_on_the_pendf_route() {
    let deck = nstan_pendf_deck_cards(" 1 33 1 1 -1 /\n 2 0 /\n 18 102 /\n 0 /\n");
    if let Some((d, n)) = j33u235_case("ns1", &deck, None) {
        assert_eq!(d, 0, "ns1: {d} of unit 27's {n} lines differ from NJOY2016.80");
    }
}

/// **`iread = 1` from a GENDF is refused by name, where NJOY2016.80 stops**
/// (gh:#1371, 2026-11-24). With `iread = 1`, `nmt1 > 0` and `mats(1) = 0`, so
/// `ngchk` goes on to condense "material 0" (`errorr.f90:11114-11128`), reaches
/// the end of the tape and stops: "ngout = 92 is not a gendf tape"
/// (`:10923-10927`). Run on 2026-11-24 on [`nstan_deck`]'s GENDF with card 7
/// `1 33` (and `1 31`) and cards 8-8a `2 0/ 18 102/` (`1 0/ 452/`), binary and
/// text GENDF: NJOY2016.80 exits 77 with that message each time. The port stops in
/// ERRORR, naming `ngchk`.
#[test]
fn iread1_from_a_gendf_is_refused_where_njoy_stops() {
    let p = njoy_root().join("tests/resources/J33U235");
    let Ok(t) = std::fs::read_to_string(&p) else {
        eprintln!("skip: {} not present", p.display());
        return;
    };
    let tmp = std::env::temp_dir().join(format!("njoy_deck_iread1_gendf_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    std::fs::write(tmp.join("tape22"), t).unwrap();
    let deck = nstan_deck_cards(" 1 33 1 1 -1 /\n 2 0 /\n 18 102 /\n").replacen(" 22 0 92 27 0 24 /", " 22 0 92 27 0 0 /", 1);
    let run = run_deck(&deck, &DeckOptions { workdir: Some(tmp.clone()), parse_only: false, run_date: None, ..DeckOptions::default() }).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    let (module, why) = run.blocked.expect("iread = 1 from a GENDF must stop the run");
    assert_eq!(module, "errorr");
    assert!(why.contains("ngchk"), "refusal names ngchk: {why}");
}
