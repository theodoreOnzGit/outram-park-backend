// SPDX-License-Identifier: AGPL-3.0-only
//! **The banks of a k batch against OpenMC v0.16.0, bit for bit** (gh:#2150).
//!
//! # Methodology
//!
//! Godiva (HEU-MET-FAST-001: bare sphere, r = 8.7407 cm, U-234/235/238 at
//! the ICSBEP densities, 293.6 K), seed 1, 200 particles, 3 batches
//! (1 inactive), 2 MeV source uniform in the bounding box and kept where
//! fissionable, ptables on, survival biasing off, one thread. Both codes read
//! the same data: NJOY2016's 293.6 K ACE for the three uraniums
//! (`reference-data/ace/reference-njoy/endf-b-viii.0/293.6K`), here through
//! `Nuclide::from_ace`, and in OpenMC through `.h5` files that
//! `openmc.data.IncidentNeutron.from_ace(..).export_to_hdf5` wrote from the
//! same ACE. No 0 K table is loaded on either side, so neither does
//! resonance scattering.
//!
//! The reference, `verification_and_validation/openmc_bank_parity/
//! openmc_banks.txt`, was written by `openmc_inputs/dump_banks.py` through
//! `openmc.lib`: the source bank before batch 1 and, after each batch, the
//! fission bank (sorted by OpenMC's `sort_bank`) and the source bank
//! `synchronize_bank` combed from it. Every float is its bit pattern.
//!
//! Compared, every field bit for bit (r, u, E, wgt, delayed group):
//!
//! - **(2)** batch 1's source sites;
//! - **(5, 7)** each batch's fission bank in OpenMC's sorted order, with each
//!   site's parent history and its order among that parent's sites;
//! - **(10, 11)** the source the comb makes for the next batch (batches 1
//!   and 2; this iteration does not comb after its last generation).
//!
//! # Prediction (written before the first run, 2026-12-19)
//!
//! Batch 1 identical: both codes start with `keff = 1` and the 80/80 track
//! lockstep is exact on Godiva. Batch 2 differs in site counts: OpenMC
//! banks with `simulation::keff`, which after batch 1 is batch 1's
//! TRACK-LENGTH k (`calculate_generation_keff`, `src/eigenvalue.cpp:47`),
//! and in active batches the running mean (`calculate_average_keff`,
//! `:375`); this iteration banks with the previous generation's
//! collision-estimate k. So `nu_t` differs from batch 2 on.
//!
//! # Results
//!
//! See the gh:#2150 comment and the `README.md` beside the reference.

use njoy_outram_park_fork::acer::read;
use njoy_outram_park_fork::reference_data::ace_reference_file_or_skip;
use outram_mc_libs::geometry::cell::{Cell, HalfSpaceSense, RegionToken};
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::{Direction, Position};
use outram_mc_libs::geometry::surface::{BoundaryType, Sphere, SurfaceKind};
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

fn reference() -> Vec<RefSite> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/openmc_bank_parity/openmc_banks.txt");
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) => panic!("{}: {e}", p.display()),
    };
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

/// **Batches 1 to 3 and their combs agree with OpenMC** (gh:#2150); ~~batch 2
/// does not, by design of the normalisation~~ until 2026-12-19. Needs `OPENMC_BANK_PARITY_LIB` (the
/// directory of `mklib.py`'s `.h5` files, the files OpenMC read); without it
/// the test prints what it measures on the ACE route and asserts nothing.
///
/// # Results (2026-12-19, OpenMC 0.16.0 `617d35a`, x86_64 Linux, one thread)
///
/// Through the `.h5` files OpenMC read (`Nuclide::from_hdf5`):
///
/// | bank | ours | OpenMC | bit-identical | worst rel |
/// |---|---|---|---|---|
/// | (2) source before batch 1 | 200 | 200 | 193 | 2.3e-16 |
/// | (5, 7) fission bank, batch 1 | 178 | 178 | 145 | 8.9e-15 |
/// | (10, 11) combed source after batch 1 | 200 | 200 | 166 | 8.9e-15 |
/// | fission bank, batch 2 | 255 | 255 | 140 | 7.8e-14 |
/// | combed source after batch 2 | 200 | 200 | 112 | 7.8e-14 |
/// | fission bank, batch 3 | 189 | 189 | 81 | 3.0e-13 |
/// | `k_generation`, batches 1-3 | | | batch 1; batch 2 +1 ulp, batch 3 +10 ulp | 1.2e-15 |
///
/// ~~Batch 2: 233 against 255, batch 3: 219 against 189~~ until the banking
/// `keff` became OpenMC's (gh:#2150, 2026-12-19, maintainer-confirmed).
///
/// In batch 1 every site has OpenMC's parent, order and delayed group, and
/// the comb picks the same sites. The non-identical sites start from 1-2 ulp
/// in a direction: `petir::mathf::RealMath` `cos`/`sin` against glibc's,
/// the same drift `openmc_bit_drift_is_petir_vs_libm.rs` pins on the tracks
/// (library code stays on PETIR; the test-only libm exception does not reach
/// `src/`).
///
/// **CORRECTED 2026-12-19: resolved, see the table.** ~~**Batch 2 differs, as predicted.** OpenMC banks batch 2 with its batch-1
/// TRACK-LENGTH k, 0.750437 (`statepoint.3.h5` `k_generation`); this
/// iteration with its batch-1 collision estimate, 0.791534. `nu_t` is 5.5 %
/// higher in OpenMC, and the bank is 255 against 233. Matching it means
/// banking with OpenMC's `simulation::keff` (track-length k while inactive,
/// the running mean once active) in the kovan-reviewed drivers; that waits
/// for the maintainer (gh:#2150).~~ Every site of batches 2 and 3 now has
/// OpenMC's parent and order; the bit-identical share falls batch by batch
/// as the 1-2 ulp direction drift propagates (worst 3.0e-13 by batch 3).
///
/// **On the ACE route** (`Nuclide::from_ace` on the NJOY ACE the `.h5` came
/// from) batch 1 already differs: 160 sites against 178. So `from_ace` and
/// `from_hdf5` do not build the same transport nuclide from one evaluation,
/// whatever their cross sections share (filed on gh:#2150).
#[test]
fn godiva_banks_match_openmc_through_batch_1() {
    let h5 = std::env::var_os("OPENMC_BANK_PARITY_LIB").is_some();
    let Some(nuclides) = nuclides_or_skip() else {
        return; // reference-data/ace not fetched: skipped, printed
    };
    let (geom, materials, settings) = godiva(1, 2);
    let source = SourceBox { lower: Position::new(-R_CM, -R_CM, -R_CM), upper: Position::new(R_CM, R_CM, R_CM) };
    let mut it = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings).with_bank_capture();

    let reference = reference();
    let bank = |name: &str, batch: usize| -> Vec<BankedSite> {
        reference.iter().filter(|s| s.bank == name && s.batch == batch).map(|s| s.site).collect()
    };
    let src = compare("(2) source before batch 1", &it.source_sites(), &bank("source", 0), false);
    let mut fission = Vec::new();
    let mut next = Vec::new();
    let mut k_gen = Vec::new();
    for b in 1..=3 {
        match it.step(&geom, &materials, &nuclides) {
            Some(r) => {
                println!("batch {b}: k_gen {:.17e}, bank {}", r.k, r.bank_size);
                k_gen.push(r.k);
            }
            None => panic!("batch {b} did not run"),
        }
        fission.push(compare(&format!("(5, 7) fission bank, batch {b}"), it.fission_bank(), &bank("fission", b), true));
        if b < 3 {
            next.push(compare(&format!("(10, 11) source after batch {b}"), &it.source_sites(), &bank("next", b), false));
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
    if !h5 {
        println!("OPENMC_BANK_PARITY_LIB unset: ACE route, measured above, nothing asserted");
        return;
    }
    // Pinned 2026-12-19 (table above). Bit-identical counts are pins: a
    // change either way is a finding. 1e-12 bounds the libm drift at ~100x
    // its measured worst; it is not a tolerance for anything else.
    assert!(src.ids_match && src.identical == 193 && src.worst_rel <= 1.0e-12, "{src:?}");
    let f1 = &fission[0];
    assert!(f1.ids_match && f1.ours == 178 && f1.identical == 145 && f1.worst_rel <= 1.0e-12, "{f1:?}");
    let n1 = &next[0];
    assert!(n1.ids_match && n1.identical == 166 && n1.worst_rel <= 1.0e-12, "{n1:?}");
    // OpenMC's `k_generation` from `dump_banks.py`'s `statepoint.3.h5`:
    // 0x3fe803944f27ee4d, 0x3ff01eb4daccb018, 0x3fed4d86eb123fe0. Batch 1
    // bit-identical; batch 2 +1 ulp, batch 3 +10 ulp (the propagated drift).
    let openmc_k = [0x3fe8_0394_4f27_ee4d_u64, 0x3ff0_1eb4_dacc_b018, 0x3fed_4d86_eb12_3fe0];
    assert_eq!(k_gen[0].to_bits(), openmc_k[0], "batch 1 k_gen");
    assert_eq!(k_gen[1].to_bits(), openmc_k[1] + 1, "batch 2 k_gen (OpenMC ...b018)");
    assert_eq!(k_gen[2].to_bits(), openmc_k[2] + 10, "batch 3 k_gen (OpenMC ...3fe0)");
    // Since OpenMC's banking keff (gh:#2150, 2026-12-19): batches 2 and 3
    // bank OpenMC's sites too. ~~(233, 255)~~ before it.
    let f2 = &fission[1];
    assert!(f2.ids_match && f2.ours == 255 && f2.identical == 140 && f2.worst_rel <= 1.0e-12, "{f2:?}");
    let n2 = &next[1];
    assert!(n2.ids_match && n2.identical == 112 && n2.worst_rel <= 1.0e-12, "{n2:?}");
    let f3 = &fission[2];
    assert!(f3.ids_match && f3.ours == 189 && f3.identical == 81 && f3.worst_rel <= 1.0e-12, "{f3:?}");
}

/// One line of `openmc_batch1.txt`'s named values, as bits.
fn batch1_reference() -> Vec<(String, Vec<String>)> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/openmc_bank_parity/openmc_batch1.txt");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => panic!("{}: {e}", path.display()),
    };
    text.lines()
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
/// OpenMC's three k estimators and the same energy tally. Needs
/// `OPENMC_BANK_PARITY_LIB`, as above; without it it prints and asserts only
/// that scoring leaves `k` bit-identical.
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
/// # Prediction (written before the run)
///
/// The batch-1 banks agree with OpenMC site for site with 1-2 ulp direction
/// drift on some sites (gh:#2150), so the estimators agree to round-off,
/// well inside 1e-12, but not every one bit for bit. The analog absorption
/// estimator sums the fewest terms (one per absorption) and is the likeliest
/// to be bit-identical.
///
/// # Results (2026-12-19, OpenMC 0.16.0 `617d35a`, x86_64 Linux, one thread)
///
/// Through the `.h5` files OpenMC read:
///
/// | quantity | OpenMC | ours | bit-identical |
/// |---|---|---|---|
/// | (8) k collision | 0.806564 | 0.806564 | yes |
/// | (8) k absorption | 0.914060 | 0.914060 | no, rel 2.7e-15 |
/// | (8) k track length | 0.750437 | 0.750437 | yes |
/// | (12) tally sum and sum_sq, 4 bins x 2 scores | — | — | 12 of 16; the flux of bins 0 and 2 (sum and sum_sq) off by 1-3e-16 rel, nu-fission identical everywhere |
/// | (13) `k_generation[0]` | 0.750437 | 0.750437 | yes |
/// | (13) state-point source, 200 sites | — | — | 166, worst 8.9e-15 (the comb of gh:#2150) |
/// | (13) state-point tallies | equal to OpenMC's in-memory tallies bit for bit, so (12) covers them |
///
/// The prediction held on the size (round-off, far inside 1e-12) and missed
/// on which estimator: the absorption estimator, predicted likeliest to be
/// bit-identical, is the one that is not; the collision and track-length
/// sums, with hundreds of terms each, are. The absorption difference is not
/// located yet; it follows from the 1-2 ulp direction drift (PETIR against
/// glibc `cos`/`sin`, gh:#2150) moving some absorption's energy or ordering
/// by an ulp, a hypothesis not tested. On the ACE route every quantity
/// differs at percent level, as the banks do (gh:#2150).
#[test]
fn godiva_batch1_estimators_tallies_statepoint_match_openmc() {
    let h5 = std::env::var_os("OPENMC_BANK_PARITY_LIB").is_some();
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
    let batch: Vec<f64> = extra.batch(t).iter().map(|v| v / tw).collect();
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
    if !h5 {
        return;
    }
    let k_ident = k_match.iter().filter(|m| m.0).count();
    let k_worst = k_match.iter().map(|m| m.1).fold(0.0_f64, f64::max);
    let t_ident = tally_match.iter().filter(|m| m.0).count();
    let t_worst = tally_match.iter().map(|m| m.1).fold(0.0_f64, f64::max);
    assert_eq!(k_match.len(), 3);
    assert_eq!(tally_match.len(), 16);
    assert!(sp_tally_same, "OpenMC's statepoint tallies differ from its in-memory ones");
    assert_eq!(sp_src.len(), sp.source_bank.len());
    println!("PINS k {k_ident}/3 worst {k_worst:.2e}; tally {t_ident}/16 worst {t_worst:.2e}; src {src_identical}");
    // Pinned 2026-12-19 (table above): counts are pins, 1e-12 bounds the
    // round-off at ~100x its measured worst.
    assert!(k_match[0].0 && k_match[2].0 && !k_match[1].0, "{k_match:?}");
    assert_eq!(t_ident, 12, "{tally_match:?}");
    assert!(kg.0, "k_generation {kg:?}");
    assert_eq!(src_identical, 166);
    assert!(k_worst <= 1.0e-12 && t_worst <= 1.0e-12 && src_worst <= 1.0e-12);
}

/// **Every batch's `k` and OpenMC's combined estimate over 10 batches**
/// (gh:#2150). `dump_combined.py`: the Godiva deck above, 200 particles,
/// 2 inactive + 8 active; reference `openmc_combined.txt`. Ours through
/// [`CsgPowerIteration::step`] and [`CsgPowerIteration::k_combined`], which
/// ports `openmc_get_keff` operation for operation. Needs
/// `OPENMC_BANK_PARITY_LIB`, as above; without it it prints only.
///
/// # Prediction (before the run)
///
/// Batch k agrees to round-off with the ulp count growing batch by batch
/// (1 ulp at batch 2, 10 at batch 3 above), and the combined estimate,
/// a smooth function of those sums, to a similar relative size (~1e-14).
///
/// # Results (2026-12-20, OpenMC 0.16.0 `617d35a`, x86_64 Linux, one thread)
///
/// `k_generation` ulps (ours - OpenMC) `[0, 1, 10, 5, 2, 2, 3, 0, 2, 0]`,
/// worst 1.21e-15 relative; combined k 0.973690089906952827 against
/// 0.973690089906957712 (5.0e-15), sigma 6.0e-14. The prediction held. The
/// first run did not: batch 4 missed by 1.8e12 ulp until two port defects
/// were fixed (U-234's partial-fission draw inside the URR tables, and the
/// (n,2n) secondary drawn instead of copied); details in the README of
/// `verification_and_validation/openmc_bank_parity/`.
#[test]
fn godiva_k_generation_and_combined_k_match_openmc_over_10_batches() {
    let h5 = std::env::var_os("OPENMC_BANK_PARITY_LIB").is_some();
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
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/openmc_bank_parity/openmc_combined.txt");
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => panic!("{}: {e}", path.display()),
    };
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
    if !h5 {
        return;
    }
    assert_eq!(ours.len(), 10);
    assert!(worst <= 1.0e-12, "{ulps:?}");
    // Pinned 2026-12-20: the drift is PETIR cos/sin against glibc (1-2 ulp
    // per rotation), carried batch to batch through the banks.
    assert_eq!(ulps, vec![0, 1, 10, 5, 2, 2, 3, 0, 2, 0], "k_generation ulps moved");
    assert!(rel(combined.0, theirs_c.0) <= 1.0e-12 && rel(combined.1, theirs_c.1) <= 1.0e-10);
}

