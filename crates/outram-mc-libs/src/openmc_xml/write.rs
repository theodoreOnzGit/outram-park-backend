// SPDX-License-Identifier: AGPL-3.0-only

//! Write an assembled [`Geometry`] as OpenMC's `<geometry>` element, so that
//! OpenMC can run a model this crate built (new work; the inverse of
//! `geometry.rs`, not a port of OpenMC's Python writer).
//!
//! Only what is reachable from the root universe is written, because OpenMC
//! takes the one unfilled universe as the root. Ids are positions in the
//! assembled arrays: surface `i` is `i + 1`, universe `u` is `u + 1` (the root
//! is 0), lattice `l` is `LATTICE_ID + l`, material `m` is `m + 1`.
//!
//! **A lattice filled by more than one cell is written behind one wrapper
//! universe** (`WRAPPER_ID + l`, a single unbounded cell), which those cells
//! fill instead. The geometry and every coordinate are unchanged; there is one
//! more level. Without it OpenMC's `count_universe_instances` walks the whole
//! lattice once per filling cell per universe: on the full HTR-10 model
//! (14 426 cells over an 18 954-tile TRISO lattice, 1502 universes) it was
//! still counting after 10 minutes.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

use super::XmlError;
use crate::geometry::cell::{CellFill, HalfSpaceSense, RegionToken};
use crate::geometry::geometry::Geometry;
use crate::geometry::lattice::{HexLattice, HexOrientation, Lattice, RectLattice, HEX_NONE};
use crate::geometry::surface::{BoundaryType, SurfaceKind};

/// The id of lattice 0; universe ids stay below `WRAPPER_ID`.
const LATTICE_ID: usize = 1_000_000;
/// The id of the wrapper universe of lattice 0.
const WRAPPER_ID: usize = 900_000;

/// The `<geometry>` element, and the indices of the materials it uses.
pub fn write_geometry(geometry: &Geometry) -> Result<(String, BTreeSet<usize>), XmlError> {
    let (universes, lattices) = match reachable(geometry) {
        Ok(found) => found,
        Err(e) => return Err(e),
    };
    let universe_id = |u: usize| {
        if u == geometry.root_universe { 0 } else { u + 1 }
    };
    let mut fills = alloc::vec![0usize; geometry.lattices.len()];
    for &u in &universes {
        for &c in &geometry.universes[u].cell_indices {
            if let CellFill::Lattice(l) = geometry.cells[c].fill {
                fills[l] += 1;
            }
        }
    }
    let mut out = String::from("<geometry>\n");
    let mut materials = BTreeSet::new();
    let mut surfaces = BTreeSet::new();
    let mut cell_id = 0;
    for &u in &universes {
        for &c in &geometry.universes[u].cell_indices {
            let cell = &geometry.cells[c];
            cell_id += 1;
            if cell.rotation.is_some() {
                return Err(XmlError::Unsupported(format!("cell {}: rotation", cell.id)));
            }
            let _ = write!(out, "<cell id=\"{cell_id}\" universe=\"{}\"", universe_id(u));
            match region_text(&cell.region) {
                Ok(text) if text.is_empty() => {}
                Ok(text) => {
                    let _ = write!(out, " region=\"{text}\"");
                }
                Err(e) => return Err(e),
            }
            surfaces.extend(cell.region.iter().filter_map(|t| match t {
                RegionToken::HalfSpace { surface_idx, .. } => Some(*surface_idx),
                _ => None,
            }));
            match cell.fill {
                CellFill::Material(m) => {
                    materials.insert(m);
                    let _ = write!(out, " material=\"{}\"", m + 1);
                }
                CellFill::Void => out.push_str(" material=\"void\""),
                CellFill::Universe(v) => {
                    let _ = write!(out, " fill=\"{}\"", universe_id(v));
                }
                CellFill::Lattice(l) => {
                    let base = if fills[l] > 1 { WRAPPER_ID } else { LATTICE_ID };
                    let _ = write!(out, " fill=\"{}\"", base + l);
                }
            }
            if let Some(t) = cell.temperature {
                let _ = write!(out, " temperature=\"{t}\"");
            }
            let t = cell.translation;
            if (t.x, t.y, t.z) != (0.0, 0.0, 0.0) {
                let _ = write!(out, " translation=\"{} {} {}\"", t.x, t.y, t.z);
            }
            out.push_str("/>\n");
        }
    }
    for &l in lattices.iter().filter(|&&l| fills[l] > 1) {
        cell_id += 1;
        let _ = write!(
            out,
            "<cell id=\"{cell_id}\" universe=\"{}\" fill=\"{}\"/>\n",
            WRAPPER_ID + l,
            LATTICE_ID + l
        );
    }
    for &s in &surfaces {
        match surface_text(&geometry.surfaces[s], s + 1) {
            Ok(text) => out.push_str(&text),
            Err(e) => return Err(e),
        }
    }
    for &l in &lattices {
        match &geometry.lattices[l] {
            Lattice::Rect(rect) => rect_text(&mut out, rect, LATTICE_ID + l, &universe_id),
            Lattice::Hex(hex) => {
                if hex.orientation != HexOrientation::Y {
                    return Err(XmlError::Unsupported("hex lattice orientation x".into()));
                }
                hex_text(&mut out, hex, LATTICE_ID + l, &universe_id);
            }
        }
    }
    out.push_str("</geometry>\n");
    Ok((out, materials))
}

/// The universes and lattices reachable from the root.
fn reachable(geometry: &Geometry) -> Result<(Vec<usize>, BTreeSet<usize>), XmlError> {
    let mut universes = alloc::vec![geometry.root_universe];
    let mut seen: BTreeSet<usize> = universes.iter().copied().collect();
    let mut lattices = BTreeSet::new();
    let mut next = 0;
    while let Some(&u) = universes.get(next) {
        next += 1;
        if u >= WRAPPER_ID - 1 {
            return Err(XmlError::Unsupported("too many universes".into()));
        }
        for &c in &geometry.universes[u].cell_indices {
            let mut children = Vec::new();
            match geometry.cells[c].fill {
                CellFill::Universe(v) => children.push(v),
                CellFill::Lattice(l) if lattices.insert(l) => match &geometry.lattices[l] {
                    Lattice::Rect(rect) => {
                        children.extend(rect.universes.iter().copied());
                        children.extend(rect.outer);
                    }
                    Lattice::Hex(hex) => {
                        children.extend(
                            hex.universes.iter().filter_map(|&v| usize::try_from(v).ok()),
                        );
                        children.extend(hex.outer);
                    }
                },
                _ => {}
            }
            for v in children {
                if seen.insert(v) {
                    universes.push(v);
                }
            }
        }
    }
    Ok((universes, lattices))
}

/// The postfix region as OpenMC's infix text, with every complement pushed
/// down to the half-spaces (De Morgan) so that no `~` is written.
///
/// **Why:** OpenMC v0.16.0 removes `~(...)` by flipping the operators inside
/// without first bracketing its intersections (`Region::Region`,
/// `src/cell.cpp`), so `~(a | b c)` is read as `(~a ~b) | ~c`. Found on the
/// HTR-10 rod and absorber-ball slots (gh:#2231): OpenMC placed points inside
/// the slot in the surrounding reflector cell too.
fn region_text(tokens: &[RegionToken]) -> Result<String, XmlError> {
    let bad = || XmlError::Invalid("region".into());
    // Each operand as written and as its complement, each with whether it is a
    // bare union, which an intersection must bracket.
    type Term = (String, bool);
    let mut stack: Vec<(Term, Term)> = Vec::new();
    let union = |a: Term, b: Term| (format!("{} | {}", a.0, b.0), true);
    let intersection = |a: Term, b: Term| {
        let group = |(text, union): Term| if union { format!("({text})") } else { text };
        (format!("{} {}", group(a), group(b)), false)
    };
    for token in tokens {
        match token {
            RegionToken::HalfSpace { surface_idx, sense } => {
                let inside = (format!("-{}", surface_idx + 1), false);
                let outside = (format!("{}", surface_idx + 1), false);
                stack.push(match sense {
                    HalfSpaceSense::Inside => (inside, outside),
                    HalfSpaceSense::Outside => (outside, inside),
                });
            }
            RegionToken::Intersection | RegionToken::Union => {
                let (Some(b), Some(a)) = (stack.pop(), stack.pop()) else {
                    return Err(bad());
                };
                stack.push(if matches!(token, RegionToken::Union) {
                    (union(a.0, b.0), intersection(a.1, b.1))
                } else {
                    (intersection(a.0, b.0), union(a.1, b.1))
                });
            }
            RegionToken::Complement => {
                let Some((plain, complement)) = stack.pop() else { return Err(bad()) };
                stack.push((complement, plain));
            }
        }
    }
    match (stack.pop(), stack.is_empty()) {
        (Some((plain, _)), true) => Ok(plain.0),
        (None, _) => Ok(String::new()),
        _ => Err(bad()),
    }
}

fn surface_text(surface: &SurfaceKind, id: usize) -> Result<String, XmlError> {
    use SurfaceKind as S;
    let (kind, coeffs): (&str, Vec<f64>) = match surface {
        S::XPlane(s) => ("x-plane", alloc::vec![s.x0]),
        S::YPlane(s) => ("y-plane", alloc::vec![s.y0]),
        S::ZPlane(s) => ("z-plane", alloc::vec![s.z0]),
        S::Plane(s) => ("plane", alloc::vec![s.a, s.b, s.c, s.d]),
        S::Sphere(s) => ("sphere", alloc::vec![s.x0, s.y0, s.z0, s.r]),
        S::XCylinder(s) => ("x-cylinder", alloc::vec![s.y0, s.z0, s.r]),
        S::YCylinder(s) => ("y-cylinder", alloc::vec![s.x0, s.z0, s.r]),
        S::ZCylinder(s) => ("z-cylinder", alloc::vec![s.x0, s.y0, s.r]),
        S::XCone(s) => ("x-cone", alloc::vec![s.x0, s.y0, s.z0, s.r_sq]),
        S::YCone(s) => ("y-cone", alloc::vec![s.x0, s.y0, s.z0, s.r_sq]),
        S::ZCone(s) => ("z-cone", alloc::vec![s.x0, s.y0, s.z0, s.r_sq]),
        S::XTorus(s) => ("x-torus", alloc::vec![s.x0, s.y0, s.z0, s.a, s.b, s.c]),
        S::YTorus(s) => ("y-torus", alloc::vec![s.x0, s.y0, s.z0, s.a, s.b, s.c]),
        S::ZTorus(s) => ("z-torus", alloc::vec![s.x0, s.y0, s.z0, s.a, s.b, s.c]),
        S::Quadric(s) => (
            "quadric",
            alloc::vec![s.a, s.b, s.c, s.d, s.e, s.f, s.g, s.h, s.j, s.k],
        ),
    };
    let boundary = match surface.bc() {
        BoundaryType::Transmissive => "",
        BoundaryType::Vacuum => " boundary=\"vacuum\"",
        BoundaryType::Reflective => " boundary=\"reflective\"",
        BoundaryType::White => " boundary=\"white\"",
        other => return Err(XmlError::Unsupported(format!("boundary {other:?}"))),
    };
    Ok(format!(
        "<surface id=\"{id}\" type=\"{kind}\" coeffs=\"{}\"{boundary}/>\n",
        joined(&coeffs)
    ))
}

fn joined<T: core::fmt::Display>(values: &[T]) -> String {
    let mut out = String::new();
    for (i, v) in values.iter().enumerate() {
        let _ = write!(out, "{}{v}", if i == 0 { "" } else { " " });
    }
    out
}

/// OpenMC lists a rectangular lattice's rows from maximum y downwards.
fn rect_text(out: &mut String, rect: &RectLattice, id: usize, universe_id: &impl Fn(usize) -> usize) {
    let [nx, ny, nz] = rect.n;
    let axes = if nz > 1 { 3 } else { 2 };
    let lower = [rect.lower_left.x, rect.lower_left.y, rect.lower_left.z];
    let mut entries = Vec::with_capacity(rect.universes.len());
    for iz in 0..nz {
        for row in 0..ny {
            let start = nx * ny * iz + nx * (ny - 1 - row);
            entries.extend(rect.universes[start..start + nx].iter().map(|&u| universe_id(u)));
        }
    }
    let _ = write!(
        out,
        "<lattice id=\"{id}\"><dimension>{}</dimension><lower_left>{}</lower_left><pitch>{}</pitch>",
        joined(&rect.n[..axes]),
        joined(&lower[..axes]),
        joined(&rect.pitch[..axes]),
    );
    if let Some(u) = rect.outer {
        let _ = write!(out, "<outer>{}</outer>", universe_id(u));
    }
    let _ = write!(out, "<universes>{}</universes></lattice>\n", joined(&entries));
}

/// The inverse of the reader's `hex_rows_y`: the drawn order of the tiles.
fn hex_text(out: &mut String, hex: &HexLattice, id: usize, universe_id: &impl Fn(usize) -> usize) {
    let count = hex.n_axial * (3 * hex.n_rings * (hex.n_rings - 1) + 1);
    // Where the reader puts each drawn word: fill with the word numbers.
    let order: Vec<i32> = (0..count as i32).collect();
    let placed = super::geometry::hex_rows_y(hex.n_rings, hex.n_axial, &order);
    let mut entries = alloc::vec![0usize; count];
    for (index, &word) in placed.iter().enumerate() {
        if word != HEX_NONE {
            if let Ok(u) = usize::try_from(hex.universes[index]) {
                entries[word as usize] = universe_id(u);
            }
        }
    }
    let _ = write!(out, "<hex_lattice id=\"{id}\" n_rings=\"{}\"", hex.n_rings);
    if hex.n_axial > 1 {
        let c = hex.center;
        let _ = write!(
            out,
            " n_axial=\"{}\"><pitch>{}</pitch><center>{} {} {}</center>",
            hex.n_axial,
            joined(&hex.pitch),
            c.x,
            c.y,
            c.z
        );
    } else {
        let _ = write!(
            out,
            "><pitch>{}</pitch><center>{} {}</center>",
            hex.pitch[0], hex.center.x, hex.center.y
        );
    }
    if let Some(u) = hex.outer {
        let _ = write!(out, "<outer>{}</outer>", universe_id(u));
    }
    let _ = write!(out, "<universes>{}</universes></hex_lattice>\n", joined(&entries));
}
