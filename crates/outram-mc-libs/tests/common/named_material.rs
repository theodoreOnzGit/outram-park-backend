// SPDX-License-Identifier: AGPL-3.0-only

//! A test material written by nuclide name (gh:#2234), shared by test files
//! through `#[path = "common/named_material.rs"]`.

use outram_mc_libs::material::material::Material;
use outram_mc_libs::outrammc as openmc;

/// The material with `composition` as its final atom densities
/// (`set_densities`): nothing normalises them, so a test keeps the bits it had
/// before it named its nuclides.
fn written(id: i32, name: &str, composition: &[(&str, f64)]) -> openmc::Material {
    let (nuclides, densities): (Vec<&str>, Vec<f64>) = composition.iter().copied().unzip();
    openmc::Material::new(name).id(id).set_densities(&nuclides, &densities)
}

/// An `openmc.Material` of `composition` \[atoms/b-cm\] at `kelvin`, bound to
/// the positions of `composition` in the test's nuclide list: the list holds
/// the same nuclides in the order written.
#[allow(dead_code)]
pub fn named_material(id: i32, name: &str, composition: &[(&str, f64)], kelvin: f64) -> Material {
    let written = written(id, name, composition);
    let names: Vec<&str> = composition.iter().map(|&(nuclide, _)| nuclide).collect();
    match written.bind_names(&names) {
        Ok(mut bound) => {
            bound.temperature_kelvin = kelvin;
            bound
        }
        Err(e) => panic!("test material {name}: {e}"),
    }
}

/// [`named_material`] for a material that shares the test's nuclide list with
/// others: bound to the positions of its nuclides in `names`.
#[allow(dead_code)]
pub fn named_material_in(names: &[&str], id: i32, name: &str, composition: &[(&str, f64)], kelvin: f64) -> Material {
    let written = written(id, name, composition);
    match written.bind_names(names) {
        Ok(mut bound) => {
            bound.temperature_kelvin = kelvin;
            bound
        }
        Err(e) => panic!("test material {name}: {e}"),
    }
}
