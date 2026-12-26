// SPDX-License-Identifier: AGPL-3.0-only

//! **The Şeker bed through the beginner API** (`outrammc::assembly`), for
//! tutorials 7 and 8 and the tests of that API. Moved out of the library
//! 2026-12-26 (maintainer: "Rewrite the bed"): the library's bed is now
//! written with `outrammc` (`pebble_beds::htr10::seker::bed`), and
//! `tests/seker_bed_outrammc_vs_assembly.rs` holds the two bit for bit.
//! The case data (sites, materials, constants) are the library's.

#![allow(dead_code, unused_imports)]

pub use outram_mc_libs::pebble_beds::htr10::seker::layer::*;

use outram_mc_libs::geometry::triso_particle::TrisoRadii;
use outram_mc_libs::outrammc::assembly::prelude::*;
use uom::si::f64::{Length, ThermodynamicTemperature};
use uom::si::length::centimeter;
use uom::si::thermodynamic_temperature::kelvin;

fn cm(x: f64) -> Length {
    Length::new::<centimeter>(x)
}

/// How the fuel ball is built.
#[derive(Clone)]
pub enum FuelBall {
    /// Tutorial 5's pebble: a shell around a fuel zone of 8335 TRISO
    /// particles in a regular lattice, delta-tracked.
    Triso,
    /// A sphere of one smeared material (the test's small stand-in for the
    /// bit-for-bit comparison, which tests the lattice, not the pebble).
    Smeared(Material),
}

/// The components of the layer, for the census.
#[derive(Debug, Clone, Copy)]
pub struct Components {
    pub kernel: Component,
    pub coatings: Component,
    pub matrix: Component,
    /// The shell of a fuel ball (counting these counts the fuel balls).
    pub shell: Component,
    /// A moderator ball (counting these counts the moderator balls).
    pub moderator: Component,
    pub helium: Component,
}

/// The built layer.
pub struct SekerLayer {
    /// The model: assemble it.
    pub model: Model,
    /// Its components.
    pub components: Components,
    /// The 13 balls the tile owns.
    pub sites: Vec<Site>,
    /// Which of them are fuel.
    pub fuel: Vec<bool>,
}

/// Tutorial 4's TRISO particle, kernel outwards, one `.containing` each.
pub fn triso_particle(m: &Materials, c: &Components) -> Shape {
    let r = TrisoRadii::HTR10;
    let kernel = Sphere::radius(cm(r.kernel))
        .filled_with(m.uo2.clone())
        .in_component(c.kernel);
    let buffer = Sphere::radius(cm(r.buffer))
        .filled_with(m.buffer.clone())
        .in_component(c.coatings)
        .containing(kernel);
    let ipyc = Sphere::radius(cm(r.ipyc))
        .filled_with(m.pyc.clone())
        .in_component(c.coatings)
        .containing(buffer);
    let sic = Sphere::radius(cm(r.sic))
        .filled_with(m.sic.clone())
        .in_component(c.coatings)
        .containing(ipyc);
    Sphere::radius(cm(r.opyc))
        .filled_with(m.pyc.clone())
        .in_component(c.coatings)
        .containing(sic)
}

/// The TRISO lattice pitch (cm) the fuel zone of [`fuel_ball`] uses: the
/// cube [`Cube::for_whole_particles_in_sphere`] finds for
/// [`PARTICLES_PER_PEBBLE`] particles in the 2.5 cm zone at [`OFFSET`].
/// A particle-centre plane is `(OFFSET[2] - 1) * pitch` below a ball's
/// centre; the centre plane itself holds none (tutorial 7). Added
/// 2026-12-18 from `tutorial_seker_bed.rs`'s private copy so drawing code
/// can share it.
pub fn triso_pitch_cm(m: &Materials, c: &Components) -> Result<f64, ModelError> {
    let particle = triso_particle(m, c);
    match Cube::for_whole_particles_in_sphere(
        &particle,
        Sphere::radius(cm(FUEL_ZONE_R_CM)),
        PARTICLES_PER_PEBBLE,
        OFFSET,
    ) {
        Ok(cube) => Ok(cube.sides_cm()[0]),
        Err(e) => Err(e),
    }
}

/// **A fuel ball centred at `centre`**, tutorial 5's pebble moved to its
/// place in the tile.
pub fn fuel_ball(m: &Materials, c: &Components, ball: &FuelBall, centre: [f64; 3]) -> Shape {
    let at = |r: f64| Sphere::radius(cm(r)).centred_at(cm(centre[0]), cm(centre[1]), cm(centre[2]));
    match ball {
        FuelBall::Triso => {
            let fuel_zone = DhRegion::new(at(FUEL_ZONE_R_CM), m.matrix.clone())
                .in_component(c.matrix)
                .with_particles(
                    triso_particle(m, c),
                    Packing::LatticeOfCount {
                        particles: PARTICLES_PER_PEBBLE,
                        offset: OFFSET,
                    },
                )
                .delta_tracking();
            at(0.5 * BALL_DIAMETER_CM)
                .filled_with(m.shell.clone())
                .in_component(c.shell)
                .containing(fuel_zone)
        }
        FuelBall::Smeared(mix) => at(0.5 * BALL_DIAMETER_CM)
            .filled_with(mix.clone())
            .in_component(c.shell),
    }
}

/// **The tile**: a hexagonal prism of helium holding the 13 balls it owns.
pub fn tile(m: &Materials, c: &Components, ball: &FuelBall, fuel: &[bool]) -> Shape {
    let mut tile = HexPrism::flat_to_flat(cm(pitch_cm()), cm(height_cm()))
        .filled_with(m.helium.clone())
        .in_component(c.helium);
    for (site, &is_fuel) in own_sites().iter().zip(fuel) {
        let centre = site_centre(*site);
        let b = if is_fuel {
            fuel_ball(m, c, ball, centre)
        } else {
            Sphere::radius(cm(0.5 * BALL_DIAMETER_CM))
                .centred_at(cm(centre[0]), cm(centre[1]), cm(centre[2]))
                .filled_with(m.shell.clone())
                .in_component(c.moderator)
        };
        tile = tile.containing(b);
    }
    tile
}

/// **The infinite stack of one layer**: the tile repeated by a hexagonal
/// lattice, in a prism of the tile's size, mirrored on every face.
pub fn layer(m: &Materials, c: &Components, ball: &FuelBall, fuel: &[bool]) -> Shape {
    HexPrism::flat_to_flat(cm(pitch_cm()), cm(height_cm()))
        .filled_with(m.helium.clone())
        .in_component(c.helium)
        .containing_lattice(Lattice::hex(tile(m, c, ball, fuel)))
        .boundary(Boundary::Reflective)
}

/// Build the whole model: components, the layer, the temperature.
pub fn build(
    data: NuclearData,
    m: &Materials,
    ball: &FuelBall,
    fuel: &[bool],
    t_k: f64,
) -> SekerLayer {
    let mut model = Model::new(data);
    let components = Components {
        kernel: model.component("Kernel"),
        coatings: model.component("Coatings"),
        matrix: model.component("Matrix"),
        shell: model.component("Fuel ball shell"),
        moderator: model.component("Moderator ball"),
        helium: model.component("Helium"),
    };
    model.add(layer(m, &components, ball, fuel));
    model.set_temperature(Temperature::Uniform(
        ThermodynamicTemperature::new::<kelvin>(t_k),
    ));
    SekerLayer {
        model,
        components,
        sites: own_sites(),
        fuel: fuel.to_vec(),
    }
}
