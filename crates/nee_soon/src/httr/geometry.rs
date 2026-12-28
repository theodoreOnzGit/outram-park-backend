// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// This file is part of OUTRAM PARK.
//
// OUTRAM PARK is free software: you can redistribute it and/or modify it
// under the terms of the GNU Affero General Public License as published
// by the Free Software Foundation, version 3 of the License only.
//
// OUTRAM PARK is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License along
// with OUTRAM PARK.  If not, see <https://www.gnu.org/licenses/>.

//! # The HTTR start-up core as CSG
//!
//! [`assemble_httr`] builds the fully-loaded 30-column core of R1 (see
//! [`super::spec`]) from the inside out:
//!
//! | level | what | how |
//! |---|---|---|
//! | TRISO | kernel, four coatings, overcoat; matrix beyond | spheres, one universe per enrichment |
//! | compact | 0.5-1.3 cm annulus, 54.6 cm | a `RectLattice` 27 x 27 x 546 (+ 1 matrix layer above and below), **delta-tracked** |
//! | fuel rod | helium hole, compacts, gap, IG-110 sleeve, coolant annulus | cylinders and planes |
//! | block | 33- or 31-hole pin lattice, BP pins, graphite | a 4-ring `HexLattice` (flats perpendicular to x), one per block kind and column rotation |
//! | column | 9 blocks of 58 cm, or a control / instrumentation / reflector column | hexagonal prism (apothem 18 cm) in a 18.1 cm tile; helium gap |
//! | core | 61 columns | a 5-ring `HexLattice` (flats perpendicular to y), pitch 36.2 cm, PGX outside |
//! | model | PGX cylinder r 212.5 cm, `|z|` < 261 cm | vacuum beyond |
//!
//! **Rotation.** The CSG supports translations only, so each column
//! rotation of R1's deck (`*trcl`, R1 Fig. 3.16) is built as its own
//! universe: the pin lattice's tiles are filled by looking up each tile's
//! position rotated back into the unrotated block, and a control column's
//! holes are placed at their rotated angles. The TRISO lattice inside each
//! compact is not rotated: it stands in for a random distribution (R1
//! §3.1.1), and rotating its square pattern by 60° would change nothing
//! physical.
//!
//! **Delta tracking.** Only the compact annulus is delta-tracked, against
//! majorant 0 of the caller's table: the region that holds 181 818 particles
//! per rod. Everything else is surface-tracked, so the majorant covers
//! only the compact's materials (`materials::mat::COMPACT`), as HTR-10's
//! covers only its bed.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use petir::mathf::RealMath;
use core::f64::consts::PI;

use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::lattice::HexOrientation;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::outrammc::{self as openmc, cm, cm_exact, BoundaryType};
use uom::si::f64::ThermodynamicTemperature;
use uom::si::thermodynamic_temperature::kelvin;

use super::materials::mat;
use super::spec::{
    self, core_map, fuel_block_slot, BpLoading, ColumnRole, FuelLayer, FuelZone, PinSlot,
    RodBank, RodPositions,
};

/// Index of the compact's majorant in the transport driver's table.
pub const COMPACT_MAJORANT: usize = 0;

/// What [`assemble_httr`] returns.
#[derive(Debug, Clone)]
pub struct AssembledHttr {
    /// The model.
    pub geometry: Geometry,
    /// The rod positions it was built with.
    pub rods: RodPositions,
    /// TRISO particles per fuel rod as built (counted from the lattice).
    pub particles_per_rod: usize,
    /// Fuel rods in the core as built.
    pub fuel_rods: usize,
}

/// The TRISO-region tracking method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompactTracking {
    /// Delta tracking inside the compact annulus (default).
    #[default]
    Delta,
    /// ABLATION: surface tracking everywhere.
    Surface,
}

const T: f64 = 300.0;

/// The model's materials by name only, in [`mat`] order: the compositions
/// reach the transport through [`super::materials::httr_material_set`].
type Materials = Vec<openmc::Material>;

fn cell(m: &openmc::Material, region: openmc::Region) -> openmc::Cell {
    openmc::Cell::new(m, region).temperature(ThermodynamicTemperature::new::<kelvin>(T))
}

/// Material `m` everywhere: two cells, either side of `s` (kept as two so
/// that a history meets the same surfaces as before).
fn uniform(s: &openmc::Surface, m: &openmc::Material) -> openmc::Universe {
    openmc::Universe::new(vec![cell(m, -s), cell(m, !s)])
}

/// A `z` cylinder of radius `r` centred on `(x0, y0)`.
fn z_cylinder(x0: f64, y0: f64, r: f64) -> openmc::Surface {
    openmc::ZCylinderAt(cm_exact(x0), cm_exact(y0), cm_exact(r))
}

fn z_plane(z0: f64) -> openmc::Surface {
    openmc::ZPlane(cm_exact(z0))
}

/// Inside cylinder `c` and between planes `lo` and `hi`.
fn can(c: &openmc::Surface, lo: &openmc::Surface, hi: &openmc::Surface) -> openmc::Region {
    -c & !lo & -hi
}

/// The inside of a hexagonal prism: all six of `h`.
fn hex_in(h: &[openmc::Surface]) -> openmc::Region {
    h[1..].iter().fold(-&h[0], |r, s| r & -s)
}

/// The six planes of a hexagonal prism of apothem `a` with flats
/// perpendicular to y (outward normals at 30, 90, ..., 330 degrees).
fn hexagon(a: f64) -> Vec<openmc::Surface> {
    (0..6)
        .map(|k| {
            let phi = (30.0 + 60.0 * k as f64) * PI / 180.0;
            openmc::Plane(phi.r_cos(), phi.r_sin(), 0.0, cm_exact(a))
        })
        .collect()
}

/// Tile centres of a hex lattice of `n_rings` rings in OpenMC's order: the
/// outermost ring first, each ring clockwise from the corner at `start`
/// degrees (90 for `orientation = 'y'`, 0 for `'x'`).
fn ring_centres(n_rings: usize, pitch: f64, start: f64) -> Vec<Vec<(f64, f64)>> {
    (0..n_rings)
        .rev()
        .map(|n| {
            if n == 0 {
                return vec![(0.0, 0.0)];
            }
            let corner = |side: usize| {
                let a = (start - 60.0 * side as f64) * PI / 180.0;
                (n as f64 * pitch * a.r_cos(), n as f64 * pitch * a.r_sin())
            };
            (0..6 * n)
                .map(|i| {
                    let (a, b) = (corner(i / n), corner(i / n + 1));
                    let f = (i % n) as f64 / n as f64;
                    (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)
                })
                .collect()
        })
        .collect()
}

/// Pin universes shared by every block.
struct Pins {
    fuel: Vec<openmc::Universe>,
    bp: Vec<openmc::Universe>,
    empty_bp: openmc::Universe,
    graphite: openmc::Universe,
    channel: openmc::Universe,
}

/// Build the HTTR fully-loaded core with its rods at `rods`.
///
/// # Panics
/// If the built TRISO lattice does not hold [`spec::TRISO_PER_LAYER`]
/// particles per layer, or the core map is not 61 columns (both checked
/// against the spec, as the HTR-10 model checks its own counts, gh:#316).
#[must_use]
pub fn assemble_httr(rods: RodPositions, tracking: CompactTracking) -> AssembledHttr {
    // Placeholders: only the index of each material matters here.
    let materials: Materials = (0..mat::COUNT).map(|m| openmc::Material::new(&format!("httr {m}"))).collect();
    let built = build(rods, tracking, &materials, &FULL_CORE);
    AssembledHttr {
        geometry: built.geometry.lower().geometry,
        rods,
        particles_per_rod: built.particles_per_rod,
        fuel_rods: built.fuel_rods,
    }
}

/// The core as `openmc.Geometry`, its cells filled with `materials` (the
/// [`mat`] order, [`super::materials::httr_openmc_material_set`]), lowering to
/// the [`super::materials::nuc`] slots.
#[must_use]
pub fn httr_openmc_geometry(rods: RodPositions, tracking: CompactTracking, materials: &[openmc::Material]) -> openmc::Geometry {
    use super::materials::{nuc, ABSORBER_GRAPHITE_SHARE};
    build(rods, tracking, materials, &FULL_CORE)
        .geometry
        .nuclide_slots(&super::materials::SLOTS)
        .slot_fraction(nuc::C12_ABSORBER, ABSORBER_GRAPHITE_SHARE)
        .slot_fraction(nuc::C13_ABSORBER, ABSORBER_GRAPHITE_SHARE)
}

/// [`build`]'s result.
struct Built {
    geometry: openmc::Geometry,
    particles_per_rod: usize,
    fuel_rods: usize,
}

/// The pin universes of every block, and the TRISO particles per layer.
fn pins_of(tracking: CompactTracking, materials: &[openmc::Material]) -> (Pins, usize) {
    let m = |i: usize| &materials[i];
    // --- TRISO particle (R1 Fig. 3.1).
    let sph: Vec<openmc::Surface> = spec::TRISO_RADII_CM.iter().map(|&r| openmc::Sphere(cm_exact(r))).collect();
    let coat = [mat::BUFFER, mat::IPYC, mat::SIC, mat::OPYC, mat::OVERCOAT];
    let matrix_u = uniform(&sph[5], m(mat::MATRIX));
    let particle_u: Vec<openmc::Universe> = (0..12)
        .map(|e| {
            let mut cells = vec![cell(m(mat::KERNEL0 + e), -&sph[0])];
            for (k, &layer) in coat.iter().enumerate() {
                cells.push(cell(m(layer), !&sph[k] & -&sph[k + 1]));
            }
            cells.push(cell(m(mat::MATRIX), !&sph[5]));
            openmc::Universe::new(cells)
        })
        .collect();

    // --- The compact's TRISO lattice: the deck's layer pattern, 546 layers,
    // plus one layer of matrix above and below so the lattice covers the
    // annulus it fills with a margin (an uncovered sliver gives negative
    // distances, as HTR-10 found).
    let [px, py, pz] = spec::TRISO_PITCH_CM;
    let nz = spec::TRISO_LAYERS + 2;
    let layer: Vec<Vec<bool>> = spec::TRISO_LAYER.iter().map(|row| row.bytes().map(|c| c == b'o').collect()).collect();
    let per_layer = layer.iter().flatten().filter(|&&p| p).count();
    assert_eq!(per_layer, spec::TRISO_PER_LAYER, "the deck's layer pattern");
    let lower_left = [-13.5 * px, -13.5 * py, -spec::COMPACT_HALF_HEIGHT - pz];
    let triso_lattice: Vec<openmc::RectLattice> = particle_u
        .iter()
        .map(|particle| {
            // z increasing, each plane top row (highest y) first.
            let planes: Vec<Vec<Vec<openmc::Universe>>> = (0..nz)
                .map(|k| {
                    let inner = k > 0 && k < nz - 1;
                    layer
                        .iter()
                        .rev()
                        .map(|row| row.iter().map(|&p| if p && inner { particle.clone() } else { matrix_u.clone() }).collect())
                        .collect()
                })
                .collect();
            openmc::RectLattice::from_cm(lower_left, [px, py, pz], planes).outer(&matrix_u)
        })
        .collect();

    // --- Fuel rod (R1 Fig. 3.3; deck cells 185-309).
    let c_hole = z_cylinder(0.0, 0.0, spec::COMPACT_INNER_R);
    let c_comp = z_cylinder(0.0, 0.0, spec::COMPACT_OUTER_R);
    let c_slv_in = z_cylinder(0.0, 0.0, spec::SLEEVE_INNER_R);
    let c_slv_out = z_cylinder(0.0, 0.0, spec::SLEEVE_OUTER_R);
    let c_chan = z_cylinder(0.0, 0.0, spec::FUEL_HOLE_R);
    let zc = (z_plane(-spec::COMPACT_HALF_HEIGHT), z_plane(spec::COMPACT_HALF_HEIGHT));
    let zs_in = (z_plane(-spec::SLEEVE_INNER_HALF_HEIGHT), z_plane(spec::SLEEVE_INNER_HALF_HEIGHT));
    let zs_out = (z_plane(-spec::SLEEVE_HALF_HEIGHT), z_plane(spec::SLEEVE_HALF_HEIGHT));
    let fuel_pin: Vec<openmc::Universe> = triso_lattice
        .iter()
        .map(|lattice| {
            let mut compact = openmc::Cell::new(lattice, !&c_hole & can(&c_comp, &zc.0, &zc.1));
            if tracking == CompactTracking::Delta {
                compact = compact.delta_tracked(COMPACT_MAJORANT);
            }
            let hole = cell(m(mat::HELIUM), can(&c_hole, &zc.0, &zc.1));
            let gap = cell(m(mat::HELIUM), can(&c_slv_in, &zs_in.0, &zs_in.1) & !can(&c_comp, &zc.0, &zc.1));
            let sleeve = cell(m(mat::SLEEVE), can(&c_slv_out, &zs_out.0, &zs_out.1) & !can(&c_slv_in, &zs_in.0, &zs_in.1));
            let coolant = cell(m(mat::HELIUM), -&c_chan & !can(&c_slv_out, &zs_out.0, &zs_out.1));
            let block = cell(m(mat::BLOCK), !&c_chan);
            openmc::Universe::new(vec![compact, hole, gap, sleeve, coolant, block])
        })
        .collect();

    // --- Burnable-poison pins (R1 Figs. 3.4-3.5; deck cells 351-362).
    let c_bp = z_cylinder(0.0, 0.0, spec::BP_R);
    let c_bph = z_cylinder(0.0, 0.0, spec::BP_HOLE_R);
    let zb: Vec<openmc::Surface> = spec::BP_Z.iter().map(|&z| z_plane(z)).collect();
    let bp_hole = || can(&c_bph, &zb[0], &zb[3]);
    let bp: Vec<openmc::Universe> = [mat::BP_2_0, mat::BP_2_5]
        .into_iter()
        .map(|poison| {
            openmc::Universe::new(vec![
                cell(m(poison), can(&c_bp, &zb[0], &zb[1])),
                cell(m(mat::DISKS), can(&c_bp, &zb[1], &zb[2])),
                cell(m(poison), can(&c_bp, &zb[2], &zb[3])),
                cell(m(mat::HELIUM), !&c_bp & bp_hole()),
                cell(m(mat::BLOCK), !bp_hole()),
            ])
        })
        .collect();
    let empty_bp = openmc::Universe::new(vec![cell(m(mat::HELIUM), bp_hole()), cell(m(mat::BLOCK), !bp_hole())]);
    let graphite = uniform(&c_bph, m(mat::BLOCK));
    let c_rch = z_cylinder(0.0, 0.0, spec::REFLECTOR_CHANNEL_R);
    let channel = openmc::Universe::new(vec![cell(m(mat::HELIUM), -&c_rch), cell(m(mat::BLOCK), !&c_rch)]);
    (Pins { fuel: fuel_pin, bp, empty_bp, graphite, channel }, per_layer)
}

/// The core, or its inner `extent.core_rings` rings of columns inside a
/// vacuum cylinder of radius `extent.radius`.
struct Extent {
    core_rings: usize,
    radius: f64,
}

const FULL_CORE: Extent = Extent { core_rings: 5, radius: spec::PERMANENT_REFLECTOR_R };

fn build(rods: RodPositions, tracking: CompactTracking, materials: &[openmc::Material], extent: &Extent) -> Built {
    let m = |i: usize| &materials[i];
    let vac = BoundaryType::Vacuum;

    // --- Root boundary: these three surfaces carry the vacuum condition
    // and are reused wherever the core's top and bottom are needed.
    let pr = z_cylinder(0.0, 0.0, extent.radius).boundary_type(vac);
    let z_bot = z_plane(-spec::CORE_HALF_HEIGHT).boundary_type(vac);
    let z_top = z_plane(spec::CORE_HALF_HEIGHT).boundary_type(vac);

    let (pins, per_layer) = pins_of(tracking, materials);

    // --- Column-level surfaces, shared by every column (tile-local frame).
    let hex = hexagon(spec::BLOCK_APOTHEM);
    let mut z_layer = vec![z_bot.clone()];
    for l in 1..spec::LAYERS_PER_COLUMN {
        z_layer.push(z_plane(-spec::CORE_HALF_HEIGHT + spec::BLOCK_HEIGHT * f64::from(l)));
    }
    z_layer.push(z_top.clone());

    // Block pin lattices, built once per (kind, rotation).
    let mut block_lattices: Vec<((BlockKind, i32), openmc::HexLattice)> = Vec::new();
    let mut block_lattice = |kind: BlockKind, rot: f64| -> openmc::HexLattice {
        let key = (kind, rot.round() as i32);
        if let Some((_, l)) = block_lattices.iter().find(|(k, _)| *k == key) {
            return l.clone();
        }
        let l = build_block_lattice(kind, rot, &pins);
        block_lattices.push((key, l.clone()));
        l
    };

    // Control-rod holes: six possible centres at 60-degree steps.
    let hole_cyl: Vec<openmc::Surface> = (0..6)
        .map(|k| {
            let a = f64::from(k) * 60.0 * PI / 180.0;
            z_cylinder(spec::CR_HOLE_OFFSET * a.r_cos(), spec::CR_HOLE_OFFSET * a.r_sin(), spec::CR_HOLE_R)
        })
        .collect();
    let z_hole = z_plane(spec::CR_HOLE_BOTTOM_Z);
    let hole_at = |deg: f64| -> (usize, f64, f64) {
        let k = ((deg.rem_euclid(360.0) / 60.0).round() as usize) % 6;
        let a = k as f64 * 60.0 * PI / 180.0;
        (k, spec::CR_HOLE_OFFSET * a.r_cos(), spec::CR_HOLE_OFFSET * a.r_sin())
    };
    let rod_u = build_rod(materials);
    // Graphite of a holed column: inside the hexagon, outside each hole.
    let graphite_with_holes = |holes: &[usize]| {
        let region = holes.iter().fold(hex_in(&hex), |r, &k| r & !(-&hole_cyl[k] & !&z_hole));
        cell(m(mat::BLOCK), region)
    };

    // --- Columns.
    let pgx_u = uniform(&pr, m(mat::PGX));
    let mut column_universes: Vec<(openmc::Universe, i32, i32)> = Vec::new();
    let mut fuel_rods = 0usize;
    let map = core_map();
    assert_eq!(map.len(), 61, "the HTTR core has 61 columns");
    for col in &map {
        let rot = col.rotation_deg;
        let mut cells = Vec::new();
        match col.role {
            ColumnRole::Fuel(zone) => {
                for (layer, k) in (-4..=4).enumerate() {
                    let kind = match FuelLayer::at(k) {
                        Some(layer) => BlockKind::Fuel {
                            e: zone.enrichment_index(layer),
                            bp: layer.bp(),
                            holes_31: zone.has_31_holes(),
                        },
                        // The deck's reflector blocks: 33 holes at the bottom
                        // of every column; 31 at the top of zones 3-4 (deck
                        // cells 503-504; R1 §3.1.2.9's text says 31 top and
                        // bottom for zones 3-4 -- the deck is followed).
                        None => BlockKind::Reflector { holes_31: k > 0 && zone.has_31_holes() },
                    };
                    if let BlockKind::Fuel { holes_31, .. } = kind {
                        fuel_rods += if holes_31 { 31 } else { 33 };
                    }
                    let lattice = block_lattice(kind, rot);
                    let region = hex_in(&hex) & !&z_layer[layer] & -&z_layer[layer + 1];
                    let z = spec::BLOCK_HEIGHT * f64::from(k);
                    cells.push(openmc::Cell::new(&lattice, region).translation_at(Position::new(0.0, 0.0, z)));
                }
            }
            ColumnRole::Control(bank) => {
                let zb = spec::FUEL_BOTTOM_Z + rods.of(bank);
                let mut holes = Vec::new();
                for (h, &a) in spec::CR_HOLE_ANGLES_DEG.iter().enumerate() {
                    let (k, x, y) = hole_at(a + rot);
                    let region = -&hole_cyl[k] & !&z_hole;
                    holes.push(k);
                    cells.push(if h < 2 {
                        openmc::Cell::new(&rod_u, region).translation_at(Position::new(x, y, zb))
                    } else {
                        cell(m(mat::HELIUM), region)
                    });
                }
                cells.push(graphite_with_holes(&holes));
            }
            ColumnRole::Instrumentation => {
                let mut holes = Vec::new();
                for &a in &spec::CR_HOLE_ANGLES_DEG {
                    let (k, _, _) = hole_at(a + rot);
                    holes.push(k);
                    cells.push(cell(m(mat::HELIUM), -&hole_cyl[k] & !&z_hole));
                }
                cells.push(graphite_with_holes(&holes));
            }
            ColumnRole::Reflector => cells.push(cell(m(mat::BLOCK), hex_in(&hex))),
        }
        cells.push(cell(m(mat::HELIUM), !hex_in(&hex)));
        column_universes.push((openmc::Universe::new(cells), col.i, col.j));
    }

    // --- Core lattice: tiles filled by position (deck core map, cell 701).
    let rings: Vec<Vec<openmc::Universe>> = ring_centres(extent.core_rings, spec::COLUMN_PITCH, 90.0)
        .iter()
        .map(|ring| {
            ring.iter()
                .map(|&(x, y)| {
                    let (i, j) = column_index(x, y);
                    column_universes
                        .iter()
                        .find(|&&(_, ci, cj)| (ci, cj) == (i, j))
                        .map(|(u, _, _)| u.clone())
                        .unwrap_or_else(|| panic!("no column at deck index ({i}, {j})"))
                })
                .collect()
        })
        .collect();
    let n = extent.core_rings;
    assert_eq!(rings.iter().map(Vec::len).sum::<usize>(), 3 * n * (n - 1) + 1, "every tile of the core lattice is a column");
    let core = openmc::HexLattice::new([cm(0.0); 2], cm(spec::COLUMN_PITCH), rings).outer(&pgx_u);

    // --- Root: the core lattice inside the permanent-reflector cylinder.
    let root = openmc::Cell::new(&core, can(&pr, &z_bot, &z_top));

    let all: Vec<&openmc::Material> = materials.iter().collect();
    Built {
        geometry: openmc::Geometry::new(vec![root]).materials(&all),
        particles_per_rod: per_layer * spec::TRISO_LAYERS,
        fuel_rods,
    }
}

// --- The rungs of the code-to-code ladder against OpenMC (gh:#2234): pieces of
// the core, surface tracked, filled with `materials` by name.

/// One fuel pin of the innermost zone's first layer in a reflecting box of the
/// pin pitch, the height of its sleeve.
#[must_use]
pub fn httr_pin_rung(materials: &[openmc::Material]) -> openmc::Geometry {
    let (pins, _) = pins_of(CompactTracking::Surface, materials);
    let half = spec::PIN_PITCH / 2.0;
    let wall = |s: openmc::Surface| s.boundary_type(BoundaryType::Reflective);
    let x = (wall(openmc::XPlane(cm_exact(-half))), wall(openmc::XPlane(cm_exact(half))));
    let y = (wall(openmc::YPlane(cm_exact(-half))), wall(openmc::YPlane(cm_exact(half))));
    let z = (wall(z_plane(-spec::SLEEVE_HALF_HEIGHT)), wall(z_plane(spec::SLEEVE_HALF_HEIGHT)));
    let region = !&x.0 & -&x.1 & !&y.0 & -&y.1 & !&z.0 & -&z.1;
    openmc::Geometry::new(vec![openmc::Cell::new(&pins.fuel[FuelZone::Z1.enrichment_index(first_layer())], region)])
}

/// One fuel block of the innermost zone's first layer in a reflecting
/// hexagonal prism.
#[must_use]
pub fn httr_block_rung(materials: &[openmc::Material]) -> openmc::Geometry {
    let (pins, _) = pins_of(CompactTracking::Surface, materials);
    let layer = first_layer();
    let kind = BlockKind::Fuel { e: FuelZone::Z1.enrichment_index(layer), bp: layer.bp(), holes_31: FuelZone::Z1.has_31_holes() };
    let lattice = build_block_lattice(kind, 0.0, &pins);
    let hex: Vec<openmc::Surface> = hexagon(spec::BLOCK_APOTHEM).into_iter().map(|s| s.boundary_type(BoundaryType::Reflective)).collect();
    let half = spec::BLOCK_HEIGHT / 2.0;
    let lo = z_plane(-half).boundary_type(BoundaryType::Reflective);
    let hi = z_plane(half).boundary_type(BoundaryType::Reflective);
    openmc::Geometry::new(vec![openmc::Cell::new(&lattice, hex_in(&hex) & !&lo & -&hi)])
}

/// The central control column and its six fuel columns, full height, inside a
/// vacuum cylinder of radius 1.5 column pitches.
#[must_use]
pub fn httr_cluster_rung(rods: RodPositions, materials: &[openmc::Material]) -> openmc::Geometry {
    let extent = Extent { core_rings: 2, radius: 1.5 * spec::COLUMN_PITCH };
    build(rods, CompactTracking::Surface, materials, &extent).geometry
}

/// The lowest fuel layer of a column.
fn first_layer() -> FuelLayer {
    match (-4..=4).find_map(FuelLayer::at) {
        Some(layer) => layer,
        None => panic!("a column holds fuel layers"),
    }
}

/// Block-lattice index `(i, j)` (the deck's `lat=2`, `a1 = (5.15, 0)`,
/// `a2 = 5.15 (cos 60, sin 60)`) of the point `(x, y)`, rounded.
fn pin_index(x: f64, y: f64) -> (i32, i32) {
    let p = spec::PIN_PITCH;
    let j = y / (p * 3.0_f64.sqrt() / 2.0);
    let i = (x - j * p / 2.0) / p;
    (i.round() as i32, j.round() as i32)
}

/// `(x, y)` rotated by `deg` degrees.
fn rotate(x: f64, y: f64, deg: f64) -> (f64, f64) {
    let (s, c) = (deg * PI / 180.0).r_sin_cos();
    (c * x - s * y, s * x + c * y)
}

/// A block's pin-lattice contents, by kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum BlockKind {
    /// A fuel block of enrichment index `e` and BP loading `bp`.
    Fuel { e: usize, bp: BpLoading, holes_31: bool },
    /// A reflector block with coolant channels at the fuel positions.
    Reflector { holes_31: bool },
}

/// The deck core-lattice index `(i, j)` (`a1 = (0, 36.2)`,
/// `a2 = 36.2 (cos 150, sin 150)`) of the point `(x, y)`, rounded.
fn column_index(x: f64, y: f64) -> (i32, i32) {
    let p = spec::COLUMN_PITCH;
    let j = x / (p * (150.0 * PI / 180.0).r_cos());
    let i = (y - j * p * (150.0 * PI / 180.0).r_sin()) / p;
    (i.round() as i32, j.round() as i32)
}

/// A block's pin lattice for `kind`, rotated by `rot` degrees.
fn build_block_lattice(kind: BlockKind, rot: f64, pins: &Pins) -> openmc::HexLattice {
    let rings = ring_centres(4, spec::PIN_PITCH, 0.0)
        .iter()
        .map(|ring| {
            ring.iter()
                .map(|&(x, y)| {
                    let (x0, y0) = rotate(x, y, -rot);
                    let (i, j) = pin_index(x0, y0);
                    let holes_31 = match kind {
                        BlockKind::Fuel { holes_31, .. } | BlockKind::Reflector { holes_31 } => holes_31,
                    };
                    let slot = fuel_block_slot(i, j, holes_31).expect("a 4-ring lattice is within 3 rings");
                    match (kind, slot) {
                        (_, PinSlot::Graphite) => &pins.graphite,
                        (BlockKind::Fuel { e, .. }, PinSlot::Fuel) => &pins.fuel[e],
                        (BlockKind::Fuel { bp, .. }, PinSlot::Bp) => match bp {
                            BpLoading::Two => &pins.bp[0],
                            BpLoading::TwoAndHalf => &pins.bp[1],
                        },
                        (BlockKind::Fuel { .. }, PinSlot::EmptyBp) => &pins.empty_bp,
                        // Reflector blocks: channels at the fuel positions only;
                        // the BP positions are solid (deck cells 485-486).
                        (BlockKind::Reflector { .. }, PinSlot::Fuel) => &pins.channel,
                        (BlockKind::Reflector { .. }, PinSlot::Bp | PinSlot::EmptyBp) => &pins.graphite,
                    }
                    .clone()
                })
                .collect()
        })
        .collect();
    openmc::HexLattice::new([cm(0.0); 2], cm(spec::PIN_PITCH), rings)
        .orientation(HexOrientation::X)
        .outer(&pins.graphite)
}

/// A control rod in its own frame: axis on the origin, bottom at `z = 0`,
/// ten 31 cm sections (R1 Figs. 3.7-3.8; deck cells 601-609). Outside the
/// rod is helium (the rest of its hole).
fn build_rod(materials: &[openmc::Material]) -> openmc::Universe {
    let m = |i: usize| &materials[i];
    let c: Vec<openmc::Surface> = [
        spec::ROD_SPINE_R,
        spec::ROD_INNER_CLAD_IN_R,
        spec::ROD_ABSORBER_IN_R,
        spec::ROD_ABSORBER_OUT_R,
        spec::ROD_OUTER_R,
    ]
    .iter()
    .map(|&r| z_cylinder(0.0, 0.0, r))
    .collect();
    // Radial materials of a section body, inside out.
    let body = [mat::ALLOY_800H, mat::HELIUM, mat::ALLOY_800H, mat::ABSORBER, mat::ALLOY_800H];
    let mut cells = Vec::new();
    let bottom = z_plane(0.0);
    let mut top = bottom.clone();
    for s in 0..spec::ROD_SECTIONS {
        let z0 = spec::ROD_SECTION * s as f64;
        let lo = top;
        let p1 = z_plane(z0 + spec::ROD_END_PLATE);
        let p2 = z_plane(z0 + spec::ROD_SECTION - spec::ROD_END_PLATE);
        top = z_plane(z0 + spec::ROD_SECTION);
        cells.push(cell(m(mat::ALLOY_800H), can(&c[4], &lo, &p1)));
        cells.push(cell(m(mat::ALLOY_800H), can(&c[4], &p2, &top)));
        for (k, &material) in body.iter().enumerate() {
            let ring = if k == 0 { can(&c[0], &p1, &p2) } else { !&c[k - 1] & can(&c[k], &p1, &p2) };
            cells.push(cell(m(material), ring));
        }
    }
    cells.push(cell(m(mat::HELIUM), !can(&c[4], &bottom, &top)));
    openmc::Universe::new(cells)
}

/// Every fuel zone, for iteration in tests and reports.
pub const ZONES: [FuelZone; 4] = [FuelZone::Z1, FuelZone::Z2, FuelZone::Z3, FuelZone::Z4];

/// Every rod bank.
pub const BANKS: [RodBank; 4] = [RodBank::C, RodBank::R1, RodBank::R2, RodBank::R3];
