// SPDX-License-Identifier: AGPL-3.0-only

//! `openmc.Model.from_xml` and `openmc.Model.from_model_xml`: a runnable
//! model from the XML decks OpenMC writes (gh:#2234).
//!
//! The decks are parsed by [`crate::openmc_xml`]; the materials become
//! [`Material`]s, so densities, thermal tables and temperatures are handled as
//! for a model built in Rust. As there, the nuclear data is loaded afterwards:
//!
//! ```ignore
//! let mut model = openmc::Model::from_model_xml("model.xml")?;
//! let nuclides = model.load_data(&library)?;
//! let result = model.run(&nuclides)?;
//! ```
//!
//! # Where this differs from the Python
//!
//! - **Tallies are not read** (`tallies.xml`, or `<tallies>` in `model.xml`):
//!   add them to the model in Rust.
//! - Only an eigenvalue deck is read; a fixed-source one is refused.
//! - The model cannot be written back out: it holds the lowered geometry, so
//!   `export_to_xml` refuses it.
//! - Anything else the reader does not implement is an error, never ignored
//!   (see [`crate::openmc_xml`]).

use super::*;
use crate::data_library::ResonanceScattering;
use crate::material::composition::{DensityUnits as Units, PercentType};
use crate::openmc_xml::{self, DensityUnits, MaterialCard, Percent, RunMode as XmlRunMode, SourceSpace, XmlModel};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;

/// Why an XML deck could not be made into a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlImportError(pub String);

impl core::fmt::Display for XmlImportError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "XML import: {}", self.0)
    }
}

fn text_of(path: &std::path::Path) -> Result<String, XmlImportError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) => Err(XmlImportError(format!("{}: {e}", path.display()))),
    }
}

/// The card as an `openmc.Material`.
fn material(card: &MaterialCard) -> Result<Material, XmlImportError> {
    let percent_type = match card.percent {
        Percent::Atom => PercentType::Ao,
        Percent::Weight => PercentType::Wo,
    };
    let mut material = Material::new(&card.name).id(card.id);
    for (nuclide, fraction) in &card.nuclides {
        material = material.add_nuclide_percent(nuclide, *fraction, percent_type);
    }
    material = match card.density {
        DensityUnits::Sum if card.percent == Percent::Weight => {
            return Err(XmlImportError(format!("material {}: weight fractions with 'sum' density", card.id)))
        }
        DensityUnits::Sum => material.set_density(Units::Sum, 0.0),
        DensityUnits::AtomPerBarnCm(value) => material.set_density(Units::AtomPerBarnCm, value),
        DensityUnits::GramPerCm3(value) => material.set_density(Units::GramPerCm3, value),
    };
    for (table, fraction) in &card.sab {
        material = material.add_s_alpha_beta_fraction(table, *fraction);
    }
    for nuclide in &card.isotropic {
        material = material.isotropic(nuclide);
    }
    if let Some(t) = card.temperature {
        material.temperature_kelvin = t;
        Arc::make_mut(&mut material.composition).temperature_set = true;
    }
    Ok(material)
}

impl Model {
    fn from_read(read: XmlModel) -> Result<Model, XmlImportError> {
        let cards = &read.settings;
        if cards.run_mode != XmlRunMode::Eigenvalue {
            return Err(XmlImportError("only an eigenvalue deck is read".to_string()));
        }
        let (source, only_fissionable) = match cards.source {
            Some(SourceSpace::Box { lower, upper, only_fissionable }) => (SourceBox { lower, upper }, only_fissionable),
            Some(SourceSpace::Point(p)) => (SourceBox { lower: p, upper: p }, false),
            // OpenMC's default source: a point at the origin.
            None => (SourceBox { lower: Position::ZERO, upper: Position::ZERO }, false),
        };
        let per_batch = cards.generations_per_batch.max(1);
        let Some(active) = cards.batches.checked_sub(cards.inactive) else {
            return Err(XmlImportError("more inactive batches than batches".to_string()));
        };
        let keff = KeffSettings {
            n_particles: cards.particles,
            n_inactive: cards.inactive * per_batch,
            n_active: active * per_batch,
            generations_per_batch: per_batch,
            seed: cards.seed,
            source_only_fissionable: only_fissionable,
            ..KeffSettings::default()
        };
        let mut settings = Settings::from_keff(&keff, source);
        settings.temperature.default_kelvin = cards.temperature_default;
        if cards.resonance_scattering {
            settings.resonance_scattering = Some(ResonanceScattering::default());
        }

        let mut materials = Vec::with_capacity(read.materials.len());
        for card in &read.materials {
            materials.push(material(card)?);
        }
        // The materials are lowered as a Rust-built model's are, on an empty
        // cell; the deck's own geometry then takes that cell's place.
        let refs: Vec<&Material> = materials.iter().collect();
        let empty = Sphere(cm(1.0)).vacuum();
        let shell = Geometry::new(alloc::vec![Cell::new(Fill::Void, -&empty)]).materials(&refs);
        let mut model = Model::new(shell, settings);
        model.geometry = read.geometry.geometry;
        model.source_geometry = None;
        Ok(model)
    }

    /// `openmc.Model.from_model_xml(path)`.
    ///
    /// # Errors
    ///
    /// A file that cannot be read, or a deck the reader does not implement.
    pub fn from_model_xml(path: impl AsRef<std::path::Path>) -> Result<Model, XmlImportError> {
        match openmc_xml::read_model(&text_of(path.as_ref())?) {
            Ok(read) => Model::from_read(read),
            Err(e) => Err(XmlImportError(e.to_string())),
        }
    }

    /// `openmc.Model.from_xml(geometry, materials, settings)`.
    ///
    /// # Errors
    ///
    /// As [`Model::from_model_xml`].
    pub fn from_xml(
        geometry: impl AsRef<std::path::Path>,
        materials: impl AsRef<std::path::Path>,
        settings: impl AsRef<std::path::Path>,
    ) -> Result<Model, XmlImportError> {
        let (materials, geometry, settings) =
            (text_of(materials.as_ref())?, text_of(geometry.as_ref())?, text_of(settings.as_ref())?);
        match openmc_xml::read(&materials, &geometry, &settings) {
            Ok(read) => Model::from_read(read),
            Err(e) => Err(XmlImportError(e.to_string())),
        }
    }
}
