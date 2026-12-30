// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors.

//! OpenMC's `tests/regression_tests/deplete_with_keff_search_control`
//! (v0.16.0, `617d35a`) with the Python-like API (gh:#2201). Research,
//! education and V&V only.
//!
//! **Methodology.** The test's pin with a rotatable and a translatable
//! universe, 1000 particles, 10 inactive + 40 active batches, one 1-day
//! Predictor/CRAM48 step at 174 W, a GRsecant search before the step and
//! again at the end, for each of the three parametrisations. Reference: OpenMC
//! itself on ENDF/B-VIII.0 with PETIR's maths preloaded
//! (`verification_and_validation/keff_search_control_vs_openmc/`). Compared:
//! every search evaluation (parameter, batches, `k - 1`, its sigma), the roots,
//! each step's `k`, and the chain nuclides' atoms.
//!
//! **Results:** see that folder's `README.md`.
#![cfg(feature = "std")]

use outram_mc_libs::outrammc::deplete::Chain as DepletionChain;
use outram_mc_libs::outrammc::deplete::ChainNuclideData;
use outram_mc_libs::outrammc::deplete::CoupledNormalization;
use outram_mc_libs::outrammc::deplete::CoupledOperator;
use outram_mc_libs::outrammc::{self, cm, BoundaryType, Cell, Geometry, Position, SourceBox, Universe};
use outram_mc_libs::outrammc::grsecant_search_for_keff;
use outram_mc_libs::outrammc::GrSecantSettings;
use outram_mc_libs::outrammc::deplete::abc::TransportOperator;
use outram_mc_libs::outrammc::deplete::abc::DepSystemSolver;
use outram_mc_libs::outrammc::deplete::cram::IPFCramSolver as CramSolver;
use std::sync::Arc;
use outram_mc_libs::outrammc::data::read_nuclide_selected;
use outram_mc_libs::outrammc::data::Nuclide;
use std::path::PathBuf;
use uom::si::f64::ThermodynamicTemperature;

const V: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/verification_and_validation/keff_search_control_vs_openmc/openmc_outputs");
const CHAIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../upstream/openmc/tests/chain_simple.xml");

fn library() -> PathBuf {
    match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    }
}

fn nuclide(name: &str) -> Nuclide {
    let path = library().join("neutron").join(format!("{name}.h5"));
    let read = match read_nuclide_selected(&path, Some("294K"), &[]) {
        Ok(read) => read,
        Err(e) => panic!("{}: {e}", path.display()),
    };
    match Nuclide::from_hdf5(&read, name) {
        Ok(built) => built,
        Err(e) => panic!("{name}: {e}"),
    }
}

#[derive(Clone, Copy)]
enum Case {
    Translation,
    Rotation,
    Refuel,
}

struct Reference {
    /// `(parameter, batches, k - 1, sigma)` of every evaluation, per search.
    searches: Vec<Vec<(f64, usize, f64, f64)>>,
    roots: Vec<f64>,
    k: Vec<f64>,
    /// `(step, nuclide, atoms)`.
    atoms: Vec<(usize, String, f64)>,
    /// `(material, nuclide, atoms/b-cm)` at the start.
    densities: Vec<(usize, String, f64)>,
    /// The fuel's densities as the operator holds them.
    number: Vec<(String, f64)>,
}

fn hex(text: &str) -> f64 {
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text),
    };
    let parsed = text.strip_prefix("0x").and_then(|t| t.split_once('p')).and_then(|(m, e)| {
        let (whole, fraction) = m.split_once('.')?;
        let bits = u64::from_str_radix(&format!("{whole}{fraction}"), 16).ok()?;
        Some(bits as f64 * 2.0_f64.powi(e.parse::<i32>().ok()? - 4 * fraction.len() as i32))
    });
    match parsed {
        Some(v) => sign * v,
        None => panic!("not a hex float: {text}"),
    }
}

fn number<T: std::str::FromStr>(text: &str) -> T {
    match text.parse() {
        Ok(v) => v,
        Err(_) => panic!("not a number: {text}"),
    }
}

fn reference(name: &str) -> Reference {
    let text = match std::fs::read_to_string(format!("{V}/{name}.txt")) {
        Ok(text) => text,
        Err(e) => panic!("{name}: {e}"),
    };
    let mut r = Reference { searches: Vec::new(), roots: Vec::new(), k: Vec::new(), atoms: Vec::new(), densities: Vec::new(), number: Vec::new() };
    let mut pending = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f[0] {
            "EVAL" => pending.push((hex(f[1]), number(f[2]), hex(f[3]), hex(f[4]))),
            "ROOT" => {
                r.roots.push(hex(f[1]));
                r.searches.push(std::mem::take(&mut pending));
            }
            "K" => r.k.push(hex(f[2])),
            "ATOMS" => r.atoms.push((number(f[1]), f[3].to_owned(), number(f[4]))),
            "NUMBER" => {
                if f[1] == "1" {
                    r.number.push((f[2].to_owned(), hex(f[3])));
                }
            }
            "DENSITY" => r.densities.push((number(f[1]), f[2].to_owned(), hex(f[3]))),
            other => panic!("unknown line {other}"),
        }
    }
    r
}

fn materials(r: &Reference) -> Vec<outrammc::Material> {
    (1..=3)
        .map(|id| {
            // OpenMC's final atom densities, stored as given (`set_densities`);
            // `add_nuclide` normalises them and can move the last bit.
            let (nuclides, densities): (Vec<&str>, Vec<f64>) =
                r.densities.iter().filter(|d| d.0 == id).map(|d| (d.1.as_str(), d.2)).unzip();
            outrammc::Material::new(&id.to_string()).set_densities(&nuclides, &densities)
        })
        .collect()
}

/// The test's `model()` with `translate_cell` / `rotate_cell` applied.
fn geometry(mats: &[outrammc::Material], translation: f64, rotation: f64) -> Geometry {
    let (f, h, w) = (&mats[0], &mats[1], &mats[2]);
    let surf_in = outrammc::ZCylinder(cm(0.5));
    let surf_mid = outrammc::ZCylinder(cm(0.8));
    let surf_out = outrammc::ZCylinder(cm(1.0)).boundary_type(BoundaryType::Reflective);
    let surf_top = outrammc::ZPlane(cm(40.0)).boundary_type(BoundaryType::Vacuum);
    let surf_bot = outrammc::ZPlane(cm(-40.0)).boundary_type(BoundaryType::Vacuum);
    let surf_trans = outrammc::ZPlane(cm(0.0));
    let surf_rot1 = outrammc::XPlane(cm(0.0));
    let surf_rot2 = outrammc::YPlane(cm(0.0));
    let cell_f = Cell::new(f, -&surf_in & -&surf_top & !&surf_bot);
    let cell_g = Cell::new(h, !&surf_in & -&surf_mid & -&surf_top & !&surf_bot & !&surf_rot2);
    let universe_rot = Universe::new(vec![Cell::new(w, -&surf_rot1), Cell::new(h, !&surf_rot1)]);
    let cell_rot = Cell::new(&universe_rot, !&surf_in & -&surf_mid & -&surf_top & !&surf_bot & -&surf_rot2)
        .rotation_degrees([0.0, 0.0, rotation]);
    let universe_trans = Universe::new(vec![Cell::new(w, !&surf_in & -&surf_trans), Cell::new(h, !&surf_in & !&surf_trans)]);
    let cell_trans = Cell::new(&universe_trans, !&surf_mid & -&surf_out & -&surf_top & !&surf_bot)
        .translation([cm(0.0), cm(0.0), cm(translation)]);
    Geometry::from_universe(Universe::new(vec![cell_f, cell_g, cell_rot, cell_trans]))
}

fn run(case: Case) {
    if !std::path::Path::new(CHAIN).exists() {
        eprintln!("skipped: needs the upstream/openmc submodule");
        return;
    }
    let (name, x0, x1, bracket) = match case {
        Case::Translation => ("translation", -11.0, -5.0, (-15.0, 0.0)),
        Case::Rotation => ("rotation", -80.0, -50.0, (-90.0, 0.0)),
        Case::Refuel => ("refuel", 2e-4, 1e-3, (1e-4, 2e-3)),
    };
    let r = reference(name);
    let mats = materials(&r);
    let settings = outrammc::lib::KeffSettings::new(1000, 10, 40);
    let source = SourceBox { lower: Position::default(), upper: Position::default() };
    let at_rest = |x: f64| match case {
        Case::Translation => geometry(&mats, x, 0.0),
        Case::Rotation => geometry(&mats, 0.0, x),
        Case::Refuel => geometry(&mats, 0.0, 0.0),
    };
    let mut model = outrammc::Model::new(at_rest(0.0), outrammc::Settings::from_keff(&settings, source));
    // The operator's tallies load these chain nuclides too; the first search
    // runs before they are loaded.
    let mut tallied = outrammc::Model::new(at_rest(0.0), outrammc::Settings::from_keff(&settings, source))
        .also_load(&["I135", "Xe135", "Xe136", "Cs135", "Gd157", "Gd156"]);
    if std::env::var_os("OUTRAM_ICSBEP_XS").is_none() {
        eprintln!("skipped: set OUTRAM_ICSBEP_XS");
        return;
    }
    let load = |model: &mut outrammc::Model| match model.load::<core::convert::Infallible>(|name, _, _| Ok(nuclide(name))) {
        Ok(nuclides) => nuclides,
        Err(e) => panic!("{e}"),
    };
    let (first_nuclides, nuclides) = (Arc::new(load(&mut model)), load(&mut tallied));
    let (geom, csg_materials) = model.parts();
    let index = |nuclide: &str| nuclides.iter().position(|n| n.name == nuclide);

    let chain = match DepletionChain::from_chain_xml_file(std::path::Path::new(CHAIN), 0.0253) {
        Ok(chain) => chain,
        Err(e) => panic!("chain: {e}"),
    };
    let names: Vec<String> = chain.nuclide_names().iter().map(|s| (*s).to_owned()).collect();
    let volume = core::f64::consts::PI * 0.5 * 0.5 * 80.0;
    let data: Vec<ChainNuclideData> = chain
        .nuclides()
        .iter()
        .map(|n| ChainNuclideData { transport: index(&n.name), fission_q: n.fission_q_ev.unwrap_or(0.0), ..ChainNuclideData::default() })
        .collect();
    let initial: Vec<f64> = names
        .iter()
        .map(|n| r.densities.iter().find(|d| d.0 == 1 && &d.1 == n).map_or(0.0, |d| d.2 * 1.0e24 * volume))
        .collect();
    // Nuclides outside the chain are rewritten from the operator's own copy.
    let mut operator_materials = csg_materials.to_vec();
    for c in &mut operator_materials[0].components {
        let name = &nuclides[c.nuclide_idx].name;
        if chain.index_of(name).is_none() {
            match r.number.iter().find(|n| &n.0 == name) {
                Some(n) => c.atom_density = n.1,
                None => panic!("{name} not in the operator's densities"),
            }
        }
    }
    let u235 = match index("U235") {
        Some(i) => i,
        None => panic!("no U235"),
    };
    let nuclides = Arc::new(nuclides);
    let mut op = match CoupledOperator::new(
        Arc::new(geom.clone()),
        nuclides.clone(),
        operator_materials,
        source,
        settings.clone(),
        vec![0],
        vec![volume],
        chain,
        data,
        vec![1.0e-5, 2.0e7],
        CoupledNormalization::FissionQ,
    ) {
        Ok(op) => op.with_direct_rates().with_upstream_seed(),
        Err(e) => panic!("{e}"),
    };
    let search_settings = GrSecantSettings {
        k_tol: 0.1,
        sigma_final: 5e-2,
        x_min: Some(bracket.0),
        x_max: Some(bracket.1),
        b0: 40,
        inactive: 10,
        ..Default::default()
    };
    // keff_search_control.run: evaluate, leaving the model at the last point.
    let search = |op: &mut CoupledOperator| {
        let mut evals = Vec::new();
        let found = grsecant_search_for_keff(
            |x, batches| {
                match case {
                    Case::Translation | Case::Rotation => {
                        let model = outrammc::Model::new(at_rest(x), outrammc::Settings::from_keff(&settings, source));
                        op.set_geometry(Arc::new(model.parts().0.clone()));
                    }
                    Case::Refuel => {
                        // `set_u235_density`, then `set_densities`' renormalisation.
                        let components = &mut op.materials[0].components;
                        for c in components.iter_mut().filter(|c| c.nuclide_idx == u235) {
                            c.atom_density = x;
                        }
                        let sum = components.iter().fold(0.0, |total, c| total + c.atom_density);
                        for c in components {
                            c.atom_density = c.atom_density / sum * sum;
                        }
                    }
                }
                let res = match op.run_in_session(batches) {
                    Ok(res) => res,
                    Err(e) => panic!("{e}"),
                };
                evals.push((x, batches + 10, res.k_mean - 1.0, res.k_std));
                res
            },
            x0,
            x1,
            &search_settings,
        );
        let found = match found {
            Ok(found) => found,
            Err(e) => panic!("{e:?}"),
        };
        (found.root, evals)
    };

    // The first search runs on the library's materials and nuclides.
    op.materials = csg_materials.to_vec();
    op.set_nuclides(first_nuclides);
    let mut roots = Vec::new();
    let mut searches = Vec::new();
    let (root, evals) = search(&mut op);
    roots.push(root);
    searches.push(evals);
    let n0 = op.atoms_from_materials(&[initial]);
    op.set_nuclides(nuclides.clone());
    let first = match op.evaluate(&n0, 174.0) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };
    let matrix = match op.form_matrix(&first.rates, 0) {
        Ok(matrix) => matrix,
        Err(e) => panic!("{e}"),
    };
    // The step is solved, then the final search writes over its result.
    let depleted = match CramSolver::Cram48.solve(&matrix, &n0[0], 86400.0, 1) {
        Ok(depleted) => depleted,
        Err(e) => panic!("{e:?}"),
    };
    let (root, evals) = search(&mut op);
    roots.push(root);
    searches.push(evals);
    let n1 = op.atoms_from_materials(&n0);
    assert_ne!(depleted, n1[0], "the step did burn");
    let last = match op.evaluate(&n1, 174.0) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };

    let rel = |a: f64, b: f64| if a == b { 0.0 } else { (a - b).abs() / a.abs().max(b.abs()) };
    let mut worst = [0.0_f64; 5];
    for (ours, theirs) in searches.iter().zip(&r.searches) {
        println!("{name} ours {ours:?}\n{name} ref  {theirs:?}");
        assert_eq!(ours.len(), theirs.len(), "{name}: evaluations");
        for (a, b) in ours.iter().zip(theirs) {
            assert_eq!(a.1, b.1, "{name}: batches");
            for (slot, pair) in [(a.0, b.0), (a.2, b.2), (a.3, b.3)].into_iter().enumerate() {
                worst[slot] = worst[slot].max(rel(pair.0, pair.1));
            }
        }
    }
    assert_eq!(roots.len(), r.roots.len());
    for (a, b) in roots.iter().zip(&r.roots) {
        worst[0] = worst[0].max(rel(*a, *b));
    }
    for (step, k) in [first.k.value, last.k.value].into_iter().enumerate() {
        println!("{name} k {step}: {k} / {}", r.k[step]);
        worst[3] = worst[3].max(rel(k, r.k[step]));
    }
    for (step, nuclide, atoms) in &r.atoms {
        let j = match names.iter().position(|n| n == nuclide) {
            Some(j) => j,
            None => panic!("{nuclide} not in the chain"),
        };
        let ours = if *step == 0 { n0[0][j] } else { n1[0][j] };
        worst[4] = worst[4].max(rel(ours, *atoms));
    }
    println!("{name} worst: parameter {:e}, k-1 {:e}, sigma {:e}, k {:e}, atoms {:e}", worst[0], worst[1], worst[2], worst[3], worst[4]);
    assert!(worst.iter().all(|w| *w < 1.0e-9), "{name}: {worst:?}");
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn translation_matches_openmc() {
    run(Case::Translation);
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn rotation_matches_openmc() {
    run(Case::Rotation);
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS and the upstream/openmc submodule"]
fn refuel_matches_openmc() {
    run(Case::Refuel);
}
