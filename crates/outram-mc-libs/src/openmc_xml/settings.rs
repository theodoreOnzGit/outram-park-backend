// SPDX-License-Identifier: AGPL-3.0-only

//! `settings.xml` (`read_settings_xml`, `src/settings.cpp`), the part that
//! changes transport. Output-only elements are skipped.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use alloc::format;

use super::tree::Node;
use super::{exactly, number, XmlError};
use crate::geometry::position::Position;

/// `<run_mode>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    Eigenvalue,
    FixedSource,
}

/// The one source's spatial distribution.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SourceSpace {
    Box { lower: Position, upper: Position, only_fissionable: bool },
    Point(Position),
}

/// The transport settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XmlSettings {
    pub run_mode: RunMode,
    pub particles: usize,
    pub batches: usize,
    pub inactive: usize,
    pub generations_per_batch: usize,
    pub seed: u64,
    /// `None`: OpenMC's default source.
    pub source: Option<SourceSpace>,
    /// \[K\]; OpenMC's default is 293.6.
    pub temperature_default: f64,
    /// `<resonance_scattering>` is enabled (method `rvs`).
    pub resonance_scattering: bool,
}

/// Elements that only change what is written, not what is computed.
const OUTPUT_ONLY: [&str; 4] = ["output", "verbosity", "state_point", "source_point"];

/// Elements old decks carry that OpenMC v0.16.0 itself does not read
/// (`src/settings.cpp` never mentions them).
const UNREAD_UPSTREAM: [&str; 1] = ["energy_grid"];

pub(super) fn read(root: &Node) -> Result<XmlSettings, XmlError> {
    let mut known = alloc::vec![
        "run_mode", "particles", "batches", "inactive", "generations_per_batch", "seed", "source",
        "temperature_default", "temperature_method", "eigenvalue", "fixed_source",
    ];
    known.extend(OUTPUT_ONLY);
    known.extend(UNREAD_UPSTREAM);
    // Only the threshold of an error message about a poor source box.
    known.push("source_rejection_fraction");
    known.push("resonance_scattering");
    if let Err(e) = root.only(&known) {
        return Err(e);
    }
    // The older form keeps the run's counts in `<eigenvalue>` or
    // `<fixed_source>`, which also names the run mode (`src/settings.cpp`).
    let block = root.each("eigenvalue").next().or_else(|| root.each("fixed_source").next());
    if let Some(block) = block {
        let counts = ["particles", "batches", "inactive", "generations_per_batch"];
        if let Err(e) = block.only(&counts) {
            return Err(e);
        }
    }
    let counts = block.unwrap_or(root);
    let count = |name: &str, default: usize| match counts.field(name) {
        Some(text) => number::<usize>(text, name),
        None => Ok(default),
    };
    let mode = root.field("run_mode").or_else(|| match block.map(|b| b.name.as_str()) {
        Some("eigenvalue") => Some("eigenvalue"),
        Some(_) => Some("fixed source"),
        None => None,
    });
    let run_mode = match mode {
        Some("eigenvalue") => RunMode::Eigenvalue,
        Some("fixed source") => RunMode::FixedSource,
        other => return Err(XmlError::Unsupported(format!("run_mode {other:?}"))),
    };
    // Only `nearest` is read: the caller picks the table nearest each cell.
    if let Some(method) = root.field("temperature_method") {
        if method != "nearest" {
            return Err(XmlError::Unsupported(format!("temperature_method `{method}`")));
        }
    }
    let resonance_scattering = match root.each("resonance_scattering").next() {
        None => false,
        Some(node) => {
            if let Err(e) = node.only(&["enable", "method"]) {
                return Err(e);
            }
            if let Some(method) = node.field("method").filter(|&m| m != "rvs") {
                return Err(XmlError::Unsupported(format!("resonance scattering `{method}`")));
            }
            node.field("enable") == Some("true")
        }
    };
    let sources: alloc::vec::Vec<&Node> = root.each("source").collect();
    let source = match sources.as_slice() {
        [] => None,
        [one] => match source(one) {
            Ok(space) => Some(space),
            Err(e) => return Err(e),
        },
        _ => return Err(XmlError::Unsupported("more than one <source>".into())),
    };
    let temperature_default = match root.field("temperature_default") {
        Some(text) => number(text, "temperature_default"),
        None => Ok(293.6),
    };
    let seed = match root.field("seed") {
        Some(text) => number(text, "seed"),
        None => Ok(1),
    };
    let numbers = (
        count("particles", 0),
        count("batches", 0),
        count("inactive", 0),
        count("generations_per_batch", 1),
        seed,
        temperature_default,
    );
    match numbers {
        (Ok(particles), Ok(batches), Ok(inactive), Ok(generations), Ok(seed), Ok(temperature)) => {
            Ok(XmlSettings {
                run_mode,
                particles,
                batches,
                inactive,
                generations_per_batch: generations,
                seed,
                source,
                temperature_default: temperature,
                resonance_scattering,
            })
        }
        (Err(e), ..) | (_, Err(e), ..) | (_, _, Err(e), ..) | (_, _, _, Err(e), ..) => Err(e),
        (.., Err(e), _) => Err(e),
        (.., Err(e)) => Err(e),
    }
}

fn source(node: &Node) -> Result<SourceSpace, XmlError> {
    if let Err(e) = node.only(&["strength", "particle", "type", "space", "constraints"]) {
        return Err(e);
    }
    if node.field("particle").is_some_and(|p| p != "neutron") {
        return Err(XmlError::Unsupported("a source of other than neutrons".into()));
    }
    if node.field("type").is_some_and(|t| t != "independent") {
        return Err(XmlError::Unsupported(format!("source type {:?}", node.field("type"))));
    }
    let mut fissionable = false;
    if let Some(constraints) = node.each("constraints").next() {
        if let Err(e) = constraints.only(&["fissionable"]) {
            return Err(e);
        }
        fissionable = constraints.field("fissionable") == Some("true");
    }
    let Some(space) = node.each("space").next() else {
        return Err(XmlError::Unsupported("a <source> with no <space>".into()));
    };
    if let Err(e) = space.only(&["type", "parameters"]) {
        return Err(e);
    }
    let (kind, text) = match (space.required("type"), space.required("parameters")) {
        (Ok(kind), Ok(text)) => (kind, text),
        (Err(e), _) | (_, Err(e)) => return Err(e),
    };
    match kind {
        // `fission` is OpenMC's older name for a box restricted to fuel.
        "box" | "fission" => match exactly(text, 6, "source box") {
            Ok(p) => Ok(SourceSpace::Box {
                lower: Position::new(p[0], p[1], p[2]),
                upper: Position::new(p[3], p[4], p[5]),
                only_fissionable: fissionable || kind == "fission",
            }),
            Err(e) => Err(e),
        },
        "point" => match exactly(text, 3, "source point") {
            Ok(p) => Ok(SourceSpace::Point(Position::new(p[0], p[1], p[2]))),
            Err(e) => Err(e),
        },
        other => Err(XmlError::Unsupported(format!("source space `{other}`"))),
    }
}
