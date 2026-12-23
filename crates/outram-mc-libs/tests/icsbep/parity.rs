// SPDX-License-Identifier: AGPL-3.0-only

//! **Bit parity with OpenMC over every ICSBEP model** (gh:#2197), with the
//! default hybrid tracking (these models declare no DH universes, so it is
//! surface tracking throughout).
//!
//! `openmc_inputs/dump_parity.py` records OpenMC's fission bank, next source
//! and generation `k` for 10 batches of 100 particles, its maths calls answered
//! by PETIR. Each of our batches starts from **OpenMC's** source sites, so a
//! difference belongs to the batch where it shows. Compared bit for bit, in
//! order, per batch: the flight path (every track state's position, direction
//! and energy, as OpenMC's track file records them), the fission bank (position,
//! direction, energy, weight, delayed group, parent, order within the parent),
//! `k`, and (except after the last batch) the next source. The source before
//! batch 1 is compared too and reported in its own column: it comes from each
//! side's reading of the source, not from transport. The first difference of
//! each model is reported
//! with its size in units in the last place (ulp). Both sides use PETIR's
//! maths, so a remaining ulp difference is **not** explained by the maths
//! library and counts as a difference.
//!
//! Not compared: cross sections and distances along the path, and tallies.
//! Results are recorded in
//! `verification_and_validation/icsbep/openmc_suite/README.md`.

use std::path::PathBuf;

use outram_mc_libs::geometry::position::{Direction, Position};
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::tracking_trace::TraceEvent;
use outram_mc_libs::physics::transport_csg::{BankedSite, CsgPowerIteration, SourceBox};

use crate::model;
use crate::run;

const PARTICLES: usize = 100;
const INACTIVE: usize = 5;
const ACTIVE: usize = 5;

/// OpenMC's record of one model.
#[derive(Default)]
pub(crate) struct Reference {
    pub(crate) source: Vec<BankedSite>,
    pub(crate) fission: Vec<Vec<BankedSite>>,
    next: Vec<Vec<BankedSite>>,
    k: Vec<f64>,
    /// Per batch, every track state in history order.
    pub(crate) tracks: Vec<Vec<Step>>,
}

/// One track state: the history it belongs to and `x y z u v w E`.
pub(crate) struct Step {
    pub(crate) particle: i64,
    pub(crate) state: [f64; 7],
}

fn float(hex: &str) -> f64 {
    match u64::from_str_radix(hex, 16) {
        Ok(bits) => f64::from_bits(bits),
        Err(e) => panic!("bad bit pattern {hex}: {e}"),
    }
}

fn integer(text: &str) -> i64 {
    match text.parse::<i64>() {
        Ok(value) => value,
        Err(e) => panic!("bad integer {text}: {e}"),
    }
}

/// The last batch named in a record.
fn lines_batches(text: &str) -> usize {
    let number = |line: &str| line.split_whitespace().nth(1).map_or(0, integer);
    text.lines().map(number).max().unwrap_or(0).max(0) as usize
}

pub(crate) fn parse(text: &str) -> Reference {
    let batches = lines_batches(text);
    let mut out = Reference {
        fission: vec![Vec::new(); batches],
        next: vec![Vec::new(); batches],
        tracks: (0..batches).map(|_| Vec::new()).collect(),
        ..Reference::default()
    };
    for line in text.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        let batch = integer(w[1]) as usize;
        if w[0] == "k" {
            out.k.push(float(w[2]));
            continue;
        }
        if w[0] == "t" {
            assert_eq!(w.len(), 10, "line {line}");
            out.tracks[batch - 1].push(Step {
                particle: integer(w[2]),
                state: std::array::from_fn(|i| float(w[3 + i])),
            });
            continue;
        }
        assert_eq!(w.len(), 14, "line {line}");
        let site = BankedSite {
            r: Position::new(float(w[3]), float(w[4]), float(w[5])),
            u: Direction::new(float(w[6]), float(w[7]), float(w[8])),
            e: float(w[9]),
            wgt: float(w[10]),
            delayed_group: integer(w[11]) as i32,
            parent_id: integer(w[12]),
            progeny_id: integer(w[13]),
        };
        match w[0] {
            "source" => out.source.push(site),
            "fission" => out.fission[batch - 1].push(site),
            "next" => out.next[batch - 1].push(site),
            other => panic!("unknown record {other}"),
        }
    }
    out
}

fn ulps(a: f64, b: f64) -> u64 {
    // Order-preserving map of the bit patterns, so the distance is in ulp.
    let key = |x: f64| {
        let bits = x.to_bits() as i64;
        if bits < 0 {
            i64::MIN - bits
        } else {
            bits
        }
    };
    key(a).abs_diff(key(b))
}

/// The first difference between two banks, or `None` if they are identical.
/// With `ids`, parent and order within the parent are compared too (OpenMC's
/// progeny ids also count a particle's own secondaries, so only their order is
/// shared).
pub(crate) fn bank_difference(ours: &[BankedSite], theirs: &[BankedSite], ids: bool) -> Option<String> {
    let mut rank = 0_i64;
    for (i, (a, b)) in ours.iter().zip(theirs).enumerate() {
        rank = if i > 0 && theirs[i - 1].parent_id == b.parent_id {
            rank + 1
        } else {
            0
        };
        let fields = [
            ("x", a.r.x, b.r.x),
            ("y", a.r.y, b.r.y),
            ("z", a.r.z, b.r.z),
            ("u", a.u.u, b.u.u),
            ("v", a.u.v, b.u.v),
            ("w", a.u.w, b.u.w),
            ("E", a.e, b.e),
            ("weight", a.wgt, b.wgt),
        ];
        let worst = fields.iter().map(|f| ulps(f.1, f.2)).max().unwrap_or(0);
        if let Some(f) = fields.iter().find(|f| f.1.to_bits() != f.2.to_bits()) {
            return Some(format!(
                "site {i} {} ours {:e} OpenMC {:e} (worst {worst} ulp)",
                f.0, f.1, f.2
            ));
        }
        if a.delayed_group != b.delayed_group {
            return Some(format!("site {i} delayed group"));
        }
        if ids && (a.parent_id != b.parent_id || a.progeny_id != rank) {
            return Some(format!(
                "site {i} parent {}/{} order {}/{rank}",
                a.parent_id, b.parent_id, a.progeny_id
            ));
        }
    }
    (ours.len() != theirs.len())
        .then(|| format!("{} sites against OpenMC's {}", ours.len(), theirs.len()))
}

/// The first track state at which the flight paths part, or `None`.
pub(crate) fn path_difference(ours: &[[f64; 7]], theirs: &[Step]) -> Option<String> {
    const NAMES: [&str; 7] = ["x", "y", "z", "u", "v", "w", "E"];
    let mut step = 0;
    for (i, (a, b)) in ours.iter().zip(theirs).enumerate() {
        step = if i > 0 && theirs[i - 1].particle == b.particle {
            step + 1
        } else {
            0
        };
        if let Some(n) = (0..7).find(|&n| a[n].to_bits() != b.state[n].to_bits()) {
            let worst = (0..7).map(|n| ulps(a[n], b.state[n])).max().unwrap_or(0);
            return Some(format!(
                "history {} state {step} {} ours {:e} OpenMC {:e} (worst {worst} ulp)",
                b.particle, NAMES[n], a[n], b.state[n]
            ));
        }
    }
    (ours.len() != theirs.len()).then(|| {
        format!(
            "{} track states against OpenMC's {}",
            ours.len(),
            theirs.len()
        )
    })
}

/// What one model's comparison found. `None` means bit for bit identical.
struct Outcome {
    /// The source before batch 1, each side reading the model's source box.
    initial_source: Option<String>,
    /// The ten batches, each started from OpenMC's sites.
    transport: Option<String>,
}

fn compare(model_name: &str, reference: &Reference) -> Outcome {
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
    let geometry = &model.geometry;
    let start_from = |lower, upper| {
        CsgPowerIteration::new(
            geometry,
            &materials,
            &nuclides,
            SourceBox { lower, upper },
            &settings,
        )
        .with_bank_capture()
    };
    let initial_source = bank_difference(
        &start_from(model.source_box.0, model.source_box.1).source_sites(),
        &reference.source,
        false,
    );
    // For transport the iteration only has to have 100 places, since every one
    // is then overwritten with OpenMC's site: a point box on the first of them.
    let Some(point) = reference.source.first().map(|s| s.r) else {
        return Outcome {
            initial_source,
            transport: Some("OpenMC recorded no source".to_string()),
        };
    };
    let mut it = start_from(point, point);
    let batches = INACTIVE + ACTIVE;
    let mut start = &reference.source;
    let mut transport = None;
    for batch in 1..=batches {
        for (i, s) in start.iter().enumerate() {
            if !it.replace_source_site(i, s.r, s.u, s.e) {
                transport = Some(format!("batch {batch}: source site {i} has no place"));
            }
        }
        if transport.is_some() {
            break;
        }
        let mut path = Vec::new();
        // A birth is `Start` here and the first state of a track in OpenMC.
        let observe = |event| match event {
            TraceEvent::Start { r, u, e } => path.push([r.x, r.y, r.z, u.u, u.v, u.w, e]),
            TraceEvent::State(s) => {
                path.push([s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.energy]);
            }
            _ => {}
        };
        let Some(report) = it.step_traced(geometry, &materials, &nuclides, observe) else {
            transport = Some(format!("batch {batch} did not run"));
            break;
        };
        let k_openmc = reference.k[batch - 1];
        let next = &reference.next[batch - 1];
        transport = path_difference(&path, &reference.tracks[batch - 1])
            .map(|d| format!("batch {batch} flight path: {d}"))
            .or_else(|| {
                bank_difference(it.fission_bank(), &reference.fission[batch - 1], true)
                    .map(|d| format!("batch {batch} fission bank: {d}"))
            })
            .or_else(|| {
                (report.k.to_bits() != k_openmc.to_bits()).then(|| {
                    format!(
                        "batch {batch} k: ours {} OpenMC {k_openmc} ({} ulp)",
                        report.k,
                        ulps(report.k, k_openmc)
                    )
                })
            })
            .or_else(|| {
                // OpenMC does not resample after the last batch.
                (batch < batches)
                    .then(|| bank_difference(&it.source_sites(), next, false))
                    .flatten()
                    .map(|d| format!("batch {batch} next source: {d}"))
            });
        if transport.is_some() {
            break;
        }
        start = next;
    }
    Outcome {
        initial_source,
        transport,
    }
}

#[test]
#[ignore = "ICSBEP bit parity: needs OpenMC's records, see the suite README"]
fn bit_parity_against_openmc() {
    let Some(folder) = std::env::var_os("OUTRAM_ICSBEP_PARITY_REF") else {
        panic!("set OUTRAM_ICSBEP_PARITY_REF to the folder `dump_parity.py` wrote");
    };
    let mut files: Vec<PathBuf> = match std::fs::read_dir(&folder) {
        Ok(entries) => entries.flatten().map(|e| e.path()).collect(),
        Err(e) => panic!("{}: {e}", PathBuf::from(&folder).display()),
    };
    files.sort();
    let (mut identical, mut total) = (0, 0);
    for file in files {
        let name = match file.file_stem().and_then(|s| s.to_str()) {
            Some(stem) => stem.replace("__", "/"),
            None => panic!("{}: unreadable name", file.display()),
        };
        total += 1;
        // A `.failed` file means OpenMC itself did not run the model.
        let outcome = if file.extension().is_some_and(|e| e == "failed") {
            Err("OpenMC failed".to_string())
        } else {
            let text = match std::fs::read_to_string(&file) {
                Ok(text) => text,
                Err(e) => panic!("{}: {e}", file.display()),
            };
            std::panic::catch_unwind(|| compare(&name, &parse(&text))).map_err(|e| {
                e.downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default()
            })
        };
        let (status, source, detail) = match outcome {
            Ok(found) => {
                let source = found.initial_source.unwrap_or_else(|| "identical".to_string());
                match found.transport {
                    None => {
                        identical += 1;
                        ("identical", source, String::new())
                    }
                    Some(difference) => ("differs", source, difference),
                }
            }
            Err(e) => ("error", String::new(), e.replace(['\n', '\t'], " ")),
        };
        println!("PARITY\t{name}\t{status}\t{detail}\t{source}");
    }
    assert!(total > 0, "no records");
    assert_eq!(identical, total, "transport identical for {identical} of {total} models");
}
