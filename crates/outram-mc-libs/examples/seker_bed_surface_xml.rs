// SPDX-License-Identifier: AGPL-3.0-only

//! **Write the surface-tracked Seker bed as OpenMC's `model.xml`** (gh:#2234).
//!
//! The bed is `pebble_beds::htr10::seker::bed_surface_tracked`, the version
//! with no `dh` universe, so OpenMC can run the same file. CLI glue: the bed
//! and the exporter are reached by their own tests.
//!
//! ```bash
//! cargo run --release -p outram-mc-libs --example seker_bed_surface_xml -- \
//!     model.xml [LAYERS PARTICLES BATCHES INACTIVE]
//! ```

use outram_mc_libs::outrammc::assembly::prelude::NuclearData;
use outram_mc_libs::outrammc::{cm, Model, Settings};
use outram_mc_libs::pebble_beds::htr10::seker::{self, BedMaterials};

/// Stop with a message: every failure here is a bad input.
fn fail(what: String) -> ! {
    eprintln!("seker_bed_surface_xml: {what}");
    std::process::exit(1)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        fail("give the file to write".into())
    };
    let number = |i: usize, default: usize| match args.get(i).map(|a| a.parse::<usize>()) {
        None => default,
        Some(Ok(n)) => n,
        Some(Err(e)) => fail(format!("argument {i}: {e}")),
    };
    let (layers, particles, batches, inactive) = (number(1, 1), number(2, 1000), number(3, 10), number(4, 3));
    let data = match NuclearData::workspace_reference() {
        Ok(d) => d,
        Err(e) => fail(format!("{e:?}")),
    };
    let recipes = seker::materials(seker::T_K);
    let materials = match BedMaterials::from_recipes(&recipes, &seker::reflector_materials(), &data.atomic_masses(), seker::T_K) {
        Ok(m) => m,
        Err(e) => fail(e.to_string()),
    };
    let bed = match seker::bed_surface_tracked(&materials, &recipes, layers) {
        Ok(b) => b,
        Err(e) => fail(e.to_string()),
    };
    let corner = |p: [f64; 3]| [cm(p[0]), cm(p[1]), cm(p[2])];
    let mut settings = Settings::new(particles, batches, inactive, corner(bed.source_lower), corner(bed.source_upper));
    settings.seed = 1;
    settings.options.source_only_fissionable = true;
    match Model::new(bed.geometry, settings).export_to_model_xml(path) {
        Ok(()) => println!("wrote {path}: {layers} layers, {:?}", bed.census),
        Err(e) => fail(e.to_string()),
    }
}
