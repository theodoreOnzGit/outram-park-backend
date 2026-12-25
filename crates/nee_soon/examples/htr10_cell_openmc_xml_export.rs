// SPDX-License-Identifier: AGPL-3.0-only

//! **Write one step of the pebble-bed ladder (gh:#2231) as OpenMC's
//! `model.xml`**: the cells of `htr10_mgxs::cells`, surface tracked, built by
//! the full core's own pebble construction.
//!
//! ```bash
//! cargo run --release -p nee_soon --example htr10_cell_openmc_xml_export -- \
//!     fuel-pebble|graphite-pebble|seker-layer|seker-bed-7|seker-bed-19 DIR [PARTICLES BATCHES INACTIVE]
//! ```
//!
//! Writes `DIR/model.xml` and draws the assembled cell into `DIR` (xy and xz
//! slices, and for a fuelled cell a slice through a row of TRISO particles).
//! `graphite-pebble` holds no fuel, so it is a fixed 2 MeV point source; the
//! others are eigenvalue runs. Flux and reaction rates are tallied by
//! material. A command-line driver, so no test reaches `main`.

use nee_soon::htr10_mgxs::cells::Htr10Cell;
use nee_soon::htr10_rmc::data::{Htr10DataConfig, Htr10NuclideLayout};
use nee_soon::htr10_rmc::materials::{htr10_material_set, Htr10MaterialConfig};
use nee_soon::htr10_rmc::openmc_export::materials_xml;
use outram_mc_libs::geometry::plot::{render_material_slice, PlotBasis, Rgb, SlicePlot};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::openmc_xml::write_geometry;
use outram_mc_libs::pebble_beds::htr10::BoronReading;
use std::path::Path;

/// Stop with a message: every failure here is a bad input.
fn fail(what: String) -> ! {
    eprintln!("htr10_cell_openmc_xml_export: {what}");
    std::process::exit(1)
}

fn argument(args: &[String], i: usize, default: usize) -> usize {
    match args.get(i).map(|a| a.parse()) {
        None => default,
        Some(Ok(n)) => n,
        Some(Err(e)) => fail(format!("argument {i}: {e}")),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [case, folder] = [0, 1].map(|i| match args.get(i) {
        Some(a) => a.clone(),
        None => fail("usage: CASE DIR [PARTICLES BATCHES INACTIVE]".into()),
    });
    let particles = argument(&args, 2, 1000);
    let batches = argument(&args, 3, 10);
    let inactive = argument(&args, 4, 3);
    let (cell, eigenvalue) = match case.as_str() {
        "fuel-pebble" => (Htr10Cell::single_pebble_with(&Default::default(), usize::MAX), true),
        "graphite-pebble" => (Htr10Cell::single_graphite_pebble(), false),
        "seker-layer" => (Htr10Cell::seker_cluster_with(1, &Default::default(), usize::MAX), true),
        "seker-bed-7" => (Htr10Cell::seker_cluster_with(2, &Default::default(), usize::MAX), true),
        "seker-bed-19" => (Htr10Cell::seker_cluster_with(3, &Default::default(), usize::MAX), true),
        other => fail(format!("unknown case {other}")),
    };

    let layout = match Htr10NuclideLayout::plan(&Htr10DataConfig::default()) {
        Ok(layout) => layout,
        Err(e) => fail(e.to_string()),
    };
    let materials = htr10_material_set(
        &layout,
        Htr10MaterialConfig {
            temperature_k: 300.15,
            boron: BoronReading::Natural,
            reflector_zone: 22,
            reflector_carbon_scale: 1.0,
        },
    );
    let (geometry, used) = match write_geometry(&cell.geometry) {
        Ok(written) => written,
        Err(e) => fail(e.to_string()),
    };
    let mut xml = match materials_xml(&used, &materials, &layout) {
        Ok(xml) => xml,
        Err(e) => fail(e),
    };
    // Every nuclide of the model, listed: the deck generator needs names.
    let mut resonant: Vec<&str> = Vec::new();
    for component in used.iter().flat_map(|&m| &materials[m].components) {
        let name = layout.slots[component.nuclide_idx].name;
        if component.atom_density > 0.0 && !resonant.contains(&name) {
            resonant.push(name);
        }
    }
    xml.push_str(&geometry);
    let [x, y, z] = cell.half_extent;
    let (mode, inactive_card, source) = if eigenvalue {
        (
            "eigenvalue",
            format!("<inactive>{inactive}</inactive>\n"),
            format!(
                "<space type=\"box\"><parameters>{} {} {} {x} {y} {z}</parameters></space>\n\
                 <constraints><fissionable>true</fissionable></constraints>\n",
                -x, -y, -z
            ),
        )
    } else {
        (
            "fixed source",
            String::new(),
            "<space type=\"point\"><parameters>0.0 0.0 0.0</parameters></space>\n\
             <energy type=\"discrete\"><parameters>2000000.0 1.0</parameters></energy>\n"
                .into(),
        )
    };
    let bins: Vec<String> = used.iter().map(|m| (m + 1).to_string()).collect();
    let scores = if eigenvalue { "flux total absorption fission nu-fission" } else { "flux total absorption" };
    xml.push_str(&format!(
        "<settings>\n<run_mode>{mode}</run_mode>\n<particles>{particles}</particles>\n\
         <batches>{batches}</batches>\n{inactive_card}\
         <source type=\"independent\" strength=\"1.0\" particle=\"neutron\">\n{source}</source>\n\
         <source_rejection_fraction>1e-05</source_rejection_fraction>\n\
         <temperature_default>300.15</temperature_default>\n\
         <temperature_method>nearest</temperature_method>\n\
         <resonance_scattering><enable>true</enable><method>rvs</method><nuclides>{}</nuclides></resonance_scattering>\n\
         </settings>\n\
         <tallies>\n<filter id=\"1\" type=\"material\"><bins>{}</bins></filter>\n\
         <tally id=\"1\"><filters>1</filters><scores>{scores}</scores></tally>\n</tallies>\n</model>\n",
        resonant.join(" "),
        bins.join(" ")
    ));
    let folder = Path::new(&folder);
    if let Err(e) = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(folder.join("model.xml"), &xml)) {
        fail(format!("{}: {e}", folder.display()));
    }

    let colours = [
        (200, 40, 40), (240, 180, 60), (60, 160, 90), (40, 80, 160), (130, 90, 170),
        (150, 150, 150), (0, 160, 170), (230, 110, 180), (170, 200, 60), (110, 60, 40),
    ];
    let legend: Vec<(Rgb, &str)> = materials
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let (r, g, b) = colours[used.iter().position(|&u| u == i).unwrap_or(0) % colours.len()];
            (Rgb::new(r, g, b), m.name.as_str())
        })
        .collect();
    let mut plots = vec![
        ("xy", PlotBasis::Xy, [0.0, 0.0, 0.0], 2.0 * x.max(y)),
        ("xz", PlotBasis::Xz, [0.0, 0.0, 0.0], 2.0 * x.max(z)),
    ];
    if cell.triso_particles > 0 {
        // Zoomed, through a row of particle centres of the central ball.
        let [bx, by, bz] = cell.balls.iter().find(|b| b.1 && b.0[2].abs() < 1.0).map_or([0.0; 3], |b| b.0);
        plots.push(("particles_xy", PlotBasis::Xy, [bx, by, bz - 0.0566], 0.8));
    }
    for (name, basis, origin, width) in plots {
        let plot = SlicePlot {
            origin: Position::new(origin[0], origin[1], origin[2]),
            basis,
            width: [width, width],
            pixels: [1100, 1100],
            level: None,
            show_overlaps: true,
            meshlines: None,
        };
        let title = format!("{case} {name}: {width:.2} x {width:.2} cm");
        let (_, image) = render_material_slice(&cell.geometry, &plot, &legend, &title);
        let path = folder.join(format!("{case}_{name}.png"));
        if let Err(e) = image.write_png(&path) {
            fail(format!("{}: {e}", path.display()));
        }
    }
    println!("wrote {} with {} materials", folder.display(), used.len());
}
