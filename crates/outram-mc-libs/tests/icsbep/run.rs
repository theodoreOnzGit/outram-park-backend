// SPDX-License-Identifier: AGPL-3.0-only

//! Run one translated model on the same HDF5 library OpenMC used and judge it
//! against OpenMC's pinned result.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide_selected;
use njoy_outram_park_fork::hdf5::thermal_read::read_thermal_selected;
use outram_mc_libs::geometry::plot::{render_material_slice, PlotBasis, SlicePlot};
use outram_mc_libs::material::material::{Material, NuclideComponent};
use outram_mc_libs::material::material_sab::{assign_material_sab, MaterialSab};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::material::thermal::ThermalScattering;
use outram_mc_libs::physics::compute::ThreadCount;
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::outrammc;
use outram_mc_libs::physics::transport_csg::SourceBox;

use crate::model::{self, Model, TEMPERATURE_K};

/// The same histories as `run_openmc.py`.
const PARTICLES: usize = 10_000;
const INACTIVE: usize = 25;
const ACTIVE: usize = 100;

/// Sigmas of the combined statistical uncertainty allowed between the codes.
/// Fixed before the first comparison. Over ~380 cases about one exceeds it by
/// chance.
const GATE_SIGMA: f64 = 3.0;

/// OpenMC's result for one model, `(value, sigma)`.
pub struct Pin {
    pub model: &'static str,
    pub k_combined: (f64, f64),
    pub k_collision: (f64, f64),
    pub k_track: (f64, f64),
    pub k_absorption: (f64, f64),
    pub leakage: (f64, f64),
}

fn library() -> PathBuf {
    match std::env::var_os("OUTRAM_ICSBEP_XS") {
        Some(dir) => PathBuf::from(dir),
        None => panic!(
            "set OUTRAM_ICSBEP_XS to OpenMC's ENDF/B-VIII.0 HDF5 library folder \
             (the one holding neutron/ and thermal/); see the suite README"
        ),
    }
}

/// Each nuclide is read once per test process.
fn nuclide(name: &str) -> Nuclide {
    static CACHE: OnceLock<Mutex<BTreeMap<String, Nuclide>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(n) = cache.get(name) {
        return n.clone();
    }
    let path = library().join("neutron").join(format!("{name}.h5"));
    // The 0 K elastic (resonance scattering) is there for some nuclides only.
    let read = match read_nuclide_selected(&path, Some("294K"), &["0K"]) {
        Ok(read) => read,
        Err(_) => match read_nuclide_selected(&path, Some("294K"), &[]) {
            Ok(read) => read,
            Err(e) => panic!("{}: {e}", path.display()),
        },
    };
    let built = match Nuclide::from_hdf5(&read, name) {
        Ok(built) => built,
        Err(e) => panic!("{name}: {e}"),
    };
    cache.insert(name.to_string(), built.clone());
    built
}

/// The S(a,b) table nearest 293.6 K, as OpenMC's `nearest` picks it.
fn thermal(table: &str) -> ThermalScattering {
    let path = library().join("thermal").join(format!("{table}.h5"));
    let mut last = String::new();
    for label in ["294K", "293K", "296K"] {
        match read_thermal_selected(&path, None, Some(label)) {
            Ok(read) => return ThermalScattering::from_hdf5_thermal(read),
            Err(e) => last = e.to_string(),
        }
    }
    panic!("{}: {last}", path.display())
}

/// The nuclides a table applies to (the file's `nuclides` attribute).
fn bound_nuclides(table: &str) -> &'static [&'static str] {
    match table {
        "c_H_in_H2O" | "c_H_in_CH2" => &["H1"],
        "c_D_in_D2O" => &["H2"],
        "c_Graphite" => &["C12", "C13"],
        "c_Be" | "c_Be_in_BeO" => &["Be9"],
        // The table's own `nuclides` list, which OpenMC applies it to
        // (gh:#2197: O17 was left free, short by 0.119 b at 4.7 eV).
        "c_O_in_BeO" => &["O16", "O17", "O18"],
        other => panic!("S(a,b) table `{other}` is not mapped to a nuclide"),
    }
}

pub fn materials(model: &Model) -> (Vec<Material>, Vec<Nuclide>) {
    let mut names: Vec<&str> = Vec::new();
    let mut materials = Vec::new();
    for card in &model.materials {
        let components = card
            .nuclides
            .iter()
            .map(|(name, density)| {
                let nuclide_idx = names.iter().position(|n| n == name).unwrap_or_else(|| {
                    names.push(name);
                    names.len() - 1
                });
                NuclideComponent {
                    nuclide_idx,
                    atom_density: *density,
                }
            })
            .collect();
        materials.push(Material {
            id: card.id,
            name: card.name.clone(),
            components,
            temperature_kelvin: TEMPERATURE_K,
        });
    }
    let nuclides: Vec<Nuclide> = names.iter().map(|n| nuclide(n)).collect();

    let mut table_names: Vec<&str> = Vec::new();
    let mut entries = Vec::new();
    for (material, card) in model.materials.iter().enumerate() {
        for table in &card.sab {
            let index = table_names
                .iter()
                .position(|t| t == table)
                .unwrap_or_else(|| {
                    table_names.push(table);
                    table_names.len() - 1
                });
            for bound in bound_nuclides(table) {
                let present = card.nuclides.iter().any(|(n, _)| n == bound);
                if let (true, Some(nuclide)) = (present, names.iter().position(|n| n == bound)) {
                    entries.push(MaterialSab {
                        material,
                        nuclide,
                        table: index,
                        fraction: 1.0,
                    });
                }
            }
        }
    }
    let tables: Vec<ThermalScattering> = table_names.iter().map(|t| thermal(t)).collect();
    match assign_material_sab(&materials, &nuclides, &tables, &entries) {
        Ok(assigned) => assigned,
        Err(e) => panic!("S(a,b): {e}"),
    }
}

/// With `OUTRAM_ICSBEP_PLOTS` set, draw x-y and x-z slices of what was built.
fn draw(model: &Model, name: &str) {
    let Some(folder) = std::env::var_os("OUTRAM_ICSBEP_PLOTS") else {
        return;
    };
    let folder = PathBuf::from(folder);
    let (low, high) = model.bounds;
    let centre = outram_mc_libs::geometry::position::Position::new(
        0.5 * (low.x + high.x),
        0.5 * (low.y + high.y),
        0.5 * (low.z + high.z),
    );
    let flat = name.replace('/', "__");
    for (basis, tag, a, b) in [
        (PlotBasis::Xy, "xy", high.x - low.x, high.y - low.y),
        (PlotBasis::Xz, "xz", high.x - low.x, high.z - low.z),
    ] {
        let width = 1.05 * a.max(b);
        let plot = SlicePlot {
            origin: centre,
            basis,
            width: [width, width],
            pixels: [600, 600],
            level: None,
            show_overlaps: true,
            meshlines: None,
        };
        let title = format!("{name} {tag}, {width:.1} cm square");
        let (_, image) = render_material_slice(&model.geometry, &plot, &[], &title);
        let path = folder.join(format!("{flat}_{tag}.png"));
        if let Err(e) = std::fs::create_dir_all(&folder).and_then(|()| image.write_png(&path)) {
            panic!("{}: {e}", path.display());
        }
    }
}

/// Run `pin.model` and require k within [`GATE_SIGMA`] of OpenMC's combined k.
pub fn check(pin: &Pin) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../upstream/mit-crpg-benchmarks/icsbep")
        .join(pin.model);
    let model = model::load(&dir);
    draw(&model, pin.model);
    let (materials, nuclides) = materials(&model);
    let settings = KeffSettings {
        n_particles: PARTICLES,
        n_inactive: INACTIVE,
        n_active: ACTIVE,
        source_only_fissionable: model.source_only_fissionable,
        ..KeffSettings::default()
    };
    let source = SourceBox {
        lower: model.source_box.0,
        upper: model.source_box.1,
    };
    let clock = std::time::Instant::now();
    let run = outrammc::Model::from_parts(&model.geometry, &materials, source, &settings)
        .threads(ThreadCount::Auto)
        .run(&nuclides);
    let seconds = clock.elapsed().as_secs_f64();
    // A dead fission source or too many lost particles is an `Err`.
    let result = match run {
        Ok(result) => result,
        Err(e) => panic!("{}: {e}", pin.model),
    };
    let (k, sigma) = result
        .k_combined
        .unwrap_or((result.k_mean, result.k_std));
    let (k_openmc, sigma_openmc) = pin.k_combined;
    let delta_pcm = (k - k_openmc) * 1.0e5;
    let z = (k - k_openmc) / sigma.hypot(sigma_openmc);
    let leakage = (result.leak_vacuum + result.leak_infinity) as f64 / result.histories as f64;
    // One greppable line per case; the workflow collects them.
    println!(
        "ICSBEP\t{}\t{k:.5}\t{sigma:.5}\t{k_openmc:.5}\t{sigma_openmc:.5}\t{delta_pcm:.0}\t{z:.2}\t{leakage:.5}\t{:.5}\t{seconds:.0}",
        pin.model, pin.leakage.0
    );
    assert!(
        z.abs() <= GATE_SIGMA,
        "{}: k = {k:.5} +/- {sigma:.5}, OpenMC {k_openmc:.5} +/- {sigma_openmc:.5} \
         ({delta_pcm:+.0} pcm, {z:+.1} sigma; OpenMC collision/track/absorption \
         {:?} {:?} {:?}, leakage {:.4} against ours {leakage:.4})",
        pin.model,
        pin.k_collision,
        pin.k_track,
        pin.k_absorption,
        pin.leakage.0,
    );
}

/// Every model not covered elsewhere translates, without transporting it.
/// With `OUTRAM_ICSBEP_PLOTS` set it draws them all.
#[test]
#[ignore = "ICSBEP suite: on demand, see the suite README"]
fn every_model_translates() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../upstream/mit-crpg-benchmarks/icsbep");
    let mut dirs = Vec::new();
    model_dirs(&root, &mut dirs);
    let mut translated = 0;
    for dir in dirs {
        let case = dir.strip_prefix(&root).unwrap_or(&dir);
        if ALREADY.iter().any(|a| case.starts_with(a)) {
            continue;
        }
        let model = model::load(&dir);
        assert!(!model.materials.is_empty(), "{}", case.display());
        draw(&model, &case.to_string_lossy());
        translated += 1;
    }
    assert_eq!(translated, 380);
}

/// Benchmarks the crate already runs elsewhere, as in `run_openmc.py`.
const ALREADY: [&str; 4] = [
    "heu-met-fast-001",
    "ieu-met-fast-002",
    "heu-sol-therm-009",
    "leu-comp-therm-008",
];

fn model_dirs(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => panic!("{}: {e}", dir.display()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            model_dirs(&path, out);
        } else if path.file_name().is_some_and(|n| n == "materials.xml") {
            out.push(dir.to_path_buf());
        }
    }
    out.sort();
}
