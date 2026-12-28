// SPDX-License-Identifier: AGPL-3.0-only

//! One `mit-crpg/benchmarks` OpenMC model, read with the library's strict
//! XML reader (`outram_mc_libs::openmc_xml`, gh:#2201).

use std::path::Path;

use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::openmc_xml::{self, SourceSpace};

/// Every material temperature \[K\]; the models give none, OpenMC's default.
pub const TEMPERATURE_K: f64 = 293.6;

/// One material, with its densities resolved.
pub struct MaterialCard {
    pub id: i32,
    pub name: String,
    /// `(nuclide, atoms/barn-cm)`.
    pub nuclides: Vec<(String, f64)>,
    /// S(a,b) table names.
    pub sab: Vec<(String, f64)>,
}

/// A translated model.
pub struct Model {
    pub geometry: Geometry,
    /// Geometry material indices index this list.
    pub materials: Vec<MaterialCard>,
    /// The extent of the bounded surfaces, for the pictures.
    pub bounds: (Position, Position),
    /// Where the first generation is sampled.
    pub source_box: (Position, Position),
    /// Whether OpenMC keeps only the source's fissionable points.
    pub source_only_fissionable: bool,
}

fn read(dir: &Path, file: &str) -> String {
    match std::fs::read_to_string(dir.join(file)) {
        Ok(text) => text,
        Err(e) => panic!(
            "{}: {e}. Is the `upstream/mit-crpg-benchmarks` submodule checked out?",
            dir.join(file).display()
        ),
    }
}

/// Read the model in `dir`.
pub fn load(dir: &Path) -> Model {
    // The one archived deck (`leu-comp-therm-008/openmc/case-1/original`)
    // names its geometry `geometry_orig.xml`.
    let file = if dir.join("geometry.xml").exists() {
        "geometry.xml"
    } else {
        "geometry_orig.xml"
    };
    let xml = match openmc_xml::read(
        &read(dir, "materials.xml"),
        &read(dir, file),
        &read(dir, "settings.xml"),
    ) {
        Ok(xml) => xml,
        Err(e) => panic!("{}: {e}", dir.display()),
    };
    let materials = xml
        .materials
        .into_iter()
        .map(|mut card| {
            // As `run_openmc.py` does for ENDF/B-VIII.0.
            card.split_natural_carbon();
            // Atom fractions of `sum` materials: no atomic weights are needed.
            let nuclides = match card.atom_densities(|_| None) {
                Ok(nuclides) => nuclides,
                Err(e) => panic!("{}: {e}", dir.display()),
            };
            MaterialCard {
                id: card.id,
                name: card.name,
                nuclides,
                sab: card.sab,
            }
        })
        .collect();
    let Some(bounds) = xml.geometry.bounds else {
        panic!("{}: no extent to sample a source in", dir.display());
    };
    let (source_box, source_only_fissionable) = match xml.settings.source {
        Some(SourceSpace::Box { lower, upper, only_fissionable }) => {
            ((lower, upper), only_fissionable)
        }
        Some(SourceSpace::Point(p)) => ((p, p), false),
        // OpenMC's default source: a point at the origin.
        None => ((Position::ZERO, Position::ZERO), false),
    };
    Model {
        geometry: xml.geometry.geometry,
        materials,
        bounds,
        source_box,
        source_only_fissionable,
    }
}
