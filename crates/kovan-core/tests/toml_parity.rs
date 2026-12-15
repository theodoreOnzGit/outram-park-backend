// SPDX-License-Identifier: AGPL-3.0-only
//! **TOML parity gate** (GitHub #2119, PR 2 of the hexagonal refactor,
//! committed with PR 4, the first change that writes TOML from the core).
//!
//! # Methodology
//!
//! kovan-core reads and writes artifact TOML with `toml` 0.9 built without
//! `std`; every other kovan writer, and every file users already have, was
//! written by `toml` 0.8.23. This test takes every TOML text in this
//! workspace's `crates/` tree: each `kovan.toml` file whole, and each
//! ```` ```toml ```` fence in each `.md` file. It parses each with both
//! versions into a table and requires:
//!
//! 1. both versions accept it, or both refuse it (the reader agrees);
//! 2. `to_string` gives identical bytes from both;
//! 3. `to_string_pretty` (what `render_artifact_block` writes) gives
//!    identical bytes from both.
//!
//! Set `KOVAN_PARITY_LIBRARY=<path>` to run the same check over a kovan
//! library as well (the maintainer's `teddy-kovan-repo`, for instance).
//!
//! # Results
//!
//! 2026-12-15, before the move, with a scratch probe of the same logic:
//! - `teddy-kovan-repo`: 508 texts, all identical in both writers;
//! - `crates/`: 2177 identical, and 1 refused by both versions (a doc
//!   example in `kovan-common/docs/kovan-common-api.md` with prose after a
//!   value; not data; that generated file was removed on 2026-12-15,
//!   gh:#2120).
//!
//! This test, 2026-12-15 (its fence finder also takes fences the probe
//! skipped, so the counts differ):
//! - `crates/`: 2232 texts, 2227 identical in both writers, 5 refused by
//!   both versions, 0 failures;
//! - with `KOVAN_PARITY_LIBRARY` set to `teddy-kovan-repo`: 507 more texts,
//!   all identical, 0 failures.
//! A difference here means a user's file would be rewritten differently by
//! the core than by the rest of kovan: report it on #2119, never loosen
//! this test.

use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "vendor" {
            continue;
        }
        match entry.file_type() {
            Ok(t) if t.is_dir() => walk(&path, out),
            Ok(t) if t.is_file() => out.push(path),
            _ => {}
        }
    }
}

/// Each ```` ```toml ```` fence's text in `md`.
fn toml_fences(md: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in md.lines() {
        match cur.as_mut() {
            None => {
                if line.trim_start().starts_with("```toml") {
                    cur = Some(String::new());
                }
            }
            Some(buf) => {
                if line.trim_start().starts_with("```") {
                    out.push(std::mem::take(buf));
                    cur = None;
                } else {
                    buf.push_str(line);
                    buf.push('\n');
                }
            }
        }
    }
    out
}

#[derive(Default, Debug)]
struct Tally {
    texts: usize,
    identical: usize,
    refused_by_both: usize,
    failures: Vec<String>,
}

fn check_tree(root: &Path, tally: &mut Tally) {
    let mut files = Vec::new();
    walk(root, &mut files);
    for f in files {
        let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let texts = if name == "kovan.toml" {
            vec![std::fs::read_to_string(&f).unwrap_or_default()]
        } else if name.ends_with(".md") {
            toml_fences(&std::fs::read_to_string(&f).unwrap_or_default())
        } else {
            continue;
        };
        for t in texts {
            tally.texts += 1;
            let old: Result<toml::Table, _> = toml::from_str(&t);
            let new: Result<toml_nostd::Table, _> = toml_nostd::from_str(&t);
            match (old, new) {
                (Ok(a), Ok(b)) => {
                    let plain = (toml::to_string(&a), toml_nostd::to_string(&b));
                    let pretty = (toml::to_string_pretty(&a), toml_nostd::to_string_pretty(&b));
                    match (plain, pretty) {
                        ((Ok(pa), Ok(pb)), (Ok(qa), Ok(qb))) if pa == pb && qa == qb => {
                            tally.identical += 1
                        }
                        _ => tally.failures.push(format!("{}: written differently", f.display())),
                    }
                }
                (Err(_), Err(_)) => tally.refused_by_both += 1,
                (a, b) => tally.failures.push(format!(
                    "{}: 0.8 accepts: {}, 0.9 accepts: {}",
                    f.display(),
                    a.is_ok(),
                    b.is_ok()
                )),
            }
        }
    }
}

#[test]
fn the_core_toml_reads_and_writes_like_toml_0_8() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut tally = Tally::default();
    check_tree(&crates, &mut tally);
    if let Ok(lib) = std::env::var("KOVAN_PARITY_LIBRARY") {
        check_tree(Path::new(&lib), &mut tally);
    }
    eprintln!("{tally:?}");
    assert!(tally.texts > 1000, "expected the workspace's TOML, found {}", tally.texts);
    assert!(tally.failures.is_empty(), "{:#?}", tally.failures);
}
