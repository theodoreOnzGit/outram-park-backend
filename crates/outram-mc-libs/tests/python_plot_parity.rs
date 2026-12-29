// SPDX-License-Identifier: AGPL-3.0-only

//! **V&V gate — `geometry::plot::ModelPlot` against OpenMC's own Python
//! `Model.plot`, pixel for pixel.**
//!
//! # Methodology
//!
//! `verification_and_validation/python_plotting_parity/model_plot/openmc_inputs/make_references.py`
//! runs OpenMC 0.16.1.dev25 (commit d7d3284a1) — `Model.plot`,
//! `Universe.plot`, `Cell.plot` and `Region.plot` — on fourteen cases over
//! five small CSG models, saves each figure with `plt.savefig` (matplotlib
//! defaults) and the id map it coloured (`Model.slice_data`, same arguments).
//! Both are committed in `.../model_plot/openmc_reference/`.
//!
//! This test builds the SAME models with this crate's types (cells in
//! ascending-id order and materials in list order, which is how OpenMC indexes
//! them), emits one standalone matplotlib script per case with
//! [`ModelPlot`], and — when `OUTRAM_PYTHON` names a Python with numpy and
//! matplotlib — runs each script and compares its PNG against the reference,
//! RGBA value by RGBA value. Without `OUTRAM_PYTHON` it prints `SKIP` for the
//! image comparison and still checks that emission is deterministic and that
//! the documented error cases are raised.
//!
//! Pass criterion, fixed before the comparison ran: **0 differing pixels in
//! every case.** The script runs the same numpy/matplotlib calls as upstream on
//! the same id map, so any difference is a defect in the id map, the default
//! resolution, the domain ordering or the transcription.
//!
//! The id maps are compared separately by
//! `.../model_plot/compare.py` (cell and material channels, exact).
//!
//! # Results (2026-09-26, x86_64 Linux/glibc, OpenMC d7d3284a1, matplotlib 3.11.2)
//!
//! Recorded in `verification_and_validation/python_plotting_parity/README.md`.
//!
//! `OUTRAM_PLOT_SCRIPT_OUT=<dir>` keeps the emitted scripts and PNGs (that is
//! how `.../model_plot/outram/` was produced).

#[path = "common/named_material.rs"]
mod named_material;
use named_material::named_material_in;
use std::path::{Path, PathBuf};

use outram_mc_libs::outrammc as openmc;
use outram_mc_libs::geometry::cell::{HalfSpaceSense, RegionToken};
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::lattice::{HexLattice, HexOrientation, Lattice};
use outram_mc_libs::geometry::plot::{
    decode_png, AxisUnits, ColorBy, DomainColour, ModelPlot, ModelPlotError, Outline, PlotBasis,
    PlotColour, Pixels,
};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::BoundaryType;
use outram_mc_libs::material::material::Material;

use HalfSpaceSense::Inside as In;

fn hs(surface_idx: usize, sense: HalfSpaceSense) -> RegionToken {
    RegionToken::HalfSpace { surface_idx, sense }
}


fn materials(list: &[(i32, &str)]) -> Vec<Material> {
    list.iter()
        .map(|&(id, name)| named_material_in(&["H1"], id, &name, &[], 293.6))
        .collect()
}

// ─── The models, mirroring make_references.py ──────────────────────────────

fn godiva() -> (Geometry, Vec<Material>) {
    let fill = openmc::Material::new("heu");
    let sphere = openmc::Sphere(openmc::cm_exact(8.7407)).vacuum();
    let cell = openmc::Cell::new(&fill, -&sphere).id(1).temperature(openmc::at_kelvin(293.6));
    let geometry = openmc::Geometry::new(vec![cell]).materials(&[&fill]).lower().geometry;
    (geometry, materials(&[(1, "heu")]))
}

/// Materials: 0 fuel, 1 clad, 2 water. Universe 1 is the pin.
fn pin_lattice() -> (Geometry, Vec<Material>) {
    let fills = [openmc::Material::new("fuel"), openmc::Material::new("clad"), openmc::Material::new("water")];
    let [fuel_or, clad_or, gt_ir, gt_or] = [0.4096, 0.475, 0.56, 0.60].map(|r| openmc::ZCylinder(openmc::cm_exact(r)));
    let [xl, xr] = [-1.89, 1.89].map(|x| openmc::XPlane(openmc::cm_exact(x)));
    let [yl, yr] = [-1.89, 1.89].map(|y| openmc::YPlane(openmc::cm_exact(y)));
    let [zb, zt] = [-10.0, 10.0].map(|z| openmc::ZPlane(openmc::cm_exact(z)).vacuum());
    let [xo_l, xo_r] = [-3.0, 3.0].map(|x| openmc::XPlane(openmc::cm_exact(x)).vacuum());
    let [yo_l, yo_r] = [-3.0, 3.0].map(|y| openmc::YPlane(openmc::cm_exact(y)).vacuum());
    let t = openmc::at_kelvin(293.6);
    let cell = |id, m: usize, region| openmc::Cell::new(&fills[m], region).id(id).temperature(t);
    let fuel_pin = openmc::Universe::new(vec![
        cell(1, 0, -&fuel_or),
        cell(2, 1, !&fuel_or & -&clad_or),
        cell(3, 2, !&clad_or),
    ])
    .id(1);
    let guide_tube = openmc::Universe::new(vec![
        cell(4, 2, -&gt_ir),
        cell(5, 1, !&gt_ir & -&gt_or),
        cell(6, 2, !&gt_or),
    ])
    .id(2);
    let mut rows = vec![vec![fuel_pin.clone(); 3]; 3];
    rows[1][1] = guide_tube;
    let lattice = openmc::RectLattice::from_cm([-1.89, -1.89, 0.0], [1.26, 1.26, 1.0], vec![rows]);
    let z = || !&zb & -&zt;
    let cells = vec![
        openmc::Cell::new(&lattice, !&xl & -&xr & !&yl & -&yr & z()).id(7),
        cell(8, 2, !&xr & -&xo_r & !&yo_l & -&yo_r & z()),
        cell(9, 2, !&xo_l & -&xl & !&yo_l & -&yo_r & z()),
        cell(10, 2, !&xl & -&xr & !&yr & -&yo_r & z()),
        cell(11, 2, !&xl & -&xr & !&yo_l & -&yl & z()),
    ];
    let geometry = openmc::Geometry::new(cells)
        .materials(&[&fills[0], &fills[1], &fills[2]])
        .in_id_order()
        .lower()
        .geometry;
    (geometry, materials(&[(1, "fuel"), (2, "clad"), (3, "water")]))
}

/// Materials a, b, c = 0, 1, 2. Cells 1 and 2 overlap on purpose; cell 4 is void.
fn overlap() -> (Geometry, Vec<Material>) {
    let fills = [openmc::Material::new("a"), openmc::Material::new("b"), openmc::Material::new("c")];
    let s1 = openmc::SphereAt([-1.0, 0.0, 0.0].map(openmc::cm_exact), openmc::cm_exact(2.0));
    let s2 = openmc::SphereAt([1.0, 0.0, 0.0].map(openmc::cm_exact), openmc::cm_exact(2.0));
    let s3 = openmc::SphereAt([0.0, 3.0, 0.0].map(openmc::cm_exact), openmc::cm_exact(0.5));
    let [x0, x1] = [-4.0, 4.0].map(|x| openmc::XPlane(openmc::cm_exact(x)).vacuum());
    let [y0, y1] = [-4.0, 4.0].map(|y| openmc::YPlane(openmc::cm_exact(y)).vacuum());
    let [z0, z1] = [-4.0, 4.0].map(|z| openmc::ZPlane(openmc::cm_exact(z)).vacuum());
    let t = openmc::at_kelvin(293.6);
    let cell = |id, m: usize, region| openmc::Cell::new(&fills[m], region).id(id).temperature(t);
    let outside = !&s1 & !&s2 & !&s3 & !&x0 & -&x1 & !&y0 & -&y1 & !&z0 & -&z1;
    let geometry = openmc::Geometry::new(vec![
        cell(1, 0, -&s1),
        cell(2, 1, -&s2),
        cell(3, 2, outside),
        openmc::Cell::new(openmc::Fill::Void, -&s3).id(4),
    ])
    .materials(&[&fills[0], &fills[1], &fills[2]])
    .lower()
    .geometry;
    (geometry, materials(&[(1, "a"), (2, "b"), (3, "c")]))
}

/// Three pin universes (a, b, c = universe indices 1, 2, 3) in a three-ring
/// hex lattice, pitch 1.5, inside a z-cylinder r = 4.2. With `axial`, two
/// levels of height 2 (z in [-2, 2]); level 1 has each ring rotated by one.
/// Cells by ascending id: 1 (root), 11, 12, 21, 22, 31, 32.
fn hex(orientation: HexOrientation, axial: bool) -> (Geometry, Vec<Material>) {
    let fills = ["m1", "m2", "m3", "m4"].map(openmc::Material::new);
    let pin = openmc::ZCylinder(openmc::cm_exact(0.5));
    let rim = openmc::ZCylinder(openmc::cm_exact(4.2)).vacuum();
    let ends = axial.then(|| [-2.0, 2.0].map(|z| openmc::ZPlane(openmc::cm_exact(z)).vacuum()));
    let t = openmc::at_kelvin(293.6);
    let pin_universe = |id: i32, m: usize| {
        openmc::Universe::new(vec![
            openmc::Cell::new(&fills[m], -&pin).id(10 * id + 1).temperature(t),
            openmc::Cell::new(&fills[3], !&pin).id(10 * id + 2).temperature(t),
        ])
        .id(id)
    };
    let [a, b, c] = [pin_universe(1, 0), pin_universe(2, 1), pin_universe(3, 2)];
    let level0 = vec![
        [&c, &a, &b].repeat(4).into_iter().cloned().collect::<Vec<_>>(),
        [&b, &c, &a].repeat(2).into_iter().cloned().collect(),
        vec![a.clone()],
    ];
    let lattice = if axial {
        let mut level1: Vec<Vec<openmc::Universe>> = level0[..2]
            .iter()
            .map(|r| {
                let mut v = r[1..].to_vec();
                v.push(r[0].clone());
                v
            })
            .collect();
        level1.push(vec![b.clone()]);
        openmc::HexLattice::stacked_from_cm([0.0; 3], [1.5, 2.0], vec![level0, level1])
    } else {
        openmc::HexLattice::new([openmc::cm(0.0); 2], openmc::cm(1.5), level0)
    };
    let lattice = lattice.orientation(orientation).outer(&a);
    let mut region = -&rim;
    if let Some([z0, z1]) = &ends {
        region = region & !z0 & -z1;
    }
    let geometry = openmc::Geometry::new(vec![openmc::Cell::new(&lattice, region).id(1)])
        .materials(&[&fills[0], &fills[1], &fills[2], &fills[3]])
        .in_id_order()
        .lower()
        .geometry;
    (geometry, materials(&[(1, "m1"), (2, "m2"), (3, "m3"), (4, "m4")]))
}

fn source_points() -> Vec<Position> {
    (0..60)
        .map(|i: i64| {
            Position::new(
                ((i % 13) - 6) as f64 * 0.9,
                ((i % 7) - 3) as f64 * 1.7,
                ((i % 5) - 2) as f64 * 0.8,
            )
        })
        .collect()
}

fn kw(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn origin_width(p: &mut ModelPlot, o: [f64; 3], w: [f64; 2]) {
    p.origin = Some(Position::new(o[0], o[1], o[2]));
    p.width = Some(w);
}

/// Every case, as `(name, script)`, in make_references.py's order.
fn cases() -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let emit = |p: &ModelPlot, g: &Geometry, m: &[Material]| p.emit(g, m).expect("emits");

    let (g, m) = godiva();
    out.push(("godiva_default", emit(&ModelPlot::new(), &g, &m)));

    let (g, m) = pin_lattice();
    out.push(("lattice_default", emit(&ModelPlot::new(), &g, &m)));

    let mut p = ModelPlot::new();
    origin_width(&mut p, [0.0; 3], [6.4, 6.4]);
    p.pixels = Pixels::Exact([160, 160]);
    p.color_by = ColorBy::Material;
    p.legend = true;
    p.colors = Some(vec![
        DomainColour {
            id: 1,
            name: "fuel".into(),
            colour: PlotColour::Rgb([255, 0, 0]),
        },
        DomainColour {
            id: 2,
            name: "clad".into(),
            colour: PlotColour::Named("gray".into()),
        },
        DomainColour {
            id: 3,
            name: "water".into(),
            colour: PlotColour::Named("LightBlue".into()),
        },
    ]);
    out.push(("lattice_material_colors_legend", emit(&p, &g, &m)));

    let mut p = ModelPlot::new();
    p.basis = PlotBasis::Xz;
    origin_width(&mut p, [0.0, 0.2, 0.0], [6.4, 22.0]);
    p.pixels = Pixels::Exact([100, 300]);
    p.seed = Some(3);
    p.legend = true;
    p.axis_units = AxisUnits::Mm;
    out.push(("lattice_xz_seed_legend_mm", emit(&p, &g, &m)));

    let mut p = ModelPlot::new();
    p.basis = PlotBasis::Yz;
    origin_width(&mut p, [0.1, 0.0, 5.0], [6.4, 6.4]);
    p.pixels = Pixels::Total(22500);
    p.color_by = ColorBy::Material;
    p.outline = Outline::On;
    out.push(("lattice_yz_outline", emit(&p, &g, &m)));

    let mut p = ModelPlot::new();
    origin_width(&mut p, [0.0; 3], [6.4, 6.4]);
    p.pixels = Pixels::Exact([120, 120]);
    p.outline = Outline::Only;
    out.push(("lattice_outline_only", emit(&p, &g, &m)));

    let mut p = ModelPlot::new();
    origin_width(&mut p, [0.0; 3], [6.4, 6.4]);
    p.pixels = Pixels::Exact([120, 120]);
    p.imshow_kwargs = kw(&[("alpha", "0.6"), ("interpolation", "'nearest'")]);
    out.push(("lattice_imshow_kwargs", emit(&p, &g, &m)));

    let mut p = ModelPlot::new();
    p.pixels = Pixels::Exact([100, 100]);
    out.push((
        "universe_default",
        p.emit_universe(&g, 1, &m).expect("emits"),
    ));
    let mut p = ModelPlot::new();
    p.pixels = Pixels::Exact([80, 80]);
    out.push(("cell_default", p.emit_cell(&g, 1, &m).expect("emits")));

    let (g, m) = overlap();
    let mut p = ModelPlot::new();
    origin_width(&mut p, [0.0; 3], [10.0, 10.0]);
    p.pixels = Pixels::Exact([100, 100]);
    p.show_overlaps = true;
    p.overlap_color = PlotColour::Named("yellow".into());
    out.push(("overlap_show_yellow", emit(&p, &g, &m)));

    let mut p = ModelPlot::new();
    origin_width(&mut p, [0.0; 3], [10.0, 10.0]);
    p.pixels = Pixels::Exact([100, 100]);
    p.color_by = ColorBy::Material;
    p.seed = Some(5);
    p.legend = true;
    p.legend_kwargs = kw(&[("loc", "'lower left'")]);
    out.push(("overlap_material_seed_legend", emit(&p, &g, &m)));

    let mut p = ModelPlot::new();
    p.width = Some([8.0, 8.0]);
    p.pixels = Pixels::Exact([100, 100]);
    let region = vec![hs(0, In), hs(1, In), RegionToken::Union];
    out.push((
        "region_union",
        p.emit_region(&g, region, &m).expect("emits"),
    ));

    let (g, m) = godiva();
    let mut p = ModelPlot::new();
    p.pixels = Pixels::Exact([120, 120]);
    p.source_points = Some(source_points());
    p.plane_tolerance = 2.0;
    p.source_kwargs = kw(&[("color", "'k'"), ("s", "4")]);
    out.push(("godiva_source_scatter", emit(&p, &g, &m)));

    let mut p = ModelPlot::new();
    origin_width(&mut p, [0.0; 3], [9.0, 9.0]);
    p.pixels = Pixels::Exact([150, 150]);
    p.seed = Some(7);
    p.legend = true;
    let (g, m) = hex(HexOrientation::Y, false);
    out.push(("hex_seed_legend", emit(&p, &g, &m)));
    let (g, m) = hex(HexOrientation::X, false);
    out.push(("hex_x_seed_legend", emit(&p, &g, &m)));

    let (g, m) = hex(HexOrientation::Y, true);
    let mut p = ModelPlot::new();
    origin_width(&mut p, [0.0, 0.0, 1.0], [9.0, 9.0]);
    p.pixels = Pixels::Exact([150, 150]);
    p.color_by = ColorBy::Material;
    out.push(("hex3d_xy_upper", emit(&p, &g, &m)));
    let mut p = ModelPlot::new();
    p.basis = PlotBasis::Xz;
    origin_width(&mut p, [0.0; 3], [9.0, 4.4]);
    p.pixels = Pixels::Exact([180, 88]);
    p.color_by = ColorBy::Material;
    p.seed = Some(2);
    p.legend = true;
    out.push(("hex3d_xz", emit(&p, &g, &m)));
    out
}

fn vv_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/python_plotting_parity/model_plot")
}

#[test]
fn emission_is_deterministic() {
    let a = cases();
    let b = cases();
    assert_eq!(a.len(), 17);
    for ((n, s1), (_, s2)) in a.iter().zip(&b) {
        assert_eq!(s1, s2, "{n}: two emissions differ");
    }
}

#[test]
fn upstream_errors_are_raised() {
    let (g, m) = godiva();
    let mut p = ModelPlot::new();
    p.legend = true;
    assert_eq!(p.emit(&g, &m), Err(ModelPlotError::LegendWithoutColours));
    let mut p = ModelPlot::new();
    p.pixels = Pixels::Exact([0, 10]);
    assert_eq!(p.emit(&g, &m), Err(ModelPlotError::Pixels));
    let mut p = ModelPlot::new();
    p.plane_tolerance = 0.0;
    assert_eq!(p.emit(&g, &m), Err(ModelPlotError::PlaneTolerance));
    let mut p = ModelPlot::new();
    p.overlap_color = PlotColour::Named("notacolour".into());
    assert!(matches!(
        p.emit(&g, &m),
        Err(ModelPlotError::UnknownColourName(_))
    ));
    assert_eq!(
        ModelPlot::new().emit::<Material>(&g, &[]),
        Err(ModelPlotError::MaterialIndex(0))
    );
}

fn run_script(py: &str, script: &Path, png: &Path) {
    let st = std::process::Command::new(py)
        .arg(script)
        .arg(png)
        .status()
        .expect("python runs");
    assert!(st.success(), "{} failed", script.display());
}

/// Returns (differing pixels, total pixels).
fn compare_png(a: &Path, b: &Path) -> (usize, usize) {
    let ia = decode_png(&std::fs::read(a).expect("read a")).expect("decode a");
    let ib = decode_png(&std::fs::read(b).expect("read b")).expect("decode b");
    assert_eq!(
        (ia.width, ia.height),
        (ib.width, ib.height),
        "{}: size differs",
        a.display()
    );
    let diff = ia
        .pixels
        .iter()
        .zip(&ib.pixels)
        .filter(|(p, q)| p != q)
        .count();
    (diff, ia.pixels.len())
}

#[test]
fn scripts_reproduce_openmc_model_plot_pixel_for_pixel() {
    let Ok(py) = std::env::var("OUTRAM_PYTHON") else {
        println!("SKIP: set OUTRAM_PYTHON to a python with numpy + matplotlib to run the image comparison");
        return;
    };
    let out = std::env::var("OUTRAM_PLOT_SCRIPT_OUT").map_or_else(
        |_| std::env::temp_dir().join("outram_python_plot_parity"),
        PathBuf::from,
    );
    std::fs::create_dir_all(&out).expect("out dir");
    let refdir = vv_dir().join("openmc_reference");
    let mut failures = Vec::new();
    for (name, script) in cases() {
        let sp = out.join(format!("{name}.py"));
        std::fs::write(&sp, &script).expect("write script");
        let png = out.join(format!("{name}.png"));
        run_script(&py, &sp, &png);
        let (d, n) = compare_png(&png, &refdir.join(format!("{name}.png")));
        println!("{name:<32} {d:>6} / {n} pixels differ");
        if d != 0 {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "differing cases: {failures:?}");
}

/// The comparison can fail: the smallest perturbation of each kind must change
/// pixels. Measured counts are recorded in the README.
#[test]
fn harness_detects_small_perturbations() {
    let Ok(py) = std::env::var("OUTRAM_PYTHON") else {
        println!("SKIP: set OUTRAM_PYTHON to run the negative controls");
        return;
    };
    let out = std::env::temp_dir().join("outram_python_plot_parity_neg");
    std::fs::create_dir_all(&out).expect("out dir");
    let refdir = vv_dir().join("openmc_reference");
    let mut controls: Vec<(&str, &str, String)> = Vec::new();

    let (g, m) = pin_lattice();
    let mut p = ModelPlot::new();
    p.basis = PlotBasis::Xz;
    origin_width(&mut p, [0.0, 0.2, 0.0], [6.4, 22.0]);
    p.pixels = Pixels::Exact([100, 300]);
    p.seed = Some(4);
    p.legend = true;
    p.axis_units = AxisUnits::Mm;
    controls.push(("seed 4 instead of 3", "lattice_xz_seed_legend_mm", p.emit(&g, &m).unwrap()));

    let mut p = ModelPlot::new();
    origin_width(&mut p, [0.02, 0.0, 0.0], [6.4, 6.4]);
    p.pixels = Pixels::Exact([120, 120]);
    p.outline = Outline::Only;
    controls.push(("origin +0.02 cm (half a pixel)", "lattice_outline_only", p.emit(&g, &m).unwrap()));

    // Rings rotated by one position: the fill-order defect this harness found.
    let (mut g, m) = hex(HexOrientation::Y, false);
    if let Lattice::Hex(h) = &mut g.lattices[0] {
        let (a, b, c) = (1usize, 2usize, 3usize);
        *h = HexLattice::from_rings(
            5,
            HexOrientation::Y,
            Position::ZERO,
            1.5,
            &[
                vec![a, b, c, a, b, c, a, b, c, a, b, c],
                vec![c, a, b, c, a, b],
                vec![a],
            ],
            Some(a),
        );
    }
    let mut p = ModelPlot::new();
    origin_width(&mut p, [0.0; 3], [9.0, 9.0]);
    p.pixels = Pixels::Exact([150, 150]);
    p.seed = Some(7);
    p.legend = true;
    controls.push(("hex rings rotated one position", "hex_seed_legend", p.emit(&g, &m).unwrap()));

    for (label, case, script) in controls {
        let sp = out.join(format!("{case}.py"));
        std::fs::write(&sp, script).expect("write");
        let png = out.join(format!("{case}.png"));
        run_script(&py, &sp, &png);
        let (d, n) = compare_png(&png, &refdir.join(format!("{case}.png")));
        println!("NEGATIVE CONTROL {label:<34} {d:>6} / {n} pixels differ");
        assert!(d > 0, "{label}: the harness did not detect the perturbation");
    }
}
