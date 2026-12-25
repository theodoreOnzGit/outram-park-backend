//! SPDX-License-Identifier: AGPL-3.0-only
//! OpenMC's `tests/unit_tests/test_deplete_activation.py` (v0.16.0, gh:#2201):
//! a W186 sphere with a 1 MeV point source, burned with source-rate
//! normalisation until half the W186 is gone.
//!
//! # Methodology
//!
//! The model and operator are ported through `outrammc`; upstream's random
//! radius and irradiation time are fixed at 3 cm and 2 days. The reference is
//! OpenMC with the PETIR libm, one thread
//! (`verification_and_validation/activation_vs_openmc/openmc_inputs/dump_reference.py`):
//! the capture tally, then the W186 atoms after one predictor step in the
//! "direct" mode and the three "flux" modes. Pass: the capture tally
//! bit-identical, atoms within 1e-9 relative.
//!
//! `test_decay` and `test_flux_rr_missing_nuclide` assert upstream's own
//! criteria (no reference run).
//!
//! # Results (2026-12-24)
//!
//! Capture tally bit-identical. Atoms: "flux" bit-identical, "direct" and
//! "flux_reactions" 1.8e-15, "flux_nuclides" 1.5e-16 relative (round-off in
//! the last step's CRAM solve). `test_decay` and the missing-nuclide case pass.

use std::path::PathBuf;
use std::sync::Arc;

use outram_mc_libs::outrammc::deplete::ChainXml as DepletionChainXml;
use outram_mc_libs::outrammc::data::read_nuclide_selected;
use outram_mc_libs::outrammc::deplete::Chain as DepletionChain;
use outram_mc_libs::outrammc::deplete::ChainNuclideData;
use outram_mc_libs::outrammc::deplete::CoupledNormalization;
use outram_mc_libs::outrammc::deplete::CoupledOperator;
use outram_mc_libs::outrammc::deplete::abc::TransportOperator;
use outram_mc_libs::outrammc::deplete::abc::DepSystemSolver;
use outram_mc_libs::outrammc::deplete::cram::IPFCramSolver as CramSolver;
use outram_mc_libs::outrammc::deplete::NuclideReaction;
use outram_mc_libs::outrammc::deplete::ReactionTable;
use outram_mc_libs::outrammc::data::Nuclide;
use outram_mc_libs::outrammc::lib::CsgGeometry;
use outram_mc_libs::outrammc::lib::CsgMaterial;
use outram_mc_libs::outrammc::lib::FixedSource;
use outram_mc_libs::outrammc::stats::{AngleKind, EnergyKind, IsotropicAngle, Monoenergetic, PointSource, SpatialKind};
use outram_mc_libs::outrammc::{self, cm, BoundaryType::Vacuum, Cell, Geometry, IndependentSource, Position, ScoreType, SourceBox, Tally, Universe};

const PI: f64 = std::f64::consts::PI;

fn library() -> PathBuf {
    match std::env::var_os("OUTRAM_ICSBEP_XS") {
        Some(p) => PathBuf::from(p),
        None => panic!("set OUTRAM_ICSBEP_XS"),
    }
}

fn read(name: &str) -> outram_mc_libs::outrammc::data::ReadNuclide {
    let path = library().join("neutron").join(format!("{name}.h5"));
    match read_nuclide_selected(&path, Some("294K"), &[]) {
        Ok(read) => read,
        Err(e) => panic!("{}: {e}", path.display()),
    }
}

fn nuclide(name: &str) -> Nuclide {
    match Nuclide::from_hdf5(&read(name), name) {
        Ok(built) => built,
        Err(e) => panic!("{name}: {e}"),
    }
}

/// The pointwise (n,gamma) table the flux modes collapse.
fn capture_table(name: &str) -> Option<NuclideReaction> {
    let read = read(name);
    let grid = read.energy.get("294K")?.clone();
    let rx = read.reactions.get(&102)?;
    Some(NuclideReaction { low: ReactionTable { grid, xs: rx.xs.clone(), threshold: rx.threshold_idx }, high: None })
}

fn chain(body: &str) -> DepletionChain {
    let xml = match DepletionChainXml::parse(&format!("<depletion_chain>{body}</depletion_chain>")) {
        Ok(xml) => xml,
        Err(e) => panic!("{e}"),
    };
    match DepletionChain::from_chain_xml(&xml, 0.0253) {
        Ok(chain) => chain,
        Err(e) => panic!("{e}"),
    }
}

fn capture_only(name: &str) -> String {
    format!(r#"<nuclide name="{name}" reactions="1"><reaction type="(n,gamma)" Q="0.0"/></nuclide>"#)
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

fn point_source() -> FixedSource {
    FixedSource::Independent(Arc::new(IndependentSource {
        spatial: SpatialKind::Point(PointSource { r: Position::new(0.0, 0.0, 0.0) }),
        energy: EnergyKind::Mono(Monoenergetic { e: 1.0e6 }),
        angle: AngleKind::Isotropic(IsotropicAngle),
        strength: 1.0,
        time: None,
    }))
}

/// A vacuum sphere of one nuclide, as the operator takes it.
struct Case {
    geometry: CsgGeometry,
    materials: Vec<CsgMaterial>,
    nuclides: Arc<Vec<Nuclide>>,
    volume: f64,
}

/// `name` at `density` atom/b-cm, also loading `extra`.
fn sphere(name: &str, density: f64, radius: f64, extra: &[&str]) -> Case {
    let w = outrammc::Material::new("m").add_nuclide(name, density);
    let surf = outrammc::Sphere(cm(radius)).boundary_type(Vacuum);
    let root = Universe::new(vec![Cell::new(&w, -&surf)]);
    let settings = outrammc::Settings::fixed_source(1000, 10);
    let model = outrammc::Model::new(Geometry::from_universe(root), settings).also_load(extra);
    let nuclides = match model.load::<core::convert::Infallible>(|n| Ok(nuclide(n))) {
        Ok(nuclides) => nuclides,
        Err(e) => match e {},
    };
    let (geometry, materials) = model.parts();
    Case { geometry: geometry.clone(), materials: materials.to_vec(), nuclides: Arc::new(nuclides), volume: 4.0 / 3.0 * PI * radius.powi(3) }
}

fn operator(case: &Case, chain: DepletionChain, energies: Vec<f64>) -> CoupledOperator {
    let data: Vec<ChainNuclideData> = chain
        .nuclide_names()
        .iter()
        .map(|name| ChainNuclideData {
            transport: case.nuclides.iter().position(|t| t.name == *name),
            gamma: capture_table(name),
            ..ChainNuclideData::default()
        })
        .collect();
    let settings = outrammc::lib::KeffSettings::new(1000, 0, 10);
    let source = SourceBox { lower: Position::default(), upper: Position::default() };
    match CoupledOperator::new(Arc::new(case.geometry.clone()), case.nuclides.clone(), case.materials.clone(), source, settings,
        vec![0], vec![case.volume], chain, data, energies, CoupledNormalization::SourceRate)
    {
        Ok(op) => op.with_fixed_source(point_source()),
        Err(e) => panic!("{e}"),
    }
}

/// One `PredictorIntegrator` step: the atoms after `dt` seconds.
fn step(op: &mut CoupledOperator, atoms: &[f64], source_rate: f64, dt: f64) -> Vec<f64> {
    let n = vec![atoms.to_vec()];
    let result = match op.evaluate(&n, source_rate) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };
    let matrix = match op.form_matrix(&result.rates, 0) {
        Ok(matrix) => matrix,
        Err(e) => panic!("{e}"),
    };
    match CramSolver::Cram48.solve(&matrix, atoms, dt, 1) {
        Ok(out) => out,
        Err(e) => panic!("{e:?}"),
    }
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS (ENDF/B-VIII.0 HDF5)"]
fn activation_matches_openmc_in_every_mode() {
    let text = include_str!("../verification_and_validation/activation_vs_openmc/openmc_outputs/reference.txt");
    let fields: Vec<Vec<&str>> = text.lines().map(|l| l.split_whitespace().collect()).collect();
    let one = |key: &str| fields.iter().find(|f| f.first() == Some(&key)).map(|f| hex(f[1]));
    let (Some(capture), Some(rate), Some(density)) = (one("CAPTURE"), one("SOURCE_RATE"), one("DENSITY")) else {
        panic!("reference.txt is missing its scalars");
    };
    let energies: Vec<f64> = fields.iter().filter(|f| f.first() == Some(&"ENERGY")).map(|f| hex(f[1])).collect();
    assert_eq!(energies.len(), 100);
    let expected = |mode: &str| -> Vec<f64> {
        fields.iter().filter(|f| f.first() == Some(&"ATOMS") && f[1] == mode).map(|f| hex(f[2])).collect()
    };

    // The plain tally upstream sizes its source rate from.
    let case = sphere("W186", density, 3.0, &[]);
    let source = SourceBox { lower: Position::default(), upper: Position::default() };
    let settings = outrammc::lib::KeffSettings::new(1000, 0, 10);
    let mut tally = Tally::new(1, "activation tally", vec![], vec![ScoreType::NGamma]);
    // The plain run takes `set_density('g/cm3', 19.3)` through the library's
    // AWR, as `Material::normalize_density`; the operator instead writes
    // Python's atom density (`DENSITY`), from its own atomic masses.
    let awr = case.nuclides[0].awr;
    let from_mass = 19.3 * 0.602214076 / 1.00866491595 * (1.0 / awr);
    let plain = sphere("W186", from_mass, 3.0, &[]);
    let model = outrammc::Model::from_parts(&plain.geometry, &plain.materials, source, &settings);
    let _ = model.run_fixed_source(&plain.nuclides, &point_source(), Some(&mut tally));
    assert_eq!(tally.bins[0].mean(10).to_bits(), capture.to_bits(), "capture: {:e} against {capture:e}", tally.bins[0].mean(10));

    let n0 = 1.0e24 * density * case.volume;
    let dt = 2.0 * 86400.0;
    let mut worst = 0.0_f64;
    for mode in ["direct", "flux", "flux_reactions", "flux_nuclides"] {
        // "flux_nuclides" also loads H3, which shifts the URR stream.
        let extra: &[&str] = if mode == "flux_nuclides" { &["H3"] } else { &[] };
        let case = sphere("W186", density, 3.0, extra);
        let mut op = operator(&case, chain(&capture_only("W186")), energies.clone());
        // Upstream's flux mode with `reactions` given tallies them directly.
        if mode != "flux" {
            op = op.with_direct_rates();
        }
        let atoms = [n0, step(&mut op, &[n0], rate, dt)[0]];
        let reference = expected(mode);
        assert_eq!(reference.len(), 2);
        for (ours, theirs) in atoms.iter().zip(&reference) {
            let relative = (ours - theirs).abs() / theirs;
            println!("{mode}: {ours:e} against {theirs:e} ({relative:e})");
            worst = worst.max(relative);
        }
    }
    assert!(worst < 1.0e-9, "worst {worst:e}");
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS (ENDF/B-VIII.0 HDF5)"]
fn decay_only_steps_halve_and_quarter() {
    let half_life = 4_365_792.0;
    let sr89 = format!(
        r#"<nuclide name="Sr89" half_life="{half_life}" decay_modes="1" reactions="1"><decay type="beta-" branching_ratio="1.0"/><reaction type="(n,gamma)" Q="0.0"/></nuclide>"#
    );
    let case = sphere("Sr89", 6.0e-3, 5.0, &[]);
    let mut op = operator(&case, chain(&sr89), vec![1.0e-5, 2.0e7]);
    let n0 = 6.0e-3 * 1.0e24 * case.volume;
    let n1 = step(&mut op, &[n0], 0.0, half_life)[0];
    let n2 = step(&mut op, &[n1], 0.0, 2.0 * half_life)[0];
    // pytest.approx's default, 1e-6 relative.
    assert!((n1 / n0 / 0.5 - 1.0).abs() < 1.0e-6, "{}", n1 / n0);
    assert!((n2 / n1 / 0.25 - 1.0).abs() < 1.0e-6, "{}", n2 / n1);
}

#[test]
#[ignore = "needs OUTRAM_ICSBEP_XS (ENDF/B-VIII.0 HDF5)"]
fn flux_rates_cover_a_chain_nuclide_not_in_the_model() {
    let density = 19.3 * 6.02214076e23 / 185.954 * 1.0e-24;
    let case = sphere("W186", density, 3.0, &["W184"]);
    let body = capture_only("W184") + &capture_only("W186");
    let mut op = operator(&case, chain(&body), vec![0.0, 20.0e6]);
    let atoms = [0.0, density * 1.0e24 * case.volume];
    let result = match op.evaluate(&[atoms.to_vec()], 10.0) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };
    assert!(result.rates.0[0].rate_for("W184").gamma > 0.0);
    let _ = step(&mut op, &atoms, 10.0, 100.0);
}
