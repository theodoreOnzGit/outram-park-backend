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
    parse_reference(&reference_text(file))
}

fn parse_reference(text: &str) -> Vec<RefSite> {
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

/// A longer comparison than the committed references hold (gh:#2150). With
/// `OPENMC_FREERUN="particles,batches,inactive,<OpenMC bank file>"` set, a
/// parity test runs its deck freely (no restart from OpenMC's sites) and
/// requires every fission site of every batch to be OpenMC's, bit for bit.
/// The bank file is written by the `openmc_inputs/dump_banks*.py` scripts.
/// Returns whether it did.
fn free_run(geom: &Geometry, materials: &[Material], nuclides: &[Nuclide], source: SourceBox, settings: &KeffSettings) -> bool {
    let Ok(spec) = std::env::var("OPENMC_FREERUN") else {
        return false;
    };
    let w: Vec<&str> = spec.splitn(4, ',').collect();
    assert_eq!(w.len(), 4, "OPENMC_FREERUN=particles,batches,inactive,file");
    let mut settings = settings.clone();
    settings.n_particles = int(w[0]) as usize;
    settings.n_inactive = int(w[2]) as usize;
    settings.n_active = int(w[1]) as usize - settings.n_inactive;
    let text = match std::fs::read_to_string(w[3]) {
        Ok(t) => t,
        Err(e) => panic!("{}: {e}", w[3]),
    };
    let theirs = parse_reference(&text);
    let mut it = CsgPowerIteration::new(geom, materials, nuclides, source, &settings).with_bank_capture();
    for b in 1..=int(w[1]) as usize {
        let k = match it.step(geom, materials, nuclides) {
            Some(r) => r.k,
            None => panic!("batch {b} did not run"),
        };
        let t: Vec<BankedSite> = theirs.iter().filter(|s| s.bank == "fission" && s.batch == b).map(|s| s.site).collect();
        let m = compare(&format!("free run, batch {b}, k_gen {k:.5}"), it.fission_bank(), &t, true);
        assert!(m.ids_match && m.ours == m.theirs && m.identical == m.theirs && m.ours > 0, "batch {b}: {m:?}");
    }
    true
}

/// Timing of the same deck against OpenMC (gh:#2154). With
/// `OPENMC_TIMING="particles,batches,inactive,threads"` set, a parity test
/// times a plain k run of its deck (data already loaded) and stops; the
/// matching OpenMC run is the deck of `openmc_inputs/` with the same numbers.
/// Returns whether it did.
fn timed(geom: &Geometry, materials: &[Material], nuclides: &[Nuclide], source: SourceBox, settings: &KeffSettings) -> bool {
    if free_run(geom, materials, nuclides, source, settings) {
        return true;
    }
    let Ok(specs) = std::env::var("OPENMC_TIMING") else {
        return false;
    };
    for spec in specs.split(';') {
        let n: Vec<usize> = spec.split(',').map(|w| int(w) as usize).collect();
        assert_eq!(n.len(), 4, "OPENMC_TIMING=particles,batches,inactive,threads[;...]");
        let mut settings = settings.clone();
        settings.n_particles = n[0];
        settings.n_inactive = n[2];
        settings.n_active = n[1] - n[2];
        settings.compute = match n[3] {
            1 => ComputeType::CpuSingleThread,
            t => ComputeType::CpuMultiThread(outram_mc_libs::physics::compute::ThreadCount::Fixed(t)),
        };
        let start = std::time::Instant::now();
        let r = outram_mc_libs::physics::transport_csg::run_keff_csg(geom, materials, nuclides, source, &settings, None);
        let t = start.elapsed().as_secs_f64();
        let histories = (n[0] * n[1]) as f64;
        println!("TIMING {spec}: {t:.2} s, {:.0} histories/s, k {:.6} +/- {:.6}, last k_gen {:.6?}", histories / t, r.k_mean, r.k_std, r.k_by_generation.last());
        if std::env::var_os("OPENMC_TIMING_PER_BATCH").is_some() {
            println!("BATCH {:.5?}", r.k_by_generation);
        }
    }
    true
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
    if timed(&geom, &materials, &nuclides, source, &settings) {
        return;
    }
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
    if timed(&geom, &materials, &nuclides, source, &settings) {
        return;
    }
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
    if timed(&geom, &materials, &nuclides, source, &settings) {
        return;
    }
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

/// Temperature of the FHR pebble, every cell and nuclide \[K\].
const FHR_TEMP_K: f64 = 600.0;
/// OpenMC's `data::nuclides` order for the pebble: first appearance.
const FHR_NUCLIDES: [(&str, &str); 12] = [
    ("U235", "n-092_U_235-ENDF8.0.endf"),
    ("U238", "n-092_U_238.endf"),
    ("O16", "n-008_O_016-ENDF8.0.endf"),
    ("C12", "n-006_C_012-ENDF8.0.endf"),
    ("C13", "n-006_C_013-ENDF8.0.endf"),
    ("Si28", "n-014_Si_028-ENDF8.0.endf"),
    ("Si29", "n-014_Si_029-ENDF8.0.endf"),
    ("Si30", "n-014_Si_030-ENDF8.0.endf"),
    ("F19", "n-009_F_019-ENDF8.0.endf"),
    ("Li7", "n-003_Li_007-ENDF8.0.endf"),
    ("Li6", "n-003_Li_006-ENDF8.0.endf"),
    ("Be9", "n-004_Be_009-ENDF8.0.endf"),
];

/// The deck's seven materials (`openmc_inputs/triso.py`), in the order kernel,
/// buffer, IPyC, SiC, OPyC, graphite, FLiBe, written atom by atom as
/// `examples/fhr_ring_rpt_endf.rs` writes them.
fn fhr_materials() -> Vec<Material> {
    let index = |name: &str| match FHR_NUCLIDES.iter().position(|n| n.0 == name) {
        Some(i) => i,
        None => panic!("{name}: not in the pebble's nuclides"),
    };
    let make = |id: i32, name: &str, rho: f64, parts: &[(&str, f64, f64)]| {
        let m_bar: f64 = parts.iter().map(|p| p.1 * p.2).sum();
        let n_tot = rho * 0.602_214_076 / m_bar;
        let ao: Vec<f64> = parts.iter().map(|p| p.1 * n_tot).collect();
        // OpenMC, `units="sum"`: density = sum of ao, then (ao / sum) * sum.
        let sum = ao.iter().fold(0.0, |a, x| a + x);
        Material {
            id,
            name: name.to_string(),
            temperature_kelvin: FHR_TEMP_K,
            components: parts
                .iter()
                .zip(&ao)
                .map(|(p, a)| NuclideComponent { nuclide_idx: index(p.0), atom_density: a / sum * sum })
                .collect(),
        }
    };
    let c = |f: f64| [("C12", f * 0.9893, 12.0), ("C13", f * 0.0107, 13.0034)];
    let u = 1.0 - 0.5 - 1.0 / 6.0;
    let kc = c(1.0 / 6.0);
    let pure = c(1.0);
    let half = c(0.5);
    let flibe_rho = (2416.0 - 0.49072 * FHR_TEMP_K) / 1000.0;
    let (li7, li6) = (2.0 * 0.99995, 2.0 * (1.0 - 0.99995));
    let s = 4.0 + li7 + li6 + 1.0;
    vec![
        make(1, "kernel", 10.5, &[("U235", 0.199 * u, 235.0439), ("U238", (1.0 - 0.199) * u, 238.0508), ("O16", 0.5, 15.9949), kc[0], kc[1]]),
        make(2, "buffer", 1.0, &pure),
        make(3, "IPyC", 1.9, &pure),
        make(4, "SiC", 3.2, &[half[0], half[1], ("Si28", 0.5 * 0.92223, 27.9769), ("Si29", 0.5 * 0.04685, 28.9765), ("Si30", 0.5 * 0.03092, 29.9738)]),
        make(5, "OPyC", 1.87, &pure),
        make(6, "graphite", 1.1995, &pure),
        make(7, "FLiBe", flibe_rho, &[("F19", 4.0 / s, 18.9984), ("Li7", li7 / s, 7.0160), ("Li6", li6 / s, 6.0151), ("Be9", 1.0 / s, 9.0122)]),
    ]
}

/// The explicit TRISO pebble nested as the OpenMC deck nests it
/// (`triso_pebble.py::buildNonAnnularPebbleUniv`, `triso.py::triso_fill`):
/// reflective sphere r = 3 -> pebble universe (fuel zone r < 1.9, graphite to
/// 2.0, FLiBe) -> a 4x4x4 `create_triso_lattice` -> the particle.
fn fhr_geometry(centres: &[Position]) -> Geometry {
    use outram_mc_libs::geometry::cell::CellFill;
    use outram_mc_libs::geometry::lattice::Lattice;
    use outram_mc_libs::pebble_beds::triso_lattice::{create_triso_lattice, TrisoLatticeBase};
    let (inside, outside) = (HalfSpaceSense::Inside, HalfSpaceSense::Outside);
    let h = |surface_idx: usize, sense| RegionToken::HalfSpace { surface_idx, sense };
    let both = |a, b| vec![a, b, RegionToken::Intersection];
    let sphere = |r: f64, bc| SurfaceKind::Sphere(Sphere { x0: 0.0, y0: 0.0, z0: 0.0, r, bc });
    // 0 fuel zone, 1 pebble, 2 the deck's outermost (never reached), 3 the
    // reflective boundary, 4..=8 the particle's layers.
    let mut surfaces = vec![
        sphere(1.9, BoundaryType::Transmissive),
        sphere(2.0, BoundaryType::Transmissive),
        sphere(4.0, BoundaryType::Vacuum),
        sphere(3.0, BoundaryType::Reflective),
    ];
    for r_um in [215.0, 315.0, 350.0, 385.0, 700.0] {
        surfaces.push(sphere(1e-4 * r_um, BoundaryType::Transmissive));
    }
    let t = FHR_TEMP_K;
    let origin = Position::new(0.0, 0.0, 0.0);
    let mut cells = vec![
        Cell::fill(1, vec![h(3, inside)], CellFill::Universe(1), origin),
        Cell::fill(2, vec![h(0, inside)], CellFill::Universe(2), origin),
        Cell::material(3, both(h(1, inside), h(0, outside)), 5, t),
        Cell::material(4, both(h(1, outside), h(2, inside)), 6, t),
        Cell::fill(5, vec![h(0, inside)], CellFill::Lattice(0), origin),
        Cell::material(6, vec![h(4, inside)], 0, t),
        Cell::material(7, both(h(4, outside), h(5, inside)), 1, t),
        Cell::material(8, both(h(5, outside), h(6, inside)), 2, t),
        Cell::material(9, both(h(6, outside), h(7, inside)), 3, t),
        Cell::material(10, both(h(7, outside), h(8, inside)), 4, t),
    ];
    let pitch = (1.9 - -1.9) / 4.0;
    let lattice = create_triso_lattice(
        centres,
        425.0e-4,
        3,
        Position::new(-1.9, -1.9, -1.9),
        [pitch; 3],
        [4, 4, 4],
        5,
        t,
        TrisoLatticeBase { surface: surfaces.len(), cell: cells.len(), universe: 4 },
        1,
    );
    assert_eq!(lattice.partly_outside, 0);
    let mut universes = vec![
        Universe { id: 0, cell_indices: vec![0] },
        Universe { id: 1, cell_indices: vec![1, 2, 3] },
        Universe { id: 2, cell_indices: vec![4] },
        Universe { id: 3, cell_indices: vec![5, 6, 7, 8, 9] },
    ];
    surfaces.extend(lattice.surfaces);
    cells.extend(lattice.cells);
    universes.extend(lattice.universes);
    Geometry {
        surfaces,
        cells,
        universes,
        lattices: vec![Lattice::Rect(lattice.lattice)],
        root_universe: 0,
    }
}

/// One nuclide processed by the port at 600 K, written to `dir` as ACE (the
/// same bytes OpenMC is given) and read back.
fn fhr_nuclide(name: &str, tape_file: &str, dir: &std::path::Path) -> Nuclide {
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
    let settings = CrossSectionSettings::default().with_reconr_tolerance(1.0e-3).with_purr(20, 64, 10_000);
    let hot = Temperature::new::<kelvin>(FHR_TEMP_K);
    let ace = match process::reconstruct(&tape, &settings)
        .and_then(|r| process::cross_sections_at(&r, hot, &settings))
        .and_then(|x| x.to_ace())
    {
        Ok(a) => a,
        Err(e) => fail("ACE", &e),
    };
    let out = dir.join(format!("{name}.ace"));
    if let Err(e) = ace.write_type1(&out) {
        fail("write", &e);
    }
    match read::read(&out).and_then(|raw| Nuclide::from_ace(&raw, name)) {
        Ok(n) => n,
        Err(e) => fail("from_ace", &e),
    }
}

/// Crystalline graphite S(a,b) at 600 K from the port's LEAPR deck, through
/// the same ACE file OpenMC is given.
fn fhr_graphite(dir: &std::path::Path) -> outram_mc_libs::material::thermal::ThermalScattering {
    use njoy_outram_park_fork::endf::tape::Tape;
    use njoy_outram_park_fork::leapr::decks::{embedded_deck_text, SabMaterial};
    use njoy_outram_park_fork::process::{self, ThermalSettings};
    use njoy_outram_park_fork::units::Temperature;
    use uom::si::thermodynamic_temperature::kelvin;
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference-data/endf/n-006_C_012-ENDF8.0.endf");
    let tape = match Tape::read_file(&path) {
        Ok(t) => t,
        Err(e) => panic!("C12: {e}"),
    };
    let Some(deck) = embedded_deck_text(SabMaterial::CrystallineGraphite) else {
        panic!("no graphite LEAPR deck");
    };
    let hot = Temperature::new::<kelvin>(FHR_TEMP_K);
    let out = dir.join("graphite.ace");
    let table = match process::thermal_ace(&tape, deck, hot, &ThermalSettings::default()) {
        Ok(a) => a,
        Err(e) => panic!("graphite thermal ACE: {e}"),
    };
    if let Err(e) = table.write_type1(&out) {
        panic!("{}: {e}", out.display());
    }
    match read::read(&out).and_then(|raw| outram_mc_libs::material::thermal::ThermalScattering::from_ace(&raw, "c_Graphite")) {
        Ok(t) => t,
        Err(e) => panic!("graphite S(a,b): {e}"),
    }
}

/// The inputs `openmc_inputs/dump_banks_fhr_triso.py` reads: the particle
/// centres and each material's atom densities, all as `f64` bit patterns.
fn fhr_write_inputs(dir: &std::path::Path, centres: &[Position], materials: &[Material]) {
    let hex = |x: f64| format!("{:016x}", x.to_bits());
    let c: String = centres.iter().map(|p| format!("{} {} {}\n", hex(p.x), hex(p.y), hex(p.z))).collect();
    let m: String = materials
        .iter()
        .map(|m| {
            let parts: Vec<String> = m.components.iter().map(|x| format!("{}:{}", FHR_NUCLIDES[x.nuclide_idx].0, hex(x.atom_density))).collect();
            format!("{} {}\n", m.name, parts.join(" "))
        })
        .collect();
    for (name, text) in [("centres.txt", c), ("materials.txt", m)] {
        if let Err(e) = std::fs::write(dir.join(name), text) {
            panic!("{name}: {e}");
        }
    }
}

/// **The explicit FHR TRISO pebble, surface tracked, against OpenMC v0.16.0,
/// batch by batch** (gh:#2150).
///
/// The maintainer's deck: whole TRISO particles (30 % by volume) randomly
/// packed in r < 1.9 cm, graphite to 2 cm, FLiBe inside a reflective sphere of
/// r = 3, 600 K, graphite S(a,b) on the coating, matrix and shell carbon.
/// Both codes are given the same particle centres, atom densities and ACE
/// files (made by this port, as in the LCT-008 case), and the same 4x4x4
/// `create_triso_lattice` nesting. 200 histories a batch; batches 2 and 3
/// start from OpenMC's sites, so a difference cannot carry over.
///
/// `OUTRAM_KEEP_ACE_DIR` keeps the ACE files and writes the inputs the OpenMC
/// script reads.
///
/// # Results (2026-12-22, OpenMC 0.16.0 `617d35a`, PETIR libm shim)
///
/// Bit for bit in all three batches: fission banks of 283, 197 and 232 sites
/// and the three source banks; a flight-by-flight trace agreed over all
/// 1 924 348 flights. Four differences had to be removed first:
///
/// 1. a surface inside a lattice tile moved the global position by an ulp
///    (local and back), so the particle was searched again from the root;
/// 2. a reflective boundary nudged the particle 1e-9 cm, where
///    `cross_reflective_bc` leaves it on the surface;
/// 3. reflection used the unit normal, not the gradient and `u.norm()`;
/// 4. (n,n alpha) and the other such reactions drew again to pick the channel
///    and three more times for extra neutrons (`sample_other_emission`).
#[test]
#[cfg_attr(not(feature = "long-tests"), ignore = "processes 12 nuclides from ENDF")]
fn fhr_triso_banks_match_openmc_batch_by_batch() {
    use outram_mc_libs::material::material_sab::{assign_material_sab, MaterialSab};
    let keep = std::env::var_os("OUTRAM_KEEP_ACE_DIR").map(PathBuf::from);
    let dir = keep
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join(format!("bank_parity_fhr_{}", std::process::id())));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        panic!("{}: {e}", dir.display());
    }
    let centres: Vec<Position> = match outram_mc_libs::dh_universe::pack_in_ball(425.0e-4, 1.9, 0.30, 20_260_910) {
        Ok(p) => p.packing.spheres().iter().map(|s| s.center).collect(),
        Err(e) => panic!("packing: {e:?}"),
    };
    let materials = fhr_materials();
    if keep.is_some() {
        fhr_write_inputs(&dir, &centres, &materials);
    }
    let built: Vec<std::sync::OnceLock<Nuclide>> = FHR_NUCLIDES.iter().map(|_| std::sync::OnceLock::new()).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((name, tape)) = FHR_NUCLIDES.get(i) else { break };
                let _ = built[i].set(fhr_nuclide(name, tape, &dir));
            });
        }
    });
    let nuclides: Vec<Nuclide> = built.into_iter().filter_map(|c| c.into_inner()).collect();
    assert_eq!(nuclides.len(), FHR_NUCLIDES.len());
    let sab = fhr_graphite(&dir);
    if keep.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    // Graphite law on the buffer, IPyC, OPyC and matrix/shell carbon.
    let entries: Vec<MaterialSab> = [1, 2, 4, 5]
        .iter()
        .flat_map(|&material| {
            [3, 4].map(|nuclide| MaterialSab { material, nuclide, table: 0, fraction: 1.0 })
        })
        .collect();
    let (materials, nuclides) = match assign_material_sab(&materials, &nuclides, &[sab], &entries) {
        Ok(x) => x,
        Err(e) => panic!("S(a,b): {e}"),
    };
    let geom = fhr_geometry(&centres);
    let (_, _, mut settings) = godiva(1, 2);
    settings.temperature_k = FHR_TEMP_K;
    let source = SourceBox {
        lower: Position::new(-1.9, -1.9, -1.9),
        upper: Position::new(1.9, 1.9, 1.9),
    };
    if timed(&geom, &materials, &nuclides, source, &settings) {
        return;
    }
    let mut it = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings).with_bank_capture();
    let petir = reference("openmc_banks_fhr_triso_petir_libm.txt");
    let pick = |name: &str, batch: usize| -> Vec<BankedSite> {
        petir.iter().filter(|s| s.bank == name && s.batch == batch).map(|s| s.site).collect()
    };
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

/// **Godiva with a 14 MeV first source** (gh:#2150): the path where a
/// reaction's yield is not a whole number (MT=5 and the like), which the
/// 2 MeV cases never reach. OpenMC multiplies the weight
/// (`src/physics.cpp:1192-1202`).
///
/// # Methodology
///
/// The Godiva deck, 500 particles, 3 batches. OpenMC through
/// `openmc_inputs/dump_banks.py` with `BANK_PARITY_SOURCE_EV=14.0e6` and
/// PETIR's maths; our source sites are replaced by its, batch by batch.
/// Pass: every site bit-identical.
///
/// # Results (2026-12-22, OpenMC 0.16.0 `617d35a`)
///
/// Bit-identical. Before the yield fix this port sampled a whole number of
/// neutrons and drew each one, and parted from OpenMC.
#[test]
fn godiva_14mev_banks_match_openmc_batch_by_batch() {
    let Some(nuclides) = nuclides_or_skip() else {
        return;
    };
    let (geom, materials, mut settings) = godiva(1, 2);
    settings.n_particles = 500;
    let source = SourceBox { lower: Position::new(-R_CM, -R_CM, -R_CM), upper: Position::new(R_CM, R_CM, R_CM) };
    let omc = reference("openmc_banks_godiva_14mev_petir_libm.txt");
    let pick = |name: &str, batch: usize| -> Vec<BankedSite> {
        omc.iter().filter(|s| s.bank == name && s.batch == batch).map(|s| s.site).collect()
    };
    let mut it = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings).with_bank_capture();
    for b in 1..=3 {
        let start = if b == 1 { pick("source", 0) } else { pick("next", b - 1) };
        for (i, s) in start.iter().enumerate() {
            assert!(it.replace_source_site(i, s.r, s.u, s.e), "batch {b}: site {i} past the source");
        }
        if it.step(&geom, &materials, &nuclides).is_none() {
            panic!("batch {b} did not run");
        }
        let m = compare(&format!("fission bank, batch {b}"), it.fission_bank(), &pick("fission", b), true);
        assert!(m.ids_match && m.ours > 0 && m.ours == m.theirs && m.identical == m.theirs, "batch {b}: {m:?}");
    }
}

/// **An isotropic reaction spends the draws OpenMC spends** (gh:#2150).
///
/// # Methodology
/// Cr-50 from ENDF/B-VIII.0 through RECONR, BROADR, PURR and ACER, whose
/// MT=51 has `LAND = 0`. One level scatter at 1.548949814324517 MeV must
/// advance the seed by three draws: the neighbouring-energy pick and the cosine
/// of OpenMC's two-point table, then the azimuth.
///
/// # Results (2026-12-22)
/// Three draws. Before the fix it was two, which parted the LCT-008 free run
/// (5000 particles) from OpenMC in batch 3.
#[test]
fn an_isotropic_ace_reaction_draws_as_openmc_does() {
    let dir = std::env::temp_dir().join(format!("bank_parity_cr50_{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        panic!("{}: {e}", dir.display());
    }
    let tape = "n-024_Cr_050-ENDF8.0.endf";
    if !PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference-data/endf").join(tape).exists() {
        eprintln!("skipped: {tape} is absent");
        return;
    }
    let cr50 = lct008_nuclide("Cr50", tape, &dir);
    let u = outram_mc_libs::geometry::position::Direction { u: 0.0, v: 0.0, w: 1.0 };
    let mut seed = 12345u64;
    let mut expected = seed;
    for _ in 0..3 {
        outram_mc_libs::prelude::prn(&mut expected);
    }
    cr50.sample_level_inelastic_scatter(51, -783.0e3, 1_548_949.814_324_517, u, &mut seed);
    assert_eq!(seed, expected);
}

/// **HEU-SOL-THERM-009 case 1: the banks of each batch are OpenMC's**
/// (gh:#2150): a water-reflected sphere of highly enriched uranium
/// oxyfluoride solution, `vv::hst009`'s 12 nuclides.
///
/// # Methodology
/// As the LCT-008 test: nuclides through this workspace's ACE files
/// (ENDF/B-VIII.0, 293.6 K, PURR tables on), NJOY2016's HinH2O table at
/// 283.6 K, URR on, DBRC not compared. OpenMC through
/// `openmc_inputs/dump_banks_hst009.py` with PETIR's maths; 200 particles,
/// 3 batches, seed 1, each batch started from OpenMC's source sites. Pass:
/// every site bit-identical. `OUTRAM_KEEP_ACE_DIR` keeps the ACE files for
/// the OpenMC script; `OPENMC_FREERUN` runs the longer free comparison.
///
/// # Results (2026-12-22): every site bit-identical
/// Banks of 182, 228 and 179 sites, and the source after batches 1 and 2.
/// The free run of 5000 particles is bit-identical over all 20 batches.
#[test]
#[cfg_attr(not(feature = "long-tests"), ignore = "processes 12 nuclides from ENDF")]
fn hst009_banks_match_openmc_batch_by_batch() {
    use outram_mc_libs::material::material_sab::{assign_material_sab, MaterialSab};
    use outram_mc_libs::material::thermal::ThermalScattering;
    use outram_mc_libs::vv::hst009;
    let Some(h2o) = ace_reference_file_or_skip(
        "reference-njoy/endf-b-viii.0/thermal/HinH2O_283.6K_64b_iwt2.ace.gz",
        "bank parity/HST-009",
    ) else {
        return;
    };
    let sab = match read::read(&h2o).and_then(|raw| ThermalScattering::from_ace(&raw, "c_H_in_H2O")) {
        Ok(t) => t,
        Err(e) => panic!("H(H2O): {e}"),
    };
    let keep = std::env::var_os("OUTRAM_KEEP_ACE_DIR").map(PathBuf::from);
    let dir = keep
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join(format!("bank_parity_hst009_{}", std::process::id())));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        panic!("{}: {e}", dir.display());
    }
    let nuclides: Vec<Nuclide> = hst009::NUCLIDES.iter().map(|(n, tape)| lct008_nuclide(n, tape, &dir)).collect();
    if keep.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    let mut materials = hst009::materials();
    for m in &mut materials {
        // OpenMC, `units="sum"`: density = sum of ao, then (ao / sum) * sum.
        let sum = m.components.iter().fold(0.0, |a, c| a + c.atom_density);
        for c in &mut m.components {
            c.atom_density = c.atom_density / sum * sum;
        }
    }
    let entries = MaterialSab::for_materials_containing(&materials, hst009::N_H1, 0, &[]);
    let (materials, nuclides) = match assign_material_sab(&materials, &nuclides, &[sab], &entries) {
        Ok(p) => p,
        Err(e) => panic!("S(a,b): {e:?}"),
    };
    let geom = hst009::geometry();
    let (_, _, settings) = godiva(1, 2);
    let source = hst009::source_box();
    if timed(&geom, &materials, &nuclides, source, &settings) {
        return;
    }
    let mut it = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings).with_bank_capture();
    let petir = reference("openmc_banks_hst009_petir_libm.txt");
    let pick = |name: &str, batch: usize| -> Vec<BankedSite> {
        petir.iter().filter(|s| s.bank == name && s.batch == batch).map(|s| s.site).collect()
    };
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
