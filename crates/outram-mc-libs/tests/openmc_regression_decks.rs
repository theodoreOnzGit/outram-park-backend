//! **OpenMC's own nested and hexagonal lattice regression decks, run by both
//! codes** (gh:#2201; maintainer, 2026-12-23: "look for one with nested
//! lattices that tests something equivalent").
//!
//! # Methodology
//!
//! Each deck is OpenMC v0.16.0's `tests/regression_tests/<name>/inputs_true.dat`
//! (`617d35a`), rebuilt here by hand: same surfaces, cells, universes, region
//! order, particle and batch counts, seed and source. Both codes read the
//! openmc.org ENDF/B-VIII.0 HDF5 library at 294 K; natural carbon becomes C12
//! in both. Atom densities are the ones OpenMC computed (its summary file).
//! OpenMC runs one thread with PETIR's maths shim; script and licence:
//! `verification_and_validation/openmc_regression_decks/openmc_inputs/`.
//! Pass: every generation's `k`, bit for bit.
//!
//! These are **not** OpenMC's `results_true.dat` numbers: those use its NNDC
//! test library, which this crate does not have.
//!
//! | deck | what it exercises | generations |
//! |---|---|---|
//! | `lattice_multiple` | a rectangular lattice in a rectangular lattice, reflective box, H in H2O | 10 |
//! | `lattice_hex_coincident` | hexagonal lattice whose cell surfaces nearly coincide, reflective hexagon, graphite | 5 |
//!
//! # Results
//!
//! 2026-12-23, x86_64 Linux, 4 cores: both decks bit-identical.
//!
//! Run with `OUTRAM_ICSBEP_XS=<endfb-viii.0-hdf5> cargo test --release -p
//! outram-mc-libs --test openmc_regression_decks -- --ignored`.
#![cfg(feature = "std")]

use std::path::PathBuf;

use njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide_selected;
use njoy_outram_park_fork::hdf5::thermal_read::read_thermal_selected;
use outram_mc_libs::geometry::cell::{Cell, CellFill, Rpn};
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::lattice::{HexLattice, HexOrientation, Lattice, RectLattice};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::{BoundaryType, Plane, SurfaceKind};
use outram_mc_libs::geometry::universe::Universe;
use outram_mc_libs::material::material::{Material, NuclideComponent};
use outram_mc_libs::material::material_sab::{assign_material_sab, MaterialSab};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::material::thermal::ThermalScattering;
use outram_mc_libs::outrammc::Model;
use outram_mc_libs::physics::transport_csg::{SourceBox};
use outram_mc_libs::physics::keff::KeffSettings;

fn library() -> PathBuf {
    match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    }
}

/// A nuclide as these decks use it: 294 K, no 0 K elastic (neither deck turns
/// resonance scattering on).
fn nuclide(name: &str) -> Nuclide {
    let path = library().join("neutron").join(format!("{name}.h5"));
    let read = match read_nuclide_selected(&path, Some("294K"), &[]) {
        Ok(read) => read,
        Err(e) => panic!("{}: {e}", path.display()),
    };
    match Nuclide::from_hdf5(&read, name) {
        Ok(built) => built,
        Err(e) => panic!("{name}: {e}"),
    }
}

/// The S(a,b) table nearest 293.6 K, as OpenMC's `nearest` picks it.
fn thermal(table: &str) -> ThermalScattering {
    let path = library().join("thermal").join(format!("{table}.h5"));
    let mut last = String::new();
    for label in ["294K", "296K"] {
        match read_thermal_selected(&path, None, Some(label)) {
            Ok(read) => return ThermalScattering::from_hdf5_thermal(read),
            Err(e) => last = e.to_string(),
        }
    }
    panic!("{}: {last}", path.display())
}

/// Run a deck and compare every generation with OpenMC.
fn compare(
    geometry: &Geometry,
    names: &[&str],
    cards: &[&[(usize, f64)]],
    sab: (usize, usize, &str),
    source: SourceBox,
    settings: KeffSettings,
    openmc: &[u64],
) {
    let materials: Vec<Material> = cards
        .iter()
        .enumerate()
        .map(|(i, parts)| {
            let parts = parts.iter().map(|&(n, a)| NuclideComponent::new(n, a)).collect();
            Material::new(i as i32 + 1, format!("m{}", i + 1), parts, 293.6)
        })
        .collect();
    let nuclides: Vec<Nuclide> = names.iter().map(|n| nuclide(n)).collect();
    let (material, bound, table) = sab;
    let entry = MaterialSab { material, nuclide: bound, table: 0, fraction: 1.0 };
    let (materials, nuclides) =
        match assign_material_sab(&materials, &nuclides, &[thermal(table)], &[entry]) {
            Ok(assigned) => assigned,
            Err(e) => panic!("S(a,b): {e}"),
        };
    let result = match Model::from_parts(geometry, &materials, source, &settings).run(&nuclides) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };
    let ours: Vec<u64> = result.k_by_generation.iter().map(|k| k.to_bits()).collect();
    assert_eq!(ours, openmc, "k by generation");
}

fn inside(surface: usize) -> Rpn {
    outram_mc_libs::geometry::cell::inside(surface)
}

fn outside(surface: usize) -> Rpn {
    outram_mc_libs::geometry::cell::outside(surface)
}

const LATTICE_MULTIPLE_K: [u64; 10] = [
    0x3ffd15cb2a38f562,
    0x3ffe3b50e9b6a8db,
    0x3ffd33bb9fa0296f,
    0x3ffd510849b987e7,
    0x3ffeb05b92db8477,
    0x3ffd6b69eeb62be0,
    0x3ffe1428f5931468,
    0x3ffc9134586f8692,
    0x3ffd2e1512cb12f6,
    0x3ffcfbe88028f91f,
];

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn lattice_multiple_matches_openmc() {
    use BoundaryType::{Reflective, Transmissive};
    let surfaces = vec![
        SurfaceKind::z_cylinder(0.0, 0.0, 0.4, Transmissive),
        SurfaceKind::z_cylinder(0.0, 0.0, 0.5, Transmissive),
        SurfaceKind::x_plane(-2.4, Reflective),
        SurfaceKind::x_plane(2.4, Reflective),
        SurfaceKind::y_plane(-2.4, Reflective),
        SurfaceKind::y_plane(2.4, Reflective),
    ];
    let material = |id, region: Rpn, m| Cell::material(id, region.tokens(), m, 293.6);
    let lattice = |id, region: Vec<_>, l| Cell::fill(id, region, CellFill::Lattice(l), Position::ZERO);
    let cells = vec![
        material(1, inside(0), 0),
        material(2, outside(0), 1),
        material(3, inside(1), 0),
        material(4, outside(1), 1),
        lattice(5, vec![], 0),
        lattice(6, (outside(2) & inside(3) & outside(4) & inside(5)).tokens(), 1),
    ];
    // Universes 0, 1: OpenMC's 1 and 2. 2: its universe 4. 3: the root.
    let universes = vec![
        Universe::new(1, vec![0, 1]),
        Universe::new(2, vec![2, 3]),
        Universe::new(4, vec![4]),
        Universe::new(6, vec![5]),
    ];
    // OpenMC writes rows from the top; ours run from the lower left.
    let inner = RectLattice::new(3, [2, 2, 1], Position::new(-1.2, -1.2, -1.0e50), [1.2, 1.2, 2.0e50], vec![0, 0, 1, 0]).outer(0);
    let outer = RectLattice::new(5, [2, 2, 1], Position::new(-2.4, -2.4, -1.0e50), [2.4, 2.4, 2.0e50], vec![2; 4]);
    let geometry = Geometry::new(surfaces, cells, universes, vec![Lattice::Rect(inner), Lattice::Rect(outer)], 3);
    // OpenMC's default source: a point at the origin, unconstrained.
    let settings = KeffSettings {
        temperature_k: 293.6,
        source_only_fissionable: false,
        ..KeffSettings::new(1000, 5, 5)
    };
    compare(
        &geometry,
        &["U235", "O16", "H1"],
        &[
            &[(0, 0.02255198209046102), (1, 0.04510396418092204)],
            &[(2, 0.06687343011365773), (1, 0.03343671505682887)],
        ],
        (1, 2, "c_H_in_H2O"),
        SourceBox { lower: Position::ZERO, upper: Position::ZERO },
        settings,
        &LATTICE_MULTIPLE_K,
    );
}

const HEX_COINCIDENT_K: [u64; 5] = [
    0x3fffad775ffb5456,
    0x400003de298b5c36,
    0x3ffdc4b96052bd8d,
    0x3ffe825d2f8543a2,
    0x3ffe7d31882f4401,
];

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn lattice_hex_coincident_matches_openmc() {
    use BoundaryType::{Reflective, Transmissive};
    let s3 = 1.732_050_807_568_877_2;
    let plane = |a, d| SurfaceKind::Plane(Plane { a, b: 1.0, c: 0.0, d, bc: Reflective });
    let surfaces = vec![
        SurfaceKind::z_cylinder(0.0, 0.0, 0.7, Transmissive),
        SurfaceKind::z_plane(0.0, Reflective),
        SurfaceKind::z_plane(10.0, Reflective),
        SurfaceKind::z_cylinder(0.0, 0.0, 0.293, Transmissive),
        SurfaceKind::z_cylinder(0.0, 0.0, 0.35, Transmissive),
        SurfaceKind::z_cylinder(0.0, 0.0, 0.352, Transmissive),
        SurfaceKind::y_plane(1.4, Reflective),
        SurfaceKind::y_plane(-1.4, Reflective),
        plane(s3, 2.8),
        plane(-s3, -2.8),
        plane(s3, -2.8),
        plane(-s3, 2.8),
    ];
    let slab = |region: Rpn| (region & outside(1) & inside(2)).tokens();
    let material = |id, region, m| Cell::material(id, region, m, 293.6);
    let container = inside(6) & outside(7) & inside(8) & inside(11) & outside(9) & outside(10);
    let cells = vec![
        material(1, slab(inside(0)), 0),
        material(2, outside(0).tokens(), 1),
        material(3, slab(inside(3)), 3),
        material(4, slab(outside(3) & inside(4)), 4),
        material(5, slab(outside(4) & inside(5)), 2),
        material(6, slab(outside(5)), 1),
        material(7, vec![], 1),
        Cell::fill(8, slab(container), CellFill::Lattice(0), Position::ZERO),
    ];
    // Universes 0, 1, 2: OpenMC's 1, 2 and 3. 3: the root.
    let universes = vec![
        Universe::new(1, vec![0, 1]),
        Universe::new(2, vec![2, 3, 4, 5]),
        Universe::new(3, vec![6]),
        Universe::new(5, vec![7]),
    ];
    let hex = HexLattice::from_rings(4, HexOrientation::Y, Position::ZERO, 1.4, &[vec![1; 6], vec![0]], Some(2));
    let geometry = Geometry::new(surfaces, cells, universes, vec![Lattice::Hex(hex)], 3);
    let settings = KeffSettings {
        temperature_k: 293.6,
        source_only_fissionable: false,
        ..KeffSettings::new(1000, 2, 3)
    }
    .seed(22);
    let corner = 0.9899494936611666;
    compare(
        &geometry,
        &["U235", "C12", "Pb204", "Pb206", "Pb207", "Pb208", "He4", "Zr90", "Zr91", "Zr92", "Zr94", "Zr96"],
        &[
            &[(0, 0.0049817)],
            &[(1, 0.017742)],
            &[(2, 0.000419888031098788), (3, 0.007228072535343421), (4, 0.006628232490916581), (5, 0.015715809163983206)],
            &[(6, 0.00054464)],
            &[(7, 0.022170000000000002), (8, 0.004781), (9, 0.007228), (10, 0.007169), (11, 0.001131)],
        ],
        (1, 1, "c_Graphite"),
        SourceBox {
            lower: Position::new(-corner, -corner, 0.0),
            upper: Position::new(corner, corner, 10.0),
        },
        settings,
        &HEX_COINCIDENT_K,
    );
}
