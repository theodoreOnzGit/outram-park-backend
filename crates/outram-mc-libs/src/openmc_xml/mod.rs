// SPDX-License-Identifier: AGPL-3.0-only

//! **Read an OpenMC model from its XML files** (`materials.xml`,
//! `geometry.xml`, `settings.xml`, or a single `model.xml`), as OpenMC
//! v0.16.0 reads them. gh:#2201.
//!
//! **Strict:** an element or attribute this reader does not implement is an
//! [`XmlError::Unsupported`], never ignored, so a deck that loads is a deck
//! whose every input was taken. Only output settings are skipped.
//!
//! The crate holds no nuclear data, so materials come back as names and
//! densities; [`MaterialCard::atom_densities`] does OpenMC's unit conversion
//! once the caller knows each nuclide's atomic weight ratio.
//!
//! Hex lattices are read for orientation `y` (2026-12-24).
//!
//! **Not read yet:** `x` hex lattices, cell rotation, source energy and angle
//! distributions, macroscopic (multigroup) data, and tallies (their presence
//! is reported in [`XmlModel::has_tallies`]).

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

mod geometry;
mod materials;
mod settings;
mod tree;
mod write;

#[cfg(test)]
mod tests;

pub use geometry::XmlGeometry;
pub use write::write_geometry;
pub use materials::{DensityUnits, MaterialCard, Percent};
pub use settings::{RunMode, SourceSpace, XmlSettings};

/// Why a deck was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmlError {
    /// Not well-formed XML.
    Syntax(String),
    /// Well formed, but uses something this reader does not implement.
    Unsupported(String),
    /// Well formed, but inconsistent (a missing field, an unknown id).
    Invalid(String),
}

impl core::fmt::Display for XmlError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Syntax(what) => write!(f, "XML syntax: {what}"),
            Self::Unsupported(what) => write!(f, "not supported: {what}"),
            Self::Invalid(what) => write!(f, "invalid input: {what}"),
        }
    }
}

impl core::error::Error for XmlError {}

/// A model as its XML states it.
#[derive(Debug, Clone)]
pub struct XmlModel {
    pub geometry: XmlGeometry,
    /// Geometry material indices index this list.
    pub materials: Vec<MaterialCard>,
    pub settings: XmlSettings,
    /// A tallies file or element was given; this reader does not read it.
    pub has_tallies: bool,
}

/// Read the three separate files.
pub fn read(
    materials_xml: &str,
    geometry_xml: &str,
    settings_xml: &str,
) -> Result<XmlModel, XmlError> {
    let roots = (tree::parse(materials_xml), tree::parse(geometry_xml), tree::parse(settings_xml));
    match roots {
        (Ok(materials), Ok(geometry), Ok(settings)) => {
            assemble(&materials, &geometry, &settings, false)
        }
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => Err(e),
    }
}

/// Read a single `model.xml`.
pub fn read_model(model_xml: &str) -> Result<XmlModel, XmlError> {
    let root = match tree::parse(model_xml) {
        Ok(root) => root,
        Err(e) => return Err(e),
    };
    if let Err(e) = root.only(&["materials", "geometry", "settings", "tallies", "plots"]) {
        return Err(e);
    }
    match (part(&root, "materials"), part(&root, "geometry"), part(&root, "settings")) {
        (Ok(materials), Ok(geometry), Ok(settings)) => {
            let tallies = root.each("tallies").next().is_some();
            assemble(materials, geometry, settings, tallies)
        }
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => Err(e),
    }
}

/// The one child of `model.xml` called `name`.
fn part<'a>(root: &'a tree::Node, name: &str) -> Result<&'a tree::Node, XmlError> {
    match root.children.iter().find(|c| c.name == name) {
        Some(node) => Ok(node),
        None => Err(XmlError::Invalid(format!("model.xml has no <{name}>"))),
    }
}

/// The geometry of a `geometry.xml`, with the material cards its cells index,
/// for a caller that builds its own materials (`vv::lct008`).
pub(crate) fn read_geometry(
    materials_xml: &str,
    geometry_xml: &str,
    temperature_default: f64,
) -> Result<(XmlGeometry, Vec<MaterialCard>), XmlError> {
    let (materials, geometry) = match (tree::parse(materials_xml), tree::parse(geometry_xml)) {
        (Ok(materials), Ok(geometry)) => (materials, geometry),
        (Err(e), _) | (_, Err(e)) => return Err(e),
    };
    let cards = match materials::read(&materials) {
        Ok(cards) => cards,
        Err(e) => return Err(e),
    };
    match geometry::read(&geometry, &cards, temperature_default) {
        Ok(geometry) => Ok((geometry, cards)),
        Err(e) => Err(e),
    }
}

fn assemble(
    materials: &tree::Node,
    geometry: &tree::Node,
    settings: &tree::Node,
    has_tallies: bool,
) -> Result<XmlModel, XmlError> {
    let materials = match materials::read(materials) {
        Ok(materials) => materials,
        Err(e) => return Err(e),
    };
    let settings = match settings::read(settings) {
        Ok(settings) => settings,
        Err(e) => return Err(e),
    };
    match geometry::read(geometry, &materials, settings.temperature_default) {
        Ok(geometry) => Ok(XmlModel { geometry, materials, settings, has_tallies }),
        Err(e) => Err(e),
    }
}

/// A number, or an error naming what it was for.
fn number<T: core::str::FromStr>(text: &str, what: &str) -> Result<T, XmlError> {
    match text.trim().parse() {
        Ok(value) => Ok(value),
        Err(_) => Err(XmlError::Invalid(format!("{what}: `{text}` is not a number"))),
    }
}

/// Whitespace-separated numbers.
fn numbers<T: core::str::FromStr>(text: &str, what: &str) -> Result<Vec<T>, XmlError> {
    text.split_whitespace().map(|t| number(t, what)).collect()
}

/// [`numbers`] with a required count.
fn exactly(text: &str, count: usize, what: &str) -> Result<Vec<f64>, XmlError> {
    match numbers::<f64>(text, what) {
        Ok(values) if values.len() == count => Ok(values),
        Ok(values) => Err(XmlError::Invalid(format!(
            "{what}: {} numbers, expected {count}",
            values.len()
        ))),
        Err(e) => Err(e),
    }
}
