// SPDX-License-Identifier: AGPL-3.0-only

//! **Dump tutorial 8's Şeker bed, as assembled, for the OpenMC
//! code-to-code script**
//! (`verification_and_validation/seker_bed_openmc/`): every kept and rejected
//! ball, the TRISO lattice pitch, the particle and ball counts taken from the
//! geometry, and the atom densities of every material.
//!
//! ```text
//! cargo run --release -p outram-mc-libs --example seker_bed_export -- OUT_DIR [N_LAYERS]
//! ```
//!
//! No test reaches this `main`: it is CLI glue that writes files. The model it
//! dumps is pinned by `tests/model_seker_bed.rs`.

use std::fmt::Write as _;
use std::path::PathBuf;

use outram_mc_libs::model::prelude::*;

#[path = "common/seker_bed_model.rs"]
#[allow(dead_code)]
mod seker_bed_model;
use seker_bed_model as bed;
use bed::layer as seker;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(out) = args.next().map(PathBuf::from) else {
        eprintln!("usage: seker_bed_export OUT_DIR [N_LAYERS]");
        std::process::exit(2);
    };
    let layers: usize = match args.next().map(|a| a.parse()) {
        None => 12,
        Some(Ok(n)) => n,
        Some(Err(e)) => panic!("N_LAYERS must be a whole number: {e}"),
    };
    let mats = seker::materials(seker::T_K);
    let data = match NuclearData::workspace_reference() {
        Ok(d) => d,
        Err(e) => panic!("the export needs reference-data/endf: {e}"),
    };
    let core = bed::build(
        data,
        &mats,
        &bed::reflector_materials(),
        &seker::FuelBall::Triso,
        layers,
        seker::T_K,
    );
    let c = core.components;
    let a = match core.model.assemble() {
        Ok(a) => a,
        Err(e) => panic!("the tutorial's model must assemble: {e}"),
    };
    let beds = match a.bed_census() {
        Ok(b) => b,
        Err(e) => panic!("the model has a bed: {e}"),
    };
    let geom = match a.census() {
        Ok(g) => g,
        Err(e) => panic!("the census of an assembled model: {e}"),
    };

    let mut balls = String::from("x_cm,y_cm,z_cm,kind\n");
    for k in &beds.kept {
        let [x, y, z] = k.centre_cm;
        let kind = if k.fuel { "fuel" } else { "moderator" };
        let _ = writeln!(balls, "{x:.17},{y:.17},{z:.17},{kind}");
    }
    for r in &beds.rejected {
        let [x, y, z] = r.centre_cm;
        let _ = writeln!(balls, "{x:.17},{y:.17},{z:.17},rejected");
    }

    let particle = seker::triso_particle(&mats, &c.layer);
    let pitch = match Cube::for_whole_particles_in_sphere(
        &particle,
        Sphere::radius(uom::si::f64::Length::new::<uom::si::length::centimeter>(
            seker::FUEL_ZONE_R_CM,
        )),
        seker::PARTICLES_PER_PEBBLE,
        seker::OFFSET,
    ) {
        Ok(cube) => cube.sides_cm()[0],
        Err(e) => panic!("the model's own particle pitch: {e}"),
    };

    let particles: usize = geom
        .packings
        .iter()
        .filter(|p| p.delta_tracked)
        .map(|p| p.particles)
        .sum();
    let meta = format!(
        "key,value\nlayers,{layers}\ntriso_pitch_cm,{pitch:.17}\nfuel_balls,{}\nmoderator_balls,{}\nrejected_balls,{}\nparticles,{particles}\n",
        geom.copies(c.layer.shell),
        geom.copies(c.layer.moderator),
        beds.rejected_balls,
    );

    let mut materials = String::from("material,nuclide,atoms_per_barn_cm\n");
    for m in &a.resolved {
        for (iso, _) in &m.nuclides {
            let _ = writeln!(
                materials,
                "{},{},{:.17e}",
                m.name,
                iso.name(),
                m.atoms_per_barn_cm(*iso)
            );
        }
    }

    let write = |name: &str, text: &str| {
        if let Err(e) = std::fs::write(out.join(name), text) {
            panic!("could not write {name}: {e}");
        }
    };
    if let Err(e) = std::fs::create_dir_all(&out) {
        panic!("could not create {}: {e}", out.display());
    }
    write("balls.csv", &balls);
    write("meta.csv", &meta);
    write("materials.csv", &materials);
    println!("{beds}");
    println!("{particles} TRISO particles; wrote {}", out.display());
}
