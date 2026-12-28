// SPDX-License-Identifier: AGPL-3.0-only

//! `geometry.xml` (`read_geometry_xml`: `src/surface.cpp`, `src/cell.cpp`,
//! `src/lattice.cpp`).

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::vec::Vec;

use super::tree::Node;
use super::{exactly, number, numbers, MaterialCard, XmlError};
use crate::geometry::cell::{Cell, CellFill, HalfSpaceSense, RegionToken};
use crate::geometry::geometry::Geometry;
use crate::geometry::lattice::{HexLattice, HexOrientation, Lattice, RectLattice, HEX_NONE};
use crate::geometry::position::Position;
use crate::geometry::surface::{
    BoundaryType, Plane, Quadric, Sphere, SurfaceKind, XCone, XCylinder, XPlane, XTorus, YCone,
    YCylinder, YPlane, YTorus, ZCone, ZCylinder, ZPlane, ZTorus,
};
use crate::geometry::universe::Universe;

/// The translated geometry.
#[derive(Debug, Clone)]
pub struct XmlGeometry {
    pub geometry: Geometry,
    /// The extent of the bounded surfaces on each axis, when they give one.
    pub bounds: Option<(Position, Position)>,
}

/// A surface's type, boundary and coefficients, before periodic pairing.
struct Raw {
    id: i32,
    kind: alloc::string::String,
    bc: BoundaryType,
    partner: Option<i32>,
    albedo: Option<f64>,
    c: Vec<f64>,
}

fn raw(node: &Node) -> Result<Raw, XmlError> {
    let known = ["id", "name", "type", "coeffs", "boundary", "periodic_surface_id", "albedo"];
    if let Err(e) = node.only(&known) {
        return Err(e);
    }
    let id: i32 = match node.required("id").and_then(|t| number(t, "surface id")) {
        Ok(id) => id,
        Err(e) => return Err(e),
    };
    let bc = match node.field("boundary") {
        None | Some("transmission" | "transmit") => BoundaryType::Transmissive,
        Some("vacuum") => BoundaryType::Vacuum,
        Some("reflective") => BoundaryType::Reflective,
        Some("white") => BoundaryType::White,
        Some("periodic") => BoundaryType::Periodic,
        Some(other) => return Err(XmlError::Unsupported(format!("boundary `{other}`"))),
    };
    let partner = match node.field("periodic_surface_id").map(|t| number(t, "periodic id")) {
        Some(Ok(p)) => Some(p),
        Some(Err(e)) => return Err(e),
        None => None,
    };
    let albedo = match node.field("albedo").map(|t| number(t, "albedo")) {
        Some(Ok(a)) => Some(a),
        Some(Err(e)) => return Err(e),
        None => None,
    };
    let (kind, coeffs) = match (node.required("type"), node.required("coeffs")) {
        (Ok(kind), Ok(coeffs)) => (kind, coeffs),
        (Err(e), _) | (_, Err(e)) => return Err(e),
    };
    let count = match kind {
        "x-plane" | "y-plane" | "z-plane" => 1,
        "x-cylinder" | "y-cylinder" | "z-cylinder" => 3,
        "plane" | "sphere" | "x-cone" | "y-cone" | "z-cone" => 4,
        "x-torus" | "y-torus" | "z-torus" => 6,
        "quadric" => 10,
        other => return Err(XmlError::Unsupported(format!("surface type `{other}`"))),
    };
    match exactly(coeffs, count, "surface coefficients") {
        Ok(c) => Ok(Raw { id, kind: kind.into(), bc, partner, albedo, c }),
        Err(e) => Err(e),
    }
}

/// The surface, and the extent it implies on each axis.
fn surface(raw: &Raw, bc: BoundaryType, extent: &mut [Vec<f64>; 3]) -> SurfaceKind {
    let c = &raw.c;
    let mut span = |axis: usize, centre: f64, r: f64| extent[axis].extend([centre - r, centre + r]);
    match raw.kind.as_str() {
        "x-plane" => {
            span(0, c[0], 0.0);
            SurfaceKind::XPlane(XPlane { x0: c[0], bc })
        }
        "y-plane" => {
            span(1, c[0], 0.0);
            SurfaceKind::YPlane(YPlane { y0: c[0], bc })
        }
        "z-plane" => {
            span(2, c[0], 0.0);
            SurfaceKind::ZPlane(ZPlane { z0: c[0], bc })
        }
        "plane" => SurfaceKind::Plane(Plane { a: c[0], b: c[1], c: c[2], d: c[3], bc }),
        "sphere" => {
            for axis in 0..3 {
                span(axis, c[axis], c[3]);
            }
            SurfaceKind::Sphere(Sphere { x0: c[0], y0: c[1], z0: c[2], r: c[3], bc })
        }
        "x-cylinder" => {
            span(1, c[0], c[2]);
            span(2, c[1], c[2]);
            SurfaceKind::XCylinder(XCylinder { y0: c[0], z0: c[1], r: c[2], bc })
        }
        "y-cylinder" => {
            span(0, c[0], c[2]);
            span(2, c[1], c[2]);
            SurfaceKind::YCylinder(YCylinder { x0: c[0], z0: c[1], r: c[2], bc })
        }
        "z-cylinder" => {
            span(0, c[0], c[2]);
            span(1, c[1], c[2]);
            SurfaceKind::ZCylinder(ZCylinder { x0: c[0], y0: c[1], r: c[2], bc })
        }
        "x-cone" => SurfaceKind::XCone(XCone { x0: c[0], y0: c[1], z0: c[2], r_sq: c[3], bc }),
        "y-cone" => SurfaceKind::YCone(YCone { x0: c[0], y0: c[1], z0: c[2], r_sq: c[3], bc }),
        "z-cone" => SurfaceKind::ZCone(ZCone { x0: c[0], y0: c[1], z0: c[2], r_sq: c[3], bc }),
        "x-torus" => SurfaceKind::XTorus(XTorus { x0: c[0], y0: c[1], z0: c[2], a: c[3], b: c[4], c: c[5], bc }),
        "y-torus" => SurfaceKind::YTorus(YTorus { x0: c[0], y0: c[1], z0: c[2], a: c[3], b: c[4], c: c[5], bc }),
        "z-torus" => SurfaceKind::ZTorus(ZTorus { x0: c[0], y0: c[1], z0: c[2], a: c[3], b: c[4], c: c[5], bc }),
        // `raw` admits nothing else.
        _ => SurfaceKind::Quadric(Quadric {
            a: c[0], b: c[1], c: c[2], d: c[3], e: c[4],
            f: c[5], g: c[6], h: c[7], j: c[8], k: c[9], bc,
        }),
    }
}

/// Pair the periodic surfaces as `prepare_boundary_conditions` does: by
/// `periodic_surface_id`, or the only two left unpaired with each other.
fn boundaries(raws: &[Raw]) -> Result<Vec<BoundaryType>, XmlError> {
    let mut partner: Vec<Option<usize>> = alloc::vec![None; raws.len()];
    for (i, raw) in raws.iter().enumerate() {
        let Some(id) = raw.partner else { continue };
        match raws.iter().position(|r| r.id == id) {
            Some(j) => {
                partner[i] = Some(j);
                partner[j] = Some(i);
            }
            None => return Err(XmlError::Invalid(format!("periodic partner {id} not found"))),
        }
    }
    let unpaired: Vec<usize> = (0..raws.len())
        .filter(|&i| raws[i].bc == BoundaryType::Periodic && partner[i].is_none())
        .collect();
    match unpaired.as_slice() {
        [] => {}
        &[i, j] => {
            partner[i] = Some(j);
            partner[j] = Some(i);
        }
        _ => return Err(XmlError::Unsupported("unpaired periodic surfaces".into())),
    }
    Ok(raws
        .iter()
        .zip(partner)
        .map(|(raw, p)| match p {
            Some(j) => BoundaryType::PeriodicWith(j),
            None => raw.bc,
        })
        .collect())
}

/// A region as this crate's postfix tokens. OpenMC's precedence: complement
/// (`~`), then intersection (whitespace), then union (`|`).
fn region(text: &str, surfaces: &BTreeMap<i32, usize>) -> Result<Vec<RegionToken>, XmlError> {
    #[derive(Clone, Copy, PartialEq, PartialOrd)]
    enum Op {
        Open,
        Union,
        Intersection,
        Complement,
    }
    fn emit(op: Op, out: &mut Vec<RegionToken>) {
        match op {
            Op::Union => out.push(RegionToken::Union),
            Op::Intersection => out.push(RegionToken::Intersection),
            Op::Complement => out.push(RegionToken::Complement),
            Op::Open => {}
        }
    }
    fn binary(op: Op, ops: &mut Vec<Op>, out: &mut Vec<RegionToken>) {
        while let Some(&top) = ops.last() {
            if top < op {
                break;
            }
            ops.pop();
            emit(top, out);
        }
        ops.push(op);
    }
    let invalid = || XmlError::Invalid(format!("region `{text}`"));
    let mut out = Vec::new();
    let mut ops = Vec::new();
    let mut after_operand = false;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'|' {
            binary(Op::Union, &mut ops, &mut out);
            after_operand = false;
            i += 1;
            continue;
        }
        if c == b')' {
            loop {
                match ops.pop() {
                    Some(Op::Open) => break,
                    Some(op) => emit(op, &mut out),
                    None => return Err(invalid()),
                }
            }
            after_operand = true;
            i += 1;
            continue;
        }
        // Everything else starts an operand: two in a row are intersected.
        if after_operand {
            binary(Op::Intersection, &mut ops, &mut out);
            after_operand = false;
        }
        match c {
            b'(' => ops.push(Op::Open),
            b'~' => ops.push(Op::Complement),
            _ => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let half: i32 = match text.get(start..i).map(|t| number(t, "region")) {
                    Some(Ok(half)) => half,
                    _ => return Err(invalid()),
                };
                let Some(&surface_idx) = surfaces.get(&half.abs()) else {
                    return Err(XmlError::Invalid(format!("unknown surface {half}")));
                };
                let sense = if half < 0 {
                    HalfSpaceSense::Inside
                } else {
                    HalfSpaceSense::Outside
                };
                out.push(RegionToken::HalfSpace { surface_idx, sense });
                after_operand = true;
                continue;
            }
        }
        i += 1;
    }
    while let Some(op) = ops.pop() {
        if op == Op::Open {
            return Err(invalid());
        }
        emit(op, &mut out);
    }
    Ok(out)
}

/// A rectangular lattice. OpenMC lists rows from maximum y downwards, z layers
/// upwards (`RectLattice`, `src/lattice.cpp`); this crate counts y upwards.
fn lattice(node: &Node, universes: &BTreeMap<i32, usize>) -> Result<(i32, RectLattice), XmlError> {
    let known = ["id", "name", "dimension", "lower_left", "pitch", "universes", "outer"];
    if let Err(e) = node.only(&known) {
        return Err(e);
    }
    let id: i32 = match node.required("id").and_then(|t| number(t, "lattice id")) {
        Ok(id) => id,
        Err(e) => return Err(e),
    };
    let list = |name: &str| node.required(name).and_then(|t| numbers::<f64>(t, name));
    let universe = |u: i32| match universes.get(&u) {
        Some(&index) => Ok(index),
        None => Err(XmlError::Invalid(format!("lattice {id}: unknown universe {u}"))),
    };
    let dim = node.required("dimension").and_then(|t| numbers::<usize>(t, "dimension"));
    let entries = node.required("universes").and_then(|t| numbers::<i32>(t, "universes"));
    let (dim, lower, pitch, entries) = match (dim, list("lower_left"), list("pitch"), entries) {
        (Ok(d), Ok(l), Ok(p), Ok(e)) => (d, l, p, e),
        (Err(e), ..) | (_, Err(e), ..) | (_, _, Err(e), _) | (.., Err(e)) => return Err(e),
    };
    if dim.len() < 2 || lower.len() != dim.len() || pitch.len() != dim.len() {
        return Err(XmlError::Invalid(format!("lattice {id}: dimensions disagree")));
    }
    let (nx, ny) = (dim[0], dim[1]);
    let nz = dim.get(2).copied().unwrap_or(1);
    if entries.len() != nx * ny * nz {
        return Err(XmlError::Invalid(format!("lattice {id}: entry count")));
    }
    let mut filled = alloc::vec![0usize; entries.len()];
    for iz in 0..nz {
        for row in 0..ny {
            for ix in 0..nx {
                filled[nx * ny * iz + nx * (ny - 1 - row) + ix] =
                    match universe(entries[nx * ny * iz + nx * row + ix]) {
                        Ok(index) => index,
                        Err(e) => return Err(e),
                    };
            }
        }
    }
    let outer = match node.field("outer").map(|t| number(t, "outer").and_then(universe)) {
        Some(Ok(index)) => Some(index),
        Some(Err(e)) => return Err(e),
        None => None,
    };
    let rect = RectLattice {
        id,
        n: [nx, ny, nz],
        lower_left: Position::new(lower[0], lower[1], lower.get(2).copied().unwrap_or(0.0)),
        pitch: [pitch[0], pitch[1], pitch.get(2).copied().unwrap_or(1.0)],
        universes: filled,
        outer,
    };
    Ok((id, rect))
}

/// A hexagonal lattice of either orientation (`HexLattice`, `src/lattice.cpp`).
fn hex_lattice(
    node: &Node,
    universes: &BTreeMap<i32, usize>,
) -> Result<(i32, HexLattice), XmlError> {
    let known = [
        "id", "name", "n_rings", "n_axial", "orientation", "center", "pitch", "universes", "outer",
    ];
    if let Err(e) = node.only(&known) {
        return Err(e);
    }
    let id: i32 = match node.required("id").and_then(|t| number(t, "lattice id")) {
        Ok(id) => id,
        Err(e) => return Err(e),
    };
    let orientation = match node.field("orientation") {
        None | Some("y") => HexOrientation::Y,
        Some("x") => HexOrientation::X,
        Some(o) => return Err(XmlError::Invalid(format!("hex lattice {id}: orientation `{o}`"))),
    };
    let universe = |u: i32| match universes.get(&u) {
        Some(&index) => Ok(index),
        None => Err(XmlError::Invalid(format!("lattice {id}: unknown universe {u}"))),
    };
    let n_rings = node.required("n_rings").and_then(|t| number::<usize>(t, "n_rings"));
    let n_axial = node.field("n_axial").map(|t| number::<usize>(t, "n_axial"));
    let center = node.required("center").and_then(|t| numbers::<f64>(t, "center"));
    let pitch = node.required("pitch").and_then(|t| numbers::<f64>(t, "pitch"));
    let entries = node.required("universes").and_then(|t| numbers::<i32>(t, "universes"));
    let (n_rings, center, pitch, entries) = match (n_rings, center, pitch, entries) {
        (Ok(n), Ok(c), Ok(p), Ok(e)) => (n, c, p, e),
        (Err(e), ..) | (_, Err(e), ..) | (_, _, Err(e), _) | (.., Err(e)) => return Err(e),
    };
    let (n_axial, axes) = match n_axial {
        Some(Ok(n)) => (n, 3),
        Some(Err(e)) => return Err(e),
        None => (1, 2),
    };
    if n_rings == 0 || center.len() != axes || pitch.len() != axes - 1 {
        return Err(XmlError::Invalid(format!("lattice {id}: dimensions disagree")));
    }
    if entries.len() != n_axial * (3 * n_rings * (n_rings - 1) + 1) {
        return Err(XmlError::Invalid(format!("lattice {id}: entry count")));
    }
    let mut mapped = Vec::with_capacity(entries.len());
    for &u in &entries {
        match universe(u) {
            Ok(index) => mapped.push(index as i32),
            Err(e) => return Err(e),
        }
    }
    let outer = match node.field("outer").map(|t| number(t, "outer").and_then(universe)) {
        Some(Ok(index)) => Some(index),
        Some(Err(e)) => return Err(e),
        None => None,
    };
    let hex = HexLattice {
        id,
        orientation,
        n_rings,
        n_axial,
        center: Position::new(center[0], center[1], center.get(2).copied().unwrap_or(0.0)),
        pitch: [pitch[0], pitch.get(1).copied().unwrap_or(0.0)],
        universes: match orientation {
            HexOrientation::Y => hex_rows_y(n_rings, n_axial, &mapped),
            HexOrientation::X => hex_rows_x(n_rings, n_axial, &mapped),
        },
        outer,
    };
    Ok((id, hex))
}

/// The skewed square array from the drawn rows of an `x` hex lattice:
/// `HexLattice::fill_lattice_x`, `src/lattice.cpp`, operation for operation.
pub(super) fn hex_rows_x(n_rings: usize, n_axial: usize, words: &[i32]) -> Vec<i32> {
    let n = n_rings as isize;
    let side = 2 * n - 1;
    let mut out = alloc::vec![HEX_NONE; (side * side) as usize * n_axial];
    let mut next = words.iter().copied();
    for m in 0..n_axial as isize {
        let mut y = n - 1;
        // One drawn row: `count` tiles, each one step to the right.
        let mut row = |a: isize, y: isize, count: isize| {
            for i in a..a + count {
                let index = side * side * m + side * (y + n - 1) + (i + n - 1);
                out[index as usize] = next.next().unwrap_or(HEX_NONE);
            }
        };
        for k in 0..n - 1 {
            row(-(n - 1), y, k + n);
            y -= 1;
        }
        for k in 0..n {
            row(-(n - 1) + k, y, side - k);
            y -= 1;
        }
    }
    out
}

/// The skewed square array from the drawn rows of a `y` hex lattice:
/// `HexLattice::fill_lattice_y`, `src/lattice.cpp`, operation for operation.
pub(super) fn hex_rows_y(n_rings: usize, n_axial: usize, words: &[i32]) -> Vec<i32> {
    let n = n_rings as isize;
    let side = 2 * n - 1;
    let mut out = alloc::vec![HEX_NONE; (side * side) as usize * n_axial];
    let mut next = words.iter().copied();
    for m in 0..n_axial as isize {
        let (mut x, mut a) = (1, n - 1);
        // One drawn row: `count` tiles, each two columns right of the last.
        let mut row = |x: &mut isize, a: &mut isize, count: isize| {
            for _ in 0..count {
                let index = side * side * m + side * (*a + n - 1) + (*x + n - 1);
                out[index as usize] = next.next().unwrap_or(HEX_NONE);
                *x += 2;
                *a -= 1;
            }
            *x -= 2 * count;
            *a += count;
        };
        for k in 0..n - 1 {
            x -= 1;
            row(&mut x, &mut a, k + 1);
        }
        for k in 0..side {
            if k % 2 == 0 {
                x -= 1;
            } else {
                x += 1;
                a -= 1;
            }
            row(&mut x, &mut a, n - (k % 2));
        }
        for k in 0..n - 1 {
            x += 1;
            a -= 1;
            row(&mut x, &mut a, n - k - 1);
        }
    }
    out
}

pub(super) fn read(
    root: &Node,
    cards: &[MaterialCard],
    temperature_default: f64,
) -> Result<XmlGeometry, XmlError> {
    if let Err(e) = root.only(&["surface", "cell", "lattice", "hex_lattice"]) {
        return Err(e);
    }
    let raws: Vec<Raw> = match root.each("surface").map(raw).collect() {
        Ok(raws) => raws,
        Err(e) => return Err(e),
    };
    let bcs = match boundaries(&raws) {
        Ok(bcs) => bcs,
        Err(e) => return Err(e),
    };
    let mut extent: [Vec<f64>; 3] = Default::default();
    let surfaces: Vec<SurfaceKind> =
        raws.iter().zip(bcs).map(|(r, bc)| surface(r, bc, &mut extent)).collect();
    let surface_index: BTreeMap<i32, usize> =
        raws.iter().enumerate().map(|(i, r)| (r.id, i)).collect();

    let mut universe_of = Vec::new();
    for node in root.each("cell") {
        match number::<i32>(node.field("universe").unwrap_or("0"), "universe") {
            Ok(u) => universe_of.push(u),
            Err(e) => return Err(e),
        }
    }
    let mut universe_ids = universe_of.clone();
    universe_ids.sort_unstable();
    universe_ids.dedup();
    let universe_index: BTreeMap<i32, usize> =
        universe_ids.iter().enumerate().map(|(i, &u)| (u, i)).collect();

    let mut lattice_index = BTreeMap::new();
    let mut lattices = Vec::new();
    // Every universe something is filled with: the root is the one left.
    let mut used = BTreeSet::new();
    for node in root.each("lattice") {
        match lattice(node, &universe_index) {
            Ok((id, rect)) => {
                used.extend(rect.universes.iter().copied());
                used.extend(rect.outer);
                lattice_index.insert(id, lattices.len());
                lattices.push(Lattice::Rect(rect));
            }
            Err(e) => return Err(e),
        }
    }

    for node in root.each("hex_lattice") {
        match hex_lattice(node, &universe_index) {
            Ok((id, hex)) => {
                used.extend(hex.universes.iter().filter_map(|&u| usize::try_from(u).ok()));
                used.extend(hex.outer);
                lattice_index.insert(id, lattices.len());
                lattices.push(Lattice::Hex(hex));
            }
            Err(e) => return Err(e),
        }
    }

    let mut universes: Vec<Universe> = universe_ids
        .iter()
        .map(|&id| Universe { id, cell_indices: Vec::new() })
        .collect();
    let mut cells = Vec::new();
    for (node, universe) in root.each("cell").zip(&universe_of) {
        let known = [
            "id", "name", "universe", "region", "material", "fill", "temperature", "translation",
        ];
        if let Err(e) = node.only(&known) {
            return Err(e);
        }
        let id: i32 = match node.required("id").and_then(|t| number(t, "cell id")) {
            Ok(id) => id,
            Err(e) => return Err(e),
        };
        let tokens = match region(node.field("region").unwrap_or(""), &surface_index) {
            Ok(tokens) => tokens,
            Err(e) => return Err(e),
        };
        let translation = match node.field("translation").map(|t| exactly(t, 3, "translation")) {
            Some(Ok(t)) => Position::new(t[0], t[1], t[2]),
            Some(Err(e)) => return Err(e),
            None => Position::ZERO,
        };
        let temperature = match node.field("temperature").map(|t| number::<f64>(t, "temperature")) {
            Some(Ok(t)) => Some(t),
            Some(Err(e)) => return Err(e),
            None => None,
        };
        let cell = match (node.field("material"), node.field("fill")) {
            (Some("void"), None) => Cell::fill(id, tokens, CellFill::Void, Position::ZERO),
            (Some(m), None) => {
                let mid: i32 = match number(m, "cell material") {
                    Ok(mid) => mid,
                    Err(e) => return Err(e),
                };
                let Some(index) = cards.iter().position(|c| c.id == mid) else {
                    return Err(XmlError::Invalid(format!("cell {id}: unknown material {mid}")));
                };
                let t = temperature.or(cards[index].temperature).unwrap_or(temperature_default);
                Cell::material(id, tokens, index, t)
            }
            (None, Some(f)) => {
                let fid: i32 = match number(f, "cell fill") {
                    Ok(fid) => fid,
                    Err(e) => return Err(e),
                };
                let fill = match (lattice_index.get(&fid), universe_index.get(&fid)) {
                    (Some(&l), None) => CellFill::Lattice(l),
                    (None, Some(&u)) => {
                        used.insert(u);
                        CellFill::Universe(u)
                    }
                    _ => return Err(XmlError::Invalid(format!("cell {id}: fill {fid}"))),
                };
                Cell::fill(id, tokens, fill, translation)
            }
            _ => {
                return Err(XmlError::Invalid(format!("cell {id}: one of `material` and `fill`")))
            }
        };
        universes[universe_index[universe]].cell_indices.push(cells.len());
        cells.push(cell);
    }

    let roots: Vec<usize> = (0..universes.len()).filter(|u| !used.contains(u)).collect();
    let &[root_universe] = roots.as_slice() else {
        return Err(XmlError::Invalid(format!("{} root universes", roots.len())));
    };
    let bound = |axis: usize| {
        let low = extent[axis].iter().copied().fold(f64::INFINITY, f64::min);
        let high = extent[axis].iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (low < high).then_some((low, high))
    };
    let bounds = match (bound(0), bound(1), bound(2)) {
        (Some(x), Some(y), Some(z)) => {
            Some((Position::new(x.0, y.0, z.0), Position::new(x.1, y.1, z.1)))
        }
        _ => None,
    };
    let mut geometry = Geometry::new(surfaces, cells, universes, lattices, root_universe);
    geometry.albedos = raws.iter().enumerate().filter_map(|(i, r)| Some((i, r.albedo?))).collect();
    Ok(XmlGeometry { geometry, bounds })
}
