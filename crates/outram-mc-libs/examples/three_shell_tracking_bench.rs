// SPDX-License-Identifier: AGPL-3.0-only
//! Cost and k of surface against hybrid (delta) tracking on the reflective
//! three-shell sphere of `tests/delta_tracking_audit.rs`, on the ENDF/B-VIII.0
//! tapes of `reference-data/endf/`; `openmc_inputs/three_shell.py` runs the
//! same case. Record:
//! `verification_and_validation/three_shell_tracking/README.md`.
//!
//! `cargo run --release -p outram-mc-libs --example three_shell_tracking_bench
//! -- [particles inactive active]`. `main` glue: no test reaches it.

use std::time::Instant;

use njoy_outram_park_fork::reference_data::reference_endf;
use outram_mc_libs::geometry::cell::{inside, outside, Cell, CellFill};
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::{BoundaryType, SurfaceKind};
use outram_mc_libs::geometry::universe::Universe;
use outram_mc_libs::material::material::{Material, NuclideComponent};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::outrammc::Model;
use outram_mc_libs::pebble_beds::delta_tracking::Majorant;
use outram_mc_libs::physics::keff::{ComputeType, KeffSettings};
use outram_mc_libs::physics::transport_csg::SourceBox;
use uom::si::f64::ThermodynamicTemperature;
use uom::si::thermodynamic_temperature::kelvin;

const T_K: f64 = 293.6;
const TAPES: [(&str, &str); 3] = [
    ("U235", "n-092_U_235-ENDF8.0.endf"),
    ("U238", "n-092_U_238.endf"),
    ("C12", "n-006_C_012-ENDF8.0.endf"),
];

/// Fuel (r < 2), graphite (2 < r < 3), dilute graphite (3 < r < 5), reflective.
fn geometry(delta: bool) -> Geometry {
    let sphere = |r, bc| SurfaceKind::sphere(0.0, 0.0, 0.0, r, bc);
    let root = Cell::fill(1, inside(0).tokens(), CellFill::Universe(1), Position::ZERO);
    Geometry {
        surfaces: vec![
            sphere(5.0, BoundaryType::Reflective),
            sphere(2.0, BoundaryType::Transmissive),
            sphere(3.0, BoundaryType::Transmissive),
        ],
        cells: vec![
            Cell::material(10, inside(1).tokens(), 0, None),
            Cell::material(11, (outside(1) & inside(2)).tokens(), 1, None),
            Cell::material(12, outside(2).tokens(), 2, None),
            if delta { root.delta_tracked(0) } else { root },
        ],
        universes: vec![Universe::new(0, vec![3]), Universe::new(1, vec![0, 1, 2])],
        lattices: vec![],
        root_universe: 0,
        albedos: Vec::new(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, default: usize| match args.get(i) {
        None => default,
        Some(a) => match a.parse() {
            Ok(n) => n,
            // A mistyped run size must not become a different run.
            Err(e) => panic!("argument {a}: {e}"),
        },
    };
    let (n, inactive, active) = (number(0, 5000), number(1, 10), number(2, 50));
    let nuclides: Vec<Nuclide> = TAPES
        .iter()
        .map(|(name, tape)| {
            // Without the data there is nothing to run.
            let path = match reference_endf(tape) {
                Some(p) => p,
                None => panic!("missing reference tape {tape}"),
            };
            match Nuclide::from_endf_file(&path, name, ThermodynamicTemperature::new::<kelvin>(T_K), 0.001) {
                Ok(nuc) => nuc,
                Err(e) => panic!("{tape}: {e}"),
            }
        })
        .collect();
    let comp = NuclideComponent::new;
    let materials = vec![
        Material::new(1, "fuel", vec![comp(0, 4.0e-4), comp(1, 4.0e-3), comp(2, 5.0e-2)], T_K),
        Material::new(2, "graphite", vec![comp(2, 8.0e-2)], T_K),
        Material::new(3, "dilute gas", vec![comp(2, 1.0e-5)], T_K),
    ];
    let majorant = Majorant::bounding(&materials, &nuclides, 1.0e-5, 2.0e7, 1024, 8, 0.01);
    let source = SourceBox {
        lower: Position::new(-5.0, -5.0, -5.0),
        upper: Position::new(5.0, 5.0, 5.0),
    };
    let settings = KeffSettings {
        temperature_k: T_K,
        compute: ComputeType::CpuSingleThread,
        ..KeffSettings::new(n, inactive, active).seed(5)
    };
    println!("hardware: {}", outram_mc_libs::perf_report::HardwareInfo::detect().headline());
    println!("{n} particles x [{inactive} + {active}], 1 thread");
    for (label, delta) in [("surface", false), ("hybrid", true)] {
        let mut model = Model::from_parts(&geometry(delta), &materials, source, &settings);
        if delta {
            model = model.majorants(std::slice::from_ref(&majorant));
        }
        let start = Instant::now();
        let r = match model.run(&nuclides) {
            Ok(r) => r,
            Err(e) => panic!("{label}: {e}"),
        };
        println!(
            "{label:8} {:8.2} s  k {:.5} +/- {:.5}  collisions {}  virtual {}",
            start.elapsed().as_secs_f64(),
            r.k_mean,
            r.k_std,
            r.collisions,
            r.virtual_collisions
        );
    }
}
