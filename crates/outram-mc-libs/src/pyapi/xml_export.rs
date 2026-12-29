// SPDX-License-Identifier: AGPL-3.0-only

//! **OpenMC's XML export** for `outrammc` models: the text
//! `openmc.Model.export_to_model_xml`, `Materials.export_to_xml`,
//! `Geometry.export_to_xml` and `Settings.export_to_xml` write (v0.16.0,
//! `617d35a`), byte for byte (gh:#2234). Ported from `openmc/model/model.py`,
//! `material.py`, `geometry.py`, `universe.py`, `cell.py`, `lattice.py`,
//! `surface.py`, `region.py`, `settings.py`, `source.py`, `stats/` and
//! `_xml.py` (MIT licence). Checked against files OpenMC wrote itself:
//! `verification_and_validation/openmc_xml_export/`.
//!
//! # Where this differs from the Python
//!
//! - **Ids** are OpenMC's automatic ones: by construction order, per class,
//!   skipping ids set by `.id(..)`. Python also counts objects that were made
//!   and never used; here only objects in the model are counted.
//! - **Settings** that still hold their default are not written (Python writes
//!   what the script assigned, even when it assigns the default).
//! - **Numbers** are floats. Python writes `1` for an `int` argument and `1.0`
//!   for a `float`; here it is always the `float` spelling.
//! - A material's `'g/cc'` and `'atom/cc'` are written as `g/cm3` and
//!   `atom/cm3`.
//! - `!region` expands the complement, as Python's `~` does; OpenMC writes
//!   `~(..)` only for an explicit `openmc.Complement`, which `outrammc` does
//!   not have, so the shapes OpenMC misreads (gh:#2233) cannot be written.
//!
//! **Anything this writer does not implement is an error**, never left out:
//! double-heterogeneity universes, delta tracking, most non-default settings,
//! and tally triggers, derivatives and some filters.

use super::*;
use crate::source::distribution::{Distribution, SpatialDistribution};
use crate::tally::filter::FilterKind;
use crate::tally::mesh::MeshKind;
use crate::tally::tally::{ScoreType, Tally, TallyEstimator};
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Why a model cannot be written as OpenMC XML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmlExportError {
    /// Something in the model that this writer does not write.
    Unsupported(String),
}

impl core::fmt::Display for XmlExportError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            XmlExportError::Unsupported(what) => write!(f, "the OpenMC XML export does not write {what}"),
        }
    }
}

fn unsupported<T>(what: &str) -> Result<T, XmlExportError> {
    Err(XmlExportError::Unsupported(what.into()))
}

/// Python's `repr(float)`, which OpenMC writes numbers with: the shortest
/// round-trip digits, in exponent form below `1e-4` and from `1e16` on, with
/// the exponent signed and at least two digits.
fn py_repr(v: f64) -> String {
    if v.is_nan() {
        return "nan".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let scientific = format!("{v:e}");
    let (mantissa, exponent) = match scientific.split_once('e') {
        Some(parts) => parts,
        None => return scientific,
    };
    let exponent: i32 = match exponent.parse() {
        Ok(x) => x,
        Err(_) => return scientific,
    };
    if !(-4..16).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", exponent.abs());
    }
    let mut fixed = format!("{v}");
    if !fixed.contains('.') {
        fixed.push_str(".0");
    }
    fixed
}

fn join(values: &[f64]) -> String {
    values.iter().map(|&v| py_repr(v)).collect::<Vec<_>>().join(" ")
}

/// lxml's escaping of an attribute value.
fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            '\r' => out.push_str("&#13;"),
            other => out.push(other),
        }
    }
    out
}

/// An XML element, written indented by two spaces a level as
/// `openmc._xml.clean_indentation` leaves it.
struct Element {
    tag: &'static str,
    attributes: Vec<(&'static str, String)>,
    text: Option<String>,
    children: Vec<Element>,
}

impl Element {
    fn new(tag: &'static str) -> Self {
        Element { tag, attributes: Vec::new(), text: None, children: Vec::new() }
    }

    fn text(tag: &'static str, text: impl Into<String>) -> Self {
        let mut e = Element::new(tag);
        e.text = Some(text.into());
        e
    }

    fn set(&mut self, key: &'static str, value: impl Into<String>) {
        self.attributes.push((key, value.into()));
    }

    fn push(&mut self, child: Element) {
        self.children.push(child);
    }

    fn write(&self, out: &mut String, level: usize) {
        let pad = "  ".repeat(level);
        out.push_str(&pad);
        out.push('<');
        out.push_str(self.tag);
        for (key, value) in &self.attributes {
            out.push_str(&format!(" {key}=\"{}\"", escaped(value)));
        }
        if let Some(text) = &self.text {
            let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            out.push_str(&format!(">{text}</{}>\n", self.tag));
        } else if self.children.is_empty() {
            out.push_str("/>\n");
        } else {
            out.push_str(">\n");
            for child in &self.children {
                child.write(out, level + 1);
            }
            out.push_str(&format!("{pad}</{}>\n", self.tag));
        }
    }
}

/// The declaration `model.xml` and `materials.xml` start with.
const HEADER: &str = "<?xml version='1.0' encoding='utf-8'?>\n";
/// The declaration `geometry.xml` and `settings.xml` start with: `ElementTree`
/// writes those two, and it spells the encoding in capitals.
const TREE_HEADER: &str = "<?xml version='1.0' encoding='UTF-8'?>\n";

/// OpenMC's automatic ids for one class of object: `wanted` holds each
/// object's `(key, creation order, id set by hand)`.
fn assign_ids(mut wanted: Vec<(usize, usize, Option<i32>)>) -> BTreeMap<usize, i32> {
    wanted.sort_by_key(|&(_, order, _)| order);
    let used: Vec<i32> = wanted.iter().filter_map(|w| w.2).collect();
    let mut next = 1;
    wanted
        .into_iter()
        .map(|(key, _, set)| {
            let id = set.unwrap_or_else(|| {
                while used.contains(&next) {
                    next += 1;
                }
                next += 1;
                next - 1
            });
            (key, id)
        })
        .collect()
}

fn surface_key(s: &Surface) -> usize {
    Arc::as_ptr(&s.0) as usize
}

fn material_key(m: &Material) -> usize {
    Arc::as_ptr(&m.composition) as usize
}

fn universe_key(u: &Universe) -> usize {
    Arc::as_ptr(u.cells()) as *const u8 as usize
}

/// Everything the root universe reaches, each object once.
#[derive(Default)]
struct Parts {
    cells: Vec<(Cell, usize)>,
    cells_seen: BTreeSet<usize>,
    universes: BTreeMap<usize, Universe>,
    rects: BTreeMap<usize, RectLattice>,
    hexes: BTreeMap<usize, HexLattice>,
    surfaces: BTreeMap<usize, Surface>,
    materials: BTreeMap<usize, Material>,
}

impl Parts {
    fn universe(&mut self, u: &Universe) -> Result<(), XmlExportError> {
        if matches!(u, Universe::Dh(_)) {
            return unsupported("a double-heterogeneity universe (OpenMC has none)");
        }
        let key = universe_key(u);
        if self.universes.insert(key, u.clone()).is_some() {
            return Ok(());
        }
        for cell in u.cells().iter() {
            // `universe.py`: a cell already written is skipped.
            if !self.cells_seen.insert(cell.serial) {
                continue;
            }
            if cell.delta_majorant.is_some() {
                return unsupported("a delta-tracked cell (OpenMC has none)");
            }
            match &cell.fill {
                Fill::Material(m) => {
                    self.materials.insert(material_key(m), m.clone());
                }
                Fill::Universe(inner) => self.universe(inner)?,
                Fill::Lattice(l) => {
                    if self.rects.insert(Arc::as_ptr(&l.0) as usize, l.clone()).is_none() {
                        for inner in l.0.universes.iter().chain(l.0.outer.iter()) {
                            self.universe(inner)?;
                        }
                    }
                }
                Fill::HexLattice(l) => {
                    if self.hexes.insert(Arc::as_ptr(&l.0) as usize, l.clone()).is_none() {
                        let tiles = l.0.levels.iter().flatten().flatten();
                        for inner in tiles.chain(l.0.outer.iter()) {
                            self.universe(inner)?;
                        }
                    }
                }
                Fill::Void => {}
            }
            for token in &cell.region.0 {
                if let Token::Half(surface, _) = token {
                    self.surfaces.insert(surface_key(surface), surface.clone());
                }
            }
            self.cells.push((cell.clone(), key));
        }
        Ok(())
    }
}

/// The ids of one geometry's objects.
struct Ids {
    materials: BTreeMap<usize, i32>,
    cells: BTreeMap<usize, i32>,
    /// Universes and lattices, which OpenMC numbers from one counter.
    universes: BTreeMap<usize, i32>,
    surfaces: BTreeMap<usize, i32>,
}

impl Ids {
    fn new(parts: &Parts) -> Self {
        let mut universes: Vec<(usize, usize, Option<i32>)> =
            parts.universes.iter().map(|(&k, u)| (k, u.serial(), u.user_id())).collect();
        universes.extend(parts.rects.iter().map(|(&k, l)| (k, l.0.serial, None)));
        universes.extend(parts.hexes.iter().map(|(&k, l)| (k, l.0.serial, None)));
        Ids {
            materials: assign_ids(parts.materials.iter().map(|(&k, m)| (k, m.composition.serial, m.composition.id)).collect()),
            cells: assign_ids(parts.cells.iter().map(|(c, _)| (c.serial, c.serial, c.id)).collect()),
            universes: assign_ids(universes),
            surfaces: assign_ids(parts.surfaces.iter().map(|(&k, s)| (k, s.1, None)).collect()),
        }
    }
}

/// `openmc.Region` as a tree, with `~` already applied.
enum Node {
    Half(i32, bool),
    And(Vec<Node>),
    Or(Vec<Node>),
}

/// `openmc.Region.__invert__`: De Morgan down to the half-spaces.
fn inverted(node: Node) -> Node {
    match node {
        Node::Half(id, inside) => Node::Half(id, !inside),
        Node::And(nodes) => Node::Or(nodes.into_iter().map(inverted).collect()),
        Node::Or(nodes) => Node::And(nodes.into_iter().map(inverted).collect()),
    }
}

/// The tree Python's operators build from the same expression: `a & b` extends
/// `a` when `a` is already an intersection (`region.py`), a half-space in front
/// of an intersection joins it (`Halfspace.__and__`, `surface.py`), and `|`
/// alike.
fn region_tree(region: &Region, ids: &Ids) -> Result<Option<Node>, XmlExportError> {
    let mut stack: Vec<Node> = Vec::new();
    for token in &region.0 {
        let node = match token {
            Token::Half(surface, sense) => match ids.surfaces.get(&surface_key(surface)) {
                Some(&id) => Node::Half(id, matches!(sense, HalfSpaceSense::Inside)),
                None => return unsupported("a region surface with no id"),
            },
            Token::Not => match stack.pop() {
                Some(node) => inverted(node),
                None => return unsupported("an empty complement"),
            },
            Token::And | Token::Or => {
                let (Some(right), Some(left)) = (stack.pop(), stack.pop()) else {
                    return unsupported("a malformed region");
                };
                match (matches!(token, Token::And), left, right) {
                    (true, Node::And(mut nodes), Node::And(more)) => {
                        nodes.extend(more);
                        Node::And(nodes)
                    }
                    (true, Node::And(mut nodes), other) => {
                        nodes.push(other);
                        Node::And(nodes)
                    }
                    (true, half @ Node::Half(..), Node::And(mut nodes)) => {
                        nodes.insert(0, half);
                        Node::And(nodes)
                    }
                    (true, a, b) => Node::And(alloc::vec![a, b]),
                    (false, Node::Or(mut nodes), Node::Or(more)) => {
                        nodes.extend(more);
                        Node::Or(nodes)
                    }
                    (false, Node::Or(mut nodes), other) => {
                        nodes.push(other);
                        Node::Or(nodes)
                    }
                    (false, half @ Node::Half(..), Node::Or(mut nodes)) => {
                        nodes.insert(0, half);
                        Node::Or(nodes)
                    }
                    (false, a, b) => Node::Or(alloc::vec![a, b]),
                }
            }
        };
        stack.push(node);
    }
    Ok(stack.pop())
}

/// `str(region)`.
fn region_text(node: &Node) -> String {
    match node {
        Node::Half(id, true) => format!("-{id}"),
        Node::Half(id, false) => format!("{id}"),
        Node::And(nodes) => format!("({})", nodes.iter().map(region_text).collect::<Vec<_>>().join(" ")),
        Node::Or(nodes) => format!("({})", nodes.iter().map(region_text).collect::<Vec<_>>().join(" | ")),
    }
}

fn id_of(map: &BTreeMap<usize, i32>, key: usize) -> i32 {
    // Every key was put in by the same walk that built the map.
    map.get(&key).copied().unwrap_or_default()
}

fn cell_element(cell: &Cell, universe: usize, ids: &Ids) -> Result<Element, XmlExportError> {
    let mut e = Element::new("cell");
    e.set("id", id_of(&ids.cells, cell.serial).to_string());
    if !cell.name.is_empty() {
        e.set("name", cell.name.clone());
    }
    match &cell.fill {
        Fill::Void => e.set("material", "void"),
        Fill::Material(m) => e.set("material", id_of(&ids.materials, material_key(m)).to_string()),
        Fill::Universe(u) => e.set("fill", id_of(&ids.universes, universe_key(u)).to_string()),
        Fill::Lattice(l) => e.set("fill", id_of(&ids.universes, Arc::as_ptr(&l.0) as usize).to_string()),
        Fill::HexLattice(l) => e.set("fill", id_of(&ids.universes, Arc::as_ptr(&l.0) as usize).to_string()),
    }
    if let Some(node) = region_tree(&cell.region, ids)? {
        let text = region_text(&node);
        let text = text.strip_prefix('(').map_or(text.as_str(), |t| t.strip_suffix(')').unwrap_or(t));
        e.set("region", text);
    }
    if let Some(t) = cell.temperature_kelvin {
        e.set("temperature", py_repr(t));
    }
    if let Some(offset) = cell.translation_cm {
        e.set("translation", join(&offset));
    }
    if let Some(angles) = cell.rotation_degrees {
        e.set("rotation", join(&angles));
    }
    e.set("universe", id_of(&ids.universes, universe).to_string());
    Ok(e)
}

fn rect_element(lattice: &RectLattice, id: i32, ids: &Ids) -> Element {
    let data = &lattice.0;
    let [nx, ny, nz] = data.shape;
    // `from_cm` marks a 2-D lattice by its one very tall tile.
    let flat = data.pitch[2] == 2.0e50;
    let n = if flat { 2 } else { 3 };
    let mut e = Element::new("lattice");
    e.set("id", id.to_string());
    e.push(Element::text("pitch", join(&data.pitch[..n])));
    if let Some(outer) = &data.outer {
        e.push(Element::text("outer", id_of(&ids.universes, universe_key(outer)).to_string()));
    }
    let shape: Vec<String> = data.shape[..n].iter().map(ToString::to_string).collect();
    e.push(Element::text("dimension", shape.join(" ")));
    e.push(Element::text("lower_left", join(&data.lower_left[..n])));
    let mut text = String::new();
    for z in 0..nz {
        // Rows are written top (highest y) first.
        for y in (0..ny).rev() {
            for x in 0..nx {
                let u = &data.universes[(z * ny + y) * nx + x];
                text.push_str(&format!("{} ", id_of(&ids.universes, universe_key(u))));
            }
            text.push('\n');
        }
        if !flat {
            text.push('\n');
        }
    }
    e.push(Element::text("universes", format!("\n{}", text.trim_end_matches('\n'))));
    e
}

/// `HexLattice._repr_axial_slice_x`: the rows of one level, `rings` outermost
/// first.
fn hex_rows_x(rings: &[Vec<i32>]) -> Vec<String> {
    let n = rings.len();
    let (pad, width) = hex_padding(rings);
    let form = |id: i32| format!("{id:^width$}");
    let mut rows: Vec<Vec<String>> = alloc::vec![Vec::new(); 2 * n - 1];
    let middle = n - 1;
    rows[middle] = alloc::vec![form(rings[n - 1][0])];
    for r in 1..n {
        let ring = &rings[n - 1 - r];
        let mut theta = 0;
        let mut y = middle;
        for _ in 0..r {
            rows[y].push(form(ring[theta]));
            y += 1;
            theta += 1;
        }
        for _ in 0..r {
            rows[y].insert(0, form(ring[theta]));
            theta += 1;
        }
        for _ in 0..r {
            rows[y].insert(0, form(ring[theta]));
            y -= 1;
            theta += 1;
        }
        for _ in 0..r {
            rows[y].insert(0, form(ring[theta]));
            y -= 1;
            theta += 1;
        }
        for _ in 0..r {
            rows[y].push(form(ring[theta]));
            theta += 1;
        }
        for _ in 0..r {
            rows[y].push(form(ring[theta]));
            y += 1;
            theta += 1;
        }
    }
    let mut lines: Vec<String> = rows.iter().map(|row| row.join(&pad)).collect();
    let last = lines.len() - 1;
    for y in 0..n - 1 {
        let indent = pad.repeat(n - 1 - y);
        lines[y] = format!("{indent}{}", lines[y]);
        lines[last - y] = format!("{indent}{}", lines[last - y]);
    }
    lines
}

/// `HexLattice._repr_axial_slice_y`.
fn hex_rows_y(rings: &[Vec<i32>]) -> Vec<String> {
    let n = rings.len();
    let (pad, width) = hex_padding(rings);
    let form = |id: i32| format!("{id:^width$}");
    let mut rows: Vec<Vec<String>> = alloc::vec![Vec::new(); 1 + 4 * (n - 1)];
    let middle = 2 * (n - 1);
    rows[middle] = alloc::vec![form(rings[n - 1][0])];
    for r in 1..n {
        let ring = &rings[n - 1 - r];
        let mut theta = 0;
        let mut y = middle + 2 * r;
        for step in [1, 2, 1] {
            for _ in 0..r {
                rows[y].push(form(ring[theta]));
                // The last step of the top ring can pass below row 0.
                y = y.wrapping_sub(step);
                theta += 1;
            }
        }
        // Back up the left side, from the row the walk down stopped on.
        for step in [1, 2, 1] {
            for _ in 0..r {
                rows[y].insert(0, form(ring[theta]));
                y = y.wrapping_add(step);
                theta += 1;
            }
        }
    }
    let mut lines: Vec<String> = rows.iter().rev().map(|row| row.join(&pad)).collect();
    let last = lines.len() - 1;
    for y in 0..n - 1 {
        let indent = pad.repeat(n - 1 - y);
        lines[y] = format!("{indent}{}", lines[y]);
        lines[last - y] = format!("{indent}{}", lines[last - y]);
    }
    let mut y = n % 2;
    while y < n {
        lines[middle + y] = format!("{pad}{}", lines[middle + y]);
        if y != 0 {
            lines[middle - y] = format!("{pad}{}", lines[middle - y]);
        }
        y += 2;
    }
    lines
}

/// The column width of a hex slice: the digits of its largest id.
fn hex_padding(rings: &[Vec<i32>]) -> (String, usize) {
    let largest = rings.iter().flatten().copied().max().unwrap_or(0);
    let width = largest.to_string().len();
    (" ".repeat(width), width)
}

fn hex_element(lattice: &HexLattice, id: i32, ids: &Ids) -> Element {
    let data = &lattice.0;
    let x = matches!(data.orientation, HexOrientation::X);
    let mut e = Element::new("hex_lattice");
    e.set("id", id.to_string());
    e.set("n_rings", data.levels.first().map_or(0, Vec::len).to_string());
    if x {
        e.set("orientation", "x");
    }
    if data.axial {
        e.set("n_axial", data.levels.len().to_string());
    }
    let pitches = if data.axial { 2 } else { 1 };
    e.push(Element::text("pitch", join(&data.pitch[..pitches])));
    if let Some(outer) = &data.outer {
        e.push(Element::text("outer", id_of(&ids.universes, universe_key(outer)).to_string()));
    }
    let components = if data.axial { 3 } else { 2 };
    e.push(Element::text("center", join(&data.center[..components])));
    let slices: Vec<String> = data
        .levels
        .iter()
        .map(|level| {
            let rings: Vec<Vec<i32>> = level
                .iter()
                .map(|ring| ring.iter().map(|u| id_of(&ids.universes, universe_key(u))).collect())
                .collect();
            let rows = if x { hex_rows_x(&rings) } else { hex_rows_y(&rings) };
            rows.join("\n")
        })
        .collect();
    e.push(Element::text("universes", format!("\n{}", slices.join("\n"))));
    e
}

fn surface_element(surface: &Surface, id: i32, geometry: &Geometry, ids: &Ids) -> Result<Element, XmlExportError> {
    use SurfaceStruct as S;
    let (kind, boundary, coefficients): (&str, BoundaryType, Vec<f64>) = match &*surface.0 {
        SurfaceKind::Plane(S::Plane { a, b, c, d, bc }) => ("plane", *bc, alloc::vec![*a, *b, *c, *d]),
        SurfaceKind::XPlane(s) => ("x-plane", s.bc, alloc::vec![s.x0]),
        SurfaceKind::YPlane(s) => ("y-plane", s.bc, alloc::vec![s.y0]),
        SurfaceKind::ZPlane(s) => ("z-plane", s.bc, alloc::vec![s.z0]),
        SurfaceKind::Sphere(s) => ("sphere", s.bc, alloc::vec![s.x0, s.y0, s.z0, s.r]),
        SurfaceKind::XCylinder(S::XCylinder { y0, z0, r, bc }) => ("x-cylinder", *bc, alloc::vec![*y0, *z0, *r]),
        SurfaceKind::YCylinder(S::YCylinder { x0, z0, r, bc }) => ("y-cylinder", *bc, alloc::vec![*x0, *z0, *r]),
        SurfaceKind::ZCylinder(s) => ("z-cylinder", s.bc, alloc::vec![s.x0, s.y0, s.r]),
        SurfaceKind::XCone(S::XCone { x0, y0, z0, r_sq, bc }) => ("x-cone", *bc, alloc::vec![*x0, *y0, *z0, *r_sq]),
        SurfaceKind::YCone(S::YCone { x0, y0, z0, r_sq, bc }) => ("y-cone", *bc, alloc::vec![*x0, *y0, *z0, *r_sq]),
        SurfaceKind::ZCone(S::ZCone { x0, y0, z0, r_sq, bc }) => ("z-cone", *bc, alloc::vec![*x0, *y0, *z0, *r_sq]),
        SurfaceKind::Quadric(S::Quadric { a, b, c, d, e, f, g, h, j, k, bc }) => {
            ("quadric", *bc, alloc::vec![*a, *b, *c, *d, *e, *f, *g, *h, *j, *k])
        }
        SurfaceKind::XTorus(S::XTorus { x0, y0, z0, a, b, c, bc }) => {
            ("x-torus", *bc, alloc::vec![*x0, *y0, *z0, *a, *b, *c])
        }
        SurfaceKind::YTorus(S::YTorus { x0, y0, z0, a, b, c, bc }) => {
            ("y-torus", *bc, alloc::vec![*x0, *y0, *z0, *a, *b, *c])
        }
        SurfaceKind::ZTorus(S::ZTorus { x0, y0, z0, a, b, c, bc }) => {
            ("z-torus", *bc, alloc::vec![*x0, *y0, *z0, *a, *b, *c])
        }
    };
    let boundary = geometry
        .boundaries
        .iter()
        .rev()
        .find(|(s, _)| s.same(surface))
        .map_or(boundary, |b| b.1);
    let partner = geometry.periodic.iter().find_map(|(a, b)| {
        if a.same(surface) {
            Some(b)
        } else if b.same(surface) {
            Some(a)
        } else {
            None
        }
    });
    let name = match (partner, boundary) {
        (Some(_), _) => "periodic",
        (None, BoundaryType::Transmissive) => "",
        (None, BoundaryType::Vacuum) => "vacuum",
        (None, BoundaryType::Reflective) => "reflective",
        (None, BoundaryType::White) => "white",
        (None, BoundaryType::Periodic) => "periodic",
        (None, BoundaryType::PeriodicWith(_)) => return unsupported("a periodic partner given by index"),
    };
    let mut e = Element::new("surface");
    e.set("id", id.to_string());
    e.set("type", kind);
    if !name.is_empty() {
        e.set("boundary", name);
        let albedo = geometry.albedo.iter().rev().find(|(s, _)| s.same(surface)).map(|a| a.1);
        if let Some(albedo) = albedo {
            // `math.isclose(albedo, 1.0)`.
            if name != "vacuum" && (albedo - 1.0).abs() > 1e-9 * albedo.abs().max(1.0) {
                e.set("albedo", py_repr(albedo));
            }
        }
    }
    e.set("coeffs", join(&coefficients));
    if let Some(partner) = partner {
        match ids.surfaces.get(&surface_key(partner)) {
            Some(id) => e.set("periodic_surface_id", id.to_string()),
            None => return unsupported("a periodic partner that no cell uses"),
        }
    }
    Ok(e)
}

fn units_text(units: DensityUnits) -> &'static str {
    match units {
        DensityUnits::GramPerCm3 => "g/cm3",
        DensityUnits::KilogramPerM3 => "kg/m3",
        DensityUnits::AtomPerBarnCm => "atom/b-cm",
        DensityUnits::AtomPerCm3 => "atom/cm3",
        DensityUnits::Sum => "sum",
    }
}

fn material_element(material: &Material, id: i32) -> Element {
    let data = &material.composition;
    let mut e = Element::new("material");
    e.set("id", id.to_string());
    if !material.name.is_empty() {
        e.set("name", material.name.clone());
    }
    // `add_nuclide` marks a material with an actinide (Z >= 89) depletable.
    let actinide = data.nuclides.iter().any(|(name, _)| {
        let symbol: String = name.chars().take_while(char::is_ascii_alphabetic).collect();
        const ACTINIDES: [&str; 20] = [
            "Ac", "Th", "Pa", "U", "Np", "Pu", "Am", "Cm", "Bk", "Cf", "Es", "Fm", "Md", "No", "Lr", "Rf", "Db", "Sg",
            "Bh", "Hs",
        ];
        ACTINIDES.contains(&symbol.as_str())
    });
    if actinide {
        e.set("depletable", "true");
    }
    if let Some(volume) = data.volume_cm3 {
        e.set("volume", py_repr(volume));
    }
    let mut density = Element::new("density");
    match data.density {
        Some((units, value)) if units != DensityUnits::Sum => {
            density.set("value", py_repr(value));
            density.set("units", units_text(units));
        }
        _ => density.set("units", "sum"),
    }
    e.push(density);
    for ((name, percent), kind) in data.nuclides.iter().zip(&data.percent_types) {
        let mut n = Element::new("nuclide");
        n.set("name", name.clone());
        let percent = if percent.abs() < f64::MIN_POSITIVE { 0.0 } else { *percent };
        let key = if *kind == PercentType::Ao { "ao" } else { "wo" };
        n.set(key, py_repr(percent));
        e.push(n);
    }
    for (table, fraction) in &data.s_alpha_beta {
        let mut sab = Element::new("sab");
        sab.set("name", table.clone());
        if *fraction != 1.0 {
            sab.set("fraction", py_repr(*fraction));
        }
        e.push(sab);
    }
    if !data.isotropic.is_empty() {
        e.push(Element::text("isotropic", data.isotropic.join(" ")));
    }
    e
}

/// The `<materials>` and `<geometry>` elements of `geometry`.
/// The `<materials>` element of `parts`, in id order.
fn materials_element(parts: &Parts, ids: &Ids) -> Element {
    let mut materials = Element::new("materials");
    let mut by_id: Vec<(i32, &Material)> =
        parts.materials.iter().map(|(&k, m)| (id_of(&ids.materials, k), m)).collect();
    by_id.sort_by_key(|m| m.0);
    materials.children = by_id.into_iter().map(|(id, m)| material_element(m, id)).collect();
    materials
}

fn geometry_elements(geometry: &Geometry) -> Result<(Element, Element), XmlExportError> {
    let mut parts = Parts::default();
    parts.universe(&geometry.root)?;
    if let Some(m) = geometry.materials.iter().find(|m| !m.composition.bound.is_empty()) {
        return unsupported(&format!("material '{}', which binds thermal tables per nuclide entry", m.name));
    }
    for m in &geometry.materials {
        parts.materials.insert(material_key(m), m.clone());
    }
    let ids = Ids::new(&parts);

    let materials = materials_element(&parts, &ids);

    // `geometry.py`: the children sorted by (tag, id).
    let mut children: Vec<(&'static str, i32, Element)> = Vec::new();
    for (cell, universe) in &parts.cells {
        children.push(("cell", id_of(&ids.cells, cell.serial), cell_element(cell, *universe, &ids)?));
    }
    for (&key, lattice) in &parts.hexes {
        let id = id_of(&ids.universes, key);
        children.push(("hex_lattice", id, hex_element(lattice, id, &ids)));
    }
    for (&key, lattice) in &parts.rects {
        let id = id_of(&ids.universes, key);
        children.push(("lattice", id, rect_element(lattice, id, &ids)));
    }
    for (&key, surface) in &parts.surfaces {
        let id = id_of(&ids.surfaces, key);
        children.push(("surface", id, surface_element(surface, id, geometry, &ids)?));
    }
    children.sort_by_key(|c| (c.0, c.1));
    let mut element = Element::new("geometry");
    element.children = children.into_iter().map(|c| c.2).collect();
    Ok((materials, element))
}

fn parameters(tag: &'static str, kind: &str, values: &[f64]) -> Element {
    let mut e = Element::new(tag);
    e.set("type", kind);
    e.push(Element::text("parameters", join(values)));
    e
}

fn independent_source(source: &IndependentSource) -> Result<Element, XmlExportError> {
    use crate::source::angle::AngleKind;
    use crate::source::energy::EnergyKind;
    let mut e = Element::new("source");
    e.set("type", "independent");
    e.set("strength", py_repr(source.strength));
    e.set("particle", "neutron");
    e.push(match space_element(&source.space) {
        Ok(space) => space,
        Err(what) => return Err(what),
    });
    // `openmc.IndependentSource` writes no angle unless one was given, and
    // isotropic is what OpenMC takes then.
    match &source.angle {
        AngleKind::Isotropic(_) => {}
        AngleKind::Monodirectional(m) => {
            let mut angle = Element::new("angle");
            angle.set("type", "monodirectional");
            angle.set("reference_uvw", join(&[m.d.u, m.d.v, m.d.w]));
            e.push(angle);
        }
        AngleKind::PolarAzimuthalDistributions(p) => {
            let (u, v) = p.frame.reference_axes();
            let mut angle = Element::new("angle");
            angle.set("type", "mu-phi");
            angle.set("reference_uvw", join(&[u.u, u.v, u.w]));
            angle.set("reference_vwu", join(&[v.u, v.v, v.w]));
            for (tag, factor) in [("mu", &p.mu), ("phi", &p.phi)] {
                angle.push(match univariate(tag, factor) {
                    Ok(child) => child,
                    Err(what) => return Err(what),
                });
            }
            e.push(angle);
        }
        // Holds `ScalarDist`s, not OpenMC's univariate classes.
        AngleKind::PolarAzimuthal(_) => return unsupported("a polar-azimuthal source angle built from ScalarDist"),
    }
    match &source.energy {
        EnergyKind::Mono(m) => e.push(parameters("energy", "discrete", &[m.e, 1.0])),
        // `IndependentSource`'s default spectrum is what OpenMC uses when
        // none is given.
        EnergyKind::Watt(w) if w.a == 0.988e6 && w.b == 2.249e-6 => {}
        EnergyKind::Watt(w) => e.push(with_parameters("energy", "watt", &[w.a, w.b])),
        EnergyKind::Distribution(d) => e.push(match univariate("energy", d) {
            Ok(energy) => energy,
            Err(what) => return Err(what),
        }),
        _ => return unsupported("this source energy distribution"),
    }
    if let Some(time) = &source.time {
        e.push(match univariate("time", time) {
            Ok(time) => time,
            Err(what) => return Err(what),
        });
    }
    Ok(e)
}

/// `<tag type=".." parameters="a b"/>`, the attribute form of `stats/univariate.py`.
fn with_parameters(tag: &'static str, kind: &str, values: &[f64]) -> Element {
    let mut e = Element::new(tag);
    e.set("type", kind);
    e.set("parameters", join(values));
    e
}

/// `Univariate.to_xml_element(tag)` (`stats/univariate.py`).
fn univariate(tag: &'static str, distribution: &Distribution) -> Result<Element, XmlExportError> {
    use crate::source::distribution::Given;
    // `_append_bias_to_xml`: a `<bias>` distribution inside the element.
    let biased = |mut e: Element, bias: Option<&Distribution>| match bias {
        None => Ok(e),
        Some(b) => match univariate("bias", b) {
            Ok(child) => {
                e.push(child);
                Ok(e)
            }
            Err(what) => Err(what),
        },
    };
    // `_append_array_bias_to_xml`.
    let weighted = |mut e: Element, bias: &[f64]| {
        if !bias.is_empty() {
            e.push(Element::text("bias", join(bias)));
        }
        Ok(e)
    };
    let pairs_of = |x: &[f64], p: &[f64]| Element::text("parameters", format!("{} {}", join(x), join(p)));
    match distribution.given() {
        Given::Uniform(a, b, bias) => biased(with_parameters(tag, "uniform", &[a, b]), bias),
        Given::Maxwell(theta, bias) => biased(with_parameters(tag, "maxwell", &[theta]), bias),
        Given::Watt(a, b, bias) => biased(with_parameters(tag, "watt", &[a, b]), bias),
        Given::PowerLaw(abn, bias) => biased(with_parameters(tag, "powerlaw", &abn), bias),
        Given::Normal(mean, std_dev, truncation, bias) => {
            // `±f64::MAX` is this crate's "no bound"; Python writes `inf`.
            let bound = |v: f64| if v.abs() == f64::MAX { v.signum() * f64::INFINITY } else { v };
            let e = match truncation {
                Some((lower, upper)) => with_parameters(tag, "normal", &[mean, std_dev, bound(lower), bound(upper)]),
                None => with_parameters(tag, "normal", &[mean, std_dev]),
            };
            biased(e, bias)
        }
        Given::Discrete { x, p, bias } => {
            let mut e = Element::new(tag);
            e.set("type", "discrete");
            e.push(pairs_of(x, p));
            weighted(e, bias)
        }
        Given::Tabular { x, p, interpolation, bias } => {
            let mut e = Element::new(tag);
            e.set("type", "tabular");
            e.set("interpolation", interpolation);
            e.push(pairs_of(x, p));
            biased(e, bias)
        }
        Given::Mixture { pairs: (probabilities, components), bias } => {
            let mut e = Element::new(tag);
            e.set("type", "mixture");
            for (p, component) in probabilities.iter().zip(components) {
                let mut pair = Element::new("pair");
                pair.set("probability", py_repr(*p));
                pair.push(match univariate("dist", component) {
                    Ok(child) => child,
                    Err(what) => return Err(what),
                });
                e.push(pair);
            }
            weighted(e, bias)
        }
    }
}

/// `Spatial.to_xml_element()`.
fn space_element(space: &crate::source::spatial::SpatialKind) -> Result<Element, XmlExportError> {
    use crate::source::spatial::SpatialKind;
    let point = |r: &[f64; 3]| parameters("space", "point", r);
    let box_of = |lo: &[f64; 3], hi: &[f64; 3]| parameters("space", "box", &[lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]);
    let distribution = match space {
        SpatialKind::Point(p) => return Ok(point(&[p.r.x, p.r.y, p.r.z])),
        SpatialKind::Box(b) => {
            let (lo, hi) = (b.lower_left, b.upper_right);
            return Ok(box_of(&[lo.x, lo.y, lo.z], &[hi.x, hi.y, hi.z]));
        }
        SpatialKind::Distribution(d) => d,
        SpatialKind::Spherical(_) => return unsupported("this source space"),
    };
    let mut e = Element::new("space");
    let factors: [(&'static str, &Distribution); 3] = match distribution {
        SpatialDistribution::Point(r) => return Ok(point(r)),
        SpatialDistribution::Box { lower_left, upper_right } => return Ok(box_of(lower_left, upper_right)),
        SpatialDistribution::Cartesian { x, y, z } => {
            e.set("type", "cartesian");
            [("x", x), ("y", y), ("z", z)]
        }
        SpatialDistribution::Cylindrical { r, phi, z, origin, z_dir, r_dir, .. } => {
            e.set("type", "cylindrical");
            // `np.allclose` against the defaults.
            let close = |a: &[f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1e-8 + 1e-5 * b.abs());
            if !close(origin, [0.0; 3]) {
                e.set("origin", join(origin));
            }
            if !close(r_dir, [1.0, 0.0, 0.0]) {
                e.set("r_dir", join(r_dir));
            }
            if !close(z_dir, [0.0, 0.0, 1.0]) {
                e.set("z_dir", join(z_dir));
            }
            [("r", r), ("phi", phi), ("z", z)]
        }
        SpatialDistribution::Spherical { r, cos_theta, phi, origin } => {
            e.set("type", "spherical");
            e.set("origin", join(origin));
            [("r", r), ("cos_theta", cos_theta), ("phi", phi)]
        }
        SpatialDistribution::PointCloud { points, strengths, bias, .. } => {
            e.set("type", "cloud");
            let coords: Vec<f64> = points.iter().flatten().copied().collect();
            e.push(Element::text("coords", join(&coords)));
            e.push(Element::text("strengths", join(strengths)));
            if !bias.is_empty() {
                e.push(Element::text("bias", join(bias)));
            }
            return Ok(e);
        }
        SpatialDistribution::Cells { .. } => return unsupported("this source space"),
    };
    for (tag, factor) in factors {
        e.push(match univariate(tag, factor) {
            Ok(child) => child,
            Err(what) => return Err(what),
        });
    }
    Ok(e)
}

fn settings_element(settings: &Settings) -> Result<Element, XmlExportError> {
    let default = Settings::eigenvalue(settings.particles, settings.batches, settings.inactive);
    if settings.tracking != TrackingMode::Hybrid {
        return unsupported("delta tracking (OpenMC has none)");
    }
    if settings.two_body_cap
        || settings.source_weighting != default.source_weighting
        || settings.k_normalisation != default.k_normalisation
        || settings.cumulative_secondary_cap
    {
        return unsupported("a setting OpenMC does not have");
    }
    let unwritten = settings.survival_biasing
        || settings.shared_secondary_bank
        || settings.max_secondaries != default.max_secondaries
        || !settings.create_fission_neutrons
        || settings.weight_windows.is_some()
        || settings.keff_trigger.is_some()
        || settings.cutoff.weight != default.cutoff.weight
        || settings.cutoff.weight_avg != default.cutoff.weight_avg
        || settings.cutoff.energy_neutron != default.cutoff.energy_neutron
        || settings.cutoff.time_neutron != default.cutoff.time_neutron
        || settings.max_lost_particles != default.max_lost_particles
        || settings.rel_max_lost_particles != default.rel_max_lost_particles;
    #[cfg(feature = "std")]
    let unwritten = unwritten || settings.resonance_scattering.is_some();
    if unwritten {
        return unsupported("this non-default setting");
    }
    let eigenvalue = settings.run_mode == RunMode::Eigenvalue;
    let mut e = Element::new("settings");
    e.push(Element::text("run_mode", if eigenvalue { "eigenvalue" } else { "fixed source" }));
    e.push(Element::text("particles", settings.particles.to_string()));
    e.push(Element::text("batches", settings.batches.to_string()));
    if eigenvalue || settings.inactive != 0 {
        e.push(Element::text("inactive", settings.inactive.to_string()));
    }
    if settings.generations_per_batch != 1 {
        e.push(Element::text("generations_per_batch", settings.generations_per_batch.to_string()));
    }
    match &settings.source {
        Source::Box(b) => {
            let mut source = Element::new("source");
            source.set("type", "independent");
            source.set("strength", "1.0");
            source.set("particle", "neutron");
            source.push(parameters(
                "space",
                "box",
                &[b.lower.x, b.lower.y, b.lower.z, b.upper.x, b.upper.y, b.upper.z],
            ));
            if settings.options.source_only_fissionable {
                let mut constraints = Element::new("constraints");
                constraints.push(Element::text("fissionable", "true"));
                source.push(constraints);
            }
            e.push(source);
        }
        Source::Independent(sources) => {
            for source in sources {
                e.push(independent_source(source)?);
            }
        }
        Source::Fixed(_) => return unsupported("a fixed source that is not an IndependentSource"),
    }
    if !settings.ptables {
        e.push(Element::text("ptables", "false"));
    }
    if settings.seed != 1 {
        e.push(Element::text("seed", settings.seed.to_string()));
    }
    #[cfg(feature = "std")]
    {
        // `_create_temperature_subelements`: one element per key, keys sorted.
        // A key left at its default is not written, as one Python never set.
        let t = &settings.temperature;
        let d = crate::data_library::TemperatureSettings::default();
        if t.default_kelvin != d.default_kelvin {
            e.push(Element::text("temperature_default", py_repr(t.default_kelvin)));
        }
        if t.multipole != d.multipole {
            e.push(Element::text("temperature_multipole", "true"));
        }
        if t.tolerance_kelvin != d.tolerance_kelvin {
            e.push(Element::text("temperature_tolerance", py_repr(t.tolerance_kelvin)));
        }
    }
    Ok(e)
}

/// The file `export_to_xml` writes for one element: the header and the
/// element.
fn document(header: &str, element: &Element) -> String {
    let mut out = String::from(header);
    element.write(&mut out, 0);
    out
}

/// Write `text` to `path`, or to `path/name` when `path` is a directory, as
/// Python's `export_to_xml` methods do.
#[cfg(feature = "std")]
fn write_xml(path: &std::path::Path, name: &str, text: String) -> Result<(), XmlExportError> {
    let path = if path.is_dir() { path.join(name) } else { path.to_path_buf() };
    match std::fs::write(path, text) {
        Ok(()) => Ok(()),
        Err(e) => unsupported(&format!("a file it cannot create: {e}")),
    }
}

/// `openmc.Materials([...])`: a collection of materials to export. A model
/// takes its materials from the geometry; this is for writing `materials.xml`
/// on its own.
#[derive(Debug, Clone, Default)]
pub struct Materials(Vec<Material>);

impl Materials {
    /// `openmc.Materials([...])`.
    #[must_use]
    pub fn new(materials: &[&Material]) -> Self {
        Materials(materials.iter().map(|m| (*m).clone()).collect())
    }

    /// The text [`Materials::export_to_xml`] writes.
    ///
    /// # Errors
    ///
    /// If a material holds something the writer does not write.
    pub fn materials_xml(&self) -> Result<String, XmlExportError> {
        let mut parts = Parts::default();
        for m in &self.0 {
            if !m.composition.bound.is_empty() {
                return unsupported(&format!("material '{}', which binds thermal tables per nuclide entry", m.name));
            }
            parts.materials.insert(material_key(m), m.clone());
        }
        let ids = Ids::new(&parts);
        Ok(document(HEADER, &materials_element(&parts, &ids)))
    }

    /// `openmc.Materials.export_to_xml(path)`.
    ///
    /// # Errors
    ///
    /// As [`Materials::materials_xml`], or if the file cannot be written.
    #[cfg(feature = "std")]
    pub fn export_to_xml(&self, path: impl AsRef<std::path::Path>) -> Result<(), XmlExportError> {
        write_xml(path.as_ref(), "materials.xml", self.materials_xml()?)
    }
}

impl Geometry {
    /// `openmc.Geometry.export_to_xml(path)`.
    ///
    /// # Errors
    ///
    /// As [`Geometry::geometry_xml`], or if the file cannot be written.
    #[cfg(feature = "std")]
    pub fn export_to_xml(&self, path: impl AsRef<std::path::Path>) -> Result<(), XmlExportError> {
        write_xml(path.as_ref(), "geometry.xml", self.geometry_xml()?)
    }

    /// `materials.xml`, as `openmc.Materials.export_to_xml` writes it for the
    /// materials of this geometry.
    ///
    /// # Errors
    ///
    /// If the geometry holds something the writer does not write.
    pub fn materials_xml(&self) -> Result<String, XmlExportError> {
        Ok(document(HEADER, &geometry_elements(self)?.0))
    }

    /// `geometry.xml`, as `openmc.Geometry.export_to_xml` writes it.
    ///
    /// # Errors
    ///
    /// If the geometry holds something the writer does not write.
    pub fn geometry_xml(&self) -> Result<String, XmlExportError> {
        Ok(document(TREE_HEADER, &geometry_elements(self)?.1))
    }
}

impl Settings {
    /// `openmc.Settings.export_to_xml(path)`.
    ///
    /// # Errors
    ///
    /// As [`Settings::settings_xml`], or if the file cannot be written.
    #[cfg(feature = "std")]
    pub fn export_to_xml(&self, path: impl AsRef<std::path::Path>) -> Result<(), XmlExportError> {
        write_xml(path.as_ref(), "settings.xml", self.settings_xml()?)
    }

    /// `settings.xml`, as `openmc.Settings.export_to_xml` writes it.
    ///
    /// # Errors
    ///
    /// If a setting is not one the writer writes.
    pub fn settings_xml(&self) -> Result<String, XmlExportError> {
        Ok(document(TREE_HEADER, &settings_element(self)?))
    }
}

// ------------------------------------------------------------------ tallies

/// `openmc.data.REACTION_NAME` for the reactions a score can name by MT; any
/// other MT is written as its number, which OpenMC reads too.
fn reaction_name(mt: i32) -> String {
    match mt {
        16 => "(n,2n)".into(),
        17 => "(n,3n)".into(),
        37 => "(n,4n)".into(),
        51..=90 => format!("(n,n{})", mt - 50),
        91 => "(n,nc)".into(),
        103 => "(n,p)".into(),
        104 => "(n,d)".into(),
        105 => "(n,t)".into(),
        106 => "(n,3He)".into(),
        107 => "(n,a)".into(),
        other => other.to_string(),
    }
}

pub(crate) fn score_name(score: ScoreType) -> Result<String, XmlExportError> {
    let name = match score {
        ScoreType::Flux => "flux",
        ScoreType::Total => "total",
        ScoreType::Fission => "fission",
        ScoreType::Absorption => "absorption",
        ScoreType::NuFission => "nu-fission",
        ScoreType::KappaFission => "kappa-fission",
        ScoreType::NGamma => "(n,gamma)",
        ScoreType::Current => "current",
        ScoreType::Events => "events",
        ScoreType::Scatter => "scatter",
        ScoreType::NuScatter => "nu-scatter",
        ScoreType::DelayedNuFission => "delayed-nu-fission",
        ScoreType::PromptNuFission => "prompt-nu-fission",
        ScoreType::InverseVelocity => "inverse-velocity",
        ScoreType::DecayRate => "decay-rate",
        ScoreType::IfpTimeNumerator => "ifp-time-numerator",
        ScoreType::IfpBetaNumerator => "ifp-beta-numerator",
        ScoreType::IfpDenominator => "ifp-denominator",
        ScoreType::FissionQPrompt => "fission-q-prompt",
        ScoreType::FissionQRecoverable => "fission-q-recoverable",
        ScoreType::Mt(mt) => return Ok(reaction_name(mt)),
        ScoreType::ScatterN => return unsupported("the elastic-only scatter score"),
    };
    Ok(name.into())
}

/// The OpenMC ids of the objects a tally filter names by lowered index.
struct FilterIds {
    lowered: Lowered,
    ids: Ids,
}

impl FilterIds {
    fn new(geometry: &Geometry) -> Result<Self, XmlExportError> {
        let mut parts = Parts::default();
        parts.universe(&geometry.root)?;
        for m in &geometry.materials {
            parts.materials.insert(material_key(m), m.clone());
        }
        Ok(FilterIds { lowered: geometry.lower(), ids: Ids::new(&parts) })
    }

    fn join(&self, indices: &[usize], keys: &[usize], ids: &BTreeMap<usize, i32>) -> Result<String, XmlExportError> {
        let mut out = Vec::with_capacity(indices.len());
        for &i in indices {
            match keys.get(i).and_then(|k| ids.get(k)) {
                Some(id) => out.push(id.to_string()),
                None => return unsupported("a filter bin that is not in the written geometry"),
            }
        }
        Ok(out.join(" "))
    }

    /// The filter's OpenMC type and the text of its `<bins>`, mesh filters
    /// aside.
    fn bins(&self, filter: &FilterKind) -> Result<(&'static str, String), XmlExportError> {
        let o = &self.lowered.origins;
        let cells = |indices: &[usize]| self.join(indices, &o.cells, &self.ids.cells);
        Ok(match filter {
            FilterKind::Cell(f) => ("cell", cells(&f.cell_indices)?),
            FilterKind::CellFrom(f) => ("cellfrom", cells(&f.cells)?),
            FilterKind::CellBorn(f) => ("cellborn", cells(&f.cells)?),
            FilterKind::Material(f) => ("material", self.join(&f.material_indices, &o.materials, &self.ids.materials)?),
            FilterKind::Universe(f) => ("universe", self.join(&f.universe_indices, &o.universes, &self.ids.universes)?),
            FilterKind::Surface(f) => {
                let keys: Vec<usize> = self.lowered.surfaces.iter().map(surface_key).collect();
                ("surface", self.join(&f.surface_indices, &keys, &self.ids.surfaces)?)
            }
            FilterKind::Energy(f) => ("energy", join(&f.bins)),
            FilterKind::EnergyOut(f) => ("energyout", join(&f.bins)),
            FilterKind::Mu(f) => ("mu", join(&f.bounds)),
            FilterKind::Polar(f) => ("polar", join(&f.edges)),
            FilterKind::Azimuthal(f) => ("azimuthal", join(&f.edges)),
            FilterKind::Time(f) => ("time", join(&f.bounds)),
            FilterKind::DelayedGroup(f) => {
                ("delayedgroup", f.groups.iter().map(|g| (g + 1).to_string()).collect::<Vec<_>>().join(" "))
            }
            _ => return unsupported("this tally filter"),
        })
    }
}

/// `<tallies>`: meshes, then filters, then tallies (`tallies.py`). Filter and
/// mesh ids are by first use, which is OpenMC's when a script makes them
/// where it first uses them.
fn tallies_element(geometry: &Geometry, tallies: &[Tally]) -> Result<Element, XmlExportError> {
    let filter_ids = FilterIds::new(geometry)?;
    let mut meshes: Vec<MeshKind> = Vec::new();
    let mut mesh_elements: Vec<Element> = Vec::new();
    let mut filters: Vec<&FilterKind> = Vec::new();
    let mut filter_elements: Vec<Element> = Vec::new();
    let mut tally_elements: Vec<Element> = Vec::new();
    for tally in tallies {
        if tally.derivative.is_some() || !tally.triggers.is_empty() {
            return unsupported("tally derivatives and triggers");
        }
        let mut used = Vec::new();
        let mut nuclides = None;
        for filter in &tally.filters {
            if let FilterKind::Nuclide(n) = filter {
                if nuclides.replace(n).is_some() {
                    return unsupported("two nuclide filters in one tally");
                }
                continue;
            }
            if let Some(i) = filters.iter().position(|&f| f == filter) {
                used.push((i + 1).to_string());
                continue;
            }
            let (kind, bins) = match filter {
                FilterKind::Mesh(f) => {
                    let id = match meshes.iter().position(|m| *m == f.mesh) {
                        Some(i) => i + 1,
                        None => {
                            let MeshKind::Regular(mesh) = &f.mesh else {
                                return unsupported("a mesh that is not regular");
                            };
                            meshes.push(f.mesh.clone());
                            let mut e = Element::new("mesh");
                            e.set("id", meshes.len().to_string());
                            let dimension: Vec<String> = mesh.dimension.iter().map(ToString::to_string).collect();
                            e.push(Element::text("dimension", dimension.join(" ")));
                            e.push(Element::text("lower_left", join(&mesh.lower_left)));
                            e.push(Element::text("upper_right", join(&mesh.upper_right)));
                            mesh_elements.push(e);
                            meshes.len()
                        }
                    };
                    ("mesh", id.to_string())
                }
                other => filter_ids.bins(other)?,
            };
            filters.push(filter);
            let mut e = Element::new("filter");
            e.set("id", filters.len().to_string());
            e.set("type", kind);
            e.push(Element::text("bins", bins));
            used.push(filters.len().to_string());
            filter_elements.push(e);
        }
        let mut e = Element::new("tally");
        e.set("id", tally.id.to_string());
        if !tally.name.is_empty() {
            e.set("name", tally.name.clone());
        }
        if nuclides.is_some_and(|n| !n.multiply_density) {
            e.set("multiply_density", "false");
        }
        if !used.is_empty() {
            e.push(Element::text("filters", used.join(" ")));
        }
        if let Some(filter) = nuclides {
            let mut names = Vec::with_capacity(filter.nuclides.len());
            for nuclide in &filter.nuclides {
                names.push(match nuclide {
                    None => "total",
                    Some(i) => match filter_ids.lowered.nuclide_names.get(*i) {
                        Some(name) => name.as_str(),
                        None => return unsupported("a tally nuclide no material holds"),
                    },
                });
            }
            e.push(Element::text("nuclides", names.join(" ")));
        }
        let mut scores = Vec::with_capacity(tally.scores.len());
        for &score in &tally.scores {
            scores.push(score_name(score)?);
        }
        e.push(Element::text("scores", scores.join(" ")));
        // The collision estimator OpenMC forces itself (IFP scores, a reaction
        // filter) is not set in a script, so Python writes nothing for it.
        let forced = tally.has_ifp_score() || tally.filters.iter().any(|f| matches!(f, FilterKind::Reaction(_)));
        match tally.estimator {
            TallyEstimator::TrackLength => {}
            TallyEstimator::Collision if forced => {}
            TallyEstimator::Collision => e.push(Element::text("estimator", "collision")),
            TallyEstimator::Analog => e.push(Element::text("estimator", "analog")),
        }
        tally_elements.push(e);
    }
    let mut element = Element::new("tallies");
    element.children = mesh_elements;
    element.children.extend(filter_elements);
    element.children.extend(tally_elements);
    Ok(element)
}

/// `model.xml`, as `openmc.Model(geometry=.., settings=..)
/// .export_to_model_xml()` writes it.
///
/// # Errors
///
/// If the model holds something the writer does not write.
pub fn model_xml(geometry: &Geometry, settings: &Settings) -> Result<String, XmlExportError> {
    model_with_tallies(geometry, settings, &[])
}

fn model_with_tallies(geometry: &Geometry, settings: &Settings, tallies: &[Tally]) -> Result<String, XmlExportError> {
    let tallies = if tallies.is_empty() { None } else { Some(tallies_element(geometry, tallies)?) };
    let (materials, geometry) = geometry_elements(geometry)?;
    let settings = settings_element(settings)?;
    let mut out = String::from(HEADER);
    out.push_str("<model>\n");
    materials.write(&mut out, 1);
    geometry.write(&mut out, 1);
    settings.write(&mut out, 1);
    match tallies {
        // OpenMC's writer leaves the settings element's trailing indent here
        // when nothing follows it.
        None => out.push_str("  </model>\n"),
        Some(tallies) => {
            tallies.write(&mut out, 1);
            out.push_str("</model>\n");
        }
    }
    Ok(out)
}

impl Model {
    /// The text [`Model::export_to_model_xml`] writes: OpenMC's `model.xml`
    /// for the geometry this model was made from and the settings it has now.
    ///
    /// # Errors
    ///
    /// For a model with no geometry as written (read from XML), one with an entropy mesh
    /// or majorants, or anything the writer does not write.
    pub fn model_xml(&self) -> Result<String, XmlExportError> {
        let Some(geometry) = &self.source_geometry else {
            return unsupported("a model made from lowered parts");
        };
        if self.entropy_mesh.is_some() || !self.majorants.is_empty() {
            return unsupported("an entropy mesh or majorants");
        }
        model_with_tallies(geometry, &self.settings, &self.tallies)
    }

    /// `openmc.Model.export_to_xml(directory)`: writes `settings.xml`,
    /// `geometry.xml`, `materials.xml` and, when the model has tallies,
    /// `tallies.xml`, creating the directory if need be. Plots, which the
    /// Python model also writes, are not part of this model.
    ///
    /// # Errors
    ///
    /// As [`Model::model_xml`], or if a file cannot be written. Every file is
    /// built before the first is written.
    #[cfg(feature = "std")]
    pub fn export_to_xml(&self, directory: impl AsRef<std::path::Path>) -> Result<(), XmlExportError> {
        // The checks `model_xml` makes: nothing is left out of a deck.
        self.model_xml()?;
        let Some(geometry) = &self.source_geometry else {
            return unsupported("a model made from lowered parts");
        };
        let mut files = alloc::vec![
            ("settings.xml", self.settings.settings_xml()?),
            ("geometry.xml", geometry.geometry_xml()?),
            ("materials.xml", geometry.materials_xml()?),
        ];
        if !self.tallies.is_empty() {
            files.push(("tallies.xml", document(TREE_HEADER, &tallies_element(geometry, &self.tallies)?)));
        }
        let directory = directory.as_ref();
        if let Err(e) = std::fs::create_dir_all(directory) {
            return unsupported(&format!("a directory it cannot create: {e}"));
        }
        for (name, text) in files {
            write_xml(&directory.join(name), name, text)?;
        }
        Ok(())
    }

    /// `openmc.Model.export_to_model_xml(path)`.
    ///
    /// # Errors
    ///
    /// As [`Model::model_xml`], or if the file cannot be written.
    #[cfg(feature = "std")]
    pub fn export_to_model_xml(&self, path: impl AsRef<std::path::Path>) -> Result<(), XmlExportError> {
        let text = self.model_xml()?;
        match std::fs::write(path, text) {
            Ok(()) => Ok(()),
            Err(e) => unsupported(&format!("a file it cannot create: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::position::Position;
    use crate::outrammc::{Cell, SourceBox, Universe, XPlane};
    use crate::physics::keff::KeffSettings;
    use uom::si::f64::Length;
    use uom::si::length::centimeter;

    /// `Halfspace.__and__` and `__or__` (`surface.py`): a half-space in front
    /// of an intersection or union joins it, so no inner brackets are written.
    #[test]
    fn a_half_space_in_front_of_a_group_joins_it() {
        let s: Vec<_> = (0..4).map(|i| XPlane(Length::new::<centimeter>(f64::from(i)))).collect();
        let and = -&s[0] & (!&s[1] & -&s[2] & !&s[3]);
        let or = -&s[0] | (!&s[1] | -&s[2] | !&s[3]);
        let void = crate::outrammc::Material::new("m");
        let universe = Universe::new(alloc::vec![Cell::new(&void, and), Cell::new(&void, or)]);
        let source = SourceBox { lower: Position::new(0.0, 0.0, 0.0), upper: Position::new(1.0, 1.0, 1.0) };
        let settings = Settings::from_keff(&KeffSettings::default(), source);
        let xml = match model_xml(&Geometry::from_universe(universe), &settings) {
            Ok(xml) => xml,
            Err(e) => panic!("{e}"),
        };
        assert!(xml.contains("region=\"-1 2 -3 4\""), "{xml}");
        assert!(xml.contains("region=\"-1 | 2 | -3 | 4\""), "{xml}");
    }
}
