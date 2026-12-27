// SPDX-License-Identifier: AGPL-3.0-only

//! **The stacked Şeker bed as `openmc` universes and a `HexLattice`.**
//!
//! Which balls are kept (whole inside the hopper) and which are fuel is the
//! bed rule of `outrammc::assembly` (`BedLayout`, Şeker & Çolak p.267); this
//! module only turns that answer into cells, universes and lattices, as an
//! OpenMC Python script would. Cell, surface and material order follow the
//! assembly builder's, so the two give the same bits.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use uom::si::f64::{Length, ThermodynamicTemperature};
use uom::si::length::centimeter;
use uom::si::thermodynamic_temperature::kelvin;

use super::layer::{self, height_cm, own_sites, pitch_cm, site_centre, FUEL_ZONE_R_CM, OFFSET, PARTICLES_PER_PEBBLE};
use super::{ReflectorMaterials, BALL_DIAMETER_CM, FUEL_BALL_FRACTION};
use crate::geometry::position::Position;
use crate::geometry::triso_particle::TrisoRadii;
use crate::model::bed::{hex_ring, BedLayout, PieceGeom};
use crate::model::lattice::Lattice as AssemblyLattice;
use crate::model::prelude::{
    BedCensus, Cube, Cuboid, HexPrism, Hopper, Material as Recipe, ModelError, Moderator, Sphere,
};
use crate::model::masses::AtomicMasses;
use crate::pyapi::{
    cm_exact, BoundaryType, Cell, Geometry, HexLattice, Material, RectLattice, Region, SphereAt, Surface,
    Universe, ZCone, ZCylinder, ZPlane,
};

/// The bed's nine materials, in the order the model indexes them.
#[derive(Debug, Clone)]
pub struct BedMaterials {
    /// UO2 kernel.
    pub uo2: Material,
    /// Porous buffer carbon.
    pub buffer: Material,
    /// Pyrolytic carbon.
    pub pyc: Material,
    /// Silicon carbide.
    pub sic: Material,
    /// Matrix graphite.
    pub matrix: Material,
    /// Shell graphite, also the moderator ball.
    pub shell: Material,
    /// Helium.
    pub helium: Material,
    /// Reflector graphite.
    pub graphite: Material,
    /// Boronated carbon brick.
    pub brick: Material,
    /// The temperature every cell of the bed is set to.
    pub temperature: ThermodynamicTemperature,
}

impl BedMaterials {
    /// The recipes ([`layer::materials`], [`super::reflector_materials`])
    /// worked out to atom densities with `masses`, at `t_k`, each naming its
    /// `c_Graphite_30p` or SiC thermal tables.
    ///
    /// # Errors
    ///
    /// A recipe `masses` cannot resolve.
    pub fn from_recipes(
        m: &layer::Materials,
        r: &ReflectorMaterials,
        masses: &AtomicMasses,
        t_k: f64,
    ) -> Result<Self, ModelError> {
        let t = ThermodynamicTemperature::new::<kelvin>(t_k);
        let make = |recipe: &Recipe| -> Result<Material, ModelError> {
            let resolved = match recipe.resolve(masses) {
                Ok(resolved) => resolved,
                Err(e) => return Err(ModelError::BadValue(alloc::format!("{e}"))),
            };
            let tables: &[&str] = match resolved.moderator {
                Some(Moderator::Graphite(_)) => &["c_Graphite_30p"],
                Some(Moderator::SiliconCarbide) => &["c_Si_in_SiC", "c_C_in_SiC"],
                Some(_) | None => &[],
            };
            let material = resolved.to_outrammc().0;
            Ok(tables.iter().fold(material, |material, table| material.add_s_alpha_beta(table)))
        };
        Ok(Self {
            uo2: make(&m.uo2)?,
            buffer: make(&m.buffer)?,
            pyc: make(&m.pyc)?,
            sic: make(&m.sic)?,
            matrix: make(&m.matrix)?,
            shell: make(&m.shell)?,
            helium: make(&m.helium)?,
            graphite: make(&r.graphite)?,
            brick: make(&r.brick)?,
            temperature: t,
        })
    }

    /// A cell of `material` at the bed's temperature.
    fn cell(&self, material: &Material, region: impl Into<Region>) -> Cell {
        Cell::new(material, region.into()).temperature(self.temperature)
    }

    fn all(&self) -> [&Material; 9] {
        [&self.uo2, &self.buffer, &self.pyc, &self.sic, &self.matrix, &self.shell, &self.helium, &self.graphite, &self.brick]
    }
}

/// The bed: its geometry, what it holds, and where a fission source starts.
#[derive(Debug, Clone)]
pub struct SekerBed {
    /// `openmc.Geometry`, materials attached.
    pub geometry: Geometry,
    /// Balls kept, rejected, fuel and moderator.
    pub census: BedCensus,
    /// Lower corner of the box holding the heavy metal \[cm\].
    pub source_lower: [f64; 3],
    /// Upper corner \[cm\].
    pub source_upper: [f64; 3],
}

fn centimetres(x: f64) -> Length {
    Length::new::<centimeter>(x)
}

fn sphere_at(c: [f64; 3], r: f64) -> Surface {
    SphereAt([cm_exact(c[0]), cm_exact(c[1]), cm_exact(c[2])], cm_exact(r))
}

/// A fuel ball at the origin: the TRISO particles, whole ones only, in a
/// cubic lattice over the fuel zone, inside the shell. `zone` makes the fuel
/// zone's universe, and so chooses how it is tracked: [`Universe::dh`] (delta)
/// or [`Universe::new`] (surface).
fn fuel_ball(m: &BedMaterials, recipes: &layer::Materials, zone_of: fn(Vec<Cell>) -> Universe) -> Result<Universe, ModelError> {
    let r = TrisoRadii::HTR10;
    let [s0, s1, s2, s3, s4] = [r.kernel, r.buffer, r.ipyc, r.sic, r.opyc].map(|r| sphere_at([0.0; 3], r));
    let particle = Universe::new(alloc::vec![
        m.cell(&m.uo2, -&s0),
        m.cell(&m.buffer, !&s0 & -&s1),
        m.cell(&m.pyc, !&s1 & -&s2),
        m.cell(&m.sic, !&s2 & -&s3),
        m.cell(&m.pyc, !&s3 & -&s4),
        m.cell(&m.matrix, !&s4),
    ]);
    let matrix = Universe::new(alloc::vec![m.cell(&m.matrix, Region::all())]);

    let shape = Sphere::radius(centimetres(r.opyc)).filled_with(recipes.matrix.clone());
    let zone = Sphere::radius(centimetres(FUEL_ZONE_R_CM));
    let pitch = Cube::for_whole_particles_in_sphere(&shape, zone, PARTICLES_PER_PEBBLE, OFFSET)?.sides_cm()[0];
    let (n, lower) = AssemblyLattice::covering_grid(FUEL_ZONE_R_CM, [pitch; 3], OFFSET, [0.0; 3]);
    let reach = FUEL_ZONE_R_CM - r.opyc;
    let at = |i: usize, axis: usize| lower[axis] + (i as f64 + 0.5) * pitch;
    // `openmc` lattice order: z planes upwards, each with its top row first.
    let planes: Vec<Vec<Vec<Universe>>> = (0..n[2])
        .map(|k| {
            (0..n[1])
                .rev()
                .map(|j| {
                    (0..n[0])
                        .map(|i| {
                            let [x, y, z] = [at(i, 0), at(j, 1), at(k, 2)];
                            let whole = x * x + y * y + z * z <= reach * reach;
                            if whole { particle.clone() } else { matrix.clone() }
                        })
                        .collect()
                })
                .collect()
        })
        .collect();
    let particles = RectLattice::from_cm(lower, [pitch; 3], planes).outer(&matrix);
    let fuel_zone = sphere_at([0.0; 3], FUEL_ZONE_R_CM);
    let zone_universe = zone_of(alloc::vec![Cell::new(&particles, Region::all())]);
    Ok(Universe::new(alloc::vec![
        Cell::new(&zone_universe, -&fuel_zone),
        m.cell(&m.shell, !&fuel_zone),
    ]))
}

/// The sites a tile draws: its 13 balls, then the pieces of its neighbours'
/// balls that reach into it.
fn tile_pieces(recipes: &layer::Materials) -> Result<Vec<PieceGeom>, ModelError> {
    let r = 0.5 * BALL_DIAMETER_CM;
    let mut tile = HexPrism::flat_to_flat(centimetres(pitch_cm()), centimetres(height_cm()))
        .filled_with(recipes.helium.clone());
    for site in own_sites() {
        let c = site_centre(site);
        tile = tile.containing(
            Sphere::radius(centimetres(r))
                .centred_at(centimetres(c[0]), centimetres(c[1]), centimetres(c[2]))
                .filled_with(recipes.shell.clone()),
        );
    }
    let (mut pieces, images) = AssemblyLattice::hex(tile).hex_pieces().map_err(ModelError::BadValue)?;
    pieces.extend(images.into_iter().map(|(_, p)| p));
    Ok(pieces)
}

/// Şeker's bed of `layers` layers in the HTR-10 core, with the simplified
/// reflector of tutorial 8 (see the module documentation of [`super`]).
/// **The fuel zones are delta tracked** (a `dh` universe);
/// [`bed_surface_tracked`] is the same bed tracked surface by surface.
///
/// # Errors
///
/// A fuel zone the TRISO particles do not fit, or a tile whose balls are not
/// spheres.
pub fn bed(m: &BedMaterials, recipes: &layer::Materials, layers: usize) -> Result<SekerBed, ModelError> {
    bed_with(m, recipes, layers, Universe::dh)
}

/// [`bed`] with the fuel zones as ordinary universes, so every particle
/// surface is tracked. This is the version for bit parity with OpenMC, which
/// has no `dh` universe: it can be written as `model.xml`. Slower than [`bed`].
///
/// # Errors
///
/// As [`bed`].
pub fn bed_surface_tracked(m: &BedMaterials, recipes: &layer::Materials, layers: usize) -> Result<SekerBed, ModelError> {
    bed_with(m, recipes, layers, Universe::new)
}

fn bed_with(
    m: &BedMaterials,
    recipes: &layer::Materials,
    layers: usize,
    zone_of: fn(Vec<Cell>) -> Universe,
) -> Result<SekerBed, ModelError> {
    let r = 0.5 * BALL_DIAMETER_CM;
    let hopper = Hopper::new(centimetres(super::CORE_RADIUS_CM), centimetres(super::CAVITY_HEIGHT_CM))
        .conical_floor(centimetres(super::CONE_HEIGHT_CM), centimetres(super::TUBE_RADIUS_CM))
        .outlet_tube(centimetres(super::TUBE_DEPTH_CM));
    let bed_top = super::loading_height_cm(layers);
    let pieces = tile_pieces(recipes)?;
    let owned: Vec<[f64; 3]> = pieces.iter().take(own_sites().len()).map(|p| p.local).collect();
    let layout = BedLayout::compute(hopper, owned, r, pitch_cm(), height_cm(), FUEL_BALL_FRACTION, bed_top);

    let fuel = fuel_ball(m, recipes, zone_of)?;
    let moderator = Universe::new(alloc::vec![m.cell(&m.shell, Region::all())]);
    let spheres: Vec<Surface> = pieces.iter().map(|p| sphere_at(p.local, r)).collect();

    // One universe per distinct state of a tile's sites (absent, moderator,
    // fuel).
    let variant = |state: &[u8]| -> Universe {
        let mut cells = Vec::new();
        let mut helium = Region::all();
        for ((&s, p), sphere) in state.iter().zip(&pieces).zip(&spheres) {
            if s == 0 {
                continue;
            }
            let ball = if s == 2 { &fuel } else { &moderator };
            cells.push(Cell::new(ball, -sphere).translation_at(Position::new(p.local[0], p.local[1], p.local[2])));
            helium = helium & !sphere;
        }
        cells.push(m.cell(&m.helium, helium));
        Universe::new(cells)
    };
    let mut states: Vec<Vec<u8>> = alloc::vec![alloc::vec![0; pieces.len()]];
    let mut universes: Vec<Universe> = alloc::vec![variant(&states[0])];

    // `openmc.HexLattice`, orientation 'y': levels upwards, each its rings
    // from the outermost in, each ring clockwise from the top.
    let rings = layout.n_rings as i32;
    let mut levels = Vec::with_capacity(layout.n_levels);
    for level in 0..layout.n_levels as i32 {
        let mut plane = Vec::new();
        for ring in (0..rings).rev() {
            let mut tiles = Vec::new();
            let (mut a, mut b) = (0, ring);
            let mut add = |a: i32, b: i32| {
                debug_assert_eq!(hex_ring(a, b), ring as usize);
                let state: Vec<u8> = pieces.iter().map(|p| layout.piece_state(a, b, level, p)).collect();
                let i = match states.iter().position(|s| *s == state) {
                    Some(i) => i,
                    None => {
                        universes.push(variant(&state));
                        states.push(state);
                        states.len() - 1
                    }
                };
                tiles.push(universes[i].clone());
            };
            if ring == 0 {
                add(0, 0);
            } else {
                for (da, db) in [(1, -1), (0, -1), (-1, 0), (-1, 1), (0, 1), (1, 0)] {
                    for _ in 0..ring {
                        add(a, b);
                        a += da;
                        b += db;
                    }
                }
            }
            plane.push(tiles);
        }
        levels.push(plane);
    }
    let helium_everywhere = Universe::new(alloc::vec![m.cell(&m.helium, Region::all())]);
    let core = HexLattice::stacked_from_cm(
        [0.0, 0.0, layout.lattice_centre_z()],
        [pitch_cm(), height_cm()],
        levels,
    )
    .outer(&helium_everywhere);

    // The cavity: cylinder, cone and discharge tube; around it graphite and
    // boronated brick.
    let z_floor = hopper.floor_z_cm();
    let z_top = super::CAVITY_HEIGHT_CM + super::TOP_REFLECTOR_CM;
    let z_bottom = z_top - super::MODEL_HEIGHT_CM;
    let plane = |z: f64| ZPlane(cm_exact(z));
    let slope = hopper.slope();
    let cylinder = ZCylinder(cm_exact(hopper.radius_cm()));
    let floor = plane(z_floor);
    let ceiling = plane(hopper.top_z_cm());
    let cone = ZCone(cm_exact(0.0), cm_exact(0.0), cm_exact(z_floor - hopper.radius_cm() / slope), slope * slope);
    let cone_bottom = plane(hopper.cone_bottom_z_cm());
    let tube = ZCylinder(cm_exact(hopper.outlet_radius_cm()));
    let bottom = plane(z_bottom).boundary_type(BoundaryType::Vacuum);
    let top = plane(z_top).boundary_type(BoundaryType::Vacuum);
    let graphite_side = ZCylinder(cm_exact(super::GRAPHITE_OUTER_CM));
    let brick_side = ZCylinder(cm_exact(super::REFLECTOR_OUTER_CM)).boundary_type(BoundaryType::Vacuum);

    let cavity = (-&cylinder & !&floor & -&ceiling)
        | (-&cone & -&floor & !&cone_bottom)
        | (-&tube & -&cone_bottom & !&bottom);
    let graphite = !&bottom & -&top & -&graphite_side;
    let brick = !&bottom & -&top & -&brick_side;
    let root = alloc::vec![
        Cell::new(&core, cavity.clone()),
        m.cell(&m.graphite, !cavity & graphite.clone()),
        m.cell(&m.brick, !graphite & brick),
    ];
    let geometry = Geometry::new(root).materials(&m.all());

    // The box of the heavy metal, cone bottom to bed top, with the assembly
    // builder's arithmetic: centre and sides, so the last bit matches.
    let z_low = hopper.cone_bottom_z_cm();
    let (source_lower, source_upper) = Cuboid::sides(
        centimetres(2.0 * hopper.radius_cm()),
        centimetres(2.0 * hopper.radius_cm()),
        centimetres(bed_top - z_low),
    )
    .centred_at(centimetres(0.0), centimetres(0.0), centimetres(0.5 * (bed_top + z_low)))
    .bounds();

    Ok(SekerBed { geometry, census: layout.census.clone(), source_lower, source_upper })
}
