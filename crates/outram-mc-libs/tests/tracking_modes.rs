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
//! **Results** (2026-12-23, release, one seed): surface 0.12775 +/- 0.00048,
//! hybrid 0.12918 +/- 0.00112 (+1.2 combined standard errors), delta
//! 0.12661 +/- 0.00137 (-0.8). Both inside the gate. One seed at modest
//! statistics: it shows no gross bias, not agreement to tens of pcm.

use outram_mc_libs::material::nuclide::Nuclide;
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
    let lattice = RectLattice::new([cm(-2.0); 3], [cm(4.0); 3], [1, 1, 1], vec![tile]).outer(&filler);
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
    let model = model(dh, tracking);
    let nuclides = match model.load(Nuclide::from_core) {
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
