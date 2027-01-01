//! `outrammc::TrackingMode` and `outrammc::Universe::dh` against surface
//! tracking.
//!
//! **Methodology.** A vacuum sphere (R = 9 cm) holding one 4 cm cube tile of
//! HEU kernel (r = 1 cm) in graphite, repeated by the lattice's outer universe
//! inside r = 8 cm. LOW-tier embedded data (`Nuclide::from_core`). The same
//! model is run (a) surface tracked, (b) with the lattice universe declared DH
//! under `Hybrid`, (c) under `Delta`. 2 000 particles, 10 inactive + 30 active
//! batches, one seed each. Pass: (b) and (c) each within 4 combined standard
//! errors of (a). Delta tracking is unbiased, so a larger gap is a defect.
//!
//! `fixed_source_and_multigroup_follow_the_setting` runs the same two modes on
//! a fixed source (flux tally) and on a one-group multigroup sphere.
//!
//! **Results** (2026-12-23, release, one seed): surface 0.12775 +/- 0.00048,
//! hybrid 0.12918 +/- 0.00112 (+1.2 combined standard errors), delta
//! 0.12661 +/- 0.00137 (-0.8). Both inside the gate. One seed at modest
//! statistics: it shows no gross bias, not agreement to tens of pcm.
//! Same date: fixed-source flux 15.978 (surface) and 16.021 (delta), +0.3 %
//! against a 5 % gate (no batch error is taken); multigroup k 1.8792 +/- 0.0030
//! and 1.8750 +/- 0.0031, -1.0 combined standard errors.

use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::fixed_source::{FixedSource};
use outram_mc_libs::physics::physics_mg::{Mgxs, MgxsLibrary};
use outram_mc_libs::physics::transport_csg::SourceBox;
use outram_mc_libs::tally::tally::{ScoreType, Tally};
use outram_mc_libs::outrammc::{
    cm, BoundaryType, Cell, Geometry, Material, Model, RectLattice, Settings, Sphere, TrackingMode,
    Universe,
};

fn model(dh: bool, tracking: TrackingMode) -> Model {
    let fuel = Material::new("HEU").add_nuclide("U235", 4.5e-2).add_nuclide("U238", 2.5e-3);
    let graphite = Material::new("graphite").add_nuclide("C0", 8.0e-2);
    let kernel = Sphere(cm(1.0));
    let tile = Universe::new(vec![Cell::new(&fuel, -&kernel), Cell::new(&graphite, !(-&kernel))]);
    let filler = Universe::new(vec![Cell::new(&graphite, -&Sphere(cm(100.0)))]);
    let lattice = RectLattice::new([cm(-2.0); 3], [cm(4.0); 3], vec![vec![vec![tile]]]).outer(&filler);
    let cells = vec![Cell::new(&lattice, -&Sphere(cm(8.0)))];
    let grains = if dh { Universe::dh(cells) } else { Universe::new(cells) };
    let zone = Sphere(cm(8.0));
    let edge = Sphere(cm(9.0)).boundary_type(BoundaryType::Vacuum);
    let geometry = Geometry::new(vec![
        Cell::new(&grains, -&zone),
        Cell::new(&graphite, !(-&zone) & -&edge),
    ]);
    let mut settings = Settings::new(2000, 40, 10, [cm(-3.0); 3], [cm(3.0); 3]);
    settings.tracking = tracking;
    Model::new(geometry, settings)
}

fn k(dh: bool, tracking: TrackingMode) -> (f64, f64) {
    let mut model = model(dh, tracking);
    let nuclides = match model.load(|name, _, _| Nuclide::from_core(name)) {
        Ok(n) => n,
        Err(e) => panic!("embedded data: {e:?}"),
    };
    match model.run(&nuclides) {
        Ok(r) => (r.k_mean, r.k_std),
        Err(e) => panic!("the run keeps its fission source: {e}"),
    }
}

#[test]
fn hybrid_and_delta_agree_with_surface_tracking() {
    let surface = k(false, TrackingMode::Hybrid);
    let hybrid = k(true, TrackingMode::Hybrid);
    let delta = k(false, TrackingMode::Delta);
    println!("surface {surface:?}\nhybrid  {hybrid:?}\ndelta   {delta:?}");
    for (name, other) in [("hybrid", hybrid), ("delta", delta)] {
        let sigma = (surface.1 * surface.1 + other.1 * other.1).sqrt();
        assert!(sigma > 0.0 && (other.0 - surface.0).abs() < 4.0 * sigma, "{name}: {other:?} against {surface:?}");
    }
    assert_ne!(surface.0, hybrid.0, "the DH universe changed how it was tracked");
}

#[test]
fn fixed_source_and_multigroup_follow_the_setting() {
    let flux = |tracking| {
        let mut model = model(false, tracking);
        let nuclides = match model.load(|name, _, _| Nuclide::from_core(name)) {
            Ok(n) => n,
            Err(e) => panic!("embedded data: {e:?}"),
        };
        let mut tally = Tally::new(1, "flux", vec![], vec![ScoreType::Flux]);
        let source = FixedSource::Point { r: Position::ZERO, energy_ev: 2.0e6 };
        let mut settings = outram_mc_libs::outrammc::Settings::fixed_source(400, 10);
        settings.tracking = tracking;
        model.with_settings(settings.clone()).with_source(source.clone()).run_fixed_source(&nuclides, Some(&mut tally));
        tally.bins[0].sum / 10.0
    };
    let (surface, delta) = (flux(TrackingMode::Hybrid), flux(TrackingMode::Delta));
    println!("fixed source flux: surface {surface}, delta {delta}");
    assert_ne!(surface, delta, "the setting reached the fixed-source run");
    assert!((delta / surface - 1.0).abs() < 0.05, "{delta} against {surface}");

    let one_group = Mgxs::new(
        "g",
        vec![1.0],
        vec![0.5],
        vec![0.4],
        vec![1.0],
        vec![1.0],
        vec![0.5],
    );
    let lib = MgxsLibrary::new(vec![one_group.clone(), one_group]);
    let mg = |tracking| {
        let mut model = model(false, tracking);
        let h = 3.0;
        let source = SourceBox { lower: Position::new(-h, -h, -h), upper: Position::new(h, h, h) };
        let mut settings = outram_mc_libs::outrammc::Settings::eigenvalue(4000, 40, 10).seed(1);
        settings.tracking = tracking;
        let r = model.with_settings(settings.clone().source(source)).run_mg(&lib);
        (r.k_mean, r.k_std)
    };
    let (surface, delta) = (mg(TrackingMode::Hybrid), mg(TrackingMode::Delta));
    println!("multigroup k: surface {surface:?}, delta {delta:?}");
    assert_ne!(surface.0, delta.0, "the setting reached the multigroup run");
    let sigma = (surface.1 * surface.1 + delta.1 * delta.1).sqrt();
    assert!((delta.0 - surface.0).abs() < 4.0 * sigma, "{delta:?} against {surface:?}");
}
