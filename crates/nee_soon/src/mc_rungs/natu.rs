//! **The `natu` rung's model**: a long bar of natural uranium metal, the
//! first demo of Neutronics Lesson 1, *Meet the Neutron* (gh:#906, #911;
//! moved 2026-11-25, gh:#1742, from `dhoby-ghaut/examples/monte_carlo_web/
//! natu/mod.rs`).
//!
//! The uranium is the natural-uranium reflector of ICSBEP IEU-MET-FAST-002
//! (Jemima), [`outram_mc_libs::vv::jemima`]'s `MATERIALS[MAT_REFLECTOR]`:
//! U-234, U-235 (0.72 % of the atoms) and U-238 at the densities the
//! recorded Jemima runs use, and the same three tapes. The bar is an
//! idealised shape (60 × 20 × 20 cm, vacuum outside), not an experiment; a
//! fresh neutron is born at one point near its left end.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use super::CsgModel;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::outrammc::{self as openmc, cm_exact, BoundaryType, Surface, XPlane, YPlane, ZPlane};
use uom::si::f64::ThermodynamicTemperature;
use uom::si::thermodynamic_temperature::kelvin;
use outram_mc_libs::physics::transport_csg::SourceBox;
use outram_mc_libs::vv::jemima;

/// The case: the type the `natu` rung names.
pub struct Natu;

/// Half-length of the bar along x, cm.
pub const HALF_X: f64 = 30.0;
/// Half-width of the bar along y and z, cm.
pub const HALF_YZ: f64 = 10.0;
/// Where a fresh neutron is born: near the left end, on the axis, cm.
pub const BIRTH_X: f64 = -20.0;

/// Jemima's three tapes, `(label shown while loading, file)`.
pub const JOBS: [(&str, &str); 3] = [
    ("U-234", jemima::NUCLIDES[0].1),
    ("U-235", jemima::NUCLIDES[1].1),
    ("U-238", jemima::NUCLIDES[2].1),
];
const NUCLIDES: [(&str, &str, &str); 3] = [
    ("U-234", jemima::NUCLIDES[0].0, jemima::NUCLIDES[0].1),
    ("U-235", jemima::NUCLIDES[1].0, jemima::NUCLIDES[1].1),
    ("U-238", jemima::NUCLIDES[2].0, jemima::NUCLIDES[2].1),
];

/// The natural uranium: Jemima's reflector material, its nuclides indexed in
/// [`NUCLIDES`] order (the same order as `jemima::NUCLIDES`).
fn natural_uranium() -> openmc::Material {
    let (name, comps) = jemima::MATERIALS[jemima::MAT_REFLECTOR];
    let t = ThermodynamicTemperature::new::<kelvin>(jemima::TEMPERATURE_K);
    comps.iter().fold(openmc::Material::new(name).temperature(t), |m, &(nuclide, density)| m.add_nuclide(nuclide, density))
}

/// The model as an `openmc` script writes it: one box cell, six vacuum planes.
fn model_geometry() -> openmc::Geometry {
    let uranium = natural_uranium();
    let vacuum = |s: Surface| s.boundary_type(BoundaryType::Vacuum);
    let (x0, x1) = (vacuum(XPlane(cm_exact(-HALF_X))), vacuum(XPlane(cm_exact(HALF_X))));
    let (y0, y1) = (vacuum(YPlane(cm_exact(-HALF_YZ))), vacuum(YPlane(cm_exact(HALF_YZ))));
    let (z0, z1) = (vacuum(ZPlane(cm_exact(-HALF_YZ))), vacuum(ZPlane(cm_exact(HALF_YZ))));
    let t = ThermodynamicTemperature::new::<kelvin>(jemima::TEMPERATURE_K);
    let bar = openmc::Cell::new(&uranium, !&x0 & -&x1 & !&y0 & -&y1 & !&z0 & -&z1).temperature(t);
    openmc::Geometry::new(vec![bar]).materials(&[&uranium])
}

/// The material as the drivers index it.
pub fn material() -> Material {
    model_geometry().lower().materials.swap_remove(0)
}

/// [`model_geometry`], lowered for the drivers.
pub fn geometry() -> Geometry {
    model_geometry().lower().geometry
}

impl CsgModel for Natu {
    const TEMPERATURE_K: f64 = jemima::TEMPERATURE_K;
    const N_U235: usize = 1;
    /// A fresh neutron comes from a fission induced at 1 MeV, as in Godiva.
    const FRESH_INCIDENT_EV: f64 = 1.0e6;
    /// A fast neutron in uranium makes tens of collisions; one slowed into
    /// U-238's resonances may make a few hundred.
    const MAX_STATES: usize = 20_000;
    fn nuclides() -> &'static [(&'static str, &'static str, &'static str)] {
        &NUCLIDES
    }
    fn materials() -> Vec<Material> {
        vec![material()]
    }
    fn geometry() -> Geometry {
        geometry()
    }
    fn source_box() -> SourceBox {
        SourceBox { lower: Position::new(-HALF_X, -HALF_YZ, -HALF_YZ), upper: Position::new(HALF_X, HALF_YZ, HALF_YZ) }
    }
    fn fresh_birth(_rng: &mut u64) -> Position {
        Position::new(BIRTH_X, 0.0, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bar holds Jemima's reflector uranium, three nuclides, one cell.
    #[test]
    fn the_bar_is_natural_uranium() {
        let m = Natu::materials();
        assert_eq!((m.len(), m[0].components.len()), (1, 3));
        assert_eq!(Natu::geometry().cells.len(), 1);
        assert_eq!(Natu::fresh_birth(&mut 0).x, BIRTH_X);
        assert_eq!(Natu::source_box().upper.x, HALF_X);
        assert_eq!(Natu::nuclides()[1].0, "U-235");
    }
}
