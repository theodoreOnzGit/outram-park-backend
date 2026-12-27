// SPDX-License-Identifier: AGPL-3.0-only
//! **OpenMC's `microxs` regression test**
//! (`tests/regression_tests/microxs/test.py`, v0.16.0 `617d35a`) on
//! `outrammc` (gh:#2201), all five parametrisations.
//!
//! **Methodology.** A bare 10 cm UO2 sphere, 1000 particles, 5 + 5 batches,
//! one-group (n,gamma) and fission cross sections of U235, O16 and Xe135 (the
//! last not in the material) by material and by a one-element mesh. The
//! reference is OpenMC itself on the same ENDF/B-VIII.0 HDF5 library with
//! PETIR's maths preloaded
//! (`verification_and_validation/microxs_vs_openmc/`); upstream's own CSV
//! values are ENDF/B-VII.1. Flux and every cross section are compared bit for
//! bit (upstream allows 1e-11).
//!
//! **Results (2026-12-24):** identical, both domains.
//!
//! **"flux" and "hybrid" modes (2026-12-24):** CASMO-40 group fluxes
//! collapsed on the pointwise data, by material and by mesh, and the material
//! case with U235 fission tallied directly. All identical.

use std::path::PathBuf;

use outram_mc_libs::outrammc::deplete::NuclideReaction;
use outram_mc_libs::outrammc::deplete::ReactionTable;
use outram_mc_libs::outrammc::deplete::get_microxs_and_flux_collapsed;
use outram_mc_libs::outrammc::deplete::get_microxs_and_flux_direct;
use outram_mc_libs::outrammc::data::Nuclide;
use outram_mc_libs::outrammc::lib::KeffSettings;
use outram_mc_libs::outrammc::{self, cm, BoundaryType::Vacuum, Cell, FilterKind, MaterialFilter, MeshFilter, MeshKind, Position, RegularMesh, ScoreType, SourceBox, Universe};
use outram_mc_libs::outrammc::lib::CsgGeometry;
use outram_mc_libs::outrammc::lib::CsgMaterial;
use outram_mc_libs::outrammc::data::read_nuclide_selected;

fn nuclide(name: &str) -> Nuclide {
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let path = library.join("neutron").join(format!("{name}.h5"));
    let read = match read_nuclide_selected(&path, Some("294K"), &[]) {
        Ok(read) => read,
        Err(e) => panic!("{}: {e}", path.display()),
    };
    match Nuclide::from_hdf5(&read, name) {
        Ok(built) => built,
        Err(e) => panic!("{name}: {e}"),
    }
}

/// Upstream's model: a vacuum sphere of UO2, with `also` loaded too.
fn sphere_model(also: &[&str]) -> (CsgGeometry, Vec<CsgMaterial>, Vec<Nuclide>) {
    let uo2 = outrammc::Material::new("uo2")
        .add_nuclide("U235", 0.023454061374079464)
        .add_nuclide("O16", 0.04690812274815893);
    let surf = outrammc::Sphere(cm(10.0)).boundary_type(Vacuum);
    let root = Universe::new(vec![Cell::new(&uo2, -&surf)]);
    let source = SourceBox { lower: Position::default(), upper: Position::default() };
    let mut model = outrammc::Model::new(outrammc::Geometry::from_universe(root), outrammc::Settings::from_keff(&settings(), source))
        .also_load(also);
    let nuclides = match model.load::<core::convert::Infallible>(|name, _, _| Ok(nuclide(name))) {
        Ok(nuclides) => nuclides,
        Err(e) => panic!("{e}"),
    };
    let (geometry, materials) = model.parts();
    (geometry.clone(), materials.to_vec(), nuclides)
}

fn settings() -> KeffSettings {
    KeffSettings { temperature_k: 293.6, source_only_fissionable: false, ..KeffSettings::new(1000, 5, 5) }
}

#[test]
#[ignore = "needs the ENDF/B-VIII.0 HDF5 library (OUTRAM_ICSBEP_XS)"]
fn microxs_direct_matches_openmc() {
    // Xe135 is loaded though no material holds it: the direct tally asks for it.
    let (geometry, materials, nuclides) = sphere_model(&["Xe135"]);
    // OpenMC's default source: isotropic, Watt, at the origin.
    let source = SourceBox { lower: Position::default(), upper: Position::default() };
    let settings = settings();
    let mesh = MeshKind::Regular(RegularMesh { lower_left: [-10.0, -10.0, -1.0e300], upper_right: [10.0, 10.0, 1.0e300], dimension: [1, 1, 1] });
    let domains: [(FilterKind, u64, [[u64; 2]; 3]); 2] = [
        (FilterKind::Material(MaterialFilter { material_indices: vec![0] }), 0x4022c52b2dc42e3f, [[0x3fc2b2285c5e94e6, 0x3ff40e414df517a8], [0x3f135763cd7aed26, 0x0000000000000000], [0x3f8e4438f4a05e21, 0x0000000000000000]]),
        (FilterKind::Mesh(MeshFilter { mesh }), 0x4022c52b2dc42e3f, [[0x3fc2b2285c5e94e6, 0x3ff40e414df517a8], [0x3f135763cd7aed26, 0x0000000000000000], [0x3f8e4438f4a05e21, 0x0000000000000000]]),
    ];
    for (domain, flux, expected) in domains {
        let out = match get_microxs_and_flux_direct(&geometry, &materials, &nuclides, source, &settings, domain, &[0, 1, 2], &[ScoreType::NGamma, ScoreType::Fission]) {
            Ok(out) => out,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(out.len(), 1);
        let ours: Vec<Vec<f64>> = out[0].micro.clone();
        let theirs: Vec<Vec<f64>> = expected.iter().map(|row| row.iter().map(|b| f64::from_bits(*b)).collect()).collect();
        assert_eq!(ours, theirs, "one-group cross sections");
        assert_eq!(out[0].flux.to_bits(), flux, "flux {}", out[0].flux);
    }
}

/// Pointwise (n,gamma) or fission of `name` at 294 K, as
/// `openmc.lib.Nuclide.collapse_rate` reads it.
fn reaction(name: &str, mt: i32) -> Option<NuclideReaction> {
    let library = std::env::var_os("OUTRAM_ICSBEP_XS")?;
    let path = PathBuf::from(library).join("neutron").join(format!("{name}.h5"));
    let read = match read_nuclide_selected(&path, Some("294K"), &[]) {
        Ok(read) => read,
        Err(e) => panic!("{}: {e}", path.display()),
    };
    let grid = read.energy.get("294K")?.clone();
    let rx = read.reactions.get(&mt)?;
    Some(NuclideReaction { low: ReactionTable { grid, xs: rx.xs.clone(), threshold: rx.threshold_idx }, high: None })
}

fn hex(text: &str) -> f64 {
    let parsed = text.strip_prefix("0x").and_then(|t| t.split_once('p')).and_then(|(m, e)| {
        let (whole, fraction) = m.split_once('.')?;
        let bits = u64::from_str_radix(&format!("{whole}{fraction}"), 16).ok()?;
        Some(bits as f64 * 2.0_f64.powi(e.parse::<i32>().ok()? - 4 * fraction.len() as i32))
    });
    match parsed {
        Some(v) => v,
        None => panic!("not a hex float: {text}"),
    }
}

#[test]
#[ignore = "needs the ENDF/B-VIII.0 HDF5 library (OUTRAM_ICSBEP_XS)"]
fn microxs_flux_and_hybrid_match_openmc() {
    let text = include_str!("../verification_and_validation/microxs_vs_openmc/openmc_outputs/collapse_reference.txt");
    let fields: Vec<Vec<&str>> = text.lines().map(|l| l.split_whitespace().collect()).collect();
    let energies: Vec<f64> = fields.iter().filter(|f| f[0] == "ENERGIES").flat_map(|f| f[1..].iter().map(|v| hex(v))).collect();
    assert_eq!(energies.len(), 41);
    // Xe135 is only collapsed, never loaded for transport.
    let (geometry, materials, nuclides) = sphere_model(&[]);
    let source = SourceBox { lower: Position::default(), upper: Position::default() };
    let settings = settings();
    let mesh = MeshKind::Regular(RegularMesh { lower_left: [-10.0, -10.0, -1.0e300], upper_right: [10.0, 10.0, 1.0e300], dimension: [1, 1, 1] });
    let names = ["U235", "O16", "Xe135"];
    let reactions = ["(n,gamma)", "fission"];
    let hybrid: (&[(usize, usize)], &[(ScoreType, usize)]) = (&[(0, 0)], &[(ScoreType::Fission, 1)]);
    let cases = [
        ("materials", "flux", FilterKind::Material(MaterialFilter { material_indices: vec![0] }), None),
        ("materials", "hybrid", FilterKind::Material(MaterialFilter { material_indices: vec![0] }), Some(hybrid)),
        ("mesh", "flux", FilterKind::Mesh(MeshFilter { mesh }), None),
    ];
    let mut compared = 0;
    for (domain, mode, filter, direct) in cases {
        let out = match get_microxs_and_flux_collapsed(&geometry, &materials, &nuclides, source, &settings, filter, &names, &reactions, &energies, reaction, direct) {
            Ok(out) => out,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(out.len(), 1);
        for f in fields.iter().filter(|f| f[0] != "ENERGIES" && f[1] == domain && f[2] == mode) {
            let (ours, theirs) = if f[0] == "FLUX" {
                (out[0].flux, hex(f[3]))
            } else {
                let row = names.iter().position(|n| *n == f[3]);
                let column = reactions.iter().position(|r| r.replace(',', ";") == f[4]);
                match (row, column) {
                    (Some(i), Some(k)) => (out[0].micro[i][k], hex(f[5])),
                    _ => panic!("unknown entry {f:?}"),
                }
            };
            assert_eq!(ours.to_bits(), theirs.to_bits(), "{domain} {mode} {f:?}: {ours} against {theirs}");
            compared += 1;
        }
    }
    assert_eq!(compared, 21);
}
