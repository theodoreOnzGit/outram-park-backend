// SPDX-License-Identifier: AGPL-3.0-only
//! Test-only access to the TurboFlow reference files
//! (`verification_and_validation/turboflow_meanline/reference/`, written by
//! `dev/turboflow_reference/generate.py`; gh:#2044).

use super::geometry::{input_from_upstream_units, CascadeGeometryInput, CascadeType};

/// The parsed JSON of reference file `name` (without `.json`).
pub(crate) fn load(name: &str) -> serde_json::Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/turboflow_meanline/reference")
        .join(format!("{name}.json"));
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => panic!("reference {} unreadable: {e}", path.display()),
    };
    match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => panic!("reference {} is not JSON: {e}", path.display()),
    }
}

/// A float array under `v[key]` (nulls, upstream NaN, become NaN).
pub(crate) fn floats(v: &serde_json::Value, key: &str) -> Vec<f64> {
    match v[key].as_array() {
        Some(a) => a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect(),
        None => panic!("reference key '{key}' is not an array"),
    }
}

/// The cascade inputs of a reference `geometry` (input) object.
pub(crate) fn geometry_inputs(g: &serde_json::Value) -> Vec<CascadeGeometryInput> {
    let types: Vec<CascadeType> = match g["cascade_type"].as_array() {
        Some(a) => a
            .iter()
            .map(|t| match t.as_str() {
                Some("stator") => CascadeType::Stator,
                Some("rotor") => CascadeType::Rotor,
                other => panic!("unknown cascade type {other:?}"),
            })
            .collect(),
        None => panic!("no cascade_type"),
    };
    let f = |k: &str| floats(g, k);
    let (rhi, rho, rti, rto) = (f("radius_hub_in"), f("radius_hub_out"), f("radius_tip_in"), f("radius_tip_out"));
    let (pitch, chord, stagger, opening) = (f("pitch"), f("chord"), f("stagger_angle"), f("opening"));
    let (lea, lew, led) = (f("leading_edge_angle"), f("leading_edge_wedge_angle"), f("leading_edge_diameter"));
    let (tet, tmax, tip, frac) = (
        f("trailing_edge_thickness"),
        f("maximum_thickness"),
        f("tip_clearance"),
        f("throat_location_fraction"),
    );
    (0..types.len())
        .map(|i| {
            input_from_upstream_units(
                types[i], rhi[i], rho[i], rti[i], rto[i], pitch[i], chord[i], stagger[i], opening[i],
                lea[i], lew[i], led[i], tet[i], tmax[i], tip[i], frac[i],
            )
        })
        .collect()
}

/// `|a - b| / max(|b|, floor)`; equal NaNs count as agreement.
pub(crate) fn rel(a: f64, b: f64, floor: f64) -> f64 {
    if a.is_nan() && b.is_nan() {
        return 0.0;
    }
    (a - b).abs() / b.abs().max(floor)
}
