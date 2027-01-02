// SPDX-License-Identifier: AGPL-3.0-only

//! Reading a GeN-Foam case back into [`GeNFoamDiffusionModel`]. **Strict by
//! comparison:** the values are read, the model's own files are regenerated,
//! and every file on disk must hold the same dictionary. An extra, missing or
//! different entry is an error.

use std::path::Path;

use outram_foam_basic_lib::io::dict::FoamFile;
use outram_foam_basic_lib::io::{FoamDict, FoamEntry};
use outram_foam_basic_lib::ldu_matrix::SolverSettings;

use super::genfoam::{FluxBc, GeNFoamDiffusionModel};
use crate::error::AppBuilderError;
use crate::genfoam::neutronics::pseudo_time::{PseudoTimeControls, VSMALL};
use crate::io::nuclear_data::read_nuclear_data;

fn fail(path: &Path, msg: impl Into<String>) -> AppBuilderError {
    AppBuilderError::Parse { file: path.display().to_string(), line: 0, msg: msg.into() }
}

fn dict_of_text(path: &Path, text: &str) -> Result<FoamDict, AppBuilderError> {
    match FoamFile::parse_named(text, path.display().to_string()) {
        Ok(f) => Ok(f.dict),
        Err(e) => Err(fail(path, e.to_string())),
    }
}

fn dict_of(path: &Path) -> Result<FoamDict, AppBuilderError> {
    match std::fs::read_to_string(path) {
        Ok(text) => dict_of_text(path, &text),
        Err(source) => Err(AppBuilderError::Io { path: path.to_path_buf(), source }),
    }
}

fn number(path: &Path, dict: &FoamDict, key: &str) -> Result<f64, AppBuilderError> {
    match dict.get(key) {
        Some(FoamEntry::Scalar(x)) => Ok(*x),
        _ => Err(fail(path, format!("`{key}` is missing or not a number"))),
    }
}

fn sub<'a>(path: &Path, dict: &'a FoamDict, key: &str) -> Result<&'a FoamDict, AppBuilderError> {
    match dict.get(key) {
        Some(FoamEntry::SubDict(d)) => Ok(d),
        _ => Err(fail(path, format!("missing dictionary `{key}`"))),
    }
}

/// Every file below `dir`, as paths relative to it.
fn files_below(dir: &Path, prefix: &str, out: &mut Vec<String>) -> Result<(), AppBuilderError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(source) => return Err(AppBuilderError::Io { path: dir.to_path_buf(), source }),
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(source) => return Err(AppBuilderError::Io { path: dir.to_path_buf(), source }),
        };
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        let path = entry.path();
        if path.is_dir() {
            // `blockMesh`'s output
            if entry.file_name() != "polyMesh" {
                if let Err(e) = files_below(&path, &format!("{name}/"), out) {
                    return Err(e);
                }
            }
        } else {
            out.push(name);
        }
    }
    Ok(())
}

fn flux_boundary(path: &Path) -> Result<Vec<(String, FluxBc)>, AppBuilderError> {
    let d = match dict_of(path) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    let boundary = match sub(path, &d, "boundaryField") {
        Ok(b) => b,
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for (name, entry) in boundary.iter() {
        let FoamEntry::SubDict(p) = entry else {
            return Err(fail(path, format!("boundaryField `{name}` is not a dictionary")));
        };
        let bc = match (p.get_word("type"), p.get("value")) {
            (Some("zeroGradient"), None) => FluxBc::ZeroGradient,
            (Some("fixedValue"), Some(FoamEntry::Tokens(t))) => {
                match t.get(1).and_then(|v| v.as_scalar()) {
                    Some(v) => FluxBc::FixedValue(v),
                    None => return Err(fail(path, format!("`{name}` value is not uniform"))),
                }
            }
            _ => return Err(fail(path, format!("flux condition on `{name}` is not supported"))),
        };
        out.push((String::from(name), bc));
    }
    Ok(out)
}

impl GeNFoamDiffusionModel {
    /// Read the case in `dir`.
    ///
    /// # Errors
    /// A missing file, a file the model does not write, or any entry that
    /// differs from what the model would write.
    pub fn from_case(dir: impl AsRef<Path>) -> Result<Self, AppBuilderError> {
        let dir = dir.as_ref();
        let control_path = dir.join("system/controlDict");
        let solution_path = dir.join("system/neutroRegion/fvSolution");
        let state_path = dir.join("0/uniform/reactorState");
        let (control, solution, state) = match (dict_of(&control_path), dict_of(&solution_path), dict_of(&state_path)) {
            (Ok(a), Ok(b), Ok(c)) => (a, b, c),
            (Err(e), ..) | (_, Err(e), _) | (.., Err(e)) => return Err(e),
        };
        let flux = match sub(&solution_path, &solution, "solvers").and_then(|s| {
            sub(&solution_path, s, "\"flux.*\"").or_else(|_| sub(&solution_path, s, "flux.*"))
        }) {
            Ok(f) => f,
            Err(e) => return Err(e),
        };
        let mut numbers = [0.0; 8];
        let wanted = [
            (&control_path, &control, "endTime"),
            (&control_path, &control, "deltaT"),
            (&control_path, &control, "writeInterval"),
            (&control_path, &control, "maxDeltaT"),
            (&control_path, &control, "maxPowerVariation"),
            (&state_path, &state, "pTarget"),
            (&solution_path, flux, "tolerance"),
            (&solution_path, flux, "maxIter"),
        ];
        for (slot, (path, dict, key)) in numbers.iter_mut().zip(wanted) {
            *slot = match number(path, dict, key) {
                Ok(x) => x,
                Err(e) => return Err(e),
            };
        }
        let [end_time, delta_t, write_interval, max_delta_t, max_power_variation, p_target, tolerance, max_iter] =
            numbers;
        let mesh = match super::import::block_mesh(&dir.join("system/neutroRegion/blockMeshDict")) {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        let nuclear_data = match read_nuclear_data(&dir.join("constant/neutroRegion/nuclearData")) {
            Ok(n) => n,
            Err(e) => return Err(e),
        };
        let flux_boundary = match flux_boundary(&dir.join("0/neutroRegion/defaultFlux")) {
            Ok(b) => b,
            Err(e) => return Err(e),
        };
        let model = Self {
            mesh,
            nuclear_data,
            flux_boundary,
            controls: PseudoTimeControls {
                delta_t,
                end_time,
                write_interval: Some(write_interval),
                adjust_time_step: true,
                max_delta_t,
                min_delta_t: VSMALL,
                max_power_variation,
                p_target,
            },
            linear: SolverSettings { tolerance, max_iter: max_iter as usize },
        };
        let expected = match model.case_files() {
            Ok(f) => f,
            Err(e) => return Err(e),
        };
        let mut present = Vec::new();
        if let Err(e) = files_below(dir, "", &mut present) {
            return Err(e);
        }
        if let Some(extra) = present.iter().find(|p| !expected.iter().any(|(rel, _)| rel == p)) {
            return Err(fail(&dir.join(extra), "this file is not supported"));
        }
        for (rel, text) in expected {
            let path = dir.join(rel);
            match (dict_of(&path), dict_of_text(&path, &text)) {
                (Ok(on_disk), Ok(ours)) if on_disk == ours => {}
                (Ok(_), Ok(_)) => return Err(fail(&path, "holds something the model cannot state")),
                (Err(e), _) | (_, Err(e)) => return Err(e),
            }
        }
        Ok(model)
    }
}
