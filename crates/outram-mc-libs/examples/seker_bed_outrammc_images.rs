// SPDX-License-Identifier: AGPL-3.0-only

//! Slices of the Şeker bed (one layer) as the assembly builder makes it
//! ("before") and as `pebble_beds::htr10::seker::bed` writes it with
//! `outrammc` ("after"), from the assembled geometries (gh:#2234). Prints how
//! many raw pixels differ. Images go to
//! `verification_and_validation/seker_bed_outrammc/`.

#[path = "common/seker_bed_model.rs"]
mod old;

use outram_mc_libs::geometry::plot::slice::{PlotBasis, SlicePlot};
use outram_mc_libs::geometry::plot::{render_material_slice, Rgb};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::outrammc::assembly::prelude::*;
use outram_mc_libs::pebble_beds::htr10::seker::{self, BedMaterials};

fn main() {
    let data = match NuclearData::workspace_reference() {
        Ok(d) => d,
        Err(e) => panic!("the workspace's ENDF tapes are tracked: {e:?}"),
    };
    let recipes = old::materials(old::T_K);
    let reflector = old::reflector_materials();
    let core = old::build(data, &recipes, &reflector, &old::FuelBall::Triso, 1, old::T_K);
    let before = match core.model.assemble() {
        Ok(a) => a,
        Err(e) => panic!("{e}"),
    };
    let masses = core.model.data().atomic_masses();
    let materials = match BedMaterials::from_recipes(&recipes, &reflector, &masses, old::T_K) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    };
    let after = match seker::bed(&materials, &recipes, 1) {
        Ok(b) => b.geometry.lower().geometry,
        Err(e) => panic!("{e}"),
    };
    let palette = [
        (Rgb::new(200, 30, 30), "UO2"),
        (Rgb::new(250, 200, 80), "buffer"),
        (Rgb::new(120, 80, 40), "PyC"),
        (Rgb::new(40, 140, 60), "SiC"),
        (Rgb::new(150, 150, 150), "matrix graphite"),
        (Rgb::new(90, 90, 90), "shell graphite"),
        (Rgb::new(180, 220, 250), "helium"),
        (Rgb::new(70, 100, 160), "reflector graphite"),
        (Rgb::new(150, 60, 160), "boronated brick"),
    ];
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("verification_and_validation/seker_bed_outrammc");
    if let Err(e) = std::fs::create_dir_all(&out) {
        panic!("{}: {e}", out.display());
    }
    // One fuel ball of the lowest plane of the bed, found from the census.
    let ball = match before.bed_census() {
        Ok(c) => match c.kept.iter().find(|b| b.fuel) {
            Some(b) => b.centre_cm,
            None => panic!("a bed has fuel balls"),
        },
        Err(e) => panic!("{e}"),
    };
    // The plane of particle centres nearest the ball's centre: centres sit at
    // (k + offset) pitches from it.
    let pitch = 0.195_123_501_374_449_95;
    let through: [f64; 3] = core::array::from_fn(|i| ball[i] + seker::layer::OFFSET[i] * pitch);
    let views: [(&str, [f64; 3], [f64; 2], &str); 4] = [
        ("core", [0.0, 0.0, 46.8], [400.0, 640.0], "whole core, x-z at y = 0 (cm)"),
        ("bed", [0.0, 0.0, -20.0], [200.0, 90.0], "one-layer bed, cone and tube, x-z at y = 0 (cm)"),
        ("ball", [ball[0], through[1], ball[2]], [7.0, 7.0], "one fuel ball, x-z (cm)"),
        ("triso", through, [0.6, 0.6], "TRISO particles near its centre, x-z (cm)"),
    ];
    for (name, at, width, title) in views {
        let plot = SlicePlot {
            origin: Position::new(at[0], at[1], at[2]),
            basis: PlotBasis::Xz,
            width,
            pixels: [(900.0 * width[0] / width[1].max(width[0])) as usize, (900.0 * width[1] / width[1].max(width[0])) as usize],
            level: None,
            show_overlaps: false,
            meshlines: None,
        };
        let mut raws = Vec::new();
        for (when, g) in [("before", &before.geometry), ("after", &after)] {
            let (raw, shown) = render_material_slice(g, &plot, &palette, &format!("{when}: {title}"));
            if let Err(e) = shown.write_png(&out.join(format!("{name}_{when}.png"))) {
                panic!("{e}");
            }
            raws.push(raw.to_png_bytes());
        }
        println!("{name}: raw images identical: {}", raws[0] == raws[1]);
    }
}
