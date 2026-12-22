// SPDX-License-Identifier: AGPL-3.0-only

//! **Differential bit-for-bit parity of the ACE chain against NJOY2016**, over
//! every incident-neutron tape in `reference-data/endf/`.
//!
//! # Methodology
//!
//! For each `n-*.endf` tape, NJOY2016 and this port each build the ACE table
//! at 0 K (`reconr → heatr → acer`) and at 293.6 K (`reconr → broadr → heatr
//! → purr 20/64 → acer`), RECONR and BROADR at 0.001, on coded tapes. Both
//! write ACE **Type 2** (unformatted doubles), so nothing is hidden by the
//! 11-digit text of Type 1. Pass: AWR, kT, NXS, JXS and every XSS word are
//! bit-identical. A tape NJOY2016 refuses must be refused by the port too.
//!
//! `NJOY2016_BIN` names the NJOY2016 executable, built from commit `ab27c641`
//! (the one this crate tracks). `NJOY_DIFF_ONLY=Cu63,U238` limits the
//! nuclides; `NJOY_DIFF_JOBS` sets the worker count; `NJOY_DIFF_REPORT` names
//! a file the table of results is written to; `NJOY_DIFF_KEEP` keeps each work
//! directory (tapes and both tables).
//!
//! # Results (2026-12-22, NJOY2016 `ab27c641`, gfortran, Linux x86-64)
//!
//! **140 of 140 tables (70 tapes at 0 K and 293.6 K) are identical in every
//! bit**, 134 043 699 words in all. The first full run had 8 that differed,
//! each a port defect read out of upstream and fixed:
//!
//! | tape | difference | upstream |
//! |---|---|---|
//! | He-4 | JXS photon locators with no reactions | `acefc.f90:5378-5383` |
//! | O-17 | first grid point of a cross section | `acefc.f90:1797-1799` (`unionx`) |
//! | Cl-35 (ENDF/B-VII.1) | MF=6 `LANG = 11..15` dropped the angles of 13 levels | `acecm.f90:423-426` |
//! | U-235 (ENDF/B-VII.0) | a photon discontinuity in an `NK = 1` section | `acefc.f90:4156-4164` |
//!
//! Also fixed on the way: `kT`'s operation order, and `a11`'s decimal scale
//! shift. The table is of neutron ACE only; thermal (LEAPR/THERMR) tables are
//! not compared here.

use njoy_outram_park_fork::acer::read::{self, RawAceTable};
use njoy_outram_park_fork::endf::tape::Tape;
use njoy_outram_park_fork::process::{self, CrossSectionSettings};
use njoy_outram_park_fork::units::Temperature;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use uom::si::thermodynamic_temperature::kelvin;

const TEMPS_K: [f64; 2] = [0.0, 293.6];

/// The NJOY2016 deck for one tape on unit 20; the table comes out on unit 30.
fn deck(mat: i32, temp_k: f64) -> String {
    let mut d = format!("reconr\n20 21\n'differential'/\n{mat} 0/\n.001/\n0/\n");
    if temp_k > 0.0 {
        d += &format!("broadr\n20 21 22\n{mat} 1 0 0 0./\n.001/\n{temp_k}/\n0/\n");
        d += &format!("heatr\n20 22 23 0/\n{mat} 0/\n");
        d += &format!("purr\n20 23 24\n{mat} 1 1 20 64/\n{temp_k}/\n1.e10/\n0/\n");
        d += "acer\n20 24 0 30 31\n";
    } else {
        d += &format!("heatr\n20 21 23 0/\n{mat} 0/\n");
        d += "acer\n20 23 0 30 31\n";
    }
    d + &format!("1 0 2 .00 0/\n'differential'/\n{mat} {temp_k}/\n1 1/\n/\nstop\n")
}

/// NJOY2016's table, or why it made none.
fn njoy_table(bin: &Path, tape: &Path, mat: i32, temp_k: f64, dir: &Path) -> Result<RawAceTable, String> {
    match std::fs::copy(tape, dir.join("tape20")) {
        Ok(_) => {}
        Err(e) => return Err(format!("copy: {e}")),
    }
    let input = dir.join("input");
    if let Err(e) = std::fs::write(&input, deck(mat, temp_k)) {
        return Err(format!("deck: {e}"));
    }
    let stdin = match std::fs::File::open(&input) {
        Ok(f) => f,
        Err(e) => return Err(format!("deck: {e}")),
    };
    let out = match Command::new(bin).current_dir(dir).stdin(stdin).stderr(Stdio::piped()).output() {
        Ok(o) => o,
        Err(e) => return Err(format!("run: {e}")),
    };
    let listing = String::from_utf8_lossy(&out.stdout);
    let table = dir.join("tape30");
    if !out.status.success() || listing.contains("***error") || !table.is_file() {
        let why = listing.lines().find(|l| l.contains("***error")).unwrap_or("no table");
        return Err(why.trim().to_string());
    }
    read::read_type2(&table).map_err(|e| format!("read NJOY table: {e}"))
}

/// The port's table through the same Type 2 bytes, or why it made none.
fn our_table(tape: &Tape, temp_k: f64, dir: &Path) -> Result<RawAceTable, String> {
    let settings = CrossSectionSettings::default().with_reconr_tolerance(1.0e-3).with_purr(20, 64, 10_000);
    let build = || -> Result<RawAceTable, String> {
        let recon = process::reconstruct(tape, &settings).map_err(|e| format!("RECONR: {e}"))?;
        let t = Temperature::new::<kelvin>(temp_k);
        let ace = process::cross_sections_at(&recon, t, &settings)
            .and_then(|x| x.to_ace())
            .map_err(|e| e.to_string())?;
        let path = dir.join("ours.ace2");
        ace.write_type2(&path).map_err(|e| e.to_string())?;
        read::read_type2(&path).map_err(|e| format!("read our table: {e}"))
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(build)) {
        Ok(r) => r,
        Err(_) => Err("panicked".into()),
    }
}

/// `None` when the two are bit-identical, else what differs.
fn difference(njoy: &RawAceTable, ours: &RawAceTable) -> Option<String> {
    let mut out = Vec::new();
    if njoy.header.awr.to_bits() != ours.header.awr.to_bits() {
        out.push("AWR".to_string());
    }
    if njoy.header.kt_mev.to_bits() != ours.header.kt_mev.to_bits() {
        out.push("kT".to_string());
    }
    if njoy.nxs != ours.nxs {
        out.push(format!("NXS {:?} != {:?}", njoy.nxs, ours.nxs));
    }
    if njoy.jxs != ours.jxs {
        out.push("JXS".to_string());
    }
    if njoy.xss.len() != ours.xss.len() {
        out.push(format!("XSS length {} != {}", njoy.xss.len(), ours.xss.len()));
    }
    let (mut n, mut first, mut worst) = (0usize, None, 0.0_f64);
    for (i, (a, b)) in njoy.xss.iter().zip(&ours.xss).enumerate() {
        if a.to_bits() != b.to_bits() {
            n += 1;
            first.get_or_insert((i + 1, *a, *b));
            let scale = a.abs().max(b.abs());
            if scale > 0.0 {
                worst = worst.max((a - b).abs() / scale);
            }
        }
    }
    if let Some((i, a, b)) = first {
        out.push(format!("{n} of {} XSS words differ, worst {worst:.2e}, first XSS({i}) NJOY {a:e} ours {b:e}", njoy.xss.len()));
    }
    (!out.is_empty()).then(|| out.join("; "))
}

/// `Cu63` from `n-029_Cu_063-ENDF8.0.endf`; the library is appended when it is
/// not ENDF/B-VIII.0.
fn label(file: &str) -> String {
    let stem = file.trim_end_matches(".endf");
    let mut parts = stem.splitn(2, '-').nth(1).unwrap_or(stem).splitn(2, '-');
    let (id, library) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let mut id = id.split('_').skip(1);
    let (el, a) = (id.next().unwrap_or(""), id.next().unwrap_or(""));
    let a = a.trim_start_matches('0');
    let base = format!("{el}{}", if a.is_empty() { "0" } else { a });
    if library == "ENDF8.0" || library.is_empty() {
        base
    } else {
        format!("{base}({library})")
    }
}

#[test]
#[ignore = "needs NJOY2016_BIN; hours over every tape"]
fn ace_tables_are_njoy2016s_bit_for_bit() {
    let bin = match std::env::var_os("NJOY2016_BIN") {
        Some(b) => PathBuf::from(b),
        None => panic!("set NJOY2016_BIN to NJOY2016 (commit ab27c641)"),
    };
    let endf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference-data/endf");
    let only: Vec<String> = std::env::var("NJOY_DIFF_ONLY")
        .map(|s| s.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    let mut tapes: Vec<String> = match std::fs::read_dir(&endf) {
        Ok(d) => d
            .flatten()
            .filter_map(|f| f.file_name().into_string().ok())
            .filter(|f| f.starts_with("n-") && f.ends_with(".endf"))
            .filter(|f| only.is_empty() || only.contains(&label(f)))
            .collect(),
        Err(e) => panic!("{}: {e}", endf.display()),
    };
    tapes.sort();
    assert!(!tapes.is_empty(), "no tapes");
    let jobs: Vec<(String, f64)> = tapes.iter().flat_map(|f| TEMPS_K.map(|t| (f.clone(), t))).collect();
    let workers = std::env::var("NJOY_DIFF_JOBS").ok().and_then(|s| s.parse().ok()).unwrap_or(2usize);
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, bool, String)>> = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for w in 0..workers {
            let (next, results, jobs, endf, bin) = (&next, &results, &jobs, &endf, &bin);
            scope.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((file, temp_k)) = jobs.get(i) else { break };
                let dir = std::env::temp_dir().join(format!("njoy_diff_{}_{w}_{i}", std::process::id()));
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    panic!("{}: {e}", dir.display());
                }
                let path = endf.join(file);
                let (ok, what) = match Tape::read_file(&path) {
                    Err(e) => (false, format!("port cannot read the tape: {e}")),
                    Ok(tape) => {
                        let mat = tape.materials()[0];
                        let njoy = njoy_table(bin, &path, mat, *temp_k, &dir);
                        match (njoy, our_table(&tape, *temp_k, &dir)) {
                            (Ok(a), Ok(b)) => match difference(&a, &b) {
                                None => (true, format!("identical ({} words)", a.xss.len())),
                                Some(d) => (false, d),
                            },
                            (Err(a), Err(b)) => (true, format!("both refuse: NJOY `{a}`; port `{b}`")),
                            (Ok(_), Err(b)) => (false, format!("port fails, NJOY does not: {b}")),
                            (Err(a), Ok(_)) => (false, format!("NJOY fails, port does not: {a}")),
                        }
                    }
                };
                if std::env::var_os("NJOY_DIFF_KEEP").is_some() {
                    println!("kept {}", dir.display());
                } else {
                    let _ = std::fs::remove_dir_all(&dir);
                }
                let line = format!("{}\t{temp_k} K\t{}\t{what}", label(file), if ok { "OK" } else { "DIFF" });
                println!("{line}");
                if let Ok(mut r) = results.lock() {
                    r.push((i, ok, line));
                }
            });
        }
    });
    let mut results = match results.into_inner() {
        Ok(r) => r,
        Err(e) => panic!("results: {e}"),
    };
    results.sort_by_key(|r| r.0);
    let table: String = results.iter().map(|r| format!("{}\n", r.2)).collect();
    if let Some(p) = std::env::var_os("NJOY_DIFF_REPORT") {
        if let Err(e) = std::fs::write(&p, &table) {
            panic!("report: {e}");
        }
    }
    let bad: Vec<&String> = results.iter().filter(|r| !r.1).map(|r| &r.2).collect();
    assert_eq!(results.len(), jobs.len(), "a worker died");
    assert!(bad.is_empty(), "{} of {} tables differ:\n{table}", bad.len(), results.len());
}
