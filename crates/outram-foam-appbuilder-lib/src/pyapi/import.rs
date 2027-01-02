// SPDX-License-Identifier: AGPL-3.0-only

//! Reading an OpenFOAM case back into [`PimpleFoamModel`] (the file route,
//! gh:#2263). **Strict:** an unknown file, keyword or value is an error, never
//! ignored, so a case cannot silently run as something else.

use std::path::{Path, PathBuf};

use outram_foam_basic_lib::io::dict::FoamFile;
use outram_foam_basic_lib::io::{FoamDict, FoamEntry, FoamValue};
use outram_foam_mesh::block_mesh::{BlockMeshDict, Grading};
use outram_foam_basic_lib::mesh::PatchKind;

use super::*;
use crate::io::control_dict::{WriteFormat};
use crate::io::fv_schemes::{DdtScheme, GradScheme, InterpolationScheme, SnGradScheme};
use crate::io::fv_solution::PimpleControl;

fn fail(path: &Path, msg: impl Into<String>) -> AppBuilderError {
    AppBuilderError::Parse { file: path.display().to_string(), line: 0, msg: msg.into() }
}

fn text_of(path: &Path) -> Result<String, AppBuilderError> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(t),
        Err(source) => Err(AppBuilderError::Io { path: path.to_path_buf(), source }),
    }
}

fn dict_of(path: &Path) -> Result<FoamDict, AppBuilderError> {
    let text = match text_of(path) {
        Ok(t) => t,
        Err(e) => return Err(e),
    };
    match FoamFile::parse_named(&text, path.display().to_string()) {
        Ok(f) => Ok(f.dict),
        Err(e) => Err(fail(path, e.to_string())),
    }
}

/// One value as its canonical text (`Gauss linear`, `(1.0 0.0 0.0)`).
fn word(v: &FoamValue) -> String {
    match v {
        FoamValue::Scalar(x) => format!("{x:?}"),
        FoamValue::Word(w) | FoamValue::Str(w) => w.clone(),
        FoamValue::List(l) => format!("({})", l.iter().map(word).collect::<Vec<_>>().join(" ")),
        FoamValue::Dict(_) => String::from("{...}"),
    }
}

fn render(e: &FoamEntry) -> String {
    match e {
        FoamEntry::Scalar(x) => format!("{x:?}"),
        FoamEntry::Word(w) | FoamEntry::Str(w) => w.clone(),
        FoamEntry::Tokens(t) => t.iter().map(word).collect::<Vec<_>>().join(" "),
        FoamEntry::List(l) => format!("({})", l.iter().map(word).collect::<Vec<_>>().join(" ")),
        FoamEntry::Dimensioned(d) => d.value.iter().map(word).collect::<Vec<_>>().join(" "),
        FoamEntry::SubDict(_) => String::from("{...}"),
    }
}

fn only(path: &Path, dict: &FoamDict, allowed: &[&str]) -> Result<(), AppBuilderError> {
    match dict.iter().find(|(k, _)| !allowed.contains(k)) {
        Some((k, _)) => Err(fail(path, format!("entry `{k}` is not supported"))),
        None => Ok(()),
    }
}

fn need<'a>(path: &Path, dict: &'a FoamDict, key: &str) -> Result<&'a FoamEntry, AppBuilderError> {
    match dict.get(key) {
        Some(e) => Ok(e),
        None => Err(fail(path, format!("missing `{key}`"))),
    }
}

fn sub<'a>(path: &Path, dict: &'a FoamDict, key: &str) -> Result<&'a FoamDict, AppBuilderError> {
    match dict.get(key) {
        Some(FoamEntry::SubDict(d)) => Ok(d),
        _ => Err(fail(path, format!("missing dictionary `{key}`"))),
    }
}

fn number(path: &Path, dict: &FoamDict, key: &str) -> Result<f64, AppBuilderError> {
    match need(path, dict, key) {
        Ok(e) => match render(e).parse::<f64>() {
            Ok(x) => Ok(x),
            Err(_) => Err(fail(path, format!("`{key}` is not a number"))),
        },
        Err(e) => Err(e),
    }
}

fn count(path: &Path, dict: &FoamDict, key: &str) -> Result<usize, AppBuilderError> {
    match number(path, dict, key) {
        Ok(x) if x >= 0.0 && x.fract() == 0.0 => Ok(x as usize),
        Ok(_) => Err(fail(path, format!("`{key}` is not a non-negative integer"))),
        Err(e) => Err(e),
    }
}

/// `key` must read exactly `expected` if present (or must be present).
fn fixed(path: &Path, dict: &FoamDict, key: &str, expected: &[&str], required: bool) -> Result<(), AppBuilderError> {
    match dict.get(key) {
        Some(e) if expected.contains(&render(e).as_str()) => Ok(()),
        Some(e) => Err(fail(path, format!("`{key} {}` is not supported", render(e)))),
        None if required => Err(fail(path, format!("missing `{key}`"))),
        None => Ok(()),
    }
}

/// Read `system/controlDict`.
pub(crate) fn control_dict(path: &Path) -> Result<ControlDict, AppBuilderError> {
    let d = match dict_of(path) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    let checks: [Result<(), AppBuilderError>; 8] = [
        only(path, &d, &["application", "startFrom", "startTime", "stopAt", "endTime", "deltaT", "writeControl", "writeInterval", "purgeWrite", "writeFormat", "writePrecision", "writeCompression", "timeFormat", "timePrecision", "runTimeModifiable"]),
        fixed(path, &d, "application", &["pimpleFoam"], true),
        fixed(path, &d, "startFrom", &["startTime"], true),
        fixed(path, &d, "stopAt", &["endTime"], true),
        fixed(path, &d, "writeControl", &["timeStep"], true),
        fixed(path, &d, "writeFormat", &["ascii"], false),
        fixed(path, &d, "writeCompression", &["off", "no"], false),
        fixed(path, &d, "timeFormat", &["general"], false),
    ];
    for c in checks {
        if let Err(e) = c {
            return Err(e);
        }
    }
    let (start, end, dt, every) = match (
        number(path, &d, "startTime"),
        number(path, &d, "endTime"),
        number(path, &d, "deltaT"),
        count(path, &d, "writeInterval"),
    ) {
        (Ok(a), Ok(b), Ok(c), Ok(e)) => (a, b, c, e),
        (Err(e), ..) | (_, Err(e), ..) | (_, _, Err(e), _) | (_, _, _, Err(e)) => return Err(e),
    };
    let base = ControlDict::default();
    let purge_write = match d.get("purgeWrite") {
        Some(_) => match count(path, &d, "purgeWrite") {
            Ok(n) => n,
            Err(e) => return Err(e),
        },
        None => base.purge_write,
    };
    let write_precision = match d.get("writePrecision") {
        Some(_) => match count(path, &d, "writePrecision") {
            Ok(n) => n,
            Err(e) => return Err(e),
        },
        None => base.write_precision,
    };
    let run_time_modifiable = match d.get("runTimeModifiable").map(render).as_deref() {
        None => base.run_time_modifiable,
        Some("true" | "yes" | "on") => true,
        Some("false" | "no" | "off") => false,
        Some(_) => return Err(fail(path, "`runTimeModifiable` is not a switch")),
    };
    Ok(ControlDict {
        application: String::from("pimpleFoam"),
        start: StartControl::StartTime(start),
        stop: StopControl::EndTime(end),
        delta_t: dt,
        write_control: WriteControl::TimeStep(every),
        purge_write,
        write_format: WriteFormat::Ascii,
        write_precision,
        run_time_modifiable,
        ..base
    })
}

fn grad_scheme(path: &Path, text: &str) -> Result<GradScheme, AppBuilderError> {
    if text == "Gauss linear" {
        return Ok(GradScheme::GaussLinear);
    }
    match text.strip_prefix("cellLimited Gauss linear ").map(str::parse::<f64>) {
        Some(Ok(k)) => Ok(GradScheme::CellLimitedGaussLinear(k)),
        _ => Err(fail(path, format!("gradient scheme `{text}` is not supported"))),
    }
}

/// Read `system/fvSchemes`.
pub(crate) fn fv_schemes(path: &Path) -> Result<FvSchemes, AppBuilderError> {
    let d = match dict_of(path) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    if let Err(e) = only(path, &d, &["ddtSchemes", "gradSchemes", "divSchemes", "laplacianSchemes", "interpolationSchemes", "snGradSchemes"]) {
        return Err(e);
    }
    let (ddt, grad, div, lap, interp, sn) = match (
        sub(path, &d, "ddtSchemes"),
        sub(path, &d, "gradSchemes"),
        sub(path, &d, "divSchemes"),
        sub(path, &d, "laplacianSchemes"),
        sub(path, &d, "interpolationSchemes"),
        sub(path, &d, "snGradSchemes"),
    ) {
        (Ok(a), Ok(b), Ok(c), Ok(e), Ok(f), Ok(g)) => (a, b, c, e, f, g),
        (Err(e), ..) | (_, Err(e), ..) | (_, _, Err(e), ..) | (_, _, _, Err(e), ..) | (_, _, _, _, Err(e), _) | (.., Err(e)) => return Err(e),
    };
    let checks: [Result<(), AppBuilderError>; 7] = [
        only(path, ddt, &["default"]),
        only(path, grad, &["default", "grad(U)"]),
        only(path, div, &["default", "div(phi,U)", "div((nuEff*dev2(T(grad(U)))))"]),
        only(path, lap, &["default"]),
        only(path, interp, &["default"]),
        fixed(path, div, "default", &["none"], true),
        fixed(path, div, "div((nuEff*dev2(T(grad(U)))))", &["Gauss linear"], true),
    ];
    for c in checks.into_iter().chain([only(path, sn, &["default"]), fixed(path, interp, "default", &["linear"], true)]) {
        if let Err(e) = c {
            return Err(e);
        }
    }
    let text = |dict: &FoamDict, key: &str| need(path, dict, key).map(render);
    let (ddt_t, grad_t, div_t, lap_t, sn_t) = match (
        text(ddt, "default"),
        text(grad, "default"),
        text(div, "div(phi,U)"),
        text(lap, "default"),
        text(sn, "default"),
    ) {
        (Ok(a), Ok(b), Ok(c), Ok(e), Ok(f)) => (a, b, c, e, f),
        (Err(e), ..) | (_, Err(e), ..) | (_, _, Err(e), ..) | (_, _, _, Err(e), _) | (.., Err(e)) => return Err(e),
    };
    let ddt = match ddt_t.as_str() {
        "Euler" => DdtScheme::Euler,
        "backward" => DdtScheme::Backward,
        _ => return Err(fail(path, format!("ddt scheme `{ddt_t}` is not supported"))),
    };
    let default_grad = match grad_scheme(path, &grad_t) {
        Ok(g) => g,
        Err(e) => return Err(e),
    };
    let grad_u = match grad.get("grad(U)") {
        None => None,
        Some(e) => match grad_scheme(path, &render(e)) {
            Ok(g) => Some(g),
            Err(e) => return Err(e),
        },
    };
    let default_div = match div_t.as_str() {
        "Gauss linear" => DivScheme::GaussLinear,
        "Gauss upwind" => DivScheme::GaussUpwind,
        "Gauss linearUpwind grad(U)" => DivScheme::GaussLinearUpwind(div_t.clone()),
        _ => return Err(fail(path, format!("div scheme `{div_t}` is not supported"))),
    };
    let limited = |s: &str| s.strip_prefix("limited ").and_then(|k| k.parse::<f64>().ok());
    let (default_laplacian, want_sn) = match lap_t.strip_prefix("Gauss linear ") {
        Some("orthogonal") => (LaplacianScheme::GaussLinearOrthogonal, SnGradScheme::Uncorrected),
        Some("uncorrected") => (LaplacianScheme::GaussLinearUncorrected, SnGradScheme::Uncorrected),
        Some("corrected") => (LaplacianScheme::GaussLinearCorrected, SnGradScheme::Corrected),
        Some(other) => match limited(other) {
            Some(k) => (LaplacianScheme::GaussLinearLimited(k), SnGradScheme::Limited(k)),
            None => return Err(fail(path, format!("laplacian scheme `{lap_t}` is not supported"))),
        },
        None => return Err(fail(path, format!("laplacian scheme `{lap_t}` is not supported"))),
    };
    let default_sn_grad = match (sn_t.as_str(), limited(&sn_t)) {
        ("corrected", _) => SnGradScheme::Corrected,
        ("uncorrected" | "orthogonal", _) => SnGradScheme::Uncorrected,
        (_, Some(k)) => SnGradScheme::Limited(k),
        _ => return Err(fail(path, format!("snGrad scheme `{sn_t}` is not supported"))),
    };
    if default_sn_grad != want_sn {
        return Err(fail(path, "the snGrad scheme differs from the laplacian's"));
    }
    Ok(FvSchemes {
        ddt,
        default_grad,
        grad_u,
        default_div,
        default_laplacian,
        default_sn_grad,
        default_interpolation: InterpolationScheme::Linear,
    })
}

/// `p`, or `"(p|pFinal)"`, as the field names it stands for.
fn solver_keys(key: &str) -> Vec<String> {
    let key = key.trim_matches('"');
    match key.strip_prefix('(').and_then(|k| k.strip_suffix(')')) {
        Some(alternatives) => alternatives.split('|').map(String::from).collect(),
        None => vec![String::from(key)],
    }
}

fn solver_config(path: &Path, c: &FoamDict) -> Result<LinearSolverConfig, AppBuilderError> {
    if let Err(e) = only(path, c, &["solver", "preconditioner", "smoother", "tolerance", "relTol", "maxIter", "nSweeps"]) {
        return Err(e);
    }
    let (tolerance, rel_tol) = match (number(path, c, "tolerance"), number(path, c, "relTol")) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return Err(e),
    };
    // v2506 `lduMatrix::solver` default
    let max_iter = match c.get("maxIter") {
        Some(_) => match count(path, c, "maxIter") {
            Ok(n) => n,
            Err(e) => return Err(e),
        },
        None => 1000,
    };
    if let Err(e) = fixed(path, c, "nSweeps", &["1.0"], false) {
        return Err(e);
    }
    let text = |key: &str| c.get(key).map(render);
    match (text("solver").as_deref(), text("preconditioner").as_deref(), text("smoother").as_deref()) {
        (Some("PCG"), Some("DIC"), None) => Ok(pcg_dic(tolerance, rel_tol, max_iter)),
        (Some("smoothSolver"), None, Some("symGaussSeidel")) => Ok(sym_gauss_seidel(tolerance, rel_tol, max_iter)),
        (Some("GAMG"), None, Some("GaussSeidel")) => Ok(LinearSolverConfig {
            solver: LinearSolverType::Gamg,
            preconditioner: None,
            tolerance,
            rel_tol,
            max_iter,
            smoother: Some(String::from("GaussSeidel")),
            n_sweep: 1,
        }),
        _ => Err(fail(path, "solver other than PCG/DIC, GAMG/GaussSeidel or smoothSolver/symGaussSeidel")),
    }
}

/// Read `system/fvSolution`.
pub(crate) fn fv_solution(path: &Path) -> Result<FvSolution, AppBuilderError> {
    let d = match dict_of(path) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    if let Err(e) = only(path, &d, &["solvers", "PIMPLE"]) {
        return Err(e);
    }
    let (solvers, pimple) = match (sub(path, &d, "solvers"), sub(path, &d, "PIMPLE")) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return Err(e),
    };
    let mut out = FvSolution::default();
    out.solvers.clear();
    for (key, entry) in solvers.iter() {
        let FoamEntry::SubDict(c) = entry else {
            return Err(fail(path, format!("solvers entry `{key}` is not a dictionary")));
        };
        let config = match solver_config(path, c) {
            Ok(c) => c,
            Err(e) => return Err(e),
        };
        for name in solver_keys(key) {
            if !["p", "pFinal", "U", "UFinal"].contains(&name.as_str()) {
                return Err(fail(path, format!("solvers entry `{name}` is not supported")));
            }
            out.solvers.insert(name, config.clone());
        }
    }
    let checks = [
        only(path, pimple, &["momentumPredictor", "nOuterCorrectors", "nCorrectors", "nNonOrthogonalCorrectors", "pRefCell", "pRefValue"]),
        fixed(path, pimple, "momentumPredictor", &["yes", "true", "on"], false),
        fixed(path, pimple, "pRefCell", &["0.0"], false),
        fixed(path, pimple, "pRefValue", &["0.0"], false),
    ];
    for c in checks {
        if let Err(e) = c {
            return Err(e);
        }
    }
    out.pimple = match (
        count(path, pimple, "nOuterCorrectors"),
        count(path, pimple, "nCorrectors"),
        count(path, pimple, "nNonOrthogonalCorrectors"),
    ) {
        (Ok(o), Ok(c), Ok(n)) => PimpleControl {
            n_outer_correctors: o,
            n_correctors: c,
            n_non_orthogonal_correctors: n,
            consistent: false,
            correct_phi: false,
            frozen_flow: false,
        },
        (Err(e), ..) | (_, Err(e), _) | (.., Err(e)) => return Err(e),
    };
    Ok(out)
}

fn block_mesh(path: &Path) -> Result<BlockMesh, AppBuilderError> {
    let d = match dict_of(path) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    let checks = [
        only(path, &d, &["scale", "convertToMeters", "vertices", "blocks", "edges", "boundary", "mergePatchPairs"]),
        fixed(path, &d, "edges", &["()"], false),
        fixed(path, &d, "mergePatchPairs", &["()"], false),
    ];
    for c in checks {
        if let Err(e) = c {
            return Err(e);
        }
    }
    let text = match text_of(path) {
        Ok(t) => t,
        Err(e) => return Err(e),
    };
    let dict = match BlockMeshDict::parse(&text) {
        Ok(d) => d,
        Err(e) => return Err(fail(path, e.to_string())),
    };
    let mut blocks = Vec::new();
    for b in &dict.blocks {
        let [Grading::Uniform(x), Grading::Uniform(y), Grading::Uniform(z)] = &b.grading else {
            return Err(fail(path, "multi-grading is not supported"));
        };
        if b.edge_grading.is_some() || b.zone.is_some() {
            return Err(fail(path, "edgeGrading and block zones are not supported"));
        }
        blocks.push(HexBlock { vertices: b.vertices, cells: b.cells, grading: [*x, *y, *z] });
    }
    let mut patches = Vec::new();
    for p in &dict.patches {
        let patch_type = match p.kind {
            PatchKind::Wall => PatchType::Wall,
            PatchKind::Patch => PatchType::Patch,
            PatchKind::Empty => PatchType::Empty,
            _ => return Err(fail(path, "patch type other than wall, patch or empty")),
        };
        patches.push(Patch { name: p.name.clone(), patch_type, faces: p.faces.clone() });
    }
    Ok(BlockMesh {
        scale: dict.convert_to_meters,
        vertices: dict.vertices.iter().map(|v| [v.x, v.y, v.z]).collect(),
        blocks,
        patches,
    })
}

/// `uniform <value>`: the value's text.
fn uniform(path: &Path, dict: &FoamDict, key: &str) -> Result<String, AppBuilderError> {
    match need(path, dict, key) {
        Ok(e) => match render(e).strip_prefix("uniform ") {
            Some(v) => Ok(String::from(v)),
            None => Err(fail(path, format!("`{key}` is not uniform"))),
        },
        Err(e) => Err(e),
    }
}

fn scalar_text(path: &Path, text: &str) -> Result<f64, AppBuilderError> {
    match text.parse::<f64>() {
        Ok(x) => Ok(x),
        Err(_) => Err(fail(path, format!("`{text}` is not a number"))),
    }
}

fn vector_text(path: &Path, text: &str) -> Result<[f64; 3], AppBuilderError> {
    let inner = text.strip_prefix('(').and_then(|t| t.strip_suffix(')'));
    let parts: Vec<f64> = inner
        .map(|t| t.split_whitespace().filter_map(|x| x.parse().ok()).collect())
        .unwrap_or_default();
    match (parts.as_slice(), inner.map(|t| t.split_whitespace().count())) {
        ([x, y, z], Some(3)) => Ok([*x, *y, *z]),
        _ => Err(fail(path, format!("`{text}` is not a vector"))),
    }
}

/// A field file: its internal value's text and, per patch, `(name, type, value)`.
type FieldText = (String, Vec<(String, String, Option<String>)>);

fn field(path: &Path, dimensions: [f64; 7]) -> Result<FieldText, AppBuilderError> {
    let d = match dict_of(path) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    if let Err(e) = only(path, &d, &["dimensions", "internalField", "boundaryField"]) {
        return Err(e);
    }
    match d.get("dimensions") {
        Some(FoamEntry::Dimensioned(x)) if x.dims == dimensions => {}
        _ => return Err(fail(path, "unexpected dimensions")),
    }
    let internal = match uniform(path, &d, "internalField") {
        Ok(v) => v,
        Err(e) => return Err(e),
    };
    let boundary = match sub(path, &d, "boundaryField") {
        Ok(b) => b,
        Err(e) => return Err(e),
    };
    let mut patches = Vec::new();
    for (name, entry) in boundary.iter() {
        let FoamEntry::SubDict(p) = entry else {
            return Err(fail(path, format!("boundaryField `{name}` is not a dictionary")));
        };
        if let Err(e) = only(path, p, &["type", "value"]) {
            return Err(e);
        }
        let kind = match need(path, p, "type") {
            Ok(e) => render(e),
            Err(e) => return Err(e),
        };
        let value = match (kind.as_str(), p.get("value")) {
            ("fixedValue", _) => match uniform(path, p, "value") {
                Ok(v) => Some(v),
                Err(e) => return Err(e),
            },
            (_, None) => None,
            (_, Some(_)) => return Err(fail(path, format!("`value` on a `{kind}` patch"))),
        };
        patches.push((String::from(name), kind, value));
    }
    Ok((internal, patches))
}

fn velocity(path: &Path) -> Result<Velocity, AppBuilderError> {
    let (internal, patches) = match field(path, [0.0, 1.0, -1.0, 0.0, 0.0, 0.0, 0.0]) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let internal = match vector_text(path, &internal) {
        Ok(v) => v,
        Err(e) => return Err(e),
    };
    let mut boundary = Vec::new();
    for (name, kind, value) in patches {
        let bc = match (kind.as_str(), value) {
            ("fixedValue", Some(v)) => match vector_text(path, &v) {
                Ok(v) => VelocityBc::FixedValue(v),
                Err(e) => return Err(e),
            },
            ("noSlip", _) => VelocityBc::NoSlip,
            ("zeroGradient", _) => VelocityBc::ZeroGradient,
            ("empty", _) => VelocityBc::Empty,
            _ => return Err(fail(path, format!("U condition `{kind}` is not supported"))),
        };
        boundary.push((name, bc));
    }
    Ok(Velocity { internal, boundary })
}

fn pressure(path: &Path) -> Result<Pressure, AppBuilderError> {
    let (internal, patches) = match field(path, [0.0, 2.0, -2.0, 0.0, 0.0, 0.0, 0.0]) {
        Ok(f) => f,
        Err(e) => return Err(e),
    };
    let internal = match scalar_text(path, &internal) {
        Ok(v) => v,
        Err(e) => return Err(e),
    };
    let mut boundary = Vec::new();
    for (name, kind, value) in patches {
        let bc = match (kind.as_str(), value) {
            ("fixedValue", Some(v)) => match scalar_text(path, &v) {
                Ok(v) => PressureBc::FixedValue(v),
                Err(e) => return Err(e),
            },
            ("zeroGradient", _) => PressureBc::ZeroGradient,
            ("empty", _) => PressureBc::Empty,
            _ => return Err(fail(path, format!("p condition `{kind}` is not supported"))),
        };
        boundary.push((name, bc));
    }
    Ok(Pressure { internal, boundary })
}

fn viscosity(dir: &Path) -> Result<f64, AppBuilderError> {
    let path = dir.join("constant/transportProperties");
    let d = match dict_of(&path) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    for c in [
        only(&path, &d, &["transportModel", "nu"]),
        fixed(&path, &d, "transportModel", &["Newtonian"], true),
    ] {
        if let Err(e) = c {
            return Err(e);
        }
    }
    let turbulence: PathBuf = dir.join("constant/turbulenceProperties");
    let t = match dict_of(&turbulence) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    for c in [only(&turbulence, &t, &["simulationType"]), fixed(&turbulence, &t, "simulationType", &["laminar"], true)] {
        if let Err(e) = c {
            return Err(e);
        }
    }
    number(&path, &d, "nu")
}

/// Refuse any file the model does not hold: upstream might read it.
fn no_other_files(dir: &Path, sub_dir: &str, allowed: &[&str]) -> Result<(), AppBuilderError> {
    let path = dir.join(sub_dir);
    let entries = match std::fs::read_dir(&path) {
        Ok(e) => e,
        Err(source) => return Err(AppBuilderError::Io { path, source }),
    };
    for entry in entries {
        let name = match entry {
            Ok(e) => e.file_name().to_string_lossy().into_owned(),
            Err(source) => return Err(AppBuilderError::Io { path, source }),
        };
        if !allowed.contains(&name.as_str()) {
            return Err(fail(&path.join(name), "this file is not supported"));
        }
    }
    Ok(())
}

impl PimpleFoamModel {
    /// Read the case in `dir` (`openmc.Model.from_xml`'s counterpart). The
    /// mesh is read from `system/blockMeshDict`; a `constant/polyMesh` written
    /// by `blockMesh` is ignored.
    ///
    /// # Errors
    /// A missing file, or any file, keyword or value the model cannot hold.
    pub fn from_case(dir: impl AsRef<Path>) -> Result<Self, AppBuilderError> {
        let dir = dir.as_ref();
        for c in [
            no_other_files(dir, "system", &["controlDict", "blockMeshDict", "fvSchemes", "fvSolution"]),
            no_other_files(dir, "constant", &["transportProperties", "turbulenceProperties", "polyMesh"]),
            no_other_files(dir, "0", &["U", "p"]),
        ] {
            if let Err(e) = c {
                return Err(e);
            }
        }
        Ok(Self {
            mesh: match block_mesh(&dir.join("system/blockMeshDict")) {
                Ok(x) => x,
                Err(e) => return Err(e),
            },
            u: match velocity(&dir.join("0/U")) {
                Ok(x) => x,
                Err(e) => return Err(e),
            },
            p: match pressure(&dir.join("0/p")) {
                Ok(x) => x,
                Err(e) => return Err(e),
            },
            nu: match viscosity(dir) {
                Ok(x) => x,
                Err(e) => return Err(e),
            },
            control: match control_dict(&dir.join("system/controlDict")) {
                Ok(x) => x,
                Err(e) => return Err(e),
            },
            schemes: match fv_schemes(&dir.join("system/fvSchemes")) {
                Ok(x) => x,
                Err(e) => return Err(e),
            },
            solution: match fv_solution(&dir.join("system/fvSolution")) {
                Ok(x) => x,
                Err(e) => return Err(e),
            },
        })
    }
}
