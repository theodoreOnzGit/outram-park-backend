// SPDX-License-Identifier: AGPL-3.0-only

//! **Writes `outram_tracks.json` for the OpenMC v0.16.0 track-by-track parity
//! cases** (`verification_and_validation/openmc_tracks_parity/`).
//!
//! The committed `openmc_tracks.json` files come from compiled OpenMC v0.16.0
//! running `<case>/openmc_inputs/run_<case>.py`. This example runs the same
//! four models through OutramMC with the same settings and writes the first 20
//! histories of generation 1 in the same layout, so `diff_tracks.py` can
//! compare them state by state. It was not committed with the first data
//! (2026-12-19, `a862545fc`); this is its replacement, written the same day.
//!
//! # What is matched to the OpenMC inputs, and why
//!
//! - **Settings**: `seed = 1`, 50 particles, 2 inactive + 3 active
//!   generations (only generation 1 is recorded), 293.6 K, analog. OpenMC's
//!   seeding is the default (`OpenMcSeeding`), so no seeding option is set.
//! - **Source**: each input's `openmc.stats.Box`, copied here, with the
//!   fissionable constraint and a 2 MeV discrete energy (the
//!   `sample_box_source_openmc` path).
//! - **Nuclear data**: the same ENDF/B-VIII.0 HDF5 library
//!   (`--hdf5-dir <library>/neutron`), the `294K` table (`temperature
//!   method = nearest` for 293.6 K). No `0K` elastic is read: OpenMC's
//!   `resonance_scattering` is off unless a run asks for it.
//! - **Nuclide order**: OpenMC numbers nuclides in order of first appearance,
//!   material by material (`Material::Material`, `src/material.cpp:236`), and
//!   the URR band draw of nuclide `i` is `future_prn(i, seeds[STREAM_URR])`
//!   (`src/nuclide.cpp:884`). The order here is built the same way from each
//!   input's materials, so `urr_xi(i, ..)` reads the same stream.
//! - **S(α,β)**: ~~`c_H_in_H2O.h5` is not read (no HDF5 thermal reader yet):
//!   H in H2O comes from `reference-data/endf/tsl-HinH2O.endf`~~ (gap 1 of
//!   the README; the tracks diverge below 10 eV until it is closed).
//!
//! # Track layout
//!
//! One JSON array, one object per history, `{"id": [1, 1, i], "states":
//! [...]}`, each state `{"r", "u", "E", "wgt", "ev"}` with every float printed
//! to 17 significant digits. `ev` is `Start` for the birth state and the
//! `TrackEvent` name for the rest. Only a source particle's own states are
//! kept: a secondary it creates is a separate track in OpenMC and is dropped
//! here.
//!
//! ```text
//! cargo run --release -p outram-mc-libs --example openmc_tracks_parity -- \
//!     --hdf5-dir /path/to/endfb-viii.0-hdf5/neutron [--case godiva|jemima|hst009|lct008|all] [--out DIR]
//! ```
//!
//! `main` and its file and argument handling are CLI glue (no test reaches
//! them, by the workspace's exception for `main`/CLI glue); the model
//! builders are the library's (`vv::godiva`, `vv::jemima`, `vv::hst009`,
//! `vv::lct008`), each tested there.

use njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide_selected;
use njoy_outram_park_fork::reference_data::reference_endf;
use outram_mc_libs::geometry::cell::{Cell, HalfSpaceSense, RegionToken};
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::{BoundaryType, Sphere, SurfaceKind};
use outram_mc_libs::geometry::universe::Universe;
use outram_mc_libs::material::material::{Material, NuclideComponent};
use outram_mc_libs::material::material_sab::{assign_material_sab, MaterialSab};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::material::thermal::ThermalScattering;
use outram_mc_libs::physics::compute::ComputeType;
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::track_output::TrackEvent;
use outram_mc_libs::physics::tracking_trace::TraceEvent;
use outram_mc_libs::physics::transport_csg::{CsgPowerIteration, SourceBox};
use outram_mc_libs::vv;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const TEMP_K: f64 = 293.6;
const N_TRACKED: usize = 20;

/// One case, assembled: geometry, materials, nuclides (S(α,β) bound copies
/// appended) and the OpenMC input's source box.
struct Case {
    geom: Geometry,
    materials: Vec<Material>,
    nuclides: Vec<Nuclide>,
    source: SourceBox,
}

/// OpenMC's nuclide numbering: first appearance over the materials in order.
fn openmc_order(materials: &[Vec<(String, f64)>]) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    for m in materials {
        for (n, _) in m {
            if !order.contains(n) {
                order.push(n.clone());
            }
        }
    }
    order
}

fn load(dir: &Path, name: &str) -> Nuclide {
    let read = match read_nuclide_selected(dir.join(format!("{name}.h5")), Some("294K"), &[]) {
        Ok(r) => r,
        Err(e) => panic!("read {name}.h5: {e}"),
    };
    match Nuclide::from_hdf5(&read, name) {
        Ok(n) => n,
        Err(e) => panic!("{name}: {e}"),
    }
}

fn h_in_h2o(neutron_dir: &Path) -> ThermalScattering {
    if let Some(lib_root) = neutron_dir.parent() {
        let h5_path = lib_root.join("thermal").join("c_H_in_H2O.h5");
        if h5_path.exists() {
            match njoy_outram_park_fork::hdf5::thermal_read::read_thermal_selected(
                &h5_path,
                Some("c_H_in_H2O"),
                Some("294K"),
            ) {
                Ok(t) => return ThermalScattering::from_hdf5_thermal(t),
                Err(e) => panic!("{}: {e}", h5_path.display()),
            }
        }
    }
    let path = match reference_endf("tsl-HinH2O.endf") {
        Some(p) => p,
        None => panic!("reference-data/endf/tsl-HinH2O.endf is missing"),
    };
    match ThermalScattering::from_endf_file(&path, 1, TEMP_K, "c_H_in_H2O") {
        Ok(t) => t,
        Err(e) => panic!("H in H2O: {e}"),
    }
}

/// Materials given as `(name, [(nuclide, atoms/b-cm)])` rows, nuclides
/// numbered in OpenMC's order and loaded from `dir`.
fn from_rows(dir: &Path, rows: &[(String, Vec<(String, f64)>)]) -> (Vec<Material>, Vec<Nuclide>, Vec<String>) {
    let comps: Vec<Vec<(String, f64)>> = rows.iter().map(|(_, c)| c.clone()).collect();
    let order = openmc_order(&comps);
    let nuclides: Vec<Nuclide> = order.iter().map(|n| load(dir, n)).collect();
    let materials = rows
        .iter()
        .enumerate()
        .map(|(i, (name, c))| Material {
            id: i as i32 + 1,
            name: name.clone(),
            temperature_kelvin: TEMP_K,
            components: c
                .iter()
                .map(|(n, d)| NuclideComponent {
                    nuclide_idx: match order.iter().position(|m| m == n) {
                        Some(i) => i,
                        // `order` is built from these same rows
                        None => panic!("{n} missing from the nuclide order"),
                    },
                    atom_density: *d,
                })
                .collect(),
        })
        .collect();
    (materials, nuclides, order)
}

fn rows_of(table: &[(&str, &[(&str, f64)])]) -> Vec<(String, Vec<(String, f64)>)> {
    table.iter().map(|(n, c)| (n.to_string(), c.iter().map(|(m, d)| (m.to_string(), *d)).collect())).collect()
}

fn godiva(dir: &Path) -> Case {
    let r = vv::godiva::RADIUS_CM;
    let rows = vec![(
        "Godiva HEU".to_string(),
        vv::godiva::NUCLIDES.iter().map(|(n, _, d)| (n.to_string(), *d)).collect::<Vec<_>>(),
    )];
    let (materials, nuclides, _) = from_rows(dir, &rows);
    let geom = Geometry {
        surfaces: vec![SurfaceKind::Sphere(Sphere { x0: 0.0, y0: 0.0, z0: 0.0, r, bc: BoundaryType::Vacuum })],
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
    Case { geom, materials, nuclides, source: SourceBox { lower: Position::new(-r, -r, -r), upper: Position::new(r, r, r) } }
}

fn jemima(dir: &Path) -> Case {
    let rows = rows_of(&vv::jemima::MATERIALS);
    let (materials, nuclides, order) = from_rows(dir, &rows);
    assert_eq!(order, ["U234", "U235", "U238"], "jemima's geometry indexes materials, not nuclides");
    let rc = vv::jemima::R_CORE;
    Case {
        geom: vv::jemima::geometry(),
        materials,
        nuclides,
        source: SourceBox { lower: Position::new(-rc, -rc, 7.62), upper: Position::new(rc, rc, 39.571) },
    }
}

fn hst009(dir: &Path) -> Case {
    let rows = rows_of(&vv::hst009::MATERIALS);
    let (materials, nuclides, order) = from_rows(dir, &rows);
    let h1 = match order.iter().position(|n| n == "H1") {
        Some(i) => i,
        None => panic!("HST-009 has no H1"),
    };
    let entries = MaterialSab::for_materials_containing(&materials, h1, 0, &[]);
    let (materials, nuclides) = match assign_material_sab(&materials, &nuclides, &[h_in_h2o(dir)], &entries) {
        Ok(x) => x,
        Err(e) => panic!("S(a,b): {e}"),
    };
    let r = vv::hst009::R_SOLUTION;
    Case {
        geom: vv::hst009::geometry(),
        materials,
        nuclides,
        source: SourceBox { lower: Position::new(-r, -r, -r), upper: Position::new(r, r, r) },
    }
}

fn lct008(dir: &Path) -> Case {
    use vv::lct008 as m;
    let case = m::Case::One;
    let spec = m::parse_materials(case.materials_xml());
    let comps: Vec<Vec<(String, f64)>> = spec.iter().map(|s| s.nuclides.clone()).collect();
    let order = openmc_order(&comps);
    let slots: BTreeMap<String, usize> = order.iter().enumerate().map(|(i, n)| (n.clone(), i)).collect();
    let nuclides: Vec<Nuclide> = order.iter().map(|n| load(dir, n)).collect();
    let (materials, _) = m::build_materials(&spec, &slots, &BTreeMap::new(), false);
    let (geom, _) = m::build_geometry_and_model(case, &materials, true);
    let (materials, nuclides) = m::assign_spec_sab(&spec, &materials, &nuclides, &slots, Some(&h_in_h2o(dir)));
    Case {
        geom,
        materials,
        nuclides,
        source: SourceBox { lower: Position::new(-12.2682, -12.2682, -50.0), upper: Position::new(12.2682, 12.2682, 50.0) },
    }
}

fn num(x: f64) -> String {
    format!("{x:.17}")
}

/// Generation 1's first [`N_TRACKED`] source particles, as JSON.
fn tracks_json(c: &Case) -> String {
    let settings = KeffSettings {
        n_particles: 50,
        n_inactive: 2,
        n_active: 3,
        temperature_k: TEMP_K,
        seed: 1,
        compute: ComputeType::CpuSingleThread,
        ..KeffSettings::default()
    };
    let mut it = CsgPowerIteration::new(&c.geom, &c.materials, &c.nuclides, c.source, &settings);
    let starts = it.source_positions();
    let mut tracks: Vec<Vec<String>> = Vec::new();
    let mut in_primary = false;
    let state = |r: Position, u: (f64, f64, f64), e: f64, w: f64, ev: &str| {
        format!(
            "{{\"r\":[{},{},{}],\"u\":[{},{},{}],\"E\":{},\"wgt\":{},\"ev\":\"{ev}\"}}",
            num(r.x), num(r.y), num(r.z), num(u.0), num(u.1), num(u.2), num(e), num(w)
        )
    };
    let report = it.step_traced(&c.geom, &c.materials, &c.nuclides, |ev| match ev {
        TraceEvent::Start { r, u, e } => {
            let k = tracks.len();
            in_primary = k < starts.len() && starts[k] == r;
            if in_primary {
                tracks.push(vec![state(r, (u.u, u.v, u.w), e, 1.0, "Start")]);
            }
        }
        TraceEvent::State(s) if in_primary => {
            let ev = match s.event {
                TrackEvent::Born => "Born",
                TrackEvent::SurfaceCrossing => "SurfaceCrossing",
                TrackEvent::Scatter => "Scatter",
                TrackEvent::Fission => "Fission",
                TrackEvent::Absorption => "Absorption",
                TrackEvent::Rouletted => "Rouletted",
                TrackEvent::Leak => "Leak",
                TrackEvent::Lost => "Lost",
            };
            if let Some(t) = tracks.last_mut() {
                t.push(state(s.r, (s.u.u, s.u.v, s.u.w), s.energy, s.weight, ev));
            }
        }
        _ => {}
    });
    if report.is_none() {
        panic!("generation 1 did not run");
    }
    let mut out = String::from("[\n");
    for (i, t) in tracks.iter().take(N_TRACKED).enumerate() {
        let sep = if i + 1 < N_TRACKED.min(tracks.len()) { "," } else { "" };
        let _ = writeln!(out, "  {{\"id\": [1, 1, {}], \"states\": [{}]}}{sep}", i + 1, t.join(","));
    }
    out.push_str("]\n");
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let dir = match arg("--hdf5-dir") {
        Some(d) => PathBuf::from(d),
        None => panic!("--hdf5-dir <library>/neutron is required"),
    };
    let out = arg("--out").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("verification_and_validation/openmc_tracks_parity"),
        PathBuf::from,
    );
    let which = arg("--case").unwrap_or_else(|| "all".into());
    for name in ["godiva", "jemima", "hst009", "lct008"] {
        if which != "all" && which != name {
            continue;
        }
        let t = std::time::Instant::now();
        let case = match name {
            "godiva" => godiva(&dir),
            "jemima" => jemima(&dir),
            "hst009" => hst009(&dir),
            _ => lct008(&dir),
        };
        let json = tracks_json(&case);
        let path = out.join(name).join("outram_tracks.json");
        if let Err(e) = std::fs::write(&path, json) {
            panic!("write {}: {e}", path.display());
        }
        println!("{name}: {} nuclides, wrote {} in {:.1} s", case.nuclides.len(), path.display(), t.elapsed().as_secs_f64());
    }
}
