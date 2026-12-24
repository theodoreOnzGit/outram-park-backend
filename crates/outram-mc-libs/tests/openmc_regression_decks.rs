//! **OpenMC's own nested and hexagonal lattice regression decks, run by both
//! codes** (gh:#2201; maintainer, 2026-12-23: "look for one with nested
//! lattices that tests something equivalent").
//!
//! # Methodology
//!
//! Each deck is OpenMC v0.16.0's `tests/regression_tests/<name>/inputs_true.dat`
//! (`617d35a`), written with the Python-like API (`outrammc`): same surfaces, cells, universes, region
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
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::SurfaceKind;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::material::thermal::ThermalScattering;
use outram_mc_libs::outrammc::{self, cm, BoundaryType::Reflective, Cell, Geometry, HexLattice, RectLattice, Universe};
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::transport_csg::SourceBox;
use uom::si::f64::ThermodynamicTemperature;
use uom::si::thermodynamic_temperature::kelvin;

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

/// Run a deck and compare every generation with OpenMC. `bound` is the
/// nuclide the deck's S(a,b) table applies to.
fn compare(geometry: Geometry, source: SourceBox, settings: KeffSettings, bound: &str, openmc: &[u64]) {
    let settings = outrammc::Settings::from_keff(&settings, source);
    let mut model = outrammc::Model::new(geometry, settings);
    let nuclides = match model.load_with_thermal::<core::convert::Infallible>(
        |name| Ok(nuclide(name)),
        |table| Ok((thermal(table), vec![bound.to_string()])),
    ) {
        Ok(nuclides) => nuclides,
        Err(e) => panic!("{e}"),
    };
    let result = match model.run(&nuclides) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };
    let ours: Vec<u64> = result.k_by_generation.iter().map(|k| k.to_bits()).collect();
    assert_eq!(ours, openmc, "k by generation");
}

/// A material from `(nuclide, atom/b-cm)` at 293.6 K.
fn material(name: &str, parts: &[(&str, f64)]) -> outrammc::Material {
    let mut material = outrammc::Material::new(name).temperature(ThermodynamicTemperature::new::<kelvin>(293.6));
    for &(nuclide, density) in parts {
        material = material.add_nuclide(nuclide, density);
    }
    material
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
    let uo2 = material("m1", &[("U235", 0.02255198209046102), ("O16", 0.04510396418092204)]);
    let water = material("m2", &[("H1", 0.06687343011365773), ("O16", 0.03343671505682887)])
        .add_s_alpha_beta("c_H_in_H2O");

    let fuel_or = outrammc::ZCylinder(cm(0.4));
    let big_or = outrammc::ZCylinder(cm(0.5));
    let left = outrammc::XPlane(cm(-2.4)).boundary_type(Reflective);
    let right = outrammc::XPlane(cm(2.4)).boundary_type(Reflective);
    let front = outrammc::YPlane(cm(-2.4)).boundary_type(Reflective);
    let back = outrammc::YPlane(cm(2.4)).boundary_type(Reflective);

    let pin1 = Universe::new(vec![Cell::new(&uo2, -&fuel_or), Cell::new(&water, !&fuel_or)]);
    let pin2 = Universe::new(vec![Cell::new(&uo2, -&big_or), Cell::new(&water, !&big_or)]);
    let z = [cm(-1.0e50), cm(2.0e50)];
    // OpenMC writes rows from the top; ours run from the lower left.
    let inner = RectLattice::new(
        [cm(-1.2), cm(-1.2), z[0]],
        [cm(1.2), cm(1.2), z[1]],
        [2, 2, 1],
        vec![pin1.clone(), pin1.clone(), pin2, pin1.clone()],
    )
    .outer(&pin1);
    let assembly = Universe::new(vec![Cell::new(&inner, outrammc::Region::all())]);
    let outer = RectLattice::new(
        [cm(-2.4), cm(-2.4), z[0]],
        [cm(2.4), cm(2.4), z[1]],
        [2, 2, 1],
        vec![assembly; 4],
    );
    let root = Geometry::new(vec![Cell::new(&outer, !&left & -&right & !&front & -&back)]).materials(&[&uo2, &water]);
    // OpenMC's default source: a point at the origin, unconstrained.
    let settings = KeffSettings {
        temperature_k: 293.6,
        source_only_fissionable: false,
        ..KeffSettings::new(1000, 5, 5)
    };
    compare(
        root,
        SourceBox { lower: Position::ZERO, upper: Position::ZERO },
        settings,
        "H1",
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
    let s3 = 1.732_050_807_568_877_2;
    let plane = |a, d| {
        outrammc::Surface::from(SurfaceKind::Plane(outrammc::Plane { a, b: 1.0, c: 0.0, d, bc: Reflective }))
    };
    let fuel = material("m1", &[("U235", 0.0049817)]);
    let graphite = material("m2", &[("C12", 0.017742)]).add_s_alpha_beta("c_Graphite");
    let lead = material(
        "m3",
        &[("Pb204", 0.000419888031098788), ("Pb206", 0.007228072535343421), ("Pb207", 0.006628232490916581), ("Pb208", 0.015715809163983206)],
    );
    let helium = material("m4", &[("He4", 0.00054464)]);
    let zirconium = material(
        "m5",
        &[("Zr90", 0.022170000000000002), ("Zr91", 0.004781), ("Zr92", 0.007228), ("Zr94", 0.007169), ("Zr96", 0.001131)],
    );

    let fuel_ir = outrammc::ZCylinder(cm(0.7));
    let bottom = outrammc::ZPlane(cm(0.0)).boundary_type(Reflective);
    let top = outrammc::ZPlane(cm(10.0)).boundary_type(Reflective);
    let pin = [outrammc::ZCylinder(cm(0.293)), outrammc::ZCylinder(cm(0.35)), outrammc::ZCylinder(cm(0.352))];
    let hex_sides = [
        outrammc::YPlane(cm(1.4)).boundary_type(Reflective),
        outrammc::YPlane(cm(-1.4)).boundary_type(Reflective),
        plane(s3, 2.8),
        plane(-s3, -2.8),
        plane(s3, -2.8),
        plane(-s3, 2.8),
    ];
    let slab = |region: outrammc::Region| region & !&bottom & -&top;

    let fuel_pin = Universe::new(vec![
        Cell::new(&fuel, slab(-&fuel_ir)),
        Cell::new(&graphite, !&fuel_ir),
    ]);
    let coolant_pin = Universe::new(vec![
        Cell::new(&helium, slab(-&pin[0])),
        Cell::new(&zirconium, slab(!&pin[0] & -&pin[1])),
        Cell::new(&lead, slab(!&pin[1] & -&pin[2])),
        Cell::new(&graphite, slab(!&pin[2])),
    ]);
    let filler = Universe::new(vec![Cell::new(&graphite, outrammc::Region::all())]);
    let hex = HexLattice::new([cm(0.0), cm(0.0)], cm(1.4), vec![vec![coolant_pin; 6], vec![fuel_pin]]).outer(&filler);
    let container = -&hex_sides[0] & !&hex_sides[1] & -&hex_sides[2] & -&hex_sides[5] & !&hex_sides[3] & !&hex_sides[4];
    let root = Geometry::new(vec![Cell::new(&hex, slab(container))])
        .materials(&[&fuel, &graphite, &lead, &helium, &zirconium]);
    let settings = KeffSettings {
        temperature_k: 293.6,
        source_only_fissionable: false,
        ..KeffSettings::new(1000, 2, 3)
    }
    .seed(22);
    let corner = 0.9899494936611666;
    compare(
        root,
        SourceBox {
            lower: Position::new(-corner, -corner, 0.0),
            upper: Position::new(corner, corner, 10.0),
        },
        settings,
        "C12",
        &HEX_COINCIDENT_K,
    );
}
