// SPDX-License-Identifier: AGPL-3.0-only

//! The `pyapi` setup API against OpenFOAM.com (ESI) v2506 (gh:#2260: export
//! gh:#2262, file route gh:#2263, direct route gh:#2264).
//!
//! # Method
//! `verification_and_validation/pyapi_gh2260/cavity/case` is the case the API
//! exports for `PimpleFoamModel::lid_driven_cavity`; `../reference` holds
//! upstream v2506 `blockMesh` + `pimpleFoam`'s `U`, `p` and internal `phi` on
//! it at steps 1, 2, 5, 10, 25, 50 and 100, at 17 digits
//! (`../run_upstream.sh`). Predictions were written first
//! (`../PREDICTIONS.md`). Pass criterion: bit identity, no tolerance.
//!
//! # Results (2027-01-02, release, x86_64)
//! Both routes: 16 520 of 16 520 values bit-identical to upstream. See
//! `verification_and_validation/pyapi_gh2260/README.md`.

#![cfg(feature = "std")]

use miniz_oxide::inflate::decompress_to_vec;
use outram_foam_appbuilder_lib::pyapi::{PimpleFoamModel, VelocityBc};
use outram_foam_appbuilder_lib::solvers::pimple_foam::PimpleFoam;
use std::collections::BTreeMap;
use std::path::PathBuf;

const STEPS: [usize; 7] = [1, 2, 5, 10, 25, 50, 100];

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("verification_and_validation/pyapi_gh2260/cavity")
}

/// Every value at one snapshot, in the reference's order: U, then p, then phi.
fn values(s: &PimpleFoam) -> Vec<u64> {
    let mut out = Vec::new();
    for v in s.u.internal.iter() {
        out.extend([v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]);
    }
    out.extend(s.p.internal.iter().map(|x| x.to_bits()));
    out.extend(s.phi.internal.iter().take(s.mesh.n_internal_faces).map(|x| x.to_bits()));
    out
}

fn reference(path: &PathBuf) -> BTreeMap<usize, Vec<u64>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => panic!("read {}: {e}", path.display()),
    };
    // gzip written with `-n`: 10-byte header, 8-byte trailer.
    let raw = match decompress_to_vec(&bytes[10..bytes.len() - 8]) {
        Ok(r) => r,
        Err(e) => panic!("inflate: {e:?}"),
    };
    let mut out: BTreeMap<usize, Vec<u64>> = BTreeMap::new();
    let mut step = 0;
    for line in String::from_utf8_lossy(&raw).lines() {
        let mut it = line.split_whitespace();
        let tag = it.next().unwrap_or("");
        let numbers = it.map(|s| match s.parse::<f64>() {
            Ok(x) => x,
            Err(e) => panic!("number {s}: {e}"),
        });
        if tag == "#time" {
            step = (numbers.sum::<f64>() / 0.005).round() as usize;
        } else {
            out.entry(step).or_default().extend(numbers.map(f64::to_bits));
        }
    }
    out
}

fn run(model: &PimpleFoamModel) -> BTreeMap<usize, Vec<u64>> {
    let mut snapshots = BTreeMap::new();
    match model.run_with(|step, s| {
        if STEPS.contains(&step) {
            snapshots.insert(step, values(s));
        }
    }) {
        Ok(_) => snapshots,
        Err(e) => panic!("the model must run: {e}"),
    }
}

fn assert_identical(route: &str, port: &BTreeMap<usize, Vec<u64>>, upstream: &BTreeMap<usize, Vec<u64>>) {
    assert_eq!(upstream.keys().copied().collect::<Vec<_>>(), STEPS, "{route}: reference snapshots");
    let mut checked = 0;
    for (step, up) in upstream {
        let ours = &port[step];
        assert_eq!(ours.len(), up.len(), "{route}: step {step} length");
        let differ = ours.iter().zip(up).filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "{route}: step {step}: {differ} of {} values differ", up.len());
        checked += up.len();
    }
    assert_eq!(checked, 7 * (3 * 400 + 400 + 760), "{route}");
}

/// The exported text is the committed case upstream was run on, so the
/// reference belongs to what the API writes today.
#[test]
fn export_is_the_case_upstream_ran() {
    let files = match PimpleFoamModel::lid_driven_cavity().case_files() {
        Ok(f) => f,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(files.len(), 8);
    for (rel, text) in files {
        let committed = std::fs::read_to_string(folder().join("case").join(rel));
        assert_eq!(committed.ok().as_deref(), Some(text.as_str()), "{rel}");
    }
}

/// Exporting, reading back and exporting again gives the same text.
#[test]
fn import_loses_nothing() {
    let read = match PimpleFoamModel::from_case(folder().join("case")) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    };
    let (a, b) = match (read.case_files(), PimpleFoamModel::lid_driven_cavity().case_files()) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => panic!("{e}"),
    };
    assert_eq!(a, b);
}

#[test]
fn file_route_is_bit_identical_to_openfoam() {
    let model = match PimpleFoamModel::from_case(folder().join("case")) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    };
    assert_identical("file route", &run(&model), &reference(&folder().join("reference/upstream.txt.gz")));
}

#[test]
fn direct_route_is_bit_identical_to_openfoam() {
    assert_identical(
        "direct route",
        &run(&PimpleFoamModel::lid_driven_cavity()),
        &reference(&folder().join("reference/upstream.txt.gz")),
    );
}

/// The comparison can fail: a lid speed one unit in the last place faster is
/// seen.
#[test]
fn a_one_ulp_change_is_detected() {
    let mut model = PimpleFoamModel::lid_driven_cavity();
    model.u.boundary[0].1 = VelocityBc::FixedValue([f64::from_bits(1.0_f64.to_bits() + 1), 0.0, 0.0]);
    let ours = run(&model);
    let up = reference(&folder().join("reference/upstream.txt.gz"));
    assert!(ours.iter().any(|(step, v)| *v != up[step]));
}

/// A case holding something the model cannot is refused, not run.
#[test]
fn an_unsupported_case_is_refused() {
    let dir = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => panic!("{e}"),
    };
    let model = PimpleFoamModel::lid_driven_cavity();
    let edit = |rel: &str, from: &str, to: &str| {
        if let Err(e) = model.export_to_case(dir.path()) {
            panic!("{e}");
        }
        let path = dir.path().join(rel);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(text.contains(from), "{rel} has no {from}");
        if let Err(e) = std::fs::write(&path, text.replace(from, to)) {
            panic!("{e}");
        }
        assert!(PimpleFoamModel::from_case(dir.path()).is_err(), "{rel}: {to} was accepted");
    };
    edit("system/fvSchemes", "Gauss linear;\n    div((nuEff", "Gauss QUICK;\n    div((nuEff");
    edit("system/controlDict", "application     pimpleFoam;", "application     pimpleFoam;\nfunctions {}");
    edit("system/fvSolution", "preconditioner  DIC;", "preconditioner  FDIC;");
    edit("system/fvSolution", "pRefValue                 0;", "pRefValue                 1;");
    edit("constant/turbulenceProperties", "laminar", "RAS");
    edit("0/U", "type noSlip;", "type slip;");
    let extra = dir.path().join("system/fvOptions");
    if let Err(e) = model.export_to_case(dir.path()).map_err(|e| e.to_string()).and_then(|()| std::fs::write(&extra, "").map_err(|e| e.to_string())) {
        panic!("{e}");
    }
    assert!(PimpleFoamModel::from_case(dir.path()).is_err(), "fvOptions was ignored");
}
