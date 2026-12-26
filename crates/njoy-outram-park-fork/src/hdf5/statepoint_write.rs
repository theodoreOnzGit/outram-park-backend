// SPDX-License-Identifier: AGPL-3.0-only

//! **`statepoint.h5`, `summary.h5` and `source.h5` writers** — GitHub #270
//! scope item 5, and the file half of #271.
//!
//! The division of labour #270 sets out: `outram-mc-libs` captures the run
//! state and stays free of file I/O in its transport loop; this crate owns the
//! codec. So these functions take **plain data** — slices and small structs —
//! and never a transport type.
//!
//! # The layout is OpenMC's, not ours
//!
//! Writing OpenMC's own layout is worth more than a bespoke one, because the
//! file is then readable by `openmc.StatePoint` and the rest of its Python
//! tooling. Where this port writes a subset, it writes a **correct subset**
//! with the right names and attributes rather than approximations: a file that
//! is 80 % right is a file that fails on the other code's reader with a
//! confusing error.
//!
//! # Checked against OpenMC
//!
//! `outram-mc-libs/tests/statepoint_restart_openmc.rs` restarts this
//! workspace from OpenMC's state point and OpenMC from ours; record in
//! `outram-mc-libs/verification_and_validation/statepoint_restart/`.
//!
//! # What is deliberately not written
//!
//! A tally's definition (filters, nuclides, scores) is not written, only its
//! `results`: OpenMC restarts from the model's own definitions, but
//! `openmc.StatePoint` cannot describe these tallies. The leakage row of
//! `global_tallies` is written as given.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use std::path::Path;

use hdf5_pure::{
    make_f64_type, make_i32_type, AttrValue, CharacterSet, CompoundTypeBuilder, Datatype, File,
    FileBuilder, StringPadding,
};

use crate::error::NjoyError;

/// `VERSION_STATEPOINT` — OpenMC's state-point format version (v0.16.0).
pub const VERSION_STATEPOINT: [i64; 2] = [18, 2];
/// Bytes of one `source_bank` record: `r`, `u`, `E`, `time`, `wgt`,
/// `delayed_group`, `surf_id`, `particle`, packed.
const SOURCE_SITE_SIZE: u32 = 84;
/// `VERSION_SUMMARY`.
pub const VERSION_SUMMARY: [i64; 2] = [6, 0];
/// `VERSION_SOURCE`.
pub const VERSION_SOURCE: [i64; 2] = [1, 0];

/// One tally's `results` in a state point.
#[derive(Debug, Clone, PartialEq)]
pub struct TallyResults {
    /// The tally's id.
    pub id: i32,
    /// Its name.
    pub name: String,
    /// Filter combinations: the first axis of `results`.
    pub n_filter_bins: usize,
    /// Nuclides times scores: the second axis.
    pub n_score_bins: usize,
    /// Per-bin sum of the realisation values, row-major over the two axes.
    pub sum: Vec<f64>,
    /// Per-bin sum of their squares.
    pub sum_sq: Vec<f64>,
    /// Number of realisations behind `sum` and `sum_sq`.
    pub n_realizations: u64,
}

/// One `source_bank` record (`SourceSite`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceSiteRecord {
    /// Position [cm].
    pub r: [f64; 3],
    /// Direction.
    pub u: [f64; 3],
    /// Energy [eV].
    pub e: f64,
    /// Birth time [s].
    pub time: f64,
    /// Weight.
    pub wgt: f64,
    /// 0 prompt, `g + 1` delayed group `g`.
    pub delayed_group: i32,
    /// Surface it was banked on; 0 for none.
    pub surf_id: i32,
    /// PDG code; 2112 for a neutron.
    pub particle: i32,
}

/// What a continuous-energy eigenvalue state point records
/// (`openmc_statepoint_write`, `src/state_point.cpp`).
#[derive(Debug, Clone, PartialEq)]
pub struct StatePointData {
    /// Master RNG seed.
    pub seed: u64,
    /// RNG stride.
    pub stride: u64,
    /// Histories per generation.
    pub n_particles: usize,
    /// Batches the run was configured with.
    pub n_batches: usize,
    /// Inactive batches.
    pub n_inactive: usize,
    /// Generations per batch.
    pub generations_per_batch: usize,
    /// Batches completed.
    pub current_batch: usize,
    /// Per-generation eigenvalues, all generations.
    pub k_generation: Vec<f64>,
    /// Sums of the products `k_col k_abs`, `k_col k_tra`, `k_abs k_tra`.
    pub k_cross: [f64; 3],
    /// Combined `k` and its standard deviation.
    pub k_combined: [f64; 2],
    /// `global_tallies`: (value, sum, sum_sq) of the collision, absorption,
    /// track-length and leakage tallies.
    pub global_tallies: [[f64; 3]; 4],
    /// Realisations behind `global_tallies`.
    pub n_realizations: u64,
    /// The fission bank.
    pub source_bank: Vec<SourceSiteRecord>,
    /// Tallies.
    pub tallies: Vec<TallyResults>,
}

fn error(what: impl core::fmt::Display) -> NjoyError {
    NjoyError::Hdf5(format!("statepoint: {what}"))
}

fn source_datatype() -> Result<Datatype, NjoyError> {
    let pos = CompoundTypeBuilder::new().f64_field("x").f64_field("y").f64_field("z").build();
    CompoundTypeBuilder::with_size(SOURCE_SITE_SIZE)
        .field("r", 0, pos.clone())
        .field("u", 24, pos)
        .field("E", 48, make_f64_type())
        .field("time", 56, make_f64_type())
        .field("wgt", 64, make_f64_type())
        .field("delayed_group", 72, make_i32_type())
        .field("surf_id", 76, make_i32_type())
        .field("particle", 80, make_i32_type())
        .build()
        .map_err(|e| error(format!("source datatype: {e:?}")))
}

/// Write a state point in OpenMC's layout, so that `openmc -r` restarts from
/// it.
///
/// # Errors
///
/// Mismatched moment arrays, a zero realisation count on a tally that has
/// scored, or an I/O failure.
pub fn write_statepoint<P: AsRef<Path>>(path: P, data: &StatePointData) -> Result<(), NjoyError> {
    for t in &data.tallies {
        let bins = t.n_filter_bins * t.n_score_bins;
        if t.sum.len() != bins || t.sum_sq.len() != bins {
            return Err(error(format!(
                "tally {}: {bins} bins, sum has {} and sum_sq has {}",
                t.id,
                t.sum.len(),
                t.sum_sq.len()
            )));
        }
        if t.n_realizations == 0 && t.sum.iter().any(|&v| v != 0.0) {
            return Err(error(format!(
                "tally {} has scores but zero realisations: a reader would divide by zero",
                t.id
            )));
        }
    }

    let mut b = FileBuilder::new();
    b.set_attr("filetype", AttrValue::AsciiString("statepoint".into()));
    b.set_attr("version", AttrValue::I64Array(VERSION_STATEPOINT.to_vec()));
    b.set_attr("photon_transport", AttrValue::I32(0));
    b.set_attr("source_present", AttrValue::I32(1));
    // As OpenMC: no results before the first active batch.
    let present = data.tallies.iter().any(|t| t.n_realizations > 0);
    b.set_attr("tallies_present", AttrValue::I32(i32::from(present)));

    let integers = [
        ("seed", data.seed as i64),
        ("stride", data.stride as i64),
        ("n_particles", data.n_particles as i64),
        ("n_batches", data.n_batches as i64),
        ("current_batch", data.current_batch as i64),
        ("n_inactive", data.n_inactive as i64),
        ("generations_per_batch", data.generations_per_batch as i64),
        ("n_realizations", data.n_realizations as i64),
    ];
    for (name, value) in integers {
        b.create_dataset(name).with_i64_data(&[value]).with_shape(&[]);
    }
    for (name, value) in [("energy_mode", "continuous-energy"), ("run_mode", "eigenvalue")] {
        let dt = Datatype::String {
            size: value.len() as u32,
            padding: StringPadding::NullPad,
            charset: CharacterSet::Ascii,
        };
        b.create_dataset(name).with_raw_data(dt, value.as_bytes().to_vec(), 1).with_shape(&[]);
    }
    b.create_dataset("k_generation").with_f64_data(&data.k_generation);
    for (name, value) in [("k_col_abs", data.k_cross[0]), ("k_col_tra", data.k_cross[1]), ("k_abs_tra", data.k_cross[2])] {
        b.create_dataset(name).with_f64_data(&[value]).with_shape(&[]);
    }
    b.create_dataset("k_combined").with_f64_data(&data.k_combined);
    let globals: Vec<f64> = data.global_tallies.iter().flatten().copied().collect();
    b.create_dataset("global_tallies").with_f64_data(&globals).with_shape(&[4, 3]);

    let mut raw = Vec::with_capacity(data.source_bank.len() * SOURCE_SITE_SIZE as usize);
    for s in &data.source_bank {
        for v in s.r.iter().chain(&s.u).chain(&[s.e, s.time, s.wgt]) {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        for v in [s.delayed_group, s.surf_id, s.particle] {
            raw.extend_from_slice(&v.to_le_bytes());
        }
    }
    b.create_dataset("source_bank").with_compound_data(source_datatype()?, raw, data.source_bank.len() as u64);

    {
        let mut tg = b.create_group("tallies");
        tg.set_attr("n_tallies", AttrValue::I64(data.tallies.len() as i64));
        if !data.tallies.is_empty() {
            tg.set_attr("ids", AttrValue::I64Array(data.tallies.iter().map(|t| i64::from(t.id)).collect()));
        }
        for t in &data.tallies {
            let mut g = tg.create_group(&format!("tally {}", t.id));
            g.set_attr("internal", AttrValue::I32(0));
            g.create_dataset("n_realizations").with_i64_data(&[t.n_realizations as i64]).with_shape(&[]);
            if present {
                let results: Vec<f64> = t.sum.iter().zip(&t.sum_sq).flat_map(|(&a, &b)| [a, b]).collect();
                g.create_dataset("results")
                    .with_f64_data(&results)
                    .with_shape(&[t.n_filter_bins as u64, t.n_score_bins as u64, 2]);
            }
            tg.add_group(g.finish());
        }
        b.add_group(tg.finish());
    }

    b.write(path.as_ref()).map_err(|e| error(format!("writing: {e}")))
}

fn numbers(file: &File, name: &str) -> Result<Vec<f64>, NjoyError> {
    file.dataset(name).and_then(|d| d.read_f64()).map_err(|e| error(format!("{name}: {e}")))
}

fn integers(file: &File, name: &str) -> Result<Vec<i64>, NjoyError> {
    file.dataset(name).and_then(|d| d.read_i64()).map_err(|e| error(format!("{name}: {e}")))
}

fn scalar(file: &File, name: &str) -> Result<i64, NjoyError> {
    integers(file, name)?.first().copied().ok_or_else(|| error(format!("{name} is empty")))
}

fn real(file: &File, name: &str) -> Result<f64, NjoyError> {
    numbers(file, name)?.first().copied().ok_or_else(|| error(format!("{name} is empty")))
}

/// The `source_bank` records, each member found by name.
fn read_source_records(file: &File) -> Result<Vec<SourceSiteRecord>, NjoyError> {
    let dataset = file.dataset("source_bank").map_err(|e| error(format!("source_bank: {e}")))?;
    let datatype = dataset.datatype().map_err(|e| error(format!("source_bank: {e}")))?;
    let Datatype::Compound { size, members } = datatype else {
        return Err(error("source_bank is not a compound dataset"));
    };
    let mut at = [0usize; 8];
    for (slot, (name, bytes)) in at.iter_mut().zip([
        ("r", 24),
        ("u", 24),
        ("E", 8),
        ("time", 8),
        ("wgt", 8),
        ("delayed_group", 4),
        ("surf_id", 4),
        ("particle", 4),
    ]) {
        match members.iter().find(|m| m.name == name) {
            Some(m) if m.datatype.type_size() == bytes && m.byte_offset + u64::from(bytes) <= u64::from(size) => {
                *slot = m.byte_offset as usize;
            }
            _ => return Err(error(format!("source_bank has no {bytes}-byte member {name}"))),
        }
    }
    let raw = dataset.read_raw().map_err(|e| error(format!("source_bank: {e}")))?;
    let [r, u, e, time, wgt, delayed_group, surf_id, particle] = at;
    Ok(raw
        .chunks_exact(size as usize)
        .map(|b| {
            let d = |o: usize| {
                let mut v = [0; 8];
                v.copy_from_slice(&b[o..o + 8]);
                f64::from_le_bytes(v)
            };
            let i = |o: usize| {
                let mut v = [0; 4];
                v.copy_from_slice(&b[o..o + 4]);
                i32::from_le_bytes(v)
            };
            SourceSiteRecord {
                r: [d(r), d(r + 8), d(r + 16)],
                u: [d(u), d(u + 8), d(u + 16)],
                e: d(e),
                time: d(time),
                wgt: d(wgt),
                delayed_group: i(delayed_group),
                surf_id: i(surf_id),
                particle: i(particle),
            }
        })
        .collect())
}

/// Read a continuous-energy eigenvalue state point, OpenMC's or one written
/// by [`write_statepoint`]. `tally_ids` names the tallies wanted; one with no
/// realisations yet comes back with empty sums.
///
/// # Errors
///
/// A file that is not such a state point, or lacks a wanted tally.
pub fn read_statepoint<P: AsRef<Path>>(path: P, tally_ids: &[i32]) -> Result<StatePointData, NjoyError> {
    let bytes = std::fs::read(path.as_ref()).map_err(|e| error(format!("{}: {e}", path.as_ref().display())))?;
    let file = File::from_bytes(bytes).map_err(|e| error(format!("open: {e}")))?;
    let mode = file
        .dataset("run_mode")
        .and_then(|d| d.read_string())
        .map_err(|e| error(format!("run_mode: {e}")))?;
    if mode.first().map(|m| m.trim_end_matches('\0')) != Some("eigenvalue") {
        return Err(error(format!("run_mode is {mode:?}, only eigenvalue restarts are read")));
    }

    let mut global_tallies = [[0.0; 3]; 4];
    let flat = numbers(&file, "global_tallies")?;
    if flat.len() != 12 {
        return Err(error(format!("global_tallies has {} values, not 12", flat.len())));
    }
    for (row, values) in global_tallies.iter_mut().zip(flat.chunks_exact(3)) {
        row.copy_from_slice(values);
    }
    let combined = numbers(&file, "k_combined")?;
    let k_combined = match combined.as_slice() {
        &[k, sd] => [k, sd],
        _ => return Err(error("k_combined is not a pair")),
    };

    let mut tallies = Vec::with_capacity(tally_ids.len());
    for &id in tally_ids {
        let at = |what: &str| format!("tallies/tally {id}/{what}");
        let n_realizations = scalar(&file, &at("n_realizations"))? as u64;
        let mut tally = TallyResults {
            id,
            name: String::new(),
            n_filter_bins: 0,
            n_score_bins: 0,
            sum: Vec::new(),
            sum_sq: Vec::new(),
            n_realizations,
        };
        // A state point from before the first active batch has no results.
        if n_realizations > 0 {
            let results = file.dataset(&at("results")).map_err(|e| error(format!("tally {id}: {e}")))?;
            let shape = results.shape().map_err(|e| error(format!("tally {id}: {e}")))?;
            let &[n_filter_bins, n_score_bins, 2] = shape.as_slice() else {
                return Err(error(format!("tally {id}: results has shape {shape:?}")));
            };
            let values = results.read_f64().map_err(|e| error(format!("tally {id}: {e}")))?;
            tally.n_filter_bins = n_filter_bins as usize;
            tally.n_score_bins = n_score_bins as usize;
            tally.sum = values.iter().copied().step_by(2).collect();
            tally.sum_sq = values.iter().copied().skip(1).step_by(2).collect();
        }
        tallies.push(tally);
    }

    Ok(StatePointData {
        seed: scalar(&file, "seed")? as u64,
        stride: scalar(&file, "stride")? as u64,
        n_particles: scalar(&file, "n_particles")? as usize,
        n_batches: scalar(&file, "n_batches")? as usize,
        n_inactive: scalar(&file, "n_inactive")? as usize,
        generations_per_batch: scalar(&file, "generations_per_batch")? as usize,
        current_batch: scalar(&file, "current_batch")? as usize,
        k_generation: numbers(&file, "k_generation")?,
        k_cross: [real(&file, "k_col_abs")?, real(&file, "k_col_tra")?, real(&file, "k_abs_tra")?],
        k_combined,
        global_tallies,
        n_realizations: scalar(&file, "n_realizations")? as u64,
        source_bank: read_source_records(&file)?,
        tallies,
    })
}

/// One material as a summary records it.
#[derive(Debug, Clone, PartialEq)]
pub struct SummaryMaterial {
    /// Its id.
    pub id: i32,
    /// Its name.
    pub name: String,
    /// Temperature \[K\].
    pub temperature_k: f64,
    /// `(nuclide name, atom density [atoms/barn-cm])`.
    pub nuclides: Vec<(String, f64)>,
}

/// Write a `summary.h5` — the geometry and materials as built.
pub fn write_summary<P: AsRef<Path>>(
    path: P,
    cells: &[(i32, &str)],
    surfaces: &[&str],
    materials: &[SummaryMaterial],
) -> Result<(), NjoyError> {
    let mut b = FileBuilder::new();
    b.set_attr("filetype", AttrValue::AsciiString("summary".into()));
    b.set_attr("version", AttrValue::I64Array(VERSION_SUMMARY.to_vec()));

    {
        let mut g = b.create_group("geometry");
        g.set_attr("n_cells", AttrValue::I64(cells.len() as i64));
        g.set_attr("n_surfaces", AttrValue::I64(surfaces.len() as i64));
        g.create_dataset("cell_ids")
            .with_i64_data(&cells.iter().map(|(id, _)| *id as i64).collect::<Vec<_>>());
        b.add_group(g.finish());
    }

    {
        let mut mg = b.create_group("materials");
        mg.set_attr("n_materials", AttrValue::I64(materials.len() as i64));
        for m in materials {
            let mut g = mg.create_group(&format!("material {}", m.id));
            g.set_attr("id", AttrValue::I32(m.id));
            g.set_attr("name", AttrValue::AsciiString(m.name.clone().into()));
            g.set_attr("temperature", AttrValue::F64(m.temperature_k));
            g.set_attr(
                "nuclides",
                AttrValue::AsciiString(
                    m.nuclides
                        .iter()
                        .map(|(n, _)| n.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                        .into(),
                ),
            );
            g.create_dataset("atom_density").with_f64_data(
                &m.nuclides.iter().map(|(_, d)| *d).collect::<Vec<_>>(),
            );
            mg.add_group(g.finish());
        }
        b.add_group(mg.finish());
    }

    b.write(path.as_ref())
        .map_err(|e| NjoyError::Hdf5(format!("writing summary: {e}")))
}

/// Write a `source.h5` — a source bank, for restart or for a second-stage run.
///
/// `sites` is `(x, y, z, u, v, w, E, weight)` per site. The **weight is
/// mandatory**: a source file that omits it is replayed at unit weight, which
/// inflates a second stage by exactly whatever weight the first stage had
/// removed, and the answer stays plausible.
pub fn write_source<P: AsRef<Path>>(path: P, sites: &[[f64; 8]]) -> Result<(), NjoyError> {
    if sites.is_empty() {
        return Err(NjoyError::Hdf5(
            "refusing to write an empty source file: a run reading it would transport \
             nothing and report zeros"
                .into(),
        ));
    }
    let mut flat = Vec::with_capacity(sites.len() * 8);
    for s in sites {
        flat.extend_from_slice(s);
    }
    let total_weight: f64 = sites.iter().map(|s| s[7]).sum();

    let mut b = FileBuilder::new();
    b.set_attr("filetype", AttrValue::AsciiString("source".into()));
    b.set_attr("version", AttrValue::I64Array(VERSION_SOURCE.to_vec()));
    b.set_attr("n_sites", AttrValue::I64(sites.len() as i64));
    // Written so a reader can check the bookkeeping of a two-stage run rather
    // than assume it.
    b.set_attr("total_weight", AttrValue::F64(total_weight));
    b.set_attr(
        "columns",
        AttrValue::AsciiString("x y z u v w E wgt".into()),
    );
    b.create_dataset("source_bank").with_f64_data(&flat);
    b.write(path.as_ref())
        .map_err(|e| NjoyError::Hdf5(format!("writing source: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join("njoy_sp_write_test");
        std::fs::create_dir_all(&d).unwrap();
        d.join(name)
    }

    fn data() -> StatePointData {
        StatePointData {
            seed: 0xDEAD_BEEF_1234_5678,
            stride: 152_917,
            n_particles: 1000,
            n_batches: 40,
            n_inactive: 10,
            generations_per_batch: 1,
            current_batch: 30,
            k_generation: (0..30).map(|i| 1.0 + f64::from(i) * 1.0e-3).collect(),
            k_cross: [1.0, 2.0, 3.0],
            k_combined: [1.01, 0.002],
            global_tallies: [[0.0, 20.0, 21.0]; 4],
            n_realizations: 20,
            source_bank: (0..5)
                .map(|i| SourceSiteRecord {
                    r: [f64::from(i), 2.0, 3.0],
                    u: [0.0, 0.0, 1.0],
                    e: 2.0e6,
                    time: 1.0e-7,
                    wgt: 0.5,
                    delayed_group: i,
                    surf_id: 0,
                    particle: 2112,
                })
                .collect(),
            tallies: vec![TallyResults {
                id: 7,
                name: String::new(),
                n_filter_bins: 3,
                n_score_bins: 1,
                sum: vec![1.0, 2.0, 3.0],
                sum_sq: vec![1.0, 4.0, 9.0],
                n_realizations: 20,
            }],
        }
    }

    /// Every field comes back from the file as written, the 64-bit seed
    /// included.
    #[test]
    fn a_statepoint_reads_back_as_written() {
        let p = tmp("statepoint.h5");
        write_statepoint(&p, &data()).unwrap();
        assert_eq!(read_statepoint(&p, &[7]).unwrap(), data());
    }

    /// **A tally with scores and zero realisations is refused.**
    ///
    /// A reader dividing by `n` produces an infinity; one that guesses `n`
    /// produces a plausible wrong mean. Neither is better than an error at
    /// write time.
    #[test]
    fn a_tally_with_scores_and_no_realisations_is_refused() {
        let mut d = data();
        d.tallies[0].n_realizations = 0;
        let err = write_statepoint(tmp("bad.h5"), &d).unwrap_err();
        assert!(format!("{err}").contains("zero realisations"), "{err}");

        // A tally that genuinely scored nothing is fine at n = 0.
        let mut d = data();
        d.tallies[0].n_realizations = 0;
        d.tallies[0].sum = vec![0.0; 3];
        assert!(write_statepoint(tmp("ok.h5"), &d).is_ok());
    }

    /// Mismatched moment arrays are refused.
    #[test]
    fn mismatched_moments_are_refused() {
        let mut d = data();
        d.tallies[0].sum_sq.pop();
        assert!(write_statepoint(tmp("bad2.h5"), &d).is_err());
    }

    /// A source file writes, and an empty one is refused — a run reading it
    /// would transport nothing and report zeros.
    #[test]
    fn a_source_writes_and_an_empty_one_is_refused() {
        let sites: Vec<[f64; 8]> = (0..4)
            .map(|i| [i as f64, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0e6, 0.25])
            .collect();
        let p = tmp("source.h5");
        write_source(&p, &sites).unwrap();
        assert!(std::fs::metadata(&p).unwrap().len() > 400);

        let err = write_source(tmp("empty.h5"), &[]).unwrap_err();
        assert!(format!("{err}").contains("empty source"), "{err}");
    }

    /// A summary writes.
    #[test]
    fn a_summary_writes() {
        let p = tmp("summary.h5");
        write_summary(
            &p,
            &[(1, "material"), (2, "void")],
            &["sphere", "x-plane"],
            &[SummaryMaterial {
                id: 1,
                name: "HEU".into(),
                temperature_k: 293.6,
                nuclides: vec![("U235".into(), 4.4994e-2), ("U238".into(), 2.4984e-3)],
            }],
        )
        .unwrap();
        assert!(std::fs::metadata(&p).unwrap().len() > 500);
    }
}
