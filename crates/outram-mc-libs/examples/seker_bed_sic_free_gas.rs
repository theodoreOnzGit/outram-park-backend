// SPDX-License-Identifier: AGPL-3.0-only
//! # The Şeker bed of HTR-10 with SiC free gas: what the SiC laws are worth
//!
//! **CLI only** (maintainer, 2026-12-18: "redo the seker pebble bed, SiC free
//! gas version ... this will be CLI only"). Tutorial 8's whole Şeker bed
//! (`tutorial_seker_bed.rs`, `outram_mc_libs::pebble_beds::htr10::seker` (moved from `examples/common/` 2026-12-18)), built
//! twice from the same statements:
//!
//! | arm | the SiC layer of every TRISO particle |
//! |---|---|
//! | `bound` (the default, correct physics) | Si and C bound in SiC: ENDF/B-VIII.0 `tsl-SiinSiC` (MAT 43) and `tsl-CinSiC` (MAT 44), by LEAPR |
//! | `free-gas` (the ablation) | the same composition and density, no bound law: Si and C scatter as a free gas |
//!
//! Every other material, and every other bound law (graphite in the buffer,
//! PyC, matrix, shell and moderator balls, reflector), is the same in both
//! arms. The free-gas arm is the treatment codes without a SiC evaluation
//! (ENDF/B-VII.0 and earlier, so the published HTR-10 benchmark calculations)
//! had to use.
//!
//! ```text
//! cargo run --release -p outram-mc-libs --example seker_bed_sic_free_gas                          # Smoke, N = 12, both arms, seed 1
//! cargo run --release -p outram-mc-libs --example seker_bed_sic_free_gas -- --fast --seeds 8      # 8 paired seeds, MCSettings::Fast sizes
//! cargo run --release -p outram-mc-libs --example seker_bed_sic_free_gas -- --layers 16           # another height
//! cargo run --release -p outram-mc-libs --example seker_bed_sic_free_gas -- --arm free-gas        # one arm only
//! cargo run --release -p outram-mc-libs --example seker_bed_sic_free_gas -- --geometry-only       # check and draw, no transport
//! cargo run --release -p outram-mc-libs --example seker_bed_sic_free_gas -- --out some/dir        # where the pictures and CSV go
//! ```
//!
//! The GitHub workflow `.github/workflows/seker-sic-free-gas.yml` runs this
//! on demand and uploads the pictures, the log and the CSV (README of this
//! crate, "Şeker bed, SiC free gas").
//!
//! ## What this checks (V&V methodology)
//!
//! Each check can fail; nothing is tuned.
//!
//! 1. **The arms differ in the SiC laws only.** From the ASSEMBLED models:
//!    the bound arm's nuclide list carries `SiInSiC` on every silicon
//!    isotope and `CInSiC` on carbon, the free-gas arm's carries neither,
//!    and once the SiC entries are set aside the two lists are equal (same
//!    nuclides, same laws, same temperatures). The geometry is the same
//!    (same surface, cell, universe and lattice counts).
//! 2. **Pictures** of the free-gas arm's assembled geometry (crate HARD
//!    RULE), whole core to one TRISO particle, in `--out` (default
//!    `target/seker_sic_free_gas/`).
//! 3. **The worth.** Each seed runs both arms at the same settings and seed;
//!    `Δk = k(free gas) − k(bound)` per seed, and over `--seeds N` the mean
//!    Δk with its standard error from the seed-to-seed spread (the per-seed
//!    σ is also printed; the arms are not correlated enough to treat a
//!    single pair as paired).
//!
//! **Prediction, written before the first run (2026-12-18):** small. SiC
//! holds a small fraction of the core's carbon (one 35 µm shell per
//! particle, against the matrix, shell and moderator-ball graphite), and the
//! bound law changes only thermal scattering off it. Expected `|Δk|` under
//! 100 pcm; the sign is not predicted. If a run resolves more than that,
//! check the arms (check 1) before believing it.
//!
//! ## Results
//!
//! None recorded yet. A run's table is printed and written to
//! `<out>/seker_sic_free_gas.csv`; record a run's numbers, settings and the
//! hardware line it prints here and on the tracking issue.

use std::path::PathBuf;
use std::time::Instant;

use outram_mc_libs::geometry::cell::SurfaceToken;
use outram_mc_libs::geometry::plot::{render_material_slice, PlotBasis, Rgb, SlicePlot};
use outram_mc_libs::geometry::position::{Direction, Position};
use outram_mc_libs::material::nuclide::Nuclide;
use njoy_outram_park_fork::leapr::decks::SabMaterial;
use outram_mc_libs::outrammc::assembly::prelude::*;
use outram_mc_libs::outrammc::assembly::NuclideKey;
use outram_mc_libs::perf_report::HardwareInfo;

use bed::layer as seker;
use outram_mc_libs::pebble_beds::htr10::seker as bed;

/// Which arm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arm {
    Bound,
    FreeGas,
}

impl Arm {
    fn label(self) -> &'static str {
        match self {
            Arm::Bound => "bound",
            Arm::FreeGas => "free-gas",
        }
    }
    fn materials(self) -> seker::Materials {
        match self {
            Arm::Bound => seker::materials(seker::T_K),
            Arm::FreeGas => seker::materials_sic_free_gas(seker::T_K),
        }
    }
}

/// Whether a nuclide key carries one of the two SiC laws.
fn is_sic_law(k: &NuclideKey) -> bool {
    matches!(k.law, Some(SabMaterial::SiInSiC) | Some(SabMaterial::CInSiC))
}

/// **Check 1**: the bound arm binds SiC, the free-gas arm does not, and
/// everything else is the same. Returns a line for the log, or why not.
fn check_arms(bound: &AssembledModel, free: &AssembledModel) -> Result<String, String> {
    let si_bound = bound.nuclides.iter().filter(|k| k.isotope.z() == 14).all(|k| k.law == Some(SabMaterial::SiInSiC));
    let c_bound = bound.nuclides.iter().any(|k| k.law == Some(SabMaterial::CInSiC));
    if !(si_bound && c_bound) {
        return Err("the bound arm does not carry SiInSiC on every Si isotope and CInSiC on carbon".into());
    }
    if free.nuclides.iter().any(is_sic_law) {
        return Err("the free-gas arm still carries a SiC law".into());
    }
    let rest = |a: &AssembledModel| -> Vec<NuclideKey> {
        let mut v: Vec<NuclideKey> = a
            .nuclides
            .iter()
            .filter(|k| !is_sic_law(k))
            .filter(|k| !matches!(k.isotope.z(), 14) || k.law.is_some())
            .cloned()
            .collect();
        v.sort_by(|x, y| format!("{x:?}").cmp(&format!("{y:?}")));
        v.dedup();
        v
    };
    // The free-gas arm's SiC nuclides are free-gas Si (dropped by the
    // filter above) and free-gas C, which the bound arm may not have; set
    // free carbon aside on both sides, then the lists must agree.
    let drop_free_c = |v: Vec<NuclideKey>| -> Vec<NuclideKey> {
        v.into_iter().filter(|k| !(k.isotope.z() == 6 && k.law.is_none())).collect()
    };
    let (rb, rf) = (drop_free_c(rest(bound)), drop_free_c(rest(free)));
    if rb != rf {
        return Err(format!("the arms differ outside SiC: {} against {} entries", rb.len(), rf.len()));
    }
    let shape = |a: &AssembledModel| {
        (a.geometry.surfaces.len(), a.geometry.cells.len(), a.geometry.universes.len(), a.geometry.lattices.len())
    };
    if shape(bound) != shape(free) {
        return Err(format!("the geometries differ: {:?} against {:?}", shape(bound), shape(free)));
    }
    Ok(format!(
        "check 1 passed: bound arm {} nuclide entries ({} with a SiC law), free-gas arm {} (none); the {} other entries and the geometry {:?} are the same",
        bound.nuclides.len(),
        bound.nuclides.iter().filter(|k| is_sic_law(k)).count(),
        free.nuclides.len(),
        rb.len(),
        shape(bound)
    ))
}

/// The material name at a point, found the way the transport finds it.
fn material_at(a: &AssembledModel, p: [f64; 3]) -> Option<&str> {
    a.geometry
        .locate(Position::new(p[0], p[1], p[2]), Direction::new(0.0, 0.0, 1.0), SurfaceToken::NONE)
        .and_then(|path| path.material)
        .map(|m| a.resolved[m].name.as_str())
}

/// A colour per material name (the legend reads the assembled names).
fn colour(name: &str) -> Rgb {
    match name {
        "UO2 kernel" => Rgb::new(214, 39, 40),
        "buffer carbon" => Rgb::new(140, 86, 75),
        "pyrolytic carbon" => Rgb::new(127, 127, 127),
        "silicon carbide" => Rgb::new(255, 187, 120),
        "silicon carbide (free gas)" => Rgb::new(255, 127, 14),
        "matrix graphite" => Rgb::new(44, 160, 44),
        "shell graphite" => Rgb::new(31, 119, 180),
        "helium" => Rgb::new(220, 235, 250),
        "reflector graphite" => Rgb::new(90, 90, 90),
        _ => Rgb::new(148, 103, 189),
    }
}

/// **Check 2**: draw the assembled geometry, whole core to one particle.
fn draw(a: &AssembledModel, pitch_t: f64, layers: usize, out: &std::path::Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let names: Vec<String> = a.resolved.iter().map(|r| r.name.clone()).collect();
    let palette: Vec<(Rgb, &str)> = names.iter().map(|n| (colour(n), n.as_str())).collect();
    let mut written = Vec::new();
    let mut slice = |file: &str, basis: PlotBasis, origin: Position, width: [f64; 2], title: &str| -> Result<(), Box<dyn std::error::Error>> {
        let plot = SlicePlot::new(basis, origin, width, [800, (800.0 * width[1] / width[0]).round() as usize]);
        let (_raw, img) = render_material_slice(&a.geometry, &plot, &palette, title);
        let p = out.join(file);
        img.write_png(&p)?;
        written.push(p);
        Ok(())
    };
    let z_mid = 0.5 * bed::loading_height_cm(layers);
    let z_top = bed::CAVITY_HEIGHT_CM + bed::TOP_REFLECTOR_CM;
    let z_bottom = z_top - bed::MODEL_HEIGHT_CM;
    slice(
        "1_core_xz.png",
        PlotBasis::Xz,
        Position::new(0.0, 0.0, 0.5 * (z_top + z_bottom)),
        [2.0 * bed::REFLECTOR_OUTER_CM + 10.0, bed::MODEL_HEIGHT_CM + 10.0],
        &format!("Seker bed N = {layers}, SiC free gas: x-z through the axis"),
    )?;
    slice(
        "2_bed_xy.png",
        PlotBasis::Xy,
        Position::new(0.0, 0.0, z_mid),
        [2.0 * bed::REFLECTOR_OUTER_CM + 10.0; 2],
        &format!("x-y at z = {z_mid:.1} cm (mid-bed)"),
    )?;
    // A fuel ball near the axis at mid-bed, and a kernel inside it.
    let census = a.bed_census()?;
    let ball = census
        .kept
        .iter()
        .filter(|k| k.fuel)
        .min_by(|p, q| {
            let d = |c: [f64; 3]| c[0] * c[0] + c[1] * c[1] + (c[2] - z_mid) * (c[2] - z_mid);
            d(p.centre_cm).total_cmp(&d(q.centre_cm))
        })
        .ok_or("no fuel ball kept")?;
    let c = ball.centre_cm;
    let zt = c[2] + (seker::OFFSET[2] - 1.0) * pitch_t;
    slice(
        "3_pebble_xy.png",
        PlotBasis::Xy,
        Position::new(c[0], c[1], zt),
        [7.0, 7.0],
        &format!("one fuel ball centred ({:.2}, {:.2}, {:.2}) cm, x-y on a TRISO-centre plane z = {zt:.4}", c[0], c[1], c[2]),
    )?;
    // The TRISO lattice has no particle centre on a ball's centre plane, so
    // both slices sit on a particle-centre plane, (OFFSET[2] - 1) pitch below.
    let mut kernel = None;
    'scan: for i in 0..250 {
        for j in 0..250 {
            let (x, y) = (c[0] - 0.5 + i as f64 * 0.004, c[1] - 0.5 + j as f64 * 0.004);
            if material_at(a, [x, y, zt]) == Some("UO2 kernel") {
                kernel = Some((x, y));
                break 'scan;
            }
        }
    }
    let (x0, y0) = kernel.ok_or("no kernel found on the fuel ball's particle-centre plane")?;
    // The kernel's centroid, so the particle sits in the middle of the view.
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
    for i in 0..60 {
        for j in 0..60 {
            let (x, y) = (x0 - 0.06 + i as f64 * 0.002, y0 - 0.06 + j as f64 * 0.002);
            if material_at(a, [x, y, zt]) == Some("UO2 kernel") {
                sx += x;
                sy += y;
                n += 1.0;
            }
        }
    }
    let (kx, ky) = (sx / n, sy / n);
    slice(
        "4_triso_xy.png",
        PlotBasis::Xy,
        Position::new(kx, ky, zt),
        [0.12, 0.12],
        &format!("one TRISO particle at z = {zt:.4} cm (the SiC layer is the free-gas material)"),
    )?;
    Ok(written)
}

/// One row of the results.
struct Row {
    seed: u64,
    arm: Arm,
    k: f64,
    sigma: f64,
    transport_s: f64,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    let value = |f: &str| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).cloned();
    let layers: usize = match value("--layers") {
        Some(s) => s.parse()?,
        None => 12,
    };
    let seeds: u64 = match value("--seeds") {
        Some(s) => s.parse()?,
        None => 1,
    };
    let arms: Vec<Arm> = match value("--arm").as_deref() {
        None | Some("both") => vec![Arm::Bound, Arm::FreeGas],
        Some("bound") => vec![Arm::Bound],
        Some("free-gas") => vec![Arm::FreeGas],
        Some(other) => return Err(format!("--arm {other}: both, bound or free-gas").into()),
    };
    // The run size: a preset's numbers, with the seed set per run.
    let (particles, inactive, active, size) = if has("--fast") {
        (5_000, 50, 120, "Fast-sized: 5000 x [50 + 120]")
    } else {
        (1_000, 20, 30, "Smoke-sized: 1000 x [20 + 30] (not a result to quote)")
    };
    let out = match value("--out") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/seker_sic_free_gas"),
    };
    std::fs::create_dir_all(&out)?;
    if let Err(e) = NuclearData::workspace_reference() {
        println!("No ENDF tapes: {e}. Clone with the reference data.");
        return Ok(());
    }
    let refl = bed::reflector_materials();
    let hardware = HardwareInfo::detect().headline();
    println!("Seker bed, N = {layers} layers ({:.3} cm), 300.15 K; arms {:?}; {size}; seeds 1..={seeds}", bed::loading_height_cm(layers), arms.iter().map(|a| a.label()).collect::<Vec<_>>());
    println!("hardware: {hardware}");

    // ── Build and assemble both arms, check them, draw ─────────────────────
    let build = |arm: Arm| -> Result<(bed::SekerBedCore, AssembledModel), Box<dyn std::error::Error>> {
        let core = bed::build(NuclearData::workspace_reference()?, &arm.materials(), &refl, &seker::FuelBall::Triso, layers, seker::T_K);
        let t = Instant::now();
        let a = core.model.assemble()?;
        println!("{} arm assembled in {:.1} s: {} nuclide entries", arm.label(), t.elapsed().as_secs_f64(), a.nuclides.len());
        Ok((core, a))
    };
    let (bound_core, bound) = build(Arm::Bound)?;
    let (free_core, free) = build(Arm::FreeGas)?;
    match check_arms(&bound, &free) {
        Ok(line) => println!("{line}"),
        Err(e) => return Err(format!("check 1 FAILED: {e}").into()),
    }
    let t = Instant::now();
    let pitch_t = seker::triso_pitch_cm(&Arm::FreeGas.materials(), &free_core.components.layer)?;
    let pictures = draw(&free, pitch_t, layers, &out)?;
    println!("check 2: {} pictures in {:.1} s:", pictures.len(), t.elapsed().as_secs_f64());
    for p in &pictures {
        println!("  {}", p.display());
    }
    if has("--geometry-only") {
        return Ok(());
    }

    // ── Run k, each arm at each seed ───────────────────────────────────────
    let mut rows: Vec<Row> = Vec::new();
    for &arm in &arms {
        let (core, a) = match arm {
            Arm::Bound => (&bound_core, &bound),
            Arm::FreeGas => (&free_core, &free),
        };
        let t = Instant::now();
        let nuclides: Vec<Nuclide> = a.load_nuclides(core.model.data())?;
        println!("\n{} arm: {} nuclides processed in {:.1} s", arm.label(), nuclides.len(), t.elapsed().as_secs_f64());
        for seed in 1..=seeds {
            let settings = PresetSettings::new(MCSettings::Custom(CustomRun { particles, inactive, active, seed }), None);
            let t = Instant::now();
            let run = a.keff_with(&nuclides, &settings)?;
            let k = run.keff();
            let row = Row { seed, arm, k: k.mean, sigma: k.std, transport_s: t.elapsed().as_secs_f64() };
            println!("  {} seed {seed}: k = {:.5} +- {:.5} ({:.0} s)", arm.label(), row.k, row.sigma, row.transport_s);
            rows.push(row);
        }
    }

    // ── The table and the worth ─────────────────────────────────────────────
    let mut csv = String::from("layers,seed,arm,k,sigma,transport_s,hardware\n");
    for r in &rows {
        csv.push_str(&format!("{layers},{},{},{:.6},{:.6},{:.1},\"{hardware}\"\n", r.seed, r.arm.label(), r.k, r.sigma, r.transport_s));
    }
    let deltas: Vec<(u64, f64, f64)> = (1..=seeds)
        .filter_map(|s| {
            let b = rows.iter().find(|r| r.seed == s && r.arm == Arm::Bound)?;
            let f = rows.iter().find(|r| r.seed == s && r.arm == Arm::FreeGas)?;
            Some((s, (f.k - b.k) * 1e5, (f.sigma * f.sigma + b.sigma * b.sigma).sqrt() * 1e5))
        })
        .collect();
    if !deltas.is_empty() {
        println!("\n{:>5} {:>18} {:>12}", "seed", "dk free-bound pcm", "sigma pcm");
        for (s, d, sd) in &deltas {
            println!("{s:>5} {d:>+18.0} {sd:>12.0}");
        }
        let n = deltas.len() as f64;
        let mean = deltas.iter().map(|d| d.1).sum::<f64>() / n;
        if deltas.len() > 1 {
            let var = deltas.iter().map(|d| (d.1 - mean) * (d.1 - mean)).sum::<f64>() / (n - 1.0);
            let sem = (var / n).sqrt();
            println!("\nSiC free gas minus bound: {mean:+.0} pcm, sem {sem:.0} pcm over {} seeds ({:.1} sigma)", deltas.len(), mean / sem);
        } else {
            println!("\nSiC free gas minus bound: {mean:+.0} +- {:.0} pcm, one seed (run --seeds N for a seed-to-seed error)", deltas[0].2);
        }
    }
    let csv_path = out.join("seker_sic_free_gas.csv");
    std::fs::write(&csv_path, csv)?;
    println!("table: {}", csv_path.display());
    println!("hardware: {hardware} (threads: the run's default)");
    Ok(())
}
