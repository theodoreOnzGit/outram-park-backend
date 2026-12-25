// SPDX-License-Identifier: AGPL-3.0-only

//! **Write the full HTR-10 model (`assemble_explicit_triso`) as OpenMC's
//! `model.xml`**, so OpenMC and OutramMC can run one input.
//!
//! ```bash
//! cargo run --release -p nee_soon --example htr10_openmc_xml_export -- \
//!     model.xml 12 [PARTICLES BATCHES INACTIVE]
//! ```
//!
//! Geometry: the surface-tracked full model at 8 rings and `N` Şeker layers,
//! reflector zones and borings included, written by
//! `openmc_xml::write_geometry`. Materials: `htr10_material_set` with the
//! default data choices at 300.15 K, natural boron, zone 22; each material
//! takes the S(α,β) tables its nuclide slots carry. Settings: eigenvalue,
//! `rvs` resonance scattering, `nearest` temperature, a fissionable box source
//! over the bed.
//!
//! **Check, run every time:** the written file is read back and its material
//! compared with the assembled model's at 400 000 points; any difference stops
//! the run.
//!
//! A command-line driver, so no unit test reaches `main`; the writer it calls
//! is tested in `outram-mc-libs`.

use nee_soon::htr10_rmc::core_model::assemble_explicit_triso;
use nee_soon::htr10_rmc::data::{Htr10DataConfig, Htr10NuclideLayout, ThermalLaw};
use nee_soon::htr10_rmc::materials::{htr10_material_set, Htr10MaterialConfig};
use outram_mc_libs::geometry::cell::SurfaceToken;
use outram_mc_libs::geometry::position::{Direction, Position};
use outram_mc_libs::openmc_xml::{read_model, write_geometry};
use outram_mc_libs::pebble_beds::htr10::BoronReading;
use std::fmt::Write as _;

/// Stop with a message: every failure here is a bad input.
fn fail(what: String) -> ! {
    eprintln!("htr10_openmc_xml_export: {what}");
    std::process::exit(1)
}

/// The library's table for a thermal law.
fn table(law: ThermalLaw) -> &'static str {
    match law {
        ThermalLaw::Graphite { mat: 30, .. } => "c_Graphite",
        ThermalLaw::Graphite { mat: 31, .. } => "c_Graphite_10p",
        ThermalLaw::Graphite { mat: 32, .. } => "c_Graphite_30p",
        ThermalLaw::Graphite { file, mat } => fail(format!("graphite law {file} MAT {mat}")),
        ThermalLaw::CInSiC => "c_C_in_SiC",
        ThermalLaw::SiInSiC => "c_Si_in_SiC",
        ThermalLaw::UInUO2 => "c_U_in_UO2",
        ThermalLaw::OInUO2 => "c_O_in_UO2",
        ThermalLaw::IronMetal => "c_Fe56",
        ThermalLaw::AluminumMetal => "c_Al27",
    }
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
    let Some(path) = args.first() else {
        fail("usage: model.xml LAYERS [PARTICLES BATCHES INACTIVE]".into());
    };
    let layers = argument(&args, 1, 12);
    let particles = argument(&args, 2, 10_000);
    let batches = argument(&args, 3, 140);
    let inactive = argument(&args, 4, 5);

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
    let core = assemble_explicit_triso(8, layers, usize::MAX);
    let (geometry, used) = match write_geometry(&core.geometry) {
        Ok(written) => written,
        Err(e) => fail(e.to_string()),
    };

    let mut xml = String::from("<?xml version='1.0' encoding='utf-8'?>\n<model>\n<materials>\n");
    for &m in &used {
        let material = &materials[m];
        let mut nuclides: Vec<(&str, f64)> = Vec::new();
        let mut tables: Vec<&str> = Vec::new();
        for component in &material.components {
            if component.atom_density <= 0.0 {
                continue;
            }
            let slot = &layout.slots[component.nuclide_idx];
            match nuclides.iter_mut().find(|(name, _)| *name == slot.name) {
                Some(entry) => entry.1 += component.atom_density,
                None => nuclides.push((slot.name, component.atom_density)),
            }
            if let Some(law) = slot.thermal {
                if !tables.contains(&table(law)) {
                    tables.push(table(law));
                }
            }
        }
        if nuclides.is_empty() {
            fail(format!("material {} is empty", material.name));
        }
        let name = material.name.replace('&', "&amp;").replace('<', "&lt;");
        let _ = writeln!(xml, "<material id=\"{}\" name=\"{name}\">", m + 1);
        xml.push_str("<density units=\"sum\"/>\n");
        for (nuclide, density) in nuclides {
            let _ = writeln!(xml, "<nuclide name=\"{nuclide}\" ao=\"{density}\"/>");
        }
        for t in tables {
            let _ = writeln!(xml, "<sab name=\"{t}\"/>");
        }
        xml.push_str("</material>\n");
    }
    xml.push_str("</materials>\n");
    xml.push_str(&geometry);
    let (r, h) = (core.bed_radius, core.bed_half_height);
    let _ = write!(
        xml,
        "<settings>\n<run_mode>eigenvalue</run_mode>\n<particles>{particles}</particles>\n\
         <batches>{batches}</batches>\n<inactive>{inactive}</inactive>\n\
         <source type=\"independent\" strength=\"1.0\" particle=\"neutron\">\n\
         <space type=\"box\"><parameters>{} {} {} {r} {r} {h}</parameters></space>\n\
         <constraints><fissionable>true</fissionable></constraints>\n</source>\n\
         <temperature_default>300.15</temperature_default>\n\
         <temperature_method>nearest</temperature_method>\n\
         <resonance_scattering><enable>true</enable><method>rvs</method></resonance_scattering>\n\
         <source_rejection_fraction>1e-05</source_rejection_fraction>\n</settings>\n</model>\n",
        -r, -r, -h
    );

    let back = match read_model(&xml) {
        Ok(model) => model,
        Err(e) => fail(format!("its own output: {e}")),
    };
    let written = &back.geometry.geometry;
    let u = Direction { u: 0.48, v: 0.6, w: 0.64 };
    let mut seed = 7u64;
    let mut next = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for point in 0..400_000 {
        // Half over the whole model, half in the bed.
        let (wide, low, high) = if point % 2 == 0 {
            (200.0, -250.0, 420.0)
        } else {
            (r, -h, h)
        };
        let p = Position::new(
            wide * (2.0 * next() - 1.0),
            wide * (2.0 * next() - 1.0),
            low + (high - low) * next(),
        );
        let here = core
            .geometry
            .locate(p, u, SurfaceToken::NONE)
            .and_then(|path| path.material)
            .map(|m| m + 1);
        let there = written
            .locate(p, u, SurfaceToken::NONE)
            .and_then(|path| path.material)
            .map(|m| back.materials[m].id as usize);
        if here != there {
            fail(format!("at {p:?}: assembled {here:?}, written {there:?}"));
        }
    }
    if let Err(e) = std::fs::write(path, &xml) {
        fail(format!("{path}: {e}"));
    }
    println!(
        "wrote {path}: N = {layers}, {} materials, {} bytes, 400000 points agree",
        used.len(),
        xml.len()
    );
}
