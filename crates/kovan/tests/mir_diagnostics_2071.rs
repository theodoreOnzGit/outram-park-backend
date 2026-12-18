// SPDX-License-Identifier: AGPL-3.0-only
//! The compiler's diagnostics come back from the MIR check (GitHub #2071,
//! item 2): `kovan-cli mir-calls --diagnostics <file>` runs the check that
//! writes the MIR shards and writes rustc's diagnostics of that same run, so
//! an editor needs no second `cargo check` for them.
//!
//! Methodology: a throwaway one-crate workspace (its own `[workspace]`, in a
//! tempdir) is checked through the compiled `kovan-cli` acting as the rustc
//! wrapper, as `generate` runs it. Two cases:
//! - a deliberate type error (`let x: u32 = "no";`, E0308) on line 1 and an
//!   unused variable on line 2: the error and the warning must come back,
//!   with their file and line, and the command must fail (no placement on an
//!   incomplete build) after writing the file;
//! - the same crate with the error fixed: the warning comes back and the
//!   command succeeds.
//!
//! Prediction (written before the first run, 2026-12-09): both pass. Under
//! `--message-format=json-render-diagnostics`, which `generate` keeps,
//! cargo's stdout carries no `compiler-message` record (checked by hand the
//! same day), so a pass here shows the diagnostics run switched to `json`.
//!
//! Result (2026-12-09): both pass.

use std::path::Path;
use std::process::{Command, Output};

/// Writes the fixture crate with `lib` as `src/lib.rs`.
fn fixture(dir: &Path, lib: &str) {
    let manifest = "[package]\nname = \"diagfix\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n";
    match std::fs::write(dir.join("Cargo.toml"), manifest) {
        Ok(()) => {}
        Err(e) => panic!("the fixture needs its manifest: {e}"),
    }
    match std::fs::create_dir_all(dir.join("src")) {
        Ok(()) => {}
        Err(e) => panic!("the fixture needs src/: {e}"),
    }
    match std::fs::write(dir.join("src").join("lib.rs"), lib) {
        Ok(()) => {}
        Err(e) => panic!("the fixture needs src/lib.rs: {e}"),
    }
}

/// `kovan-cli mir-calls --root <dir> --diagnostics <file>`.
fn check(dir: &Path, file: &Path) -> Output {
    let out = Command::new(env!("CARGO_BIN_EXE_kovan-cli"))
        .args(["mir-calls", "--root"])
        .arg(dir)
        .arg("--diagnostics")
        .arg(file)
        .output();
    match out {
        Ok(o) => o,
        Err(e) => panic!("kovan-cli must start: {e}"),
    }
}

/// The diagnostics file as (level, code, file, line) of each record.
fn read(file: &Path) -> Vec<(String, String, String, u64)> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => panic!("the diagnostics file must be written: {e}"),
    };
    let v: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => panic!("the diagnostics file must be JSON: {e}"),
    };
    let mut out = Vec::new();
    for d in v.as_array().into_iter().flatten() {
        let m = &d["message"];
        let span = m["spans"].as_array().and_then(|s| s.first());
        out.push((
            m["level"].as_str().unwrap_or_default().to_string(),
            m["code"]["code"].as_str().unwrap_or_default().to_string(),
            // The file is rustc's own JSON, passed through unchanged, and
            // rustc writes the platform's separator (`src\lib.rs` on
            // Windows; kovan daily went red there, gh:#1318). Compare with
            // `/` on every platform.
            span.and_then(|s| s["file_name"].as_str()).unwrap_or_default().replace('\\', "/"),
            span.and_then(|s| s["line_start"].as_u64()).unwrap_or_default(),
        ));
    }
    out
}

fn tempdir() -> tempfile::TempDir {
    match tempfile::tempdir() {
        Ok(t) => t,
        Err(e) => panic!("a tempdir is needed for the fixture: {e}"),
    }
}

#[test]
fn a_type_error_comes_back_from_the_mir_check() {
    let tmp = tempdir();
    fixture(tmp.path(), "pub fn f() -> u32 { let x: u32 = \"no\"; x }\npub fn g() { let unused = 1; }\n");
    let file = tmp.path().join("diagnostics.json");
    let out = check(tmp.path(), &file);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "a check with an error fails:\n{stderr}");
    let diags = read(&file);
    assert!(
        diags.iter().any(|(level, code, f, line)| level == "error" && code == "E0308" && f == "src/lib.rs" && *line == 1),
        "the E0308 on line 1 comes back: {diags:?}\n{stderr}"
    );
    assert!(
        diags.iter().any(|(level, _, f, line)| level == "warning" && f == "src/lib.rs" && *line == 2),
        "the unused-variable warning on line 2 comes back: {diags:?}"
    );
    assert!(stderr.contains("mismatched types"), "the rendered text is still in the log:\n{stderr}");
}

#[test]
fn a_clean_check_returns_its_warnings_and_succeeds() {
    let tmp = tempdir();
    fixture(tmp.path(), "pub fn f() -> u32 { 1 }\npub fn g() { let unused = f(); }\n");
    let file = tmp.path().join("diagnostics.json");
    let out = check(tmp.path(), &file);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "a check without errors succeeds:\n{stderr}");
    let diags = read(&file);
    assert!(diags.iter().all(|(level, ..)| level != "error"), "no error: {diags:?}");
    assert!(
        diags.iter().any(|(level, _, f, line)| level == "warning" && f == "src/lib.rs" && *line == 2),
        "the warning on line 2 comes back: {diags:?}\n{stderr}"
    );
}
