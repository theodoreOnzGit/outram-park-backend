// SPDX-License-Identifier: AGPL-3.0-only

//! Translate one `mit-crpg/benchmarks` OpenMC model into this crate's CSG.
//!
//! Only the forms those models use are read (surveyed 2026-12-22): x/y/z and
//! general planes, spheres, y/z cylinders; intersections of half-spaces;
//! rectangular lattices without an outer universe; `sum` densities with atom
//! fractions; `<sab>` cards. Anything else panics with its name.

use std::collections::BTreeMap;
use std::path::Path;

use outram_mc_libs::geometry::cell::{Cell, CellFill, HalfSpaceSense, RegionToken};
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::lattice::{Lattice, RectLattice};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::{
    BoundaryType, Plane, Sphere, SurfaceKind, XPlane, YCylinder, YPlane, ZCylinder, ZPlane,
};
use outram_mc_libs::geometry::universe::Universe;
use outram_mc_libs::vv::lct008::{attr, elements, strip_comments};

/// Every material temperature \[K\]; the models give none, OpenMC's default.
pub const TEMPERATURE_K: f64 = 293.6;

/// Natural carbon split for ENDF/B-VIII.0, as `run_openmc.py` does.
const CARBON: [(&str, f64); 2] = [("C12", 0.9893), ("C13", 0.0107)];

/// One material as the XML states it.
pub struct MaterialCard {
    pub id: i32,
    pub name: String,
    /// `(nuclide, atoms/barn-cm)`.
    pub nuclides: Vec<(String, f64)>,
    /// S(a,b) table names.
    pub sab: Vec<String>,
}

/// A translated model.
pub struct Model {
    pub geometry: Geometry,
    /// Geometry material indices index this list.
    pub materials: Vec<MaterialCard>,
    /// The extent of the bounded surfaces, for the pictures.
    pub bounds: (Position, Position),
    /// Where the first generation is sampled.
    pub source_box: (Position, Position),
    /// Whether OpenMC keeps only the source's fissionable points.
    pub source_only_fissionable: bool,
}

fn read(dir: &Path, file: &str) -> String {
    match std::fs::read_to_string(dir.join(file)) {
        Ok(text) => strip_comments(&text),
        Err(e) => panic!(
            "{}: {e}. Is the `upstream/mit-crpg-benchmarks` submodule checked out?",
            dir.join(file).display()
        ),
    }
}

/// An attribute, or else the child element of the same name.
fn field<'a>(attrs: &'a str, body: &'a str, name: &str) -> Option<&'a str> {
    attr(attrs, name).or_else(|| elements(body, name).first().map(|(_, text)| text.trim()))
}

fn required<'a>(attrs: &'a str, body: &'a str, name: &str, what: &str) -> &'a str {
    match field(attrs, body, name) {
        Some(value) => value,
        None => panic!("{what} has no `{name}`"),
    }
}

fn number<T: std::str::FromStr>(text: &str, what: &str) -> T {
    match text.trim().parse() {
        Ok(value) => value,
        Err(_) => panic!("{what}: `{text}` is not a number"),
    }
}

fn numbers<T: std::str::FromStr>(text: &str, what: &str) -> Vec<T> {
    text.split_whitespace().map(|t| number(t, what)).collect()
}

fn materials(xml: &str) -> Vec<MaterialCard> {
    let mut out = Vec::new();
    for (a, body) in elements(xml, "material") {
        let id: i32 = number(required(a, "", "id", "material"), "material id");
        let units = elements(body, "density")
            .first()
            .and_then(|(d, _)| attr(d, "units"));
        assert_eq!(units, Some("sum"), "material {id}: only `sum` densities");
        let mut nuclides = Vec::new();
        // Natural carbon's isotopes go to the END of the material, where the
        // OpenMC deck (`run_openmc.py`) puts them. The order is physics here:
        // it sets each nuclide's index, which keys its URR random stream
        // (OpenMC `future_prn(index_, ..)`), and the collision-nuclide loop.
        let mut carbon = Vec::new();
        for (n, _) in elements(body, "nuclide") {
            let name = required(n, "", "name", "nuclide");
            let density: f64 = number(required(n, "", "ao", name), "ao");
            if name == "C0" {
                for (isotope, fraction) in CARBON {
                    carbon.push((isotope.to_string(), density * fraction));
                }
            } else {
                nuclides.push((name.to_string(), density));
            }
        }
        nuclides.append(&mut carbon);
        // OpenMC's `Material::normalize_density` (`src/material.cpp`) divides
        // by the sum and multiplies it back, which can move a density by an
        // ulp; do the same, in the same order.
        let total: f64 = nuclides.iter().fold(0.0, |s, (_, a)| s + a);
        for (_, a) in &mut nuclides {
            *a = *a / total * total;
        }
        let sab = elements(body, "sab")
            .iter()
            .map(|(s, _)| required(s, "", "name", "sab").to_string())
            .collect();
        out.push(MaterialCard {
            id,
            name: attr(a, "name").unwrap_or("").to_string(),
            nuclides,
            sab,
        });
    }
    out
}

/// A surface and the extent \[cm\] it implies on each axis, for a source box.
fn surface(a: &str, body: &str) -> (i32, SurfaceKind, [Vec<f64>; 3]) {
    let id: i32 = number(required(a, body, "id", "surface"), "surface id");
    let kind = required(a, body, "type", "surface");
    let c: Vec<f64> = numbers(required(a, body, "coeffs", "surface"), "coeffs");
    let bc = match field(a, body, "boundary") {
        Some("vacuum") => BoundaryType::Vacuum,
        Some("reflective") => BoundaryType::Reflective,
        Some("transmission") | None => BoundaryType::Transmissive,
        Some(other) => panic!("surface {id}: boundary `{other}`"),
    };
    let mut extent: [Vec<f64>; 3] = Default::default();
    let surface = match kind {
        "x-plane" => {
            extent[0].push(c[0]);
            SurfaceKind::XPlane(XPlane { x0: c[0], bc })
        }
        "y-plane" => {
            extent[1].push(c[0]);
            SurfaceKind::YPlane(YPlane { y0: c[0], bc })
        }
        "z-plane" => {
            extent[2].push(c[0]);
            SurfaceKind::ZPlane(ZPlane { z0: c[0], bc })
        }
        "plane" => SurfaceKind::Plane(Plane {
            a: c[0],
            b: c[1],
            c: c[2],
            d: c[3],
            bc,
        }),
        "sphere" => {
            for axis in 0..3 {
                extent[axis].extend([c[axis] - c[3], c[axis] + c[3]]);
            }
            SurfaceKind::Sphere(Sphere {
                x0: c[0],
                y0: c[1],
                z0: c[2],
                r: c[3],
                bc,
            })
        }
        "y-cylinder" => {
            extent[0].extend([c[0] - c[2], c[0] + c[2]]);
            extent[2].extend([c[1] - c[2], c[1] + c[2]]);
            SurfaceKind::YCylinder(YCylinder {
                x0: c[0],
                z0: c[1],
                r: c[2],
                bc,
            })
        }
        "z-cylinder" => {
            extent[0].extend([c[0] - c[2], c[0] + c[2]]);
            extent[1].extend([c[1] - c[2], c[1] + c[2]]);
            SurfaceKind::ZCylinder(ZCylinder {
                x0: c[0],
                y0: c[1],
                r: c[2],
                bc,
            })
        }
        other => panic!("surface {id}: type `{other}` is not translated"),
    };
    (id, surface, extent)
}

/// `-1 2 -3` (all intersected) as this crate's postfix tokens.
fn region(text: &str, surfaces: &BTreeMap<i32, usize>, cell: i32) -> Vec<RegionToken> {
    assert!(
        !text.contains(['|', '~', '(']),
        "cell {cell}: region `{text}` uses more than intersection"
    );
    let mut tokens = Vec::new();
    for (i, half) in numbers::<i32>(text, "region").into_iter().enumerate() {
        let surface_idx = match surfaces.get(&half.abs()) {
            Some(index) => *index,
            None => panic!("cell {cell}: unknown surface {half}"),
        };
        let sense = if half < 0 {
            HalfSpaceSense::Inside
        } else {
            HalfSpaceSense::Outside
        };
        tokens.push(RegionToken::HalfSpace { surface_idx, sense });
        if i > 0 {
            tokens.push(RegionToken::Intersection);
        }
    }
    tokens
}

/// OpenMC lists lattice rows from maximum y downwards, z layers upwards
/// (`RectLattice`, `src/lattice.cpp`); this crate counts y upwards.
fn lattice(a: &str, body: &str, universes: &BTreeMap<i32, usize>) -> (i32, RectLattice) {
    let id: i32 = number(required(a, body, "id", "lattice"), "lattice id");
    assert!(field(a, body, "outer").is_none(), "lattice {id}: `outer`");
    let dim: Vec<usize> = numbers(required(a, body, "dimension", "lattice"), "dimension");
    let lower: Vec<f64> = numbers(required(a, body, "lower_left", "lattice"), "lower_left");
    let pitch: Vec<f64> = numbers(required(a, body, "pitch", "lattice"), "pitch");
    let entries: Vec<i32> = numbers(required(a, body, "universes", "lattice"), "universes");
    let (nx, ny) = (dim[0], dim[1]);
    let nz = dim.get(2).copied().unwrap_or(1);
    assert_eq!(entries.len(), nx * ny * nz, "lattice {id}: entry count");
    let mut filled = vec![0usize; entries.len()];
    for iz in 0..nz {
        for row in 0..ny {
            for ix in 0..nx {
                let uid = entries[nx * ny * iz + nx * row + ix];
                filled[nx * ny * iz + nx * (ny - 1 - row) + ix] = match universes.get(&uid) {
                    Some(index) => *index,
                    None => panic!("lattice {id}: unknown universe {uid}"),
                };
            }
        }
    }
    let rect = RectLattice {
        id,
        n: [nx, ny, nz],
        lower_left: Position::new(lower[0], lower[1], lower.get(2).copied().unwrap_or(0.0)),
        pitch: [pitch[0], pitch[1], pitch.get(2).copied().unwrap_or(1.0)],
        universes: filled,
        outer: None,
    };
    (id, rect)
}

fn geometry(xml: &str, cards: &[MaterialCard]) -> (Geometry, (Position, Position)) {
    let mut surface_index = BTreeMap::new();
    let mut surfaces = Vec::new();
    let mut extent: [Vec<f64>; 3] = Default::default();
    for (a, body) in elements(xml, "surface") {
        let (id, s, e) = surface(a, body);
        surface_index.insert(id, surfaces.len());
        surfaces.push(s);
        for (all, one) in extent.iter_mut().zip(e) {
            all.extend(one);
        }
    }

    let cell_blocks = elements(xml, "cell");
    let universe_of = |a: &str, body: &str| -> i32 {
        number(field(a, body, "universe").unwrap_or("0"), "universe")
    };
    let mut universe_ids: Vec<i32> = cell_blocks.iter().map(|(a, b)| universe_of(a, b)).collect();
    universe_ids.sort_unstable();
    universe_ids.dedup();
    let universe_index: BTreeMap<i32, usize> =
        universe_ids.iter().enumerate().map(|(i, &u)| (u, i)).collect();

    let mut lattice_index = BTreeMap::new();
    let mut lattices = Vec::new();
    for (a, body) in elements(xml, "lattice") {
        let (id, rect) = lattice(a, body, &universe_index);
        lattice_index.insert(id, lattices.len());
        lattices.push(Lattice::Rect(rect));
    }

    let material_index: BTreeMap<i32, usize> =
        cards.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
    let mut universes: Vec<Universe> = universe_ids
        .iter()
        .map(|&id| Universe {
            id,
            cell_indices: Vec::new(),
        })
        .collect();
    let mut cells = Vec::new();
    for (a, body) in &cell_blocks {
        let id: i32 = number(required(a, body, "id", "cell"), "cell id");
        let tokens = region(field(a, body, "region").unwrap_or(""), &surface_index, id);
        let cell = match (field(a, body, "material"), field(a, body, "fill")) {
            (Some("void"), None) => Cell::fill(id, tokens, CellFill::Void, Position::ZERO),
            (Some(m), None) => {
                let mid: i32 = number(m, "cell material");
                match material_index.get(&mid) {
                    Some(&index) => Cell::material(id, tokens, index, TEMPERATURE_K),
                    None => panic!("cell {id}: unknown material {mid}"),
                }
            }
            (None, Some(f)) => {
                let fid: i32 = number(f, "cell fill");
                let fill = match (lattice_index.get(&fid), universe_index.get(&fid)) {
                    (Some(&l), None) => CellFill::Lattice(l),
                    (None, Some(&u)) => CellFill::Universe(u),
                    (Some(_), Some(_)) => panic!("cell {id}: fill {fid} is ambiguous"),
                    (None, None) => panic!("cell {id}: fill {fid} is unknown"),
                };
                Cell::fill(id, tokens, fill, Position::ZERO)
            }
            _ => panic!("cell {id}: needs exactly one of `material` and `fill`"),
        };
        universes[universe_index[&universe_of(a, body)]]
            .cell_indices
            .push(cells.len());
        cells.push(cell);
    }

    let bound = |axis: usize| -> (f64, f64) {
        let low = extent[axis].iter().copied().fold(f64::INFINITY, f64::min);
        let high = extent[axis].iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(low < high, "no extent on axis {axis} to sample a source in");
        (low, high)
    };
    let ((x0, x1), (y0, y1), (z0, z1)) = (bound(0), bound(1), bound(2));
    let bounds = (Position::new(x0, y0, z0), Position::new(x1, y1, z1));
    let geometry = Geometry {
        surfaces,
        cells,
        universes,
        lattices,
        root_universe: universe_index[&0],
    };
    (geometry, bounds)
}

/// The model's own source region, when `settings.xml` gives one, and whether
/// OpenMC keeps only its fissionable points: a `fission` space does, a `box` or
/// a `point` does not.
fn source_box(settings: &str) -> Option<((Position, Position), bool)> {
    let (a, body) = *elements(settings, "space").first()?;
    let kind = field(a, body, "type")?;
    if !["box", "fission", "point"].contains(&kind) {
        return None;
    }
    let p: Vec<f64> = numbers(field(a, body, "parameters")?, "source");
    let lower = Position::new(p[0], p[1], p[2]);
    let upper = if kind == "point" { lower } else { Position::new(p[3], p[4], p[5]) };
    Some(((lower, upper), kind == "fission"))
}

/// Read the model in `dir`.
pub fn load(dir: &Path) -> Model {
    let cards = materials(&read(dir, "materials.xml"));
    // The one archived deck (`leu-comp-therm-008/openmc/case-1/original`)
    // names its geometry `geometry_orig.xml`.
    let file = if dir.join("geometry.xml").exists() {
        "geometry.xml"
    } else {
        "geometry_orig.xml"
    };
    let (geometry, bounds) = geometry(&read(dir, file), &cards);
    let (source_box, source_only_fissionable) =
        source_box(&read(dir, "settings.xml")).unwrap_or((bounds, true));
    Model {
        geometry,
        materials: cards,
        bounds,
        source_box,
        source_only_fissionable,
    }
}
