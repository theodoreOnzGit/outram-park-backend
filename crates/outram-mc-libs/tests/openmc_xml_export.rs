// SPDX-License-Identifier: AGPL-3.0-only

//! **The XML `outrammc` writes is OpenMC's, byte for byte** (gh:#2234).
//!
//! # Methodology
//!
//! Each model here is the line-for-line twin of one in
//! `verification_and_validation/openmc_xml_export/openmc_inputs/make_reference.py`,
//! which builds it with OpenMC v0.16.0 (`617d35a`) and saves what
//! `export_to_model_xml` / `export_to_xml` write. The pass criterion is equal
//! bytes. Nothing is transported and no nuclear data is read.
//!
//! # Results (2026-12-26)
//!
//! All nine files are identical. This shows the writer agrees on these shapes;
//! it says nothing about shapes none of the six models uses.
//!
//! **2026-12-28:** two library benchmark models, Godiva and Jemima (`vv`),
//! are identical too.

#![cfg(feature = "std")]

use outram_mc_libs::material::composition::PercentType;
use outram_mc_libs::prelude::api::outrammc as openmc;
use outram_mc_libs::source::energy::{EnergyKind, WattSpectrum};
use outram_mc_libs::source::spatial::{BoxSource, PointSource, SpatialKind};
use uom::si::f64::{ThermodynamicTemperature, Volume};
use uom::si::thermodynamic_temperature::kelvin;
use uom::si::volume::cubic_centimeter;

use openmc::{cm, cm_exact, BoundaryType, DensityUnits, Fill, HexOrientation, Position, Region};

fn reference(name: &str) -> String {
    let path = format!(
        "{}/verification_and_validation/openmc_xml_export/openmc_inputs/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) => panic!("the committed OpenMC file {path} must be readable: {e}"),
    }
}

/// Run `export` into a new temporary directory and keep what it wrote.
fn written(tag: &str, export: impl FnOnce(&std::path::Path) -> Result<(), openmc::XmlExportError>) -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!("outram_xml_export_{tag}_{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&directory) {
        panic!("cannot create {}: {e}", directory.display());
    }
    if let Err(e) = export(&directory) {
        panic!("{e}");
    }
    directory
}

fn read(path: &std::path::Path) -> Result<String, openmc::XmlExportError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) => panic!("{}: {e}", path.display()),
    }
}

fn check(name: &str, ours: Result<String, openmc::XmlExportError>) {
    let ours = match ours {
        Ok(text) => text,
        Err(e) => panic!("{name}: {e}"),
    };
    let theirs = reference(name);
    for (i, (a, b)) in ours.lines().zip(theirs.lines()).enumerate() {
        assert_eq!(a, b, "{name}, line {}", i + 1);
    }
    assert_eq!(ours, theirs, "{name}");
}

fn pin_cell() -> (openmc::Geometry, openmc::Settings) {
    let uo2 = openmc::Material::new("uo2")
        .add_nuclide("U235", 0.00075)
        .add_nuclide("U238", 0.0222)
        .add_nuclide("O16", 0.046)
        .set_density(DensityUnits::GramPerCm3, 10.4);
    let water = openmc::Material::new("water")
        .add_nuclide("H1", 2.0)
        .add_nuclide("O16", 1.0)
        .set_density(DensityUnits::GramPerCm3, 0.997)
        .add_s_alpha_beta("c_H_in_H2O");
    let steel = openmc::Material::new("")
        .add_nuclide("Fe56", 0.0837)
        .volume(Volume::new::<cubic_centimeter>(12.5));

    let fuel_or = openmc::ZCylinder(cm(0.39));
    let clad_or = openmc::ZCylinder(cm(0.46));
    let fuel = openmc::Cell::new(&uo2, -&fuel_or);
    let clad = openmc::Cell::new(&steel, !&fuel_or & -&clad_or)
        .temperature(ThermodynamicTemperature::new::<kelvin>(600.0));
    let moderator = openmc::Cell::new(&water, !&clad_or).name("moderator");
    let pin = openmc::Universe::new(vec![fuel, clad, moderator]);
    let empty = openmc::Universe::new(vec![openmc::Cell::new(&water, Region::all())]);

    let lattice = openmc::RectLattice::new(
        [cm(-1.89), cm(-1.89)],
        [cm(1.26), cm(1.26)],
        vec![
            vec![pin.clone(), pin.clone(), pin.clone()],
            vec![pin.clone(), empty.clone(), pin.clone()],
            vec![pin.clone(), pin.clone(), pin.clone()],
        ],
    )
    .outer(&empty);

    let left = openmc::XPlane(cm(-1.89)).reflective();
    let right = openmc::XPlane(cm(1.89)).reflective();
    let front = openmc::YPlane(cm(-1.89)).reflective();
    let back = openmc::YPlane(cm(1.89)).reflective();
    let bottom = openmc::ZPlane(cm(-10.0)).vacuum();
    let top = openmc::ZPlane(cm(10.0)).vacuum();
    let core = openmc::Cell::new(&lattice, !&left & -&right & !&front & -&back & !&bottom & -&top);

    let mut settings = openmc::Settings::new(
        1000,
        10,
        2,
        [cm(-1.89), cm(-1.89), cm(-10.0)],
        [cm(1.89), cm(1.89), cm(10.0)],
    );
    settings.seed = 7;
    // The reference has `constraints={'fissionable': True}`.
    settings.options.source_only_fissionable = true;
    (openmc::Geometry::new(vec![core]), settings)
}

/// The pin cell with three `IndependentSource`s covering the space, angle,
/// energy and time distributions the writer writes.
#[test]
fn source_distributions_model_xml() {
    use outram_mc_libs::geometry::position::Direction;
    use outram_mc_libs::source::angle::{AngleKind, IsotropicAngle, MonodirectionalAngle};
    use outram_mc_libs::source::distribution::{Distribution, SpatialDistribution};
    use outram_mc_libs::source::source::IndependentSource;

    let uniform = |a: f64, b: f64| Distribution::Uniform { a, b, bias: None };
    let isotropic = || AngleKind::Isotropic(IsotropicAngle);
    let two_pi = 6.283185307179586;
    let cylindrical = match SpatialDistribution::cylindrical(
        uniform(0.0, 0.3),
        uniform(0.0, two_pi),
        uniform(-1.0, 1.0),
        [0.1, 0.2, 0.3],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
    ) {
        Ok(space) => space,
        Err(e) => panic!("{e}; the frame is the default one"),
    };

    let (geometry, mut settings) = pin_cell();
    settings.options.source_only_fissionable = false;
    settings.source = vec![
        IndependentSource {
            space: SpatialKind::Distribution(SpatialDistribution::Cartesian {
                x: uniform(-1.0, 1.0),
                y: uniform(-0.5, 0.5),
                z: uniform(0.0, 2.0),
            }),
            angle: AngleKind::Monodirectional(MonodirectionalAngle { d: Direction::new(0.0, 0.6, 0.8) }),
            energy: EnergyKind::Distribution(uniform(1.0e5, 2.0e6)),
            strength: 1.0,
            time: Some(uniform(0.0, 1.0e-6)),
        },
        IndependentSource {
            space: SpatialKind::Distribution(cylindrical),
            angle: isotropic(),
            energy: EnergyKind::Distribution(Distribution::Maxwell { theta: 1.3e6, bias: None }),
            strength: 0.5,
            time: None,
        },
        IndependentSource {
            space: SpatialKind::Distribution(SpatialDistribution::Spherical {
                r: uniform(0.0, 0.3),
                cos_theta: uniform(-1.0, 1.0),
                phi: uniform(0.0, two_pi),
                origin: [0.0; 3],
            }),
            angle: isotropic(),
            energy: EnergyKind::Watt(WattSpectrum { a: 0.965e6, b: 2.29e-6 }),
            strength: 0.25,
            time: None,
        },
    ]
    .into();
    check("source_distributions.xml", openmc::model_xml(&geometry, &settings));
}

/// The pin cell with sources covering the point cloud, the mu-phi angle and
/// the discrete, tabular, power-law, normal, mixture and biased distributions.
#[test]
fn more_source_distributions_model_xml() {
    use outram_mc_libs::geometry::position::Direction;
    use outram_mc_libs::source::angle::{AngleKind, PolarAzimuthalAngle, PolarAzimuthalDistributions, ScalarDist};
    use outram_mc_libs::source::distribution::{Distribution, SpatialDistribution, TabularInterp};
    use outram_mc_libs::source::source::IndependentSource;

    let two_pi = 6.283185307179586;
    let ok = |d: Result<Distribution, String>| match d {
        Ok(d) => d,
        Err(e) => panic!("{e}"),
    };
    let cloud = |strengths: &[f64], bias: Option<&[f64]>| {
        let points = vec![[0.0, 0.0, 0.0], [0.1, -0.2, 0.3]];
        let built = match bias {
            Some(b) => SpatialDistribution::point_cloud_biased(points, strengths, b),
            None => SpatialDistribution::point_cloud(points, strengths),
        };
        match built {
            Ok(space) => SpatialKind::Distribution(space),
            Err(e) => panic!("{e}"),
        }
    };
    let point = || SpatialKind::Distribution(SpatialDistribution::Point([0.0; 3]));
    let frame = match PolarAzimuthalAngle::new(
        Direction::new(0.0, 3.0, 4.0),
        Direction::new(1.0, 1.0, 0.0),
        ScalarDist::Constant(1.0),
        ScalarDist::Constant(0.0),
    ) {
        Ok(frame) => frame,
        Err(e) => panic!("{e}"),
    };
    let source = |space, angle, energy, time| IndependentSource { space, angle, energy: EnergyKind::Distribution(energy), strength: 1.0, time: Some(time) };
    let isotropic = || AngleKind::Isotropic(outram_mc_libs::source::angle::IsotropicAngle);

    let (geometry, mut settings) = pin_cell();
    settings.options.source_only_fissionable = false;
    settings.source = vec![
        source(
            cloud(&[1.0, 3.0], None),
            AngleKind::PolarAzimuthalDistributions(PolarAzimuthalDistributions {
                frame,
                mu: Distribution::uniform(0.0, 1.0),
                phi: Distribution::uniform(0.0, two_pi),
            }),
            Distribution::discrete_biased(&[1.0e6, 2.0e6], &[0.25, 0.75], &[0.5, 0.5]),
            Distribution::power_law(1.0e-9, 1.0e-6, 2.5),
        ),
        source(
            cloud(&[2.0, 1.0], Some(&[1.0, 1.0])),
            isotropic(),
            Distribution::tabular(&[1.0e3, 1.0e5, 2.0e6], &[1.0, 2.0, 0.5], TabularInterp::LogLog),
            ok(Distribution::normal(1.0e-6, 1.0e-7, 0.0, f64::MAX)),
        ),
        source(
            point(),
            isotropic(),
            Distribution::mixture_biased(
                vec![
                    (0.4, Distribution::discrete(&[1.0e6], &[1.0])),
                    (0.6, ok(Distribution::uniform(1.0e5, 2.0e5).with_bias(Distribution::power_law(1.0e5, 2.0e5, 1.0)))),
                ],
                &[0.5, 0.5],
            ),
            ok(Distribution::normal(0.0, 1.0e-7, -f64::MAX, f64::MAX)),
        ),
        source(
            point(),
            isotropic(),
            ok(Distribution::watt(0.965e6, 2.29e-6).with_bias(Distribution::maxwell(1.3e6))),
            Distribution::discrete(&[0.0, 1.0e-6], &[0.5, 0.5]),
        ),
    ]
    .into();
    check("source_more.xml", openmc::model_xml(&geometry, &settings));
}

#[test]
fn pin_cell_model_xml() {
    let (geometry, settings) = pin_cell();
    check("pin_cell.xml", openmc::model_xml(&geometry, &settings));
}

/// `openmc.Model.from_xml` on the three files OpenMC wrote for the pin cell:
/// the materials and their nuclides arrive as written. No nuclear data is
/// read; `tests/internal_vs_xml_path_2234.rs` runs an imported model.
#[test]
fn a_model_is_read_from_openmc_s_three_files() {
    let file = |name: &str| {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("verification_and_validation/openmc_xml_export/openmc_inputs")
            .join(name)
    };
    let model = match openmc::Model::from_xml(
        file("pin_cell_geometry.xml"),
        file("pin_cell_materials.xml"),
        file("pin_cell_settings.xml"),
    ) {
        Ok(model) => model,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(model.materials.len(), 3);
    for nuclide in ["U235", "U238", "O16", "H1", "Fe56"] {
        assert!(model.nuclide_names.iter().any(|n| n == nuclide), "{nuclide}");
    }
}

/// `openmc.Materials([...]).export_to_xml()` on its own.
#[test]
fn a_materials_collection_exports_on_its_own() {
    let water = openmc::Material::new("water").add_nuclide("H1", 0.06);
    let materials = openmc::Materials::new(&[&water]);
    let directory = written("materials", |directory| materials.export_to_xml(directory));
    let ball = openmc::Sphere(cm(1.0)).vacuum();
    let geometry = openmc::Geometry::new(vec![openmc::Cell::new(&water, -&ball)]);
    assert_eq!(read(&directory.join("materials.xml")), geometry.materials_xml());
}

#[test]
fn pin_cell_separate_files() {
    let (geometry, settings) = pin_cell();
    check("pin_cell_materials.xml", geometry.materials_xml());
    check("pin_cell_geometry.xml", geometry.geometry_xml());
    check("pin_cell_settings.xml", settings.settings_xml());

    // The `export_to_xml` methods write the same text: to a named file, or to
    // the default name in a directory.
    let directory = written("pin_cell", |directory| {
        geometry.export_to_xml(directory)?;
        settings.export_to_xml(directory.join("settings.xml"))
    });
    check("pin_cell_geometry.xml", read(&directory.join("geometry.xml")));
    check("pin_cell_settings.xml", read(&directory.join("settings.xml")));
}

#[test]
fn every_surface_and_lattice_model_xml() {
    let mat = openmc::Material::new("").add_nuclide("C12", 0.08).add_nuclide_percent("C13", 1.0e-5, PercentType::Wo);

    let ball = openmc::Sphere(cm(1.0));
    let off = openmc::SphereAt([cm(3.0), cm(0.5), cm(-0.25)], cm(0.5));
    let plane = openmc::Plane(1.0, 1.0, 0.0, cm_exact(2.0));
    let xc = openmc::XCylinder(cm(0.1), cm(0.2), cm(0.3));
    let yc = openmc::YCylinder(cm(0.1), cm(0.2), cm(0.3));
    let zc = openmc::ZCylinderAt(cm_exact(1e-5), cm_exact(1e16), cm(0.3));
    let cone = openmc::ZCone(cm(0.0), cm(0.0), cm(5.0), 0.25);
    let xcone = openmc::XCone(cm(1.0), cm(0.0), cm(0.0), 0.5);
    let ycone = openmc::YCone(cm(0.0), cm(1.0), cm(0.0), 0.5);
    let quad = openmc::Quadric(1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -4.0);
    let zero = cm(0.0);
    let xt = openmc::XTorus(zero, zero, zero, cm(3.0), cm(1.0), cm(0.5));
    let yt = openmc::YTorus(zero, zero, zero, cm(3.0), cm(1.0), cm(0.5));
    let zt = openmc::ZTorus(zero, zero, zero, cm(3.0), cm(1.0), cm(0.5));

    let inner = openmc::Universe::new(vec![
        openmc::Cell::new(&mat, -&ball),
        openmc::Cell::new(Fill::Void, !&ball),
    ]);
    let a = openmc::Cell::new(&inner, -&ball | -&off & -&plane)
        .translation([cm(1.0), cm(0.0), cm(-2.0)])
        .rotation_degrees([0.0, 0.0, 30.0]);
    let b = openmc::Cell::new(&mat, !(-&ball | -&off) & (!&xc | !&yc) & !&zc);
    let c = openmc::Cell::new(&mat, (-&cone & -&xcone) | (-&ycone & -&quad) | (-&xt & -&yt & -&zt))
        .temperature(ThermodynamicTemperature::new::<kelvin>(900.0));

    let ball_u = openmc::Universe::new(vec![
        openmc::Cell::new(&mat, -&openmc::Sphere(cm(0.4))),
        openmc::Cell::new(&mat, Region::all()),
    ]);
    let other = openmc::Universe::new(vec![openmc::Cell::new(&mat, Region::all())]);
    let (u, o) = (&ball_u, &other);

    let rect = openmc::RectLattice::new(
        [cm(-1.0), cm(-1.0), cm(-1.0)],
        [cm(1.0), cm(1.0), cm(1.0)],
        vec![
            vec![vec![u.clone(), o.clone()], vec![o.clone(), u.clone()]],
            vec![vec![o.clone(), u.clone()], vec![u.clone(), o.clone()]],
        ],
    );
    let ring = |n: usize, last: &openmc::Universe| {
        let mut ring = vec![u.clone(); n - 1];
        ring.push(last.clone());
        ring
    };
    let mut middle = vec![u.clone(); 6];
    middle[0] = o.clone();
    let hex_y = openmc::HexLattice::new([cm(0.0), cm(0.0)], cm(1.0), vec![ring(12, o), middle, vec![o.clone()]])
        .outer(&other);
    let level = vec![ring(6, o), vec![o.clone()]];
    let hex_x = openmc::HexLattice::stacked([cm(0.0), cm(0.0), cm(1.0)], [cm(1.0), cm(2.0)], vec![level.clone(), level])
        .orientation(HexOrientation::X);

    let d = openmc::Cell::new(&rect, -&openmc::SphereAt([cm(10.0), cm(0.0), cm(0.0)], cm(1.0)));
    let e = openmc::Cell::new(&hex_y, -&openmc::SphereAt([cm(20.0), cm(0.0), cm(0.0)], cm(3.0)));
    let f = openmc::Cell::new(&hex_x, -&openmc::SphereAt([cm(30.0), cm(0.0), cm(0.0)], cm(3.0)).vacuum());
    let geometry = openmc::Geometry::new(vec![a, b, c, d, e, f]);

    let mut settings = openmc::Settings::eigenvalue(500, 4, 0);
    settings.run_mode = openmc::RunMode::FixedSource;
    settings.source = openmc::IndependentSource {
        space: SpatialKind::Point(PointSource { r: Position::new(0.0, 0.5, 0.0) }),
        energy: EnergyKind::Mono(outram_mc_libs::source::energy::Monoenergetic { e: 2.53e-2 }),
        ..Default::default()
    }
    .into();
    check("shapes.xml", openmc::model_xml(&geometry, &settings));
}

#[test]
fn boundary_conditions_model_xml() {
    let mat = openmc::Material::new("a<b> & \"c\"")
        .add_nuclide("Pu239", 0.02)
        .set_density(DensityUnits::AtomPerBarnCm, 0.05);

    let left = openmc::XPlane(cm(-5.0)).boundary_type(BoundaryType::Periodic);
    let right = openmc::XPlane(cm(5.0)).boundary_type(BoundaryType::Periodic);
    let front = openmc::YPlane(cm(-5.0)).boundary_type(BoundaryType::White);
    let back = openmc::YPlane(cm(5.0)).reflective();
    let bottom = openmc::ZPlane(cm(-5.0)).vacuum();
    let top = openmc::ZPlane(cm(5.0)).vacuum();
    let ball = openmc::Sphere(cm_exact(1.234_567_890_123_456_7));

    let cube = !&left & -&right & !&front & -&back & !&bottom & -&top;
    let a = openmc::Cell::new(&mat, -&ball);
    let b = openmc::Cell::new(Fill::Void, cube & !(-&ball)).name("rest");
    let geometry = openmc::Geometry::new(vec![a, b]).periodic_surfaces(&left, &right).albedo(&back, 0.75);

    let mut settings = openmc::Settings::eigenvalue(100, 3, 1);
    settings.generations_per_batch = 2;
    settings.ptables = false;
    settings.source = openmc::IndependentSource {
        space: SpatialKind::Box(BoxSource {
            lower_left: Position::new(-5.0, -5.0, -5.0),
            upper_right: Position::new(5.0, 5.0, 5.0),
        }),
        energy: EnergyKind::Watt(WattSpectrum { a: 1.0e6, b: 2.5e-6 }),
        strength: 2.5,
        ..Default::default()
    }
    .into();
    check("boundaries.xml", openmc::model_xml(&geometry, &settings));
}

#[test]
fn hex_lattice_layouts_model_xml() {
    let mat = openmc::Material::new("").add_nuclide("C12", 0.08);
    let wide = openmc::Universe::new(vec![openmc::Cell::new(&mat, Region::all())]).id(100);
    let narrow = openmc::Universe::new(vec![openmc::Cell::new(&mat, Region::all())]).id(7);
    let mut cells: Vec<openmc::Cell> = Vec::new();
    for orientation in [HexOrientation::Y, HexOrientation::X] {
        for n_rings in 2..6 {
            let mut rings: Vec<Vec<openmc::Universe>> = (0..n_rings - 1)
                .map(|r| {
                    (0..6 * (n_rings - 1 - r))
                        .map(|k| if k % 4 == r { wide.clone() } else { narrow.clone() })
                        .collect()
                })
                .collect();
            rings.push(vec![wide.clone()]);
            let lattice = openmc::HexLattice::new([cm(0.0), cm(0.0)], cm(1.0), rings).orientation(orientation);
            let centre = [cm_exact(20.0 * cells.len() as f64), cm_exact(0.0), cm_exact(0.0)];
            cells.push(openmc::Cell::new(&lattice, -&openmc::SphereAt(centre, cm(1.0))));
        }
    }
    let geometry = openmc::Geometry::new(cells);
    let mut settings = openmc::Settings::eigenvalue(10, 1, 0);
    settings.source = openmc::Source::Independent(Vec::new());
    check("hex_padding.xml", openmc::model_xml(&geometry, &settings));
}

#[test]
fn tallies_model_xml() {
    use outram_mc_libs::tally::filter::{
        AzimuthalFilter, CellFilter, EnergyFilter, EnergyOutFilter, FilterKind, MaterialFilter, MeshFilter, MuFilter,
        NuclideFilter, PolarFilter, TimeFilter, UniverseFilter,
    };
    use outram_mc_libs::tally::mesh::{MeshKind, RegularMesh};
    use outram_mc_libs::tally::tally::{ScoreType as S, Tally, TallyEstimator};

    let fuel = openmc::Material::new("").add_nuclide("U235", 0.02);
    let water = openmc::Material::new("").add_nuclide("H1", 0.06);
    let ball = openmc::Sphere(cm(1.0));
    let out = openmc::Sphere(cm(5.0)).vacuum();
    let a = openmc::Cell::new(&fuel, -&ball);
    let b = openmc::Cell::new(&water, !&ball & -&out);
    let geometry = openmc::Geometry::new(vec![a, b]);
    let surfaces = match geometry.surface_filter(&[&out, &ball]) {
        Some(filter) => filter,
        None => panic!("the geometry uses both spheres"),
    };

    let mut settings = openmc::Settings::eigenvalue(100, 2, 0);
    settings.source = openmc::Source::Independent(Vec::new());
    let mut model = openmc::Model::new(geometry, settings);

    // Lowered indices: material 0 is the fuel, 1 the water.
    let cells = FilterKind::Cell(CellFilter { cell_indices: vec![0, 1] });
    let energy = FilterKind::Energy(EnergyFilter { bins: vec![0.0, 0.625, 20.0e6] });
    let first = Tally::new(
        1,
        "",
        vec![cells, energy.clone()],
        vec![S::Flux, S::Total, S::Fission, S::Absorption, S::NuFission, S::KappaFission],
    );
    let mut second = Tally::new(
        2,
        "second",
        vec![
            FilterKind::Material(MaterialFilter { material_indices: vec![1, 0] }),
            energy,
            FilterKind::EnergyOut(EnergyOutFilter { bins: vec![0.0, 1.0, 2.0e7] }),
        ],
        vec![S::Scatter, S::NuScatter, S::Events],
    );
    second.estimator = TallyEstimator::Analog;
    let mesh = MeshKind::Regular(RegularMesh { lower_left: [-5.0; 3], upper_right: [5.0; 3], dimension: [2, 3, 4] });
    let mut third = Tally::new(
        3,
        "",
        vec![FilterKind::Mesh(MeshFilter { mesh }), FilterKind::Universe(UniverseFilter { universe_indices: vec![0] })],
        vec![
            S::Flux,
            S::NGamma,
            S::DelayedNuFission,
            S::PromptNuFission,
            S::InverseVelocity,
            S::DecayRate,
            S::FissionQPrompt,
            S::FissionQRecoverable,
        ],
    );
    third.estimator = TallyEstimator::Collision;
    let pi = core::f64::consts::PI;
    let fourth = Tally::new(
        4,
        "",
        vec![
            surfaces,
            FilterKind::Mu(MuFilter { bounds: vec![-1.0, 0.0, 1.0] }),
            FilterKind::Polar(PolarFilter { edges: vec![0.0, pi / 2.0, pi] }),
            FilterKind::Azimuthal(AzimuthalFilter { edges: vec![-pi, 0.0, pi] }),
            FilterKind::Time(TimeFilter { bounds: vec![0.0, 1.0e-6, 1.0] }),
        ],
        vec![S::Current],
    );
    let fifth = Tally::new(
        5,
        "",
        vec![FilterKind::Nuclide(NuclideFilter { nuclides: vec![Some(0), None], multiply_density: true })],
        vec![S::Fission, S::Mt(16), S::Mt(51)],
    );
    model.tallies = vec![first, second, third, fourth, fifth];
    check("tallies.xml", model.model_xml());

    // `openmc.Model.export_to_xml(directory)`, against OpenMC's own
    // `tallies.xml` for the same model.
    let directory = written("tallies", |directory| model.export_to_xml(directory));
    check("tallies_separate.xml", read(&directory.join("tallies.xml")));
    for name in ["settings.xml", "geometry.xml", "materials.xml"] {
        assert!(directory.join(name).is_file(), "{name} was not written");
    }
}

#[test]
fn what_is_not_written_is_refused() {
    let (geometry, mut settings) = pin_cell();
    settings.survival_biasing = true;
    assert!(openmc::model_xml(&geometry, &settings).is_err());
}

/// Methodology: the temperature settings written by
/// `openmc.Settings.temperature = {'default': 300.0, 'tolerance': 50.0,
/// 'multipole': True}` (OpenMC v0.16.0, `export_to_xml`, 2026-12-27) against
/// ours. Pass: the same three lines in the same order. Result: identical.
#[test]
fn temperature_settings_are_written_as_openmc_writes_them() {
    let (_, mut settings) = pin_cell();
    settings.temperature.default_kelvin = 300.0;
    settings.temperature.tolerance_kelvin = 50.0;
    settings.temperature.multipole = true;
    let xml = match settings.settings_xml() {
        Ok(xml) => xml,
        Err(e) => panic!("{e}"),
    };
    let want = "  <temperature_default>300.0</temperature_default>\n  <temperature_multipole>true</temperature_multipole>\n  <temperature_tolerance>50.0</temperature_tolerance>\n";
    assert!(xml.contains(want), "{xml}");
}

/// Run settings shared by the benchmark twins: 1000 particles, 10 batches, 2
/// inactive, a box source.
fn benchmark_settings(lo: [f64; 3], hi: [f64; 3]) -> openmc::Settings {
    openmc::Settings::new(1000, 10, 2, lo.map(cm), hi.map(cm))
}

/// The library's own benchmark models (`vv`), written as XML.
#[test]
fn godiva_model_xml() {
    use outram_mc_libs::vv::godiva;
    let heu = godiva::NUCLIDES.iter().fold(openmc::Material::new("HEU"), |m, &(n, _, d)| m.add_nuclide(n, d));
    let surface = openmc::Sphere(cm(godiva::RADIUS_CM)).vacuum();
    let t = ThermodynamicTemperature::new::<kelvin>(godiva::TEMPERATURE_K);
    let geometry = openmc::Geometry::new(vec![openmc::Cell::new(&heu, -&surface).temperature(t)]);
    let r = godiva::RADIUS_CM;
    check("godiva.xml", openmc::model_xml(&geometry, &benchmark_settings([-r; 3], [r; 3])));
}

#[test]
fn jemima_model_xml() {
    use outram_mc_libs::vv::jemima::{openmc_geometry, R_CORE, Z_CORE_HI, Z_CORE_LO};
    let settings = benchmark_settings([-R_CORE, -R_CORE, Z_CORE_LO], [R_CORE, R_CORE, Z_CORE_HI]);
    check("jemima.xml", openmc::model_xml(&openmc_geometry(), &settings));
}
