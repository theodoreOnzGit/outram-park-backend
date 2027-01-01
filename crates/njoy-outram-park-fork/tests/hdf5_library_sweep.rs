// SPDX-License-Identifier: AGPL-3.0-only
//! # The whole ENDF/B-VIII.0 library, ACE to HDF5, against OpenMC (gh:#2248)
//!
//! Runs `verification_and_validation/hdf5_from_ace/library_sweep.py`: for
//! every neutron and thermal tape, NJOY2016 makes an ACE table, OpenMC and
//! the `ace_to_hdf5` example each convert it, and `compare.py` compares every
//! group, dataset and attribute bit for bit.
//!
//! **Pass criterion:** every tape identical, except the two that never reach
//! a comparison (NJOY2016 or OpenMC stops first). Results and methodology:
//! the folder's `README.md`.
//!
//! Ignored: it needs inputs this repository does not hold and runs for
//! hours. Set
//!
//! - `OUTRAM_ENDF_NEUTRONS`, `OUTRAM_ENDF_THERMAL`: the unpacked
//!   ENDF/B-VIII.0 folders;
//! - `OUTRAM_OPENMC_PYTHON`: a Python with OpenMC 0.16.0 and h5py;
//! - `NJOY2016` on `PATH` as `njoy`;
//!
//! then (on GitHub Actions: `.github/workflows/njoy-hdf5-parity.yml`, which
//! splits the library with `OUTRAM_SWEEP_SHARD=i/n`)
//!
//! ```text
//! cargo build --release -p njoy-outram-park-fork --example ace_to_hdf5
//! cargo test --release -p njoy-outram-park-fork --test hdf5_library_sweep -- --ignored --nocapture
//! ```

use std::path::PathBuf;
use std::process::Command;

fn env(name: &str) -> String {
    match std::env::var(name) {
        Ok(v) => v,
        Err(e) => panic!("set {name} (see this test's module doc): {e}"),
    }
}

fn endf_count(dir: &str) -> usize {
    match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "endf"))
            .count(),
        Err(e) => panic!("{dir}: {e}"),
    }
}

/// The script's own `OUTRAM_SWEEP_SHARD=i/n` (default: everything).
fn shard() -> (usize, usize) {
    let text = std::env::var("OUTRAM_SWEEP_SHARD").unwrap_or_else(|_| "0/1".into());
    let parts: Vec<usize> = text.split('/').filter_map(|x| x.parse().ok()).collect();
    match parts.as_slice() {
        [i, n] if i < n => (*i, *n),
        _ => panic!("OUTRAM_SWEEP_SHARD is i/n with i < n, got {text}"),
    }
}

#[test]
#[ignore = "hours; needs the ENDF/B-VIII.0 tapes, NJOY2016 and OpenMC"]
fn whole_library_converts_as_openmc_does() {
    let neutrons = env("OUTRAM_ENDF_NEUTRONS");
    let thermal = env("OUTRAM_ENDF_THERMAL");
    let python = env("OUTRAM_OPENMC_PYTHON");
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script = crate_dir.join("verification_and_validation/hdf5_from_ace/library_sweep.py");
    let binary = crate_dir.join("../../target/release/examples/ace_to_hdf5");
    assert!(binary.exists(), "build the ace_to_hdf5 example first");
    let out = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => panic!("temporary folder: {e}"),
    };
    let results = out.path().join("results.jsonl");
    let status = Command::new(python)
        .arg("-I")
        .arg(script)
        .arg(&neutrons)
        .arg(&thermal)
        .arg(binary)
        .arg(&results)
        .arg("2")
        .status();
    match status {
        Ok(s) => assert!(s.success(), "library_sweep.py failed: {s}"),
        Err(e) => panic!("cannot run library_sweep.py: {e}"),
    }
    let text = match std::fs::read_to_string(&results) {
        Ok(t) => t,
        Err(e) => panic!("{}: {e}", results.display()),
    };
    let tapes = endf_count(&neutrons) + endf_count(&thermal);
    let (shard, shards) = shard();
    assert_eq!(
        text.lines().count(),
        (tapes + shards - 1 - shard) / shards,
        "one record per tape of the shard"
    );
    // n-000_n_001: OpenMC cannot read NJOY's table. B-10: NJOY2016 cannot
    // write a Type-1 table (compared by hand through `ace_to_type1`).
    let not_compared = ["\"n-000_n_001\"", "\"n-005_B_010\""];
    let bad: Vec<&str> = text
        .lines()
        .filter(|l| !l.contains("\"status\": \"identical\""))
        .filter(|l| !not_compared.iter().any(|t| l.contains(t)))
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}
