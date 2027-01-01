// SPDX-License-Identifier: AGPL-3.0-only

//! **OutramMC on the HTR-10 model from OpenMC's own `model.xml`, surface tracked**:
//! `k` of every generation, inactive and active, by every estimator.
//!
//! The geometry, materials, source and run settings are all read from the file
//! OpenMC runs (`openmc_xml`), and the nuclear data from the same HDF5 library.
//! Single thread. `materials` and `record` are reached by
//! `tests/htr10_full_bed_openmc.rs`; `main` and `draw` are CLI glue.
//!
//! ```bash
//! cargo run --release -p outram-mc-libs --example seker_bed_xml_keff -- \
//!     model.xml /path/to/endfb-viii.0-hdf5 record.txt [PICTURE_DIR]
//! ```
//!
//! With `PICTURE_DIR`, slices of the geometry as assembled from the file are
//! drawn there first, coloured by material.
//!
//! The record has, per generation: `k` (bit pattern and value: the
//! track-length estimate), a fingerprint of the fission bank and of the next
//! source in the layout of `dump_parity.py`, the collision, absorption and
//! track-length estimators, OpenMC's combined estimate over the active
//! generations so far, and the wall time. Method and results:
//! `verification_and_validation/seker_bed_openmc/README.md`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide_selected;
use njoy_outram_park_fork::hdf5::thermal_read::read_thermal_selected;
use outram_mc_libs::geometry::plot::{render_material_slice, PlotBasis, Rgb, SlicePlot};
use outram_mc_libs::geometry::cell::SurfaceToken;
use outram_mc_libs::geometry::position::{Direction, Position};
use outram_mc_libs::material::material::{Material, NuclideComponent};
use outram_mc_libs::material::material_sab::{assign_material_sab, MaterialSab};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::material::thermal::ThermalScattering;
use outram_mc_libs::openmc_xml::{self, SourceSpace, XmlModel};
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::transport_csg::{
    BankedSite, CsgPowerIteration, ExtraScoring, SourceBox,
};
use sha2::{Digest, Sha256};

/// Stop with a message: every failure here is a bad input.
fn fail(what: String) -> ! {
    eprintln!("seker_bed_xml_keff: {what}");
    std::process::exit(1)
}

/// The nuclides an S(a,b) table applies to.
fn bound_nuclides(table: &str) -> &'static [&'static str] {
    match table {
        "c_Graphite" | "c_Graphite_10p" | "c_Graphite_30p" | "c_C_in_SiC" => &["C12", "C13"],
        "c_Si_in_SiC" => &["Si28", "Si29", "Si30"],
        "c_H_in_H2O" => &["H1"],
        "c_U_in_UO2" => &["U234", "U235", "U238"],
        "c_O_in_UO2" => &["O16", "O17", "O18"],
        "c_Fe56" => &["Fe56"],
        "c_Al27" => &["Al27"],
        other => fail(format!("S(a,b) table `{other}` is not mapped to a nuclide")),
    }
}

/// The table's temperature nearest 300.15 K, as OpenMC's `nearest` picks it.
fn thermal(library: &Path, table: &str) -> ThermalScattering {
    let path = library.join("thermal").join(format!("{table}.h5"));
    let mut last = String::new();
    for label in ["300K", "296K", "294K"] {
        match read_thermal_selected(&path, None, Some(label)) {
            Ok(read) => return ThermalScattering::from_hdf5_thermal(read),
            Err(e) => last = e.to_string(),
        }
    }
    fail(format!("{}: {last}", path.display()))
}

fn nuclide(library: &Path, name: &str, resonance_scattering: bool) -> Nuclide {
    let path = library.join("neutron").join(format!("{name}.h5"));
    // The 0 K elastic is what resonance scattering samples from.
    let zero: &[&str] = if resonance_scattering { &["0K"] } else { &[] };
    let read = match read_nuclide_selected(&path, Some("294K"), zero) {
        Ok(read) => read,
        Err(_) => match read_nuclide_selected(&path, Some("294K"), &[]) {
            Ok(read) => read,
            Err(e) => fail(format!("{}: {e}", path.display())),
        },
    };
    match Nuclide::from_hdf5(&read, name) {
        Ok(built) => built,
        Err(e) => fail(format!("{name}: {e}")),
    }
}

pub fn materials(model: &XmlModel, library: &Path) -> (Vec<Material>, Vec<Nuclide>) {
    let mut names: Vec<String> = Vec::new();
    let mut materials = Vec::new();
    for card in &model.materials {
        let densities = match card.atom_densities(|_| None) {
            Ok(densities) => densities,
            Err(e) => fail(format!("material {}: {e}", card.id)),
        };
        let components = densities
            .into_iter()
            .map(|(name, atom_density)| {
                let nuclide_idx = names.iter().position(|n| *n == name).unwrap_or_else(|| {
                    names.push(name);
                    names.len() - 1
                });
                NuclideComponent {
                    nuclide_idx,
                    atom_density,
                }
            })
            .collect();
        materials.push(Material { composition: Default::default(),
            id: card.id,
            name: card.name.clone(),
            components,
            temperature_kelvin: card.temperature.unwrap_or(model.settings.temperature_default),
            isotropic_in_lab: Vec::new(),
        });
    }
    let nuclides: Vec<Nuclide> = names
        .iter()
        .map(|n| nuclide(library, n, model.settings.resonance_scattering))
        .collect();

    let mut tables: BTreeMap<String, usize> = BTreeMap::new();
    let mut loaded = Vec::new();
    let mut entries = Vec::new();
    for (material, card) in model.materials.iter().enumerate() {
        for (table, fraction) in &card.sab {
            let index = *tables.entry(table.clone()).or_insert_with(|| {
                loaded.push(thermal(library, table));
                loaded.len() - 1
            });
            for bound in bound_nuclides(table) {
                let present = materials[material]
                    .components
                    .iter()
                    .any(|c| names[c.nuclide_idx] == *bound);
                if let (true, Some(nuclide)) = (present, names.iter().position(|n| n == bound)) {
                    entries.push(MaterialSab {
                        material,
                        nuclide,
                        table: index,
                        fraction: *fraction,
                    });
                }
            }
        }
    }
    match assign_material_sab(&materials, &nuclides, &loaded, &entries) {
        Ok(assigned) => assigned,
        Err(e) => fail(format!("S(a,b): {e}")),
    }
}

/// Slices through the assembled geometry: the whole core, the bed, a ball and
/// the particles inside it.
/// A point in a fuel kernel near the bed's middle: the first of a fixed grid
/// (0.02 cm, finer than the kernel) inside material 1.
fn fuel_point(geometry: &outram_mc_libs::geometry::geometry::Geometry) -> [f64; 3] {
    let u = Direction { u: 0.48, v: 0.6, w: 0.64 };
    let steps = |n: i32| (-n..=n).map(|i| 0.02 * f64::from(i));
    steps(100)
        .flat_map(|dz| steps(300).map(move |x| (x, 3.0 + dz)))
        .flat_map(|(x, z)| steps(300).map(move |y| [x, y, z]))
        .find(|p| {
            geometry
                .locate(Position::new(p[0], p[1], p[2]), u, SurfaceToken::NONE)
                .and_then(|path| path.material)
                == Some(0)
        })
        .unwrap_or([0.0, 0.0, 3.0])
}

fn draw(model: &XmlModel, folder: &Path) {
    let geometry = &model.geometry.geometry;
    let colours = [
        (200, 40, 40),
        (240, 180, 60),
        (60, 160, 90),
        (40, 80, 160),
        (130, 90, 170),
        (150, 150, 150),
        (255, 255, 255),
        (90, 90, 90),
        (140, 100, 60),
        (0, 160, 170),
        (230, 110, 180),
        (170, 200, 60),
        (110, 60, 40),
        (60, 60, 160),
        (250, 130, 40),
        (20, 20, 20),
    ];
    let legend: Vec<(Rgb, &str)> = model
        .materials
        .iter()
        .zip(colours.iter().cycle())
        .map(|(card, &(r, g, b))| (Rgb::new(r, g, b), card.name.as_str()))
        .collect();
    for (name, basis, origin, width, pixels) in [
        ("core_xz", PlotBasis::Xz, [0.0, 0.0, 46.8], [400.0, 620.0], [800, 1240]),
        ("bed_xy", PlotBasis::Xy, [0.0, 0.0, 3.0], [190.0, 190.0], [1200, 1200]),
        ("bed_xz", PlotBasis::Xz, [0.0, 0.0, 15.0], [40.0, 30.0], [1200, 900]),
        ("balls_xy", PlotBasis::Xy, [0.0, 0.0, 3.0], [20.0, 20.0], [1200, 1200]),
        // Through a row of particle centres inside a fuel ball.
        ("particles_xy", PlotBasis::Xy, fuel_point(geometry), [1.2, 1.2], [1200, 1200]),
    ] {
        let plot = SlicePlot {
            origin: Position::new(origin[0], origin[1], origin[2]),
            basis,
            width,
            pixels,
            level: None,
            show_overlaps: true,
            meshlines: None,
        };
        let title = format!("{name}: {} x {} cm, from model.xml", width[0], width[1]);
        let (_, image) = render_material_slice(geometry, &plot, &legend, &title);
        let path = folder.join(format!("{name}.png"));
        if let Err(e) = std::fs::create_dir_all(folder).and_then(|()| image.write_png(&path)) {
            fail(format!("{}: {e}", path.display()));
        }
    }
}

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

/// The per-batch record of a surface-tracked eigenvalue run, one `line` at a
/// time, in the layout `seker_fingerprint.py` writes for OpenMC.
pub fn record(
    geometry: &outram_mc_libs::geometry::geometry::Geometry,
    materials: &[Material],
    nuclides: &[Nuclide],
    source: SourceBox,
    settings: &KeffSettings,
    load_seconds: f64,
    line: &mut impl FnMut(String),
) {
    let (inactive, active) = (settings.n_inactive, settings.n_active);
    let mut run = CsgPowerIteration::new(
        geometry,
        materials,
        nuclides,
        source,
        settings,
    )
    .with_bank_capture();
    let mut scoring = ExtraScoring::new().with_k_estimators();
    line(format!(
        "# OutramMC surface tracked, 1 thread; particles {} inactive {inactive} active {active} seed {}",
        settings.n_particles, settings.seed
    ));
    line(format!("load_seconds {load_seconds:.1}"));
    line(format!("source 0 {}", fingerprint(&run.source_sites(), false)));
    let n = settings.n_particles as f64;
    let transport = Instant::now();
    for batch in 1..=inactive + active {
        let clock = Instant::now();
        let Some((report, _)) = run.step_scored(geometry, materials, nuclides, &mut scoring)
        else {
            fail(format!("batch {batch} did not run"));
        };
        let seconds = clock.elapsed().as_secs_f64();
        let Some(k) = scoring.take_k_estimators() else {
            fail("the k estimators are off".into());
        };
        scoring.discard();
        line(format!("k {batch} {:016x} {}", report.k.to_bits(), report.k));
        line(format!("fission {batch} {}", fingerprint(run.fission_bank(), true)));
        if batch < inactive + active {
            line(format!("next {batch} {}", fingerprint(&run.source_sites(), false)));
        }
        // From the fourth active generation, where the combination is defined.
        let combined = match run.k_combined() {
            Some((mean, std)) if batch > inactive + 3 => format!("{mean} {std}"),
            _ => "- -".into(),
        };
        line(format!(
            "gen {batch} {} {} {} {} {} {combined} {seconds:.3}",
            if report.active { "active" } else { "inactive" },
            report.k,
            k.collision / n,
            k.absorption / n,
            k.tracklength / n,
        ));
    }
    line(format!("transport_seconds {:.1}", transport.elapsed().as_secs_f64()));
}

fn main() {
    let start = Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (model_file, library, out_file, pictures) = match args.as_slice() {
        [model, library, out] => (model, library, out, None),
        [model, library, out, pictures] => (model, library, out, Some(pictures)),
        _ => fail("usage: model.xml LIBRARY_DIR OUT [PICTURE_DIR]".into()),
    };
    let text = match std::fs::read_to_string(model_file) {
        Ok(text) => text,
        Err(e) => fail(format!("{model_file}: {e}")),
    };
    let model = match openmc_xml::read_model(&text) {
        Ok(model) => model,
        Err(e) => fail(format!("{model_file}: {e}")),
    };
    if let Some(folder) = pictures {
        draw(&model, Path::new(folder));
    }
    let (materials, nuclides) = materials(&model, Path::new(library));
    let Some(SourceSpace::Box {
        lower,
        upper,
        only_fissionable,
    }) = model.settings.source
    else {
        fail("the deck has no box source".into());
    };
    let inactive = model.settings.inactive;
    let active = model.settings.batches.saturating_sub(inactive);
    let settings = KeffSettings {
        n_particles: model.settings.particles,
        n_inactive: inactive,
        n_active: active,
        seed: model.settings.seed,
        source_only_fissionable: only_fissionable,
        ..KeffSettings::default()
    };
    let mut settings = settings;
    let log = outram_mc_libs::physics::track_output::TrackLog::new(1000, 1_000_000);
    if std::env::var("TRACKS_OUT").is_ok() {
        settings.track_log = Some(log.clone());
    }
    let geometry = &model.geometry.geometry;
    let mut out = match std::fs::File::create(out_file) {
        Ok(out) => out,
        Err(e) => fail(format!("{out_file}: {e}")),
    };
    let mut line = |text: String| {
        println!("{text}");
        if let Err(e) = writeln!(out, "{text}") {
            fail(format!("{out_file}: {e}"));
        }
    };
    let load_seconds = start.elapsed().as_secs_f64();
    record(geometry, &materials, &nuclides, SourceBox { lower, upper }, &settings, load_seconds, &mut line);
}
