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
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::{BoundaryType, Sphere, SurfaceKind};
use outram_mc_libs::geometry::universe::Universe;
use outram_mc_libs::material::material::{Material, NuclideComponent};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::compute::ComputeType;
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::transport_csg::{BankedSite, CsgPowerIteration, SourceBox};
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

/// **Batch 1 and its comb agree with OpenMC; batch 2 does not, by design of
/// the normalisation** (gh:#2150). Needs `OPENMC_BANK_PARITY_LIB` (the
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
/// | fission bank, batch 2 | 233 | 255 | — | — |
/// | fission bank, batch 3 | 219 | 189 | — | — |
///
/// In batch 1 every site has OpenMC's parent, order and delayed group, and
/// the comb picks the same sites. The non-identical sites start from 1-2 ulp
/// in a direction: `petir::mathf::RealMath` `cos`/`sin` against glibc's,
/// the same drift `openmc_bit_drift_is_petir_vs_libm.rs` pins on the tracks
/// (library code stays on PETIR; the test-only libm exception does not reach
/// `src/`).
///
/// **Batch 2 differs, as predicted.** OpenMC banks batch 2 with its batch-1
/// TRACK-LENGTH k, 0.750437 (`statepoint.3.h5` `k_generation`); this
/// iteration with its batch-1 collision estimate, 0.791534. `nu_t` is 5.5 %
/// higher in OpenMC, and the bank is 255 against 233. Matching it means
/// banking with OpenMC's `simulation::keff` (track-length k while inactive,
/// the running mean once active) in the kovan-reviewed drivers; that waits
/// for the maintainer (gh:#2150).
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
        n_inactive: 1,
        n_active: 2,
        temperature_k: TEMP_K,
        seed: 1,
        compute: ComputeType::CpuSingleThread,
        ..KeffSettings::default()
    };
    let source = SourceBox { lower: Position::new(-R_CM, -R_CM, -R_CM), upper: Position::new(R_CM, R_CM, R_CM) };
    let mut it = CsgPowerIteration::new(&geom, &materials, &nuclides, source, &settings).with_bank_capture();

    let reference = reference();
    let bank = |name: &str, batch: usize| -> Vec<BankedSite> {
        reference.iter().filter(|s| s.bank == name && s.batch == batch).map(|s| s.site).collect()
    };
    let src = compare("(2) source before batch 1", &it.source_sites(), &bank("source", 0), false);
    let mut fission = Vec::new();
    let mut next = Vec::new();
    for b in 1..=3 {
        match it.step(&geom, &materials, &nuclides) {
            Some(r) => println!("batch {b}: k_gen {:.17e}, bank {}", r.k, r.bank_size),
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
    // The finding, pinned so a fix is seen: batch 2 banks with a different k.
    assert_eq!((fission[1].ours, fission[1].theirs), (233, 255), "batch 2 bank sizes moved");
}
