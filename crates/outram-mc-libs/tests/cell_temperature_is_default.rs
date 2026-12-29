// SPDX-License-Identifier: AGPL-3.0-only

//! **Cell temperature is the transport DEFAULT, and this test keeps it so**
//! (GitHub #313, 2026-11-14; the `correct_physics_is_default` pattern).
//!
//! # Methodology
//!
//! OpenMC resolves temperature at the cell (`Cell::sqrtkT_`,
//! `assign_temperatures`, `src/geometry_aux.cpp:170-198`): a cell with a
//! `temperature` overrides its material's, a cell without takes the
//! material's. Here `Cell::temperature` is `Option<f64>` and the `outrammc::Model::run*`
//! drivers apply it with no flag. A bare Godiva-composition HEU sphere
//! ... **A first version used bare Godiva and its 1200 K control was blind**
//! (three arms bit-identical at 1200 K and 293.6 K: a fast sphere has no
//! collision where the multipole temperature matters, the lesson of
//! `temperature_precedence.rs`), so the model is a lightly moderated one: the
//! embedded multipole `Core` nuclides U-235 (4.5e-3) and H-1 (3.0e-2
//! atoms/(b cm)) in a vacuum-bounded sphere of r = 12 cm, whose cross sections
//! depend on the material temperature. It is run through the ordinary entry
//! points; 300 histories x [2 inactive + 3 active], fixed seed.
//!
//! Predictions fixed before running (all about bits, so no statistics):
//!
//! 1. cell `Some(1200)` on a 293.6 K material  ==  cell `None` on a 1200 K
//!    material, bit for bit, on the sequential driver, the parallel driver and
//!    one `CsgPowerIteration::step` (the cell temperature really reaches the
//!    lookup, by every driver);
//! 2. cell `None` on a 293.6 K material  ==  the first geometry after
//!    `without_cell_temperatures()` (the ablation is an explicit act that
//!    restores the material's temperature);
//! 3. 1. and 2. differ in k (the harness can see 1200 K against 293.6 K).
//!
//! # Results (2026-11-14, release)
//!
//! See the assertions' printed k values and the note on gh:#313.

#[path = "common/named_material.rs"]
mod named_material;
use outram_mc_libs::outrammc as openmc;
use named_material::named_material;
use outram_mc_libs::geometry::cell::{inside};
use outram_mc_libs::geometry::cell::{Cell, CellFill};
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::BoundaryType;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::compute::ThreadCount;
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::transport_csg::{
    CsgPowerIteration, SourceBox,
};

const R: f64 = 12.0;

fn nuclides() -> Vec<Nuclide> {
    vec![Nuclide::from_core("U235").unwrap(), Nuclide::from_core("H1").unwrap()]
}

fn heu(t: f64) -> Material {
    named_material(1, "U235 + H1", &[("U235", 4.5e-3), ("H1", 3.0e-2)], t)
}

fn sphere(cell_t: Option<f64>) -> Geometry {
    outram_mc_libs::vv::one_sphere(R, BoundaryType::Vacuum, true, cell_t)
}

fn settings() -> KeffSettings {
    KeffSettings::new(300, 2, 3).seed(7)
}

fn source_box() -> SourceBox {
    let h = R / 3f64.sqrt();
    SourceBox { lower: Position::new(-h, -h, -h), upper: Position::new(h, h, h) }
}

/// The sphere filled with `m` through `Model::new`. A cell with no temperature
/// runs at `settings.temperature['default']`, set here to `m`'s.
fn run(cell_t: Option<f64>, m: &Material) -> openmc::Model {
    let names = nuclides();
    let names: Vec<&str> = names.iter().map(|n| n.name.as_str()).collect();
    let geometry = outram_mc_libs::vv::one_sphere_geometry(R, BoundaryType::Vacuum, Some(m), cell_t).nuclide_order(&names);
    let mut settings = openmc::Settings::from_keff(&settings(), source_box());
    settings.temperature.default_kelvin = m.temperature_kelvin;
    openmc::Model::new(geometry, settings)
}

fn k_seq(cell_t: Option<f64>, m: &Material) -> f64 {
    match run(cell_t, m).sequential().run(&nuclides()) { Ok(r) => r, Err(e) => panic!("{e}") }.k_mean
}

fn k_par(cell_t: Option<f64>, m: &Material) -> f64 {
    match run(cell_t, m).threads(ThreadCount::Fixed(2)).run(&nuclides()) { Ok(r) => r, Err(e) => panic!("{e}") }.k_mean
}

fn k_step(g: &Geometry, m: &Material) -> f64 {
    let nucs = nuclides();
    let mats = std::slice::from_ref(m);
    let mut it = CsgPowerIteration::new(g, mats, &nucs, source_box(), &settings());
    it.step(g, mats, &nucs).expect("one generation").k
}

#[test]
fn constructors_default_a_cell_to_unset() {
    let fill = Cell::fill(1, vec![], CellFill::Universe(0), Position::ZERO);
    assert_eq!(fill.temperature, None);
    assert_eq!(Cell::material(1, vec![], 0, None).temperature, None);
    assert_eq!(Cell::material(1, vec![], 0, 600.0).temperature, Some(600.0));
}

#[test]
fn a_declared_cell_temperature_reaches_every_k_driver_by_default() {
    let (hot_cell, hot_material) = (Some(1200.0), None);
    let cold = heu(293.6);
    let hot = heu(1200.0);

    let (a_seq, b_seq) = (k_seq(hot_cell, &cold), k_seq(hot_material, &hot));
    let (a_par, b_par) = (k_par(hot_cell, &cold), k_par(hot_material, &hot));
    let (a_step, b_step) = (k_step(&sphere(hot_cell), &cold), k_step(&sphere(hot_material), &hot));
    println!("seq {a_seq:.6} vs {b_seq:.6}; par {a_par:.6} vs {b_par:.6}; step {a_step:.6} vs {b_step:.6}");
    assert_eq!(a_seq.to_bits(), b_seq.to_bits(), "sequential driver ignored the cell temperature");
    assert_eq!(a_par.to_bits(), b_par.to_bits(), "parallel driver ignored the cell temperature");
    assert_eq!(a_step.to_bits(), b_step.to_bits(), "CsgPowerIteration::step ignored the cell temperature");

    // The ablation is explicit, and restores the material's temperature.
    let ablated = sphere(hot_cell).without_cell_temperatures();
    assert!(ablated.cells.iter().all(|c| c.temperature.is_none()));
    // The ablated geometry is the one with no cell temperature, so every driver
    // runs it alike; `step` takes the lowered form, so it is run too.
    assert_eq!(format!("{ablated:?}"), format!("{:?}", sphere(None)));
    assert_eq!(k_step(&ablated, &cold).to_bits(), k_step(&sphere(None), &cold).to_bits());
    let unset_seq = k_seq(None, &cold);

    // The harness can see 1200 K against 293.6 K.
    assert_ne!(a_seq.to_bits(), unset_seq.to_bits(), "1200 K and 293.6 K gave one k");
}

#[test]
fn a_cell_that_agrees_with_its_material_changes_nothing() {
    let m = heu(293.6);
    assert_eq!(
        k_seq(Some(293.6), &m).to_bits(),
        k_seq(None, &m).to_bits()
    );
}

/// A material whose cells all declare one temperature takes it at its own
/// index, so tallies by material still see it (gh:#2234); a material whose
/// cells disagree gets an appended copy. Methodology: the binding alone, on
/// one and two cells of one material. Pass: one material and an unmoved fill
/// when they agree, a second material when they do not.
#[test]
fn agreeing_cells_bind_in_place_and_disagreeing_cells_copy() {
    use outram_mc_libs::material::cell_temperature::bind_cell_temperatures;
    let cold = [heu(293.6)];
    let (g, m) = bind_cell_temperatures(&sphere(Some(900.0)), &cold)
        .expect("valid")
        .expect("a mismatch");
    assert_eq!((m.len(), m[0].temperature_kelvin), (1, 900.0));
    assert_eq!(g.cells[0].fill, CellFill::Material(0));

    let mut two = sphere(Some(900.0));
    two.cells.push(Cell::material(2, inside(0).tokens(), 0, None));
    let (g, m) = bind_cell_temperatures(&two, &cold)
        .expect("valid")
        .expect("a mismatch");
    assert_eq!(m.len(), 2);
    assert_eq!((m[0].temperature_kelvin, m[1].temperature_kelvin), (293.6, 900.0));
    assert_eq!((g.cells[0].fill, g.cells[1].fill), (CellFill::Material(1), CellFill::Material(0)));
}
