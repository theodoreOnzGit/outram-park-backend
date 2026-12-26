// SPDX-License-Identifier: AGPL-3.0-only

//! **The Şeker bed through the beginner API** (`outrammc::assembly`), for
//! tutorials 7 and 8 and the tests of that API. Moved out of the library
//! 2026-12-26 (maintainer: "Rewrite the bed"): the library's bed is now
//! written with `outrammc` (`pebble_beds::htr10::seker::bed`), and
//! `tests/seker_bed_outrammc_vs_assembly.rs` holds the two bit for bit.
//! The case data (sites, materials, constants) are the library's.

#![allow(dead_code, unused_imports)]

#[path = "seker_layer_model.rs"]
pub mod layer;

pub use layer::{
    fuel_ball, height_cm, materials, own_sites, pitch_cm, site_centre, FuelBall, Materials, Site,
    BALL_DIAMETER_CM, FUEL_BALL_FRACTION, T_K,
};
pub use outram_mc_libs::pebble_beds::htr10::seker::*;

use outram_mc_libs::outrammc::assembly::prelude::*;
use uom::si::f64::{Length, Ratio, ThermodynamicTemperature};
use uom::si::length::centimeter;
use uom::si::ratio::ratio;
use uom::si::thermodynamic_temperature::kelvin;

fn cm(x: f64) -> Length {
    Length::new::<centimeter>(x)
}

/// The components of the core, for the census.
#[derive(Debug, Clone, Copy)]
pub struct Components {
    /// The pebble's components, tutorial 7's.
    pub layer: layer::Components,
    /// The solid graphite reflector.
    pub reflector: Component,
    /// The boronated bricks.
    pub bricks: Component,
}

/// The built core.
pub struct SekerBedCore {
    /// The model: assemble it.
    pub model: Model,
    /// Its components.
    pub components: Components,
    /// Şeker layers.
    pub layers: usize,
    /// The bed's top \[cm\] above the floor (z = 0).
    pub bed_top_cm: f64,
}

/// **The tile**: tutorial 7's hexagonal prism of helium holding the 13 balls
/// it owns, every one a *fuel* ball here (the stack puts moderator balls
/// where the rule says).
pub fn tile(m: &Materials, c: &Components, ball: &FuelBall) -> Shape {
    let mut tile = HexPrism::flat_to_flat(cm(pitch_cm()), cm(height_cm()))
        .filled_with(m.helium.clone())
        .in_component(c.layer.helium);
    for site in own_sites() {
        tile = tile.containing(fuel_ball(m, &c.layer, ball, site_centre(site)));
    }
    tile
}

/// **The moderator ball**: graphite, the shell's, the fuel ball's radius.
pub fn moderator_ball(m: &Materials, c: &Components) -> Shape {
    Sphere::radius(cm(0.5 * BALL_DIAMETER_CM))
        .filled_with(m.shell.clone())
        .in_component(c.layer.moderator)
}

/// **The bed**: the tile stacked in a hopper, `layers` Şeker layers tall.
pub fn cavity(m: &Materials, c: &Components, ball: &FuelBall, layers: usize) -> Shape {
    let bed = Lattice::hex_bed(
        tile(m, c, ball),
        moderator_ball(m, c),
        Ratio::new::<ratio>(FUEL_BALL_FRACTION),
        cm(loading_height_cm(layers)),
    );
    Hopper::new(cm(CORE_RADIUS_CM), cm(CAVITY_HEIGHT_CM))
        .conical_floor(cm(CONE_HEIGHT_CM), cm(TUBE_RADIUS_CM))
        .outlet_tube(cm(TUBE_DEPTH_CM))
        .filled_with(m.helium.clone())
        .in_component(c.layer.helium)
        .containing_lattice(bed)
}

/// **The core**: the cavity in the graphite reflector in the boronated
/// bricks, vacuum outside. z = 0 is the floor of the bed.
pub fn build(
    data: NuclearData,
    m: &Materials,
    refl: &ReflectorMaterials,
    ball: &FuelBall,
    layers: usize,
    t_k: f64,
) -> SekerBedCore {
    let mut model = Model::new(data);
    let components = Components {
        layer: layer::Components {
            kernel: model.component("Kernel"),
            coatings: model.component("Coatings"),
            matrix: model.component("Matrix"),
            shell: model.component("Fuel ball shell"),
            moderator: model.component("Moderator ball"),
            helium: model.component("Helium"),
        },
        reflector: model.component("Graphite reflector"),
        bricks: model.component("Boronated bricks"),
    };
    // From the inside out, one statement each.
    let cavity = cavity(m, &components, ball, layers);
    let z_top = CAVITY_HEIGHT_CM + TOP_REFLECTOR_CM;
    let z_bottom = z_top - MODEL_HEIGHT_CM;
    let z_mid = 0.5 * (z_top + z_bottom);
    let graphite = Cylinder::radius(cm(GRAPHITE_OUTER_CM))
        .height(cm(MODEL_HEIGHT_CM))
        .centred_at(cm(0.0), cm(0.0), cm(z_mid))
        .filled_with(refl.graphite.clone())
        .in_component(components.reflector)
        .containing(cavity);
    let bricks = Cylinder::radius(cm(REFLECTOR_OUTER_CM))
        .height(cm(MODEL_HEIGHT_CM))
        .centred_at(cm(0.0), cm(0.0), cm(z_mid))
        .filled_with(refl.brick.clone())
        .in_component(components.bricks)
        .containing(graphite);
    model.add(bricks);
    model.set_temperature(Temperature::Uniform(
        ThermodynamicTemperature::new::<kelvin>(t_k),
    ));
    SekerBedCore {
        model,
        components,
        layers,
        bed_top_cm: loading_height_cm(layers),
    }
}
