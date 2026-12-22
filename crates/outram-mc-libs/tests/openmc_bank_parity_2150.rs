// SPDX-License-Identifier: AGPL-3.0-only
//! **The banks of a k batch against OpenMC v0.16.0, bit for bit** (gh:#2150).
//!
//! # Methodology
//!
//! Godiva (HEU-MET-FAST-001: bare sphere, r = 8.7407 cm, U-234/235/238 at
//! the ICSBEP densities, 293.6 K), seed 1, 200 particles, 3 batches
//! (1 inactive), 2 MeV source uniform in the bounding box and kept where
//! fissionable, ptables on, survival biasing off, one thread. Both codes use
//! the same data, NJOY2016's 293.6 K ACE for the three uraniums
//! (`reference-data/ace/reference-njoy/endf-b-viii.0/293.6K`): here through
//! [`Nuclide::from_ace`], in OpenMC through the `.h5` that
//! `openmc.data.IncidentNeutron.from_ace(..).export_to_hdf5` wrote from it.
//! `OPENMC_BANK_PARITY_LIB=<that directory>` reads the `.h5` here instead;
//! the assertions are the same.
//!
//! **Each batch starts from OpenMC's source sites**
//! (`replace_source_site`, maintainer direction 2026-12-22): a mismatch then
//! belongs to the batch where it shows.
//!
//! **Two references**, written by `openmc_inputs/dump_*.py`:
//!
//! - `*_petir_libm.txt`: OpenMC with its `cos`, `sin`, `exp`, `log`, `pow`
//!   answered by PETIR (`openmc_inputs/petir_libm_shim.rs`, `LD_PRELOAD`), so
//!   the maths library is held fixed. **Everything is asserted bit for bit.**
//! - the unsuffixed files: OpenMC as built, against glibc. The only allowed
//!   difference is the libm drift, asserted below 1e-12 relative.
//!
//! Compared, every field bit for bit (r, u, E, wgt, delayed group):
//!
//! - **(2)** batch 1's source sites;
//! - **(5, 7)** each batch's fission bank in OpenMC's sorted order, with each
//!   site's parent history and its order among that parent's sites;
//! - **(10, 11)** the source the comb makes for the next batch (batches 1
//!   and 2; this iteration does not comb after its last generation).
//!
//! # Results (2026-12-22, OpenMC 0.16.0 `617d35a`, x86_64 Linux, one thread)
//!
//! Against PETIR-libm OpenMC: every site of the source, the three fission
//! banks and both combed sources is bit-identical (200, 178, 200, 255, 200,
//! 189); `k_generation` is bit-identical for all 10 batches; the three batch-1
//! k estimators and all 16 batch-1 tally sums are bit-identical. Against glibc OpenMC the
//! worst relative difference is at round-off (1.1e-15 in the batch-1 banks,
//! 3.0e-13 by batch 3).
//!
//! **Not covered:** Jemima, HST-009 and LCT-008 banks; (n,xn) by MT=5; more
//! than one thread.

use njoy_outram_park_fork::acer::read;
use njoy_outram_park_fork::reference_data::ace_reference_file_or_skip;
use outram_mc_libs::geometry::cell::{Cell, HalfSpaceSense, RegionToken};
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::{BoundaryType, Sphere, SurfaceKind, ZCylinder, ZPlane};
use outram_mc_libs::geometry::universe::Universe;
use outram_mc_libs::material::material::{Material, NuclideComponent};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::compute::ComputeType;
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::state_point::StatePoint;
use outram_mc_libs::physics::transport_csg::{BankedSite, CsgPowerIteration, ExtraScoring, SourceBox};
use outram_mc_libs::tally::filter::{EnergyFilter, FilterKind};
use outram_mc_libs::tally::tally::{ScoreType, Tally};
use std::path::PathBuf;

const R_CM: f64 = 8.7407;
const TEMP_K: f64 = 293.6;
const NUCLIDES: [(&str, f64); 3] = [("U234", 4.9184e-4), ("U235", 4.4994e-2), ("U238", 2.4984e-3)];

/// The atom density OpenMC computes from the deck: `set_density("atom/b-cm",
/// sum)` with each nuclide given in `ao`, normalised as `sum * (ao / sum(ao))`
/// (`openmc/material.py`, the lever 2 of `openmc_tracks_bit_identity_linux.rs`).
fn openmc_density(ao: f64) -> f64 {
    let sum = NUCLIDES[0].1 + NUCLIDES[1].1 + NUCLIDES[2].1;
    sum * (ao / sum)
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / a.abs().max(b.abs()).max(1.0e-30)
}

fn worst_rel(a: &BankedSite, b: &BankedSite) -> f64 {
    [
        rel(a.r.x, b.r.x), rel(a.r.y, b.r.y), rel(a.r.z, b.r.z),
        rel(a.u.u, b.u.u), rel(a.u.v, b.u.v), rel(a.u.w, b.u.w),
        rel(a.e, b.e), rel(a.wgt, b.wgt),
    ]
    .into_iter()
    .fold(0.0, f64::max)
}

/// One reference line: bank, batch, the site, OpenMC's raw ids.
struct RefSite {
    bank: String,
    batch: usize,
    site: BankedSite,
}

fn f(hex: &str) -> f64 {
    match u64::from_str_radix(hex, 16) {
        Ok(b) => f64::from_bits(b),
        Err(e) => panic!("bad bit pattern {hex}: {e}"),
    }
}

fn int(s: &str) -> i64 {
    match s.parse::<i64>() {
        Ok(v) => v,
        Err(e) => panic!("bad integer {s}: {e}"),
    }
}

/// A reference file of `openmc_bank_parity/`.
fn reference_text(file: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/openmc_bank_parity")
        .join(file);
    match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) => panic!("{}: {e}", p.display()),
    }
}

fn reference(file: &str) -> Vec<RefSite> {
    let text = reference_text(file);
    let mut out = Vec::new();
    for l in text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let w: Vec<&str> = l.split_whitespace().collect();
        assert_eq!(w.len(), 14, "line {l}");
        out.push(RefSite {
            bank: w[0].to_string(),
            batch: int(w[1]) as usize,
            site: BankedSite {
                r: Position::new(f(w[3]), f(w[4]), f(w[5])),
                u: outram_mc_libs::geometry::position::Direction::new(f(w[6]), f(w[7]), f(w[8])),
                e: f(w[9]),
                wgt: f(w[10]),
                delayed_group: int(w[11]) as i32,
                parent_id: int(w[12]),
                progeny_id: int(w[13]),
            },
        });
    }
    out
}

fn load(name: &str) -> Option<Nuclide> {
    if let Some(dir) = std::env::var_os("OPENMC_BANK_PARITY_LIB") {
        let p = PathBuf::from(dir).join(format!("{name}.h5"));
        let read = match njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide_selected(&p, Some("294K"), &[]) {
            Ok(r) => r,
            Err(e) => panic!("{}: {e}", p.display()),
        };
        return match Nuclide::from_hdf5(&read, name) {
            Ok(n) => Some(n),
            Err(e) => panic!("{name}: {e}"),
        };
    }
    let path = ace_reference_file_or_skip(
        &format!("reference-njoy/endf-b-viii.0/293.6K/{name}.ace.gz"),
        &format!("bank parity/{name}"),
    )?;
    let raw = match read::read(&path) {
        Ok(r) => r,
        Err(e) => panic!("{}: {e}", path.display()),
    };
    match Nuclide::from_ace(&raw, name) {
        Ok(n) => Some(n),
        Err(e) => panic!("{name}: {e}"),
    }
}

/// The fields OpenMC and this crate both define for every site.
fn same_site(a: &BankedSite, b: &BankedSite) -> bool {
    a.r.x.to_bits() == b.r.x.to_bits()
        && a.r.y.to_bits() == b.r.y.to_bits()
        && a.r.z.to_bits() == b.r.z.to_bits()
        && a.u.u.to_bits() == b.u.u.to_bits()
        && a.u.v.to_bits() == b.u.v.to_bits()
        && a.u.w.to_bits() == b.u.w.to_bits()
        && a.e.to_bits() == b.e.to_bits()
        && a.wgt.to_bits() == b.wgt.to_bits()
        && a.delayed_group == b.delayed_group
}

/// OpenMC's progeny ids as their order within each parent (they count the
/// particle's own secondaries too, so they can skip numbers).
fn progeny_ranks(bank: &[BankedSite]) -> Vec<i64> {
    let mut out = Vec::with_capacity(bank.len());
    let mut k = 0_i64;
    for (i, s) in bank.iter().enumerate() {
        if i > 0 && bank[i - 1].parent_id == s.parent_id {
            k += 1;
        } else {
            k = 0;
        }
        out.push(k);
    }
    out
}

/// How one of our banks compares with OpenMC's.
#[derive(Debug)]
struct BankMatch {
    ours: usize,
    theirs: usize,
    /// Sites equal in every field, bit for bit.
    identical: usize,
    /// Worst relative difference over r, u, E, wgt (same-length banks only).
    worst_rel: f64,
    /// Every site has OpenMC's parent and order within its parent, and the
    /// same delayed group.
    ids_match: bool,
}

fn compare(label: &str, ours: &[BankedSite], theirs: &[BankedSite], ids: bool) -> BankMatch {
    let ranks = progeny_ranks(theirs);
    let n = ours.len().min(theirs.len());
    let mut m = BankMatch { ours: ours.len(), theirs: theirs.len(), identical: 0, worst_rel: 0.0, ids_match: ours.len() == theirs.len() };
    for i in 0..n {
        let id_ok = ours[i].delayed_group == theirs[i].delayed_group
            && (!ids || (ours[i].parent_id == theirs[i].parent_id && ours[i].progeny_id == ranks[i]));
        m.ids_match &= id_ok;
        if id_ok && same_site(&ours[i], &theirs[i]) {
            m.identical += 1;
        }
        m.worst_rel = m.worst_rel.max(worst_rel(&ours[i], &theirs[i]));
    }
    println!("{label}: {m:?}");
    m
}

fn nuclides_or_skip() -> Option<Vec<Nuclide>> {
    let mut nuclides = Vec::new();
    for (n, _) in NUCLIDES {
        nuclides.push(load(n)?);
    }
    Some(nuclides)
}

/// The Godiva deck of `dump_banks.py`: geometry, material and settings.
fn godiva(n_inactive: usize, n_active: usize) -> (Geometry, Vec<Material>, KeffSettings) {
    let materials = vec![Material {
        id: 1,
        name: "Godiva HEU".to_string(),
        temperature_kelvin: TEMP_K,
        components: NUCLIDES
            .iter()
            .enumerate()
            .map(|(i, (_, d))| NuclideComponent { nuclide_idx: i, atom_density: openmc_density(*d) })
            .collect(),
    }];
    let geom = Geometry {
        surfaces: vec![SurfaceKind::Sphere(Sphere { x0: 0.0, y0: 0.0, z0: 0.0, r: R_CM, bc: BoundaryType::Vacuum })],
        cells: vec![Cell::material(
            1,
            vec![RegionToken::HalfSpace { surface_idx: 0, sense: HalfSpaceSense::Inside }],
            0,
            TEMP_K,
        )],
        universes: vec![Universe { id: 0, cell_indices: vec![0] }],
        lattices: vec![],
        root_universe: 0,
    };
    let settings = KeffSettings {
        n_particles: 200,
        n_inactive,
        n_active,
        temperature_k: TEMP_K,
        seed: 1,
        compute: ComputeType::CpuSingleThread,
        ..KeffSettings::default()
    };
    (geom, materials, settings)
}

/// **The source, the fission banks of batches 1 to 3 and the combed sources
/// are OpenMC's, bit for bit** (gh:#2150). Method and results in the module
/// documentation.
///
/// History: ~~160 sites against 178 on the ACE route~~ (`from_ace` took ESZ's
/// total and no prompt-fission angle table; it follows OpenMC since
/// 2026-12-22); ~~batch 3 one site differing by 3.0e-13~~ (the MT=4 and
/// level competition terms in the unresolved range, 2026-12-22); ~~the
/// absorption estimator off by 2.7e-15~~ (the redundant (n,p)/(n,a) lumps
/// summed where OpenMC sums the levels, 2026-12-22).
#[test]
fn godiva_banks_match_openmc_through_batch_1() {
    let Some(nuclides) = nuclides_or_skip() else {
        return; // reference-data/ace not fetched: skipped, printed
    };
    let (geom, materials, settings) = godiva(1, 2);
    let source = SourceBox { lower: Position::new(-R_CM, -R_CM, -R_CM), upper: Position::new(R_CM, R_CM, R_CM) };
    let mut it = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings).with_bank_capture();

    let petir = reference("openmc_banks_petir_libm.txt");
    let glibc = reference("openmc_banks.txt");
    let pick = |r: &[RefSite], name: &str, batch: usize| -> Vec<BankedSite> {
        r.iter().filter(|s| s.bank == name && s.batch == batch).map(|s| s.site).collect()
    };
    // Ours against both references: bit for bit, and within round-off.
    let check = |label: &str, ours: &[BankedSite], name: &str, batch: usize, ids: bool| {
        let m = compare(label, ours, &pick(&petir, name, batch), ids);
        assert!(m.ids_match && m.ours > 0 && m.identical == m.theirs, "{label}: {m:?}");
        let g = compare(&format!("{label}, glibc"), ours, &pick(&glibc, name, batch), ids);
        assert!(g.ids_match && g.worst_rel <= 1.0e-12, "{label}, glibc: {g:?}");
    };
    check("(2) source before batch 1", &it.source_sites(), "source", 0, false);
    for b in 1..=3 {
        // Each batch starts from OpenMC's sites, so no difference carries
        // from one batch into the next (AGENTS.md, gh:#2150).
        if b > 1 {
            for (i, s) in pick(&petir, "next", b - 1).iter().enumerate() {
                assert!(it.replace_source_site(i, s.r, s.u, s.e), "batch {b}: site {i} past the source");
            }
        }
        match it.step(&geom, &materials, &nuclides) {
            Some(r) => println!("batch {b}: k_gen {:.17e}, bank {}", r.k, r.bank_size),
            None => panic!("batch {b} did not run"),
        }
        check(&format!("(5, 7) fission bank, batch {b}"), it.fission_bank(), "fission", b, true);
        if b < 3 {
            check(&format!("(10, 11) source after batch {b}"), &it.source_sites(), "next", b, false);
        }
    }
    // Capturing draws no random number: the same run without it gives the
    // same k, bit for bit.
    let mut plain = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings);
    let mut captured = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings).with_bank_capture();
    for _ in 0..3 {
        let (a, b) = match (plain.step(&geom, &materials, &nuclides), captured.step(&geom, &materials, &nuclides)) {
            (Some(a), Some(b)) => (a, b),
            _ => panic!("a generation did not run"),
        };
        assert_eq!(a.k.to_bits(), b.k.to_bits(), "bank capture moved k");
    }
    assert!(plain.fission_bank().is_empty(), "no capture asked, none kept");
}

/// One line of `openmc_batch1.txt`'s named values, as bits.
fn batch1_reference() -> Vec<(String, Vec<String>)> {
    reference_text("openmc_batch1_petir_libm.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let mut w = l.split_whitespace().map(str::to_string);
            let name = w.next().unwrap_or_default();
            (name, w.collect())
        })
        .collect()
}

/// Ours against OpenMC's value: (bit-identical, relative difference).
fn pair(ours: f64, theirs: f64) -> (bool, f64) {
    (ours.to_bits() == theirs.to_bits(), rel(ours, theirs))
}

/// **Batch-1 k estimators, tally sums and state point against OpenMC**
/// (gh:#2151, items 8, 12 and 13). Same Godiva deck as above, one batch,
/// not inactive in OpenMC (`dump_batch1.py`), so batch 1 is accumulated
/// there; here the same batch is stepped with an [`ExtraScoring`] carrying
/// OpenMC's three k estimators and the same energy tally. Reference:
/// `openmc_batch1_petir_libm.txt` (PETIR's maths on both sides).
///
/// # Method
///
/// - (8) OpenMC's global tallies after batch 1 hold each estimator's batch
///   sum divided by the source weight, 200 (`accumulate_tallies`), so ours
///   are [`ExtraScoring::take_k_estimators`] divided by 200.0.
/// - (12) OpenMC's `sum` / `sum_sq` of the tally after one batch are
///   `v/200` and `(v/200)^2` of the batch value `v`; ours are
///   [`ExtraScoring::batch`] divided by 200.0, squared for `sum_sq`.
/// - (13) OpenMC's `statepoint.1.h5`: `k_generation[0]` is the batch's
///   track-length k; its tallies are read back. Ours is a
///   [`StatePoint`] filled from the run; the HDF5 bytes are not compared.
///
/// # Results (2026-12-22, OpenMC 0.16.0 `617d35a`, x86_64 Linux, one thread)
///
/// All three estimators, `k_generation`, all 200 state-point source sites and
/// all 16 tally sum / sum_sq values bit-identical. ~~12 of 16~~ (the test
/// divided by 200 where OpenMC multiplies by `1.0 / 200`).
#[test]
fn godiva_batch1_estimators_tallies_statepoint_match_openmc() {
    let Some(nuclides) = nuclides_or_skip() else {
        return;
    };
    // Two active batches so the iteration combs after batch 1 (the last
    // batch keeps its source); only batch 1 is stepped.
    let (geom, materials, settings) = godiva(0, 2);
    let source = SourceBox { lower: Position::new(-R_CM, -R_CM, -R_CM), upper: Position::new(R_CM, R_CM, R_CM) };
    let edges = vec![1e-5, 1e5, 1e6, 1e7, 2e7];
    let mut extra = ExtraScoring::new().with_k_estimators();
    let t = extra.add_tally(Tally {
        id: 1,
        name: "spectrum".to_string(),
        filters: vec![FilterKind::Energy(EnergyFilter { bins: edges })],
        scores: vec![ScoreType::Flux, ScoreType::NuFission],
        bins: Vec::new(),
        derivative: None,
    });
    let mut it = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings).with_bank_capture();
    let report = match it.step_scored(&geom, &materials, &nuclides, &mut extra) {
        Some((r, _)) => r,
        None => panic!("batch 1 did not run"),
    };
    // Scoring draws no random number: k as without it.
    let mut plain = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings);
    match plain.step(&geom, &materials, &nuclides) {
        Some(p) => assert_eq!(p.k.to_bits(), report.k.to_bits(), "k estimators moved k"),
        None => panic!("batch 1 did not run"),
    }
    let tw = settings.n_particles as f64;
    let k = match extra.take_k_estimators() {
        Some(k) => k,
        None => panic!("k estimators were asked for"),
    };
    let ours_k = [k.collision / tw, k.absorption / tw, k.tracklength / tw];
    // OpenMC multiplies by `norm = 1.0 / (particles * gen_per_batch)`
    // (`Tally::accumulate`, `src/tallies/tally.cpp`); `v / tw` rounds 1 ulp
    // differently for some `v`.
    let norm = 1.0 / tw;
    let batch: Vec<f64> = extra.batch(t).iter().map(|v| v * norm).collect();
    // (13) our state point after batch 1.
    let sp = StatePoint {
        generations_done: 1,
        n_inactive: 0,
        n_particles: settings.n_particles,
        rng_master_seed: settings.seed,
        k_by_generation: vec![ours_k[2]],
        source_bank: it
            .source_sites()
            .iter()
            .map(|s| [s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.e])
            .collect(),
        tallies: vec![extra.tally(t).clone()],
    };
    println!("ours  k collision {:.17e} absorption {:.17e} tracklength {:.17e}", ours_k[0], ours_k[1], ours_k[2]);

    let reference = batch1_reference();
    let mut k_match = Vec::new();
    for (name, v) in &reference {
        if name == "global" && v[1] == "1" && v[0] != "3" {
            let i = int(&v[0]) as usize;
            k_match.push(pair(ours_k[i], f(&v[2])));
        }
    }
    let mut tally_match = Vec::new();
    let mut sp_tally_same = true;
    for (name, v) in &reference {
        if name == "tally" {
            let i = int(&v[0]) as usize * 2 + int(&v[1]) as usize;
            tally_match.push(pair(batch[i], f(&v[2])));
            tally_match.push(pair(batch[i] * batch[i], f(&v[3])));
        }
        if name == "sp_tally" {
            let tally_line = reference.iter().find(|(n, w)| n == "tally" && w[0] == v[0] && w[1] == v[1]);
            sp_tally_same &= tally_line.is_some_and(|(_, w)| w[2] == v[2] && w[3] == v[3]);
        }
    }
    let k_gen = reference.iter().find(|(n, _)| n == "k_generation").map(|(_, v)| f(&v[1]));
    let sp_src: Vec<[f64; 7]> = reference
        .iter()
        .filter(|(n, _)| n == "sp_source")
        .map(|(_, v)| [f(&v[1]), f(&v[2]), f(&v[3]), f(&v[4]), f(&v[5]), f(&v[6]), f(&v[7])])
        .collect();
    let src_identical = sp
        .source_bank
        .iter()
        .zip(&sp_src)
        .filter(|(a, b)| a.iter().zip(b.iter()).all(|(x, y)| x.to_bits() == y.to_bits()))
        .count();
    let src_worst = sp
        .source_bank
        .iter()
        .zip(&sp_src)
        .flat_map(|(a, b)| a.iter().zip(b.iter()).map(|(x, y)| rel(*x, *y)).collect::<Vec<_>>())
        .fold(0.0_f64, f64::max);
    let kg = match k_gen {
        Some(kg) => pair(sp.k_by_generation[0], kg),
        None => panic!("no k_generation in the reference"),
    };
    println!("(8) k estimators [collision, absorption, tracklength]: {k_match:?}");
    println!("(12) tally sum/sum_sq: {tally_match:?}");
    println!("(13) k_generation {kg:?}; source {src_identical}/{} identical, worst {src_worst:.2e}; \
              statepoint tallies equal the in-memory ones: {sp_tally_same}", sp_src.len());
    let k_ident = k_match.iter().filter(|m| m.0).count();
    let k_worst = k_match.iter().map(|m| m.1).fold(0.0_f64, f64::max);
    let t_ident = tally_match.iter().filter(|m| m.0).count();
    let t_worst = tally_match.iter().map(|m| m.1).fold(0.0_f64, f64::max);
    assert_eq!(k_match.len(), 3);
    assert_eq!(tally_match.len(), 16);
    assert!(sp_tally_same, "OpenMC's statepoint tallies differ from its in-memory ones");
    assert_eq!(sp_src.len(), sp.source_bank.len());
    println!("PINS k {k_ident}/3 worst {k_worst:.2e}; tally {t_ident}/16 worst {t_worst:.2e}; src {src_identical}");
    assert_eq!(k_ident, 3, "{k_match:?}");
    assert!(kg.0, "k_generation {kg:?}");
    assert_eq!(src_identical, sp_src.len());
    assert_eq!(t_ident, 16, "{tally_match:?}");
}

/// **Every batch's `k` and OpenMC's combined estimate over 10 batches**
/// (gh:#2150). `dump_combined.py`: the Godiva deck above, 200 particles,
/// 2 inactive + 8 active; reference `openmc_combined_petir_libm.txt`. Ours
/// through [`CsgPowerIteration::step`] and
/// [`CsgPowerIteration::k_combined`], which ports `openmc_get_keff` operation
/// for operation.
///
/// # Results (2026-12-22, OpenMC 0.16.0 `617d35a`, x86_64 Linux, one thread)
///
/// All 10 `k_generation` values and the combined k bit-identical. Against
/// glibc OpenMC: ulps `[0, 1, 0, 3, 1, 2, 3, 0, 2, 0]`, worst 6.2e-16. Two
/// port defects were found by this case on 2026-12-20 (README).
#[test]
fn godiva_k_generation_and_combined_k_match_openmc_over_10_batches() {
    let Some(nuclides) = nuclides_or_skip() else {
        return;
    };
    let (geom, materials, settings) = godiva(2, 8);
    let source = SourceBox { lower: Position::new(-R_CM, -R_CM, -R_CM), upper: Position::new(R_CM, R_CM, R_CM) };
    let mut it = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings);
    let mut ours = Vec::new();
    while let Some(r) = it.step(&geom, &materials, &nuclides) {
        ours.push(r.k);
    }
    let combined = match it.k_combined() {
        Some(c) => c,
        None => panic!("a surface-tracked run combines its estimators"),
    };
    let text = reference_text("openmc_combined_petir_libm.txt");
    let mut theirs = Vec::new();
    let mut theirs_c = (0.0, 0.0);
    for l in text.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        match w.first() {
            Some(&"k_generation") => theirs.push(f(w[2])),
            Some(&"combined") => theirs_c = (f(w[1]), f(w[2])),
            _ => {}
        }
    }
    let ulps: Vec<i64> = ours.iter().zip(&theirs).map(|(a, b)| a.to_bits() as i64 - b.to_bits() as i64).collect();
    let worst = ours.iter().zip(&theirs).map(|(a, b)| rel(*a, *b)).fold(0.0_f64, f64::max);
    println!("k_generation ulps (ours - OpenMC): {ulps:?}, worst rel {worst:.2e}");
    println!(
        "combined ours {:.17e} +- {:.17e}\n combined OpenMC {:.17e} +- {:.17e}; rel {:.2e} / {:.2e}",
        combined.0, combined.1, theirs_c.0, theirs_c.1, rel(combined.0, theirs_c.0), rel(combined.1, theirs_c.1)
    );
    assert_eq!((ours.len(), theirs.len()), (10, 10));
    assert_eq!(ulps, vec![0; 10], "k_generation differs from OpenMC's");
    assert_eq!(combined.0.to_bits(), theirs_c.0.to_bits(), "combined k");
    assert!(rel(combined.1, theirs_c.1) <= 1.0e-12, "combined sigma");
}

/// Jemima (IEU-MET-FAST-002), the deck of `openmc_inputs/dump_banks_jemima.py`:
/// an oralloy cylinder in a natural-uranium reflector, four cells. Surfaces and
/// half-spaces are in the deck's order.
fn jemima() -> (Geometry, Vec<Material>, KeffSettings, SourceBox) {
    let material = |id, name: &str, ao: [f64; 3]| {
        let sum = ao[0] + ao[1] + ao[2];
        Material {
            id,
            name: name.to_string(),
            temperature_kelvin: TEMP_K,
            components: ao
                .iter()
                .enumerate()
                .map(|(i, a)| NuclideComponent { nuclide_idx: i, atom_density: sum * (a / sum) })
                .collect(),
        }
    };
    let materials = vec![
        material(1, "oralloy core", [8.4430e-05, 7.7777e-03, 3.9671e-02]),
        material(2, "natural uranium reflector", [2.6433e-06, 3.4603e-04, 4.7711e-02]),
    ];
    let (vac, pass) = (BoundaryType::Vacuum, BoundaryType::Transmissive);
    let plane = |z0, bc| SurfaceKind::ZPlane(ZPlane { z0, bc });
    let cylinder = |r, bc| SurfaceKind::ZCylinder(ZCylinder { x0: 0.0, y0: 0.0, r, bc });
    let surfaces = vec![
        plane(0.0, vac),
        plane(7.62, pass),
        plane(39.571, pass),
        plane(47.0894, vac),
        cylinder(19.05, pass),
        cylinder(26.6446, vac),
    ];
    let above = |i| RegionToken::HalfSpace { surface_idx: i, sense: HalfSpaceSense::Outside };
    let below = |i| RegionToken::HalfSpace { surface_idx: i, sense: HalfSpaceSense::Inside };
    let and = |tokens: Vec<RegionToken>| {
        let mut out = Vec::new();
        for (n, t) in tokens.into_iter().enumerate() {
            out.push(t);
            if n > 0 {
                out.push(RegionToken::Intersection);
            }
        }
        out
    };
    let cells = vec![
        Cell::material(1, and(vec![above(0), below(1), below(5)]), 1, TEMP_K),
        Cell::material(2, and(vec![above(1), below(2), below(4)]), 0, TEMP_K),
        Cell::material(3, and(vec![above(1), below(2), above(4), below(5)]), 1, TEMP_K),
        Cell::material(4, and(vec![above(2), below(3), below(5)]), 1, TEMP_K),
    ];
    let geom = Geometry {
        surfaces,
        cells,
        universes: vec![Universe { id: 0, cell_indices: vec![0, 1, 2, 3] }],
        lattices: vec![],
        root_universe: 0,
    };
    let (_, _, settings) = godiva(1, 2);
    let source = SourceBox { lower: Position::new(-19.05, -19.05, 7.62), upper: Position::new(19.05, 19.05, 39.571) };
    (geom, materials, settings, source)
}

/// **Jemima's source, fission banks of batches 1 to 3 and combed sources are
/// OpenMC's, bit for bit** (gh:#2150), each batch restarted from OpenMC's
/// sites. Same method and data as the Godiva case; the geometry has planes,
/// cylinders, two materials and crossings between cells.
///
/// # Results (2026-12-22, OpenMC 0.16.0 `617d35a`, PETIR maths, one thread)
///
/// Every site bit-identical (fission banks 229, 219, 208).
#[test]
fn jemima_banks_match_openmc_batch_by_batch() {
    let Some(nuclides) = nuclides_or_skip() else {
        return;
    };
    let (geom, materials, settings, source) = jemima();
    let mut it = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings).with_bank_capture();
    let petir = reference("openmc_banks_jemima_petir_libm.txt");
    let pick = |name: &str, batch: usize| -> Vec<BankedSite> {
        petir.iter().filter(|s| s.bank == name && s.batch == batch).map(|s| s.site).collect()
    };
    let check = |label: &str, ours: &[BankedSite], theirs: &[BankedSite], ids: bool| {
        let m = compare(label, ours, theirs, ids);
        assert!(m.ids_match && m.ours > 0 && m.ours == m.theirs && m.identical == m.theirs, "{label}: {m:?}");
    };
    check("source before batch 1", &it.source_sites(), &pick("source", 0), false);
    for b in 1..=3 {
        if b > 1 {
            for (i, s) in pick("next", b - 1).iter().enumerate() {
                assert!(it.replace_source_site(i, s.r, s.u, s.e), "batch {b}: site {i} past the source");
            }
        }
        match it.step(&geom, &materials, &nuclides) {
            Some(r) => println!("batch {b}: k_gen {:.17e}, bank {}", r.k, r.bank_size),
            None => panic!("batch {b} did not run"),
        }
        check(&format!("fission bank, batch {b}"), it.fission_bank(), &pick("fission", b), true);
        if b < 3 {
            check(&format!("source after batch {b}"), &it.source_sites(), &pick("next", b), false);
        }
    }
}

/// The nuclide from the ACE table the tutorial library holds
/// (`examples/common/lct008_ace_library.sh`: RECONR, BROADR, HEATR, PURR
/// 20/64/10000, ACER), written to `dir` for OpenMC to read, and read back.
fn lct008_nuclide(name: &str, tape_file: &str, dir: &std::path::Path) -> Nuclide {
    use njoy_outram_park_fork::endf::tape::Tape;
    use njoy_outram_park_fork::process::{self, CrossSectionSettings};
    use njoy_outram_park_fork::units::Temperature;
    use uom::si::thermodynamic_temperature::kelvin;
    let fail = |what: &str, e: &dyn std::fmt::Debug| -> ! { panic!("{name}: {what}: {e:?}") };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference-data/endf").join(tape_file);
    let tape = match Tape::read_file(&path) {
        Ok(t) => t,
        Err(e) => fail("tape", &e),
    };
    let settings = CrossSectionSettings::default()
        .with_reconr_tolerance(1.0e-3)
        .with_purr(20, 64, 10_000);
    let recon0 = match process::reconstruct(&tape, &settings) {
        Ok(r) => r,
        Err(e) => fail("RECONR", &e),
    };
    let hot = Temperature::new::<kelvin>(TEMP_K);
    let ace = match process::cross_sections_at(&recon0, hot, &settings).and_then(|x| x.to_ace()) {
        Ok(a) => a,
        Err(e) => fail("ACER", &e),
    };
    let out = dir.join(format!("{name}.ace"));
    if let Err(e) = ace.write_type1(&out) {
        fail("write", &e);
    }
    let raw = match read::read(&out) {
        Ok(r) => r,
        Err(e) => fail("read", &e),
    };
    match Nuclide::from_ace(&raw, name) {
        Ok(n) => n,
        Err(e) => fail("from_ace", &e),
    }
}

/// **LEU-COMP-THERM-008 case 1, all 35 nuclides: the banks of each batch
/// against OpenMC's** (gh:#2150), each batch restarted from OpenMC's sites.
///
/// ~~Run on the 11-nuclide tier.~~ **CHANGED 2026-12-22** (maintainer:
/// "Deprecate the 11 nuclide test, delete it, only run the full 35 nuclide
/// model"): the deck's `materials.xml` as committed, nothing dropped.
///
/// # Methodology
///
/// Both codes run the benchmark's `geometry.xml` and `materials.xml` on the
/// same data: the ACE files this workspace writes (ENDF/B-VIII.0, 293.6 K,
/// with PURR's probability tables) and NJOY2016's HinH2O table at 283.6 K. URR
/// is therefore on in both; DBRC is not compared. OpenMC through
/// `openmc_inputs/dump_banks_lct008.py` with PETIR's maths; 200 particles,
/// 3 batches, seed 1. Pass: every site bit-identical. `OUTRAM_KEEP_ACE_DIR`
/// keeps the ACE files there for the OpenMC script.
/// # Results (2026-12-22): every site bit-identical
///
/// Banks of 237, 221 and 196 sites, and the source after batches 1 and 2.
/// Two causes of difference were fixed to get there: the port re-located each
/// particle from the root instead of carrying each level's coordinates, and
/// interpolated the thermal cross section in another order.
#[test]
#[cfg_attr(not(feature = "long-tests"), ignore = "processes 35 nuclides from ENDF (~2 min)")]
fn lct008_banks_match_openmc_batch_by_batch() {
    use outram_mc_libs::material::thermal::ThermalScattering;
    use outram_mc_libs::vv::lct008 as lct;
    let Some(h2o) = ace_reference_file_or_skip(
        "reference-njoy/endf-b-viii.0/thermal/HinH2O_283.6K_64b_iwt2.ace.gz",
        "bank parity/LCT-008",
    ) else {
        return;
    };
    let sab = match read::read(&h2o).and_then(|raw| ThermalScattering::from_ace(&raw, "c_H_in_H2O")) {
        Ok(t) => t,
        Err(e) => panic!("H(H2O): {e}"),
    };
    let spec = lct::parse_materials(lct::MATERIALS_XML_CASE1);
    // OpenMC's `data::nuclides` order: first appearance in `materials.xml`.
    let mut names: Vec<String> = Vec::new();
    for m in &spec {
        for (n, _) in &m.nuclides {
            if !names.contains(n) {
                names.push(n.clone());
            }
        }
    }
    assert_eq!(names.len(), 35, "{names:?}");
    let keep = std::env::var_os("OUTRAM_KEEP_ACE_DIR").map(PathBuf::from);
    let dir = keep
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join(format!("bank_parity_lct008_{}", std::process::id())));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        panic!("{}: {e}", dir.display());
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let built: Vec<std::sync::OnceLock<Nuclide>> = names.iter().map(|_| std::sync::OnceLock::new()).collect();
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(name) = names.get(i) else { break };
                let Some((_, tape)) = lct::TAPES.iter().find(|(n, _)| n == name) else {
                    panic!("{name}: no tape");
                };
                let _ = built[i].set(lct008_nuclide(name, tape, &dir));
            });
        }
    });
    let nuclides: Vec<Nuclide> = built.into_iter().filter_map(|c| c.into_inner()).collect();
    assert_eq!(nuclides.len(), 35);
    if keep.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    let slots: std::collections::BTreeMap<String, usize> =
        names.iter().enumerate().map(|(i, n)| (n.clone(), i)).collect();
    let (mut materials, _) = lct::build_materials(&spec, &slots, &Default::default(), false);
    for m in &mut materials {
        // OpenMC, `units="sum"`: density = sum of ao, then (ao / sum) * sum.
        let sum = m.components.iter().fold(0.0, |a, c| a + c.atom_density);
        for c in &mut m.components {
            c.atom_density = c.atom_density / sum * sum;
        }
    }
    let (geom, _) = lct::build_geometry_and_model(lct::Case::One, &materials, true);
    let (materials, nuclides) = lct::assign_spec_sab(&spec, &materials, &nuclides, &slots, Some(&sab));
    let (_, _, settings) = godiva(1, 2);
    let source = SourceBox {
        lower: Position::new(-12.2682, -12.2682, -50.0),
        upper: Position::new(12.2682, 12.2682, 50.0),
    };
    let mut it = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings).with_bank_capture();
    let petir = reference("openmc_banks_lct008_petir_libm.txt");
    let pick = |name: &str, batch: usize| -> Vec<BankedSite> {
        petir.iter().filter(|s| s.bank == name && s.batch == batch).map(|s| s.site).collect()
    };
    // Every bank is checked before failing, so the report names the first
    // that differs and how far the later ones are off.
    let mut bad = Vec::new();
    let mut check = |label: &str, ours: &[BankedSite], theirs: &[BankedSite], ids: bool| {
        let m = compare(label, ours, theirs, ids);
        if !(m.ids_match && m.ours > 0 && m.ours == m.theirs && m.identical == m.theirs) {
            bad.push(format!("{label}: {m:?}"));
        }
    };
    check("source before batch 1", &it.source_sites(), &pick("source", 0), false);
    for b in 1..=3 {
        if b > 1 {
            for (i, s) in pick("next", b - 1).iter().enumerate() {
                assert!(it.replace_source_site(i, s.r, s.u, s.e), "batch {b}: site {i} past the source");
            }
        }
        match it.step(&geom, &materials, &nuclides) {
            Some(r) => println!("batch {b}: k_gen {:.17e}, bank {}", r.k, r.bank_size),
            None => panic!("batch {b} did not run"),
        }
        check(&format!("fission bank, batch {b}"), it.fission_bank(), &pick("fission", b), true);
        if b < 3 {
            check(&format!("source after batch {b}"), &it.source_sites(), &pick("next", b), false);
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
