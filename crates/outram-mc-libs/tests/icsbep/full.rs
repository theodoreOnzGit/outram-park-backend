// SPDX-License-Identifier: AGPL-3.0-only

//! **Full-length bit parity with OpenMC, free-running** (gh:#2201).
//!
//! 10000 particles, 25 inactive and 100 active batches, seed 1. Unlike
//! [`crate::parity`], nothing is handed from OpenMC to us: each side samples
//! its own source and runs all 125 batches. Compared per batch, bit for bit:
//! generation `k`, and a SHA-256 of every fission-bank and next-source site.
//! The first difference of each model is reported with its batch.
//!
//! The references are OpenMC v0.16.0 with PETIR answering its maths calls, one
//! thread, written by `openmc_inputs/dump_parity.py --full` and kept in
//! `reference-data/ace/openmc-bit-parity/references`. `OUTRAM_ICSBEP_FULL_REF`
//! overrides the folder; `OUTRAM_ICSBEP_FULL_MATCH` and
//! `OUTRAM_ICSBEP_FULL_SHARD=i/n` select models.
//!
//! `OUTRAM_ICSBEP_FULL_DETAIL=<file>`, a `.detail` record from
//! `dump_parity.py --full --detail N`, names the first fission site of batch
//! `N` that differs, and with `--track P` (the site's `parent_id + 1`) the track
//! state at which that history parts from OpenMC's.

use std::path::PathBuf;

use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::tracking_trace::TraceEvent;
use outram_mc_libs::physics::transport_csg::{BankedSite, CsgPowerIteration, SourceBox};
use sha2::{Digest, Sha256};

use crate::model;
use crate::parity;
use crate::run;

const PARTICLES: usize = 10_000;
const INACTIVE: usize = 25;
const ACTIVE: usize = 100;

/// `count sha256` of a bank, the byte layout of `dump_parity.py::fingerprint`.
fn fingerprint(sites: &[BankedSite], ids: bool) -> String {
    let mut hash = Sha256::new();
    let mut rank = 0_i64;
    for (i, s) in sites.iter().enumerate() {
        rank = if i > 0 && sites[i - 1].parent_id == s.parent_id {
            rank + 1
        } else {
            0
        };
        for x in [s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.e, s.wgt] {
            hash.update(x.to_le_bytes());
        }
        hash.update(s.delayed_group.to_le_bytes());
        if ids {
            hash.update(s.parent_id.to_le_bytes());
            hash.update(rank.to_le_bytes());
        }
    }
    let digest: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    format!("{} {digest}", sites.len())
}

/// The rest of the reference line starting with `key`.
fn expected<'a>(reference: &'a str, key: &str) -> &'a str {
    match reference.lines().find_map(|line| line.strip_prefix(key)) {
        Some(rest) => rest.trim(),
        None => panic!("the reference has no `{key}` line"),
    }
}

/// The batch and text of `OUTRAM_ICSBEP_FULL_DETAIL`, if set.
fn detail_record() -> Option<(usize, String)> {
    let file = std::env::var_os("OUTRAM_ICSBEP_FULL_DETAIL")?;
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) => panic!("{}: {e}", PathBuf::from(&file).display()),
    };
    let batch = text.split_whitespace().nth(1).and_then(|b| b.parse().ok());
    let Some(batch) = batch else {
        panic!("the detail record names no batch");
    };
    Some((batch, text))
}

/// Where batch `batch` parts from OpenMC's detail record.
fn explain(record: &str, batch: usize, ours: &[BankedSite], path: &[[f64; 7]]) -> String {
    let theirs = parity::parse(record);
    let fission = &theirs.fission[batch - 1];
    let bank = parity::bank_difference(ours, fission, true)
        .unwrap_or_else(|| "fission bank identical".to_string());
    let states = &theirs.tracks[batch - 1];
    let Some(particle) = states.first().map(|s| s.particle) else {
        let differs = |a: &BankedSite, b: &BankedSite| {
            a.parent_id != b.parent_id || a.e.to_bits() != b.e.to_bits() || a.r.x != b.r.x
        };
        let first = ours.iter().zip(fission).position(|(a, b)| differs(a, b));
        let Some(first) = first else {
            return bank;
        };
        let parent = ours[first].parent_id.min(fission[first].parent_id);
        let of = |sites: &[BankedSite]| {
            let mine = sites.iter().filter(|s| s.parent_id == parent);
            mine.map(|s| format!("(x {:e} E {:e})", s.r.x, s.e))
                .collect::<Vec<_>>()
                .join(" ")
        };
        return format!(
            "{bank}; first differing parent {parent} at site {first}: ours {} OpenMC {}",
            of(ours),
            of(fission)
        );
    };
    let Some(born) = theirs.source.get(particle as usize - 1) else {
        return format!("no source site for particle {particle}");
    };
    let start = path.iter().position(|s| {
        s[0].to_bits() == born.r.x.to_bits() && s[3].to_bits() == born.u.u.to_bits()
    });
    let Some(start) = start else {
        return format!("{bank}; particle {particle} never born");
    };
    let end = (start + states.len()).min(path.len());
    let Some(parted) = parity::path_difference(&path[start..end], states) else {
        return format!("{bank}; particle {particle}: track identical");
    };
    // The two states before the first difference and the differing pair.
    let ours = &path[start..end];
    let at = ours
        .iter()
        .zip(states)
        .position(|(a, b)| (0..7).any(|n| a[n].to_bits() != b.state[n].to_bits()))
        .unwrap_or(0);
    let around: Vec<String> = (at.saturating_sub(2)..=at.min(ours.len().saturating_sub(1)))
        .map(|i| format!("\n  {i} ours   {:?}\n  {i} OpenMC {:?}", ours[i], states[i].state))
        .collect();
    format!("{bank}; particle {particle}: {parted}{}", around.concat())
}

/// The first place the run parts from OpenMC's, or `None`.
fn first_difference(model_name: &str, reference: &str) -> Option<String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../upstream/mit-crpg-benchmarks/icsbep")
        .join(model_name);
    let model = model::load(&dir);
    let (materials, nuclides) = run::materials(&model);
    let settings = KeffSettings {
        n_particles: PARTICLES,
        n_inactive: INACTIVE,
        n_active: ACTIVE,
        source_only_fissionable: model.source_only_fissionable,
        ..KeffSettings::default()
    };
    let mut it = CsgPowerIteration::new(
        &model.geometry,
        &materials,
        &nuclides,
        SourceBox {
            lower: model.source_box.0,
            upper: model.source_box.1,
        },
        &settings,
    )
    .with_bank_capture();
    let differs = |what: &str, ours: String, theirs: &str| {
        (ours != theirs).then(|| {
            let count = |s: &str| s.split(' ').next().unwrap_or("").to_string();
            format!("{what}: {} sites, OpenMC {}", count(&ours), count(theirs))
        })
    };
    if let Some(d) = differs(
        "initial source",
        fingerprint(&it.source_sites(), false),
        expected(reference, "source 0 "),
    ) {
        return Some(d);
    }
    let batches = INACTIVE + ACTIVE;
    let detail = detail_record();
    for batch in 1..=batches {
        let report = match &detail {
            Some((at, record)) if *at == batch => {
                let mut path = Vec::new();
                let observe = |event| match event {
                    TraceEvent::Start { r, u, e } => {
                        path.push([r.x, r.y, r.z, u.u, u.v, u.w, e]);
                    }
                    TraceEvent::State(s) => {
                        path.push([s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.energy]);
                    }
                    _ => {}
                };
                let report = it.step_traced(&model.geometry, &materials, &nuclides, observe);
                println!("DETAIL\t{}", explain(record, batch, it.fission_bank(), &path));
                report
            }
            _ => it.step(&model.geometry, &materials, &nuclides),
        };
        let Some(report) = report else {
            return Some(format!("batch {batch} did not run"));
        };
        let k = expected(reference, &format!("k {batch} "));
        let ours = format!("{:016x}", report.k.to_bits());
        if !k.starts_with(&ours) {
            return Some(format!("batch {batch} k: ours {} OpenMC {k}", report.k));
        }
        let fission = differs(
            &format!("batch {batch} fission bank"),
            fingerprint(it.fission_bank(), true),
            expected(reference, &format!("fission {batch} ")),
        );
        if fission.is_some() {
            return fission;
        }
        // OpenMC does not resample after the last batch.
        if batch < batches {
            let next = differs(
                &format!("batch {batch} next source"),
                fingerprint(&it.source_sites(), false),
                expected(reference, &format!("next {batch} ")),
            );
            if next.is_some() {
                return next;
            }
        }
    }
    None
}

#[test]
#[ignore = "full-length ICSBEP bit parity: hours, run on GitHub Actions"]
fn full_bit_parity_against_openmc() {
    let folder = std::env::var_os("OUTRAM_ICSBEP_FULL_REF").map_or_else(
        || {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../reference-data/ace/openmc-bit-parity/references")
        },
        PathBuf::from,
    );
    let mut files: Vec<PathBuf> = match std::fs::read_dir(&folder) {
        Ok(entries) => entries.flatten().map(|e| e.path()).collect(),
        Err(e) => panic!("{}: {e}", folder.display()),
    };
    files.retain(|f| f.extension().is_some_and(|e| e == "txt"));
    files.sort();
    let wanted = std::env::var("OUTRAM_ICSBEP_FULL_MATCH").unwrap_or_default();
    let shard = std::env::var("OUTRAM_ICSBEP_FULL_SHARD").unwrap_or_else(|_| "0/1".into());
    let parts: Vec<usize> = shard.split('/').filter_map(|p| p.parse().ok()).collect();
    let &[index, count] = parts.as_slice() else {
        panic!("OUTRAM_ICSBEP_FULL_SHARD `{shard}` is not i/n");
    };
    let (mut identical, mut total) = (0, 0);
    for (number, file) in files.iter().enumerate() {
        let name = match file.file_stem().and_then(|s| s.to_str()) {
            Some(stem) => stem.replace("__", "/"),
            None => panic!("{}: unreadable name", file.display()),
        };
        if number % count.max(1) != index || !name.contains(&wanted) {
            continue;
        }
        total += 1;
        let reference = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) => panic!("{}: {e}", file.display()),
        };
        let outcome = std::panic::catch_unwind(|| first_difference(&name, &reference));
        match outcome {
            Ok(None) => {
                identical += 1;
                println!("FULL\t{name}\tidentical");
            }
            Ok(Some(difference)) => println!("FULL\t{name}\tdiffers\t{difference}"),
            Err(_) => println!("FULL\t{name}\terror"),
        }
    }
    assert!(total > 0, "no references selected");
    assert_eq!(identical, total, "identical for {identical} of {total} models");
}
