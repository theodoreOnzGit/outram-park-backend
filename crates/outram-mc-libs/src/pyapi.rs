//! **A Python-like way to write a model**, exported as
//! `prelude::api::outrammc` (maintainer, 2026-12-22: "start refactoring now ...
//! to clean up api").
//!
//! Materials own their nuclides by name, surfaces are values, regions are
//! written with operators, and cells are filled with the thing itself. It
//! **lowers** to the index-based [`CsgGeometry`] and runs on the existing
//! transport: there is no physics here.
//!
//! | OpenMC | here |
//! |---|---|
//! | `-s` (inside) | `-&s` |
//! | `+s` (outside) | `!&s` (Rust has no unary plus) |
//! | `a & b`, `a \| b`, `~a` | `a & b`, `a \| b`, `!a` |
//!
//! ```
//! use outram_mc_libs::outrammc::{self, cm, BoundaryType::Reflective};
//!
//! let fuel = outrammc::Material::new("fuel").add_nuclide("U235", 4.5e-2);
//! let water = outrammc::Material::new("water").add_nuclide("H1", 6.6e-2);
//!
//! let fuel_or = outrammc::ZCylinder(cm(0.39));
//! let left = outrammc::XPlane(cm(-0.63)).boundary_type(Reflective);
//! let right = outrammc::XPlane(cm(0.63)).boundary_type(Reflective);
//!
//! let geometry = outrammc::Geometry::new(vec![
//!     outrammc::Cell::new(&fuel, -&fuel_or),
//!     outrammc::Cell::new(&water, !&fuel_or & !&left & -&right),
//! ]);
//! let built = geometry.lower();
//! assert_eq!(built.nuclide_names, ["U235", "H1"]);
//! ```
//!
//! # Scope so far
//!
//! Atom densities only (no `add_element`, `enrichment` or `set_density`; the
//! beginner [`model`](crate::model) API has those), no hex lattices, and no
//! S(alpha, beta) by name: bind the table in the loader given to
//! [`Model::load`].

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use alloc::sync::Arc;
use core::ops::{BitAnd, BitOr, Neg, Not};

use uom::si::f64::{Length, ThermodynamicTemperature};
use uom::si::length::centimeter;
use uom::si::thermodynamic_temperature::kelvin;

use crate::geometry::cell::{Cell as CsgCell, CellFill, HalfSpaceSense, RegionToken};
use crate::geometry::geometry::Geometry as CsgGeometry;
use crate::geometry::lattice::{Lattice as CsgLattice, RectLattice as CsgRectLattice};
use crate::geometry::position::Position;
use crate::geometry::surface::SurfaceKind;
use crate::geometry::universe::Universe as CsgUniverse;
use crate::material::material::{Material as CsgMaterial, NuclideComponent};
use crate::material::nuclide::Nuclide;
use crate::physics::keff::{KeffResult, KeffSettings};
use crate::physics::compute::{ComputeType, ThreadCount};
use crate::physics::delta_tracking::Majorant;
use crate::geometry::distribcell::DistribcellOffsets;
use crate::physics::fixed_source::{
    run_fixed_source, run_fixed_source_traced, FixedSource, FixedSourceResult, FixedSourceSettings,
};
use crate::physics::physics_mg::{run_keff_mg, MgSettings, MgxsLibrary};
use crate::physics::track_output::TrackRecorder;
use crate::source::extra::SurfaceSource;
use crate::physics::transport_csg::{run_keff_csg_par_progress, run_keff_csg_seq_progress};
use crate::physics::transport_csg::{
    check_fission_bank_survived, EmptyFissionBank, GenerationProgress, SourceBox,
};
use crate::tally::mesh::RegularMesh;
use crate::tally::tally::{Tally, TallyBin};

pub use crate::geometry::surface::BoundaryType;

/// A length in centimetres.
#[must_use]
pub fn cm(value: f64) -> Length {
    Length::new::<centimeter>(value)
}

fn in_cm(value: Length) -> f64 {
    value.get::<centimeter>()
}

// ---------------------------------------------------------------- materials

#[derive(Debug, Clone)]
struct MaterialData {
    name: String,
    nuclides: Vec<(String, f64)>,
    temperature_kelvin: f64,
}

/// `openmc.Material`: a mixture, by nuclide name. Cloning shares it, so the
/// same material in two cells is one material in the lowered model.
#[derive(Debug, Clone)]
pub struct Material(Arc<MaterialData>);

impl Material {
    /// An empty material at 293.6 K (OpenMC's default).
    #[must_use]
    pub fn new(name: &str) -> Self {
        Material(Arc::new(MaterialData {
            name: name.into(),
            nuclides: Vec::new(),
            temperature_kelvin: 293.6,
        }))
    }

    /// Add a nuclide at `atom_density` atoms/barn-cm.
    #[must_use]
    pub fn add_nuclide(mut self, nuclide: &str, atom_density: f64) -> Self {
        Arc::make_mut(&mut self.0).nuclides.push((nuclide.into(), atom_density));
        self
    }

    /// Set the temperature.
    #[must_use]
    pub fn temperature(mut self, temperature: ThermodynamicTemperature) -> Self {
        Arc::make_mut(&mut self.0).temperature_kelvin = temperature.get::<kelvin>();
        self
    }
}

// ----------------------------------------------------------------- surfaces

/// A surface as a value. Clones are the same surface.
#[derive(Debug, Clone)]
pub struct Surface(Arc<SurfaceKind>);

impl From<SurfaceKind> for Surface {
    fn from(kind: SurfaceKind) -> Self {
        Surface(Arc::new(kind))
    }
}

impl Surface {
    /// `boundary_type=...`. Call it before using the surface in a region: it
    /// makes a new surface if this one is already shared.
    #[must_use]
    pub fn boundary_type(mut self, boundary: BoundaryType) -> Self {
        let bc = match Arc::make_mut(&mut self.0) {
            SurfaceKind::XPlane(s) => &mut s.bc,
            SurfaceKind::YPlane(s) => &mut s.bc,
            SurfaceKind::ZPlane(s) => &mut s.bc,
            SurfaceKind::Plane(s) => &mut s.bc,
            SurfaceKind::Sphere(s) => &mut s.bc,
            SurfaceKind::XCylinder(s) => &mut s.bc,
            SurfaceKind::YCylinder(s) => &mut s.bc,
            SurfaceKind::ZCylinder(s) => &mut s.bc,
            SurfaceKind::XCone(s) => &mut s.bc,
            SurfaceKind::YCone(s) => &mut s.bc,
            SurfaceKind::ZCone(s) => &mut s.bc,
            SurfaceKind::Quadric(s) => &mut s.bc,
            SurfaceKind::XTorus(s) => &mut s.bc,
            SurfaceKind::YTorus(s) => &mut s.bc,
            SurfaceKind::ZTorus(s) => &mut s.bc,
        };
        *bc = boundary;
        self
    }

    /// `boundary_type='reflective'`.
    #[must_use]
    pub fn reflective(self) -> Self {
        self.boundary_type(BoundaryType::Reflective)
    }

    /// `boundary_type='vacuum'`.
    #[must_use]
    pub fn vacuum(self) -> Self {
        self.boundary_type(BoundaryType::Vacuum)
    }
}

/// The inside of a `width` by `height` box along z, centred on the axis, with
/// `boundary` on all four sides: OpenMC's `-openmc.model.RectangularPrism(..)`.
/// `!` it for the outside.
#[must_use]
pub fn rectangular_prism(width: Length, height: Length, boundary: BoundaryType) -> Region {
    let (x, y) = (cm(in_cm(width) / 2.0), cm(in_cm(height) / 2.0));
    let side = |s: Surface| s.boundary_type(boundary);
    !&side(XPlane(-x)) & -&side(XPlane(x)) & !&side(YPlane(-y)) & -&side(YPlane(y))
}

const OPEN: BoundaryType = BoundaryType::Transmissive;

/// `openmc.XPlane(x0)`.
#[allow(non_snake_case)]
#[must_use]
pub fn XPlane(x0: Length) -> Surface {
    SurfaceKind::x_plane(in_cm(x0), OPEN).into()
}

/// `openmc.YPlane(y0)`.
#[allow(non_snake_case)]
#[must_use]
pub fn YPlane(y0: Length) -> Surface {
    SurfaceKind::y_plane(in_cm(y0), OPEN).into()
}

/// `openmc.ZPlane(z0)`.
#[allow(non_snake_case)]
#[must_use]
pub fn ZPlane(z0: Length) -> Surface {
    SurfaceKind::z_plane(in_cm(z0), OPEN).into()
}

/// `openmc.ZCylinder(r=r)`, on the z axis; see [`ZCylinderAt`].
#[allow(non_snake_case)]
#[must_use]
pub fn ZCylinder(r: Length) -> Surface {
    ZCylinderAt(cm(0.0), cm(0.0), r)
}

/// `openmc.ZCylinder(x0=x0, y0=y0, r=r)`.
#[allow(non_snake_case)]
#[must_use]
pub fn ZCylinderAt(x0: Length, y0: Length, r: Length) -> Surface {
    SurfaceKind::z_cylinder(in_cm(x0), in_cm(y0), in_cm(r), OPEN)
        .into()
}

/// `openmc.Sphere(r=r)`, at the origin; see [`SphereAt`].
#[allow(non_snake_case)]
#[must_use]
pub fn Sphere(r: Length) -> Surface {
    SphereAt([cm(0.0); 3], r)
}

/// `openmc.Sphere(x0=.., y0=.., z0=.., r=r)`.
#[allow(non_snake_case)]
#[must_use]
pub fn SphereAt(centre: [Length; 3], r: Length) -> Surface {
    let [x0, y0, z0] = centre.map(in_cm);
    SurfaceKind::sphere(x0, y0, z0, in_cm(r), OPEN).into()
}

// ------------------------------------------------------------------ regions

#[derive(Debug, Clone)]
enum Token {
    Half(Surface, HalfSpaceSense),
    And,
    Or,
    Not,
}

/// `openmc.Region`: half-spaces joined by `&`, `|` and `!`.
#[derive(Debug, Clone)]
pub struct Region(Vec<Token>);

impl Neg for &Surface {
    type Output = Region;
    /// OpenMC's `-surface`.
    fn neg(self) -> Region {
        Region(vec![Token::Half(self.clone(), HalfSpaceSense::Inside)])
    }
}

impl Not for &Surface {
    type Output = Region;
    /// OpenMC's `+surface`.
    fn not(self) -> Region {
        Region(vec![Token::Half(self.clone(), HalfSpaceSense::Outside)])
    }
}

impl BitAnd for Region {
    type Output = Region;
    fn bitand(mut self, rhs: Region) -> Region {
        self.0.extend(rhs.0);
        self.0.push(Token::And);
        self
    }
}

impl BitOr for Region {
    type Output = Region;
    fn bitor(mut self, rhs: Region) -> Region {
        self.0.extend(rhs.0);
        self.0.push(Token::Or);
        self
    }
}

impl Not for Region {
    type Output = Region;
    fn not(mut self) -> Region {
        self.0.push(Token::Not);
        self
    }
}

// --------------------------------------------------- cells and universes

#[derive(Debug, Clone)]
struct LatticeData {
    lower_left: [f64; 3],
    pitch: [f64; 3],
    shape: [usize; 3],
    universes: Vec<Universe>,
    outer: Option<Universe>,
}

/// `openmc.RectLattice`. Clones are the same lattice.
#[derive(Debug, Clone)]
pub struct RectLattice(Arc<LatticeData>);

impl RectLattice {
    /// `shape` tiles of size `pitch` from `lower_left`. `universes` is in
    /// natural order: x fastest, then y from low to high, then z. A
    /// two-dimensional lattice has `shape[2] == 1`.
    ///
    /// # Panics
    ///
    /// If `universes` does not have one entry per tile.
    #[must_use]
    pub fn new(
        lower_left: [Length; 3],
        pitch: [Length; 3],
        shape: [usize; 3],
        universes: Vec<Universe>,
    ) -> Self {
        assert_eq!(universes.len(), shape[0] * shape[1] * shape[2], "one universe per tile");
        RectLattice(Arc::new(LatticeData {
            lower_left: lower_left.map(in_cm),
            pitch: pitch.map(in_cm),
            shape,
            universes,
            outer: None,
        }))
    }

    /// `lattice.outer = universe`.
    #[must_use]
    pub fn outer(mut self, universe: &Universe) -> Self {
        Arc::make_mut(&mut self.0).outer = Some(universe.clone());
        self
    }
}

/// What `openmc.Cell(fill=...)` takes. Build it with `From`.
#[derive(Debug, Clone)]
pub enum Fill {
    Material(Material),
    Universe(Universe),
    Lattice(RectLattice),
    Void,
}

impl From<&Material> for Fill {
    fn from(m: &Material) -> Self {
        Fill::Material(m.clone())
    }
}

impl From<&RectLattice> for Fill {
    fn from(l: &RectLattice) -> Self {
        Fill::Lattice(l.clone())
    }
}

impl From<&Universe> for Fill {
    fn from(u: &Universe) -> Self {
        Fill::Universe(u.clone())
    }
}

/// `openmc.Cell(fill=..., region=...)`.
#[derive(Debug, Clone)]
pub struct Cell {
    fill: Fill,
    region: Region,
    temperature_kelvin: Option<f64>,
}

impl Cell {
    #[must_use]
    pub fn new(fill: impl Into<Fill>, region: Region) -> Self {
        Cell { fill: fill.into(), region, temperature_kelvin: None }
    }

    /// `cell.temperature = ...`, overriding the material's.
    #[must_use]
    pub fn temperature(mut self, temperature: ThermodynamicTemperature) -> Self {
        self.temperature_kelvin = Some(temperature.get::<kelvin>());
        self
    }
}

/// `openmc.Universe(cells=[...])`. Clones are the same universe.
#[derive(Debug, Clone)]
pub struct Universe(Arc<Vec<Cell>>);

impl Universe {
    #[must_use]
    pub fn new(cells: Vec<Cell>) -> Self {
        Universe(Arc::new(cells))
    }
}

/// `openmc.Geometry([cells])`.
#[derive(Debug, Clone)]
pub struct Geometry {
    root: Universe,
}

/// A [`Geometry`] lowered to the index-based types the transport runs.
#[derive(Debug, Clone)]
pub struct Lowered {
    pub geometry: CsgGeometry,
    pub materials: Vec<CsgMaterial>,
    /// `materials[..].components[..].nuclide_idx` indexes this list.
    pub nuclide_names: Vec<String>,
}

#[derive(Default)]
struct Lowering {
    surfaces: Vec<Surface>,
    materials: Vec<Material>,
    universes: Vec<Universe>,
    lattices: Vec<RectLattice>,
    lowered_lattices: Vec<CsgLattice>,
    nuclide_names: Vec<String>,
    cells: Vec<CsgCell>,
    lowered_universes: Vec<CsgUniverse>,
}

/// Index of `item` in `seen`, adding it if it is new.
fn index_of<T: Clone>(seen: &mut Vec<T>, item: &T, same: impl Fn(&T, &T) -> bool) -> usize {
    match seen.iter().position(|s| same(s, item)) {
        Some(i) => i,
        None => {
            seen.push(item.clone());
            seen.len() - 1
        }
    }
}

impl Lowering {
    /// Lower `universe` once, returning its index. The root is 0.
    fn universe(&mut self, universe: &Universe) -> usize {
        let before = self.universes.len();
        let index = index_of(&mut self.universes, universe, |a, b| Arc::ptr_eq(&a.0, &b.0));
        if index < before {
            return index;
        }
        self.lowered_universes.push(CsgUniverse { id: index as i32, cell_indices: Vec::new() });
        for cell in universe.0.iter() {
            let mut region = Vec::with_capacity(cell.region.0.len());
            for token in &cell.region.0 {
                region.push(match token {
                    Token::Half(s, sense) => RegionToken::HalfSpace {
                        surface_idx: index_of(&mut self.surfaces, s, |a, b| Arc::ptr_eq(&a.0, &b.0)),
                        sense: *sense,
                    },
                    Token::And => RegionToken::Intersection,
                    Token::Or => RegionToken::Union,
                    Token::Not => RegionToken::Complement,
                });
            }
            // Reserve the cell's slot before descending into its fill, so a
            // universe's own cells keep their written order.
            let slot = self.cells.len();
            self.cells.push(CsgCell::material(slot as i32 + 1, region, 0, cell.temperature_kelvin));
            self.lowered_universes[index].cell_indices.push(slot);
            let fill = match &cell.fill {
                Fill::Material(m) => {
                    CellFill::Material(index_of(&mut self.materials, m, |a, b| Arc::ptr_eq(&a.0, &b.0)))
                }
                Fill::Universe(u) => CellFill::Universe(self.universe(u)),
                Fill::Lattice(lattice) => CellFill::Lattice(self.lattice(lattice)),
                Fill::Void => CellFill::Void,
            };
            self.cells[slot].fill = fill;
        }
        index
    }

    /// Lower `lattice` once, returning its index.
    fn lattice(&mut self, lattice: &RectLattice) -> usize {
        let before = self.lattices.len();
        let index = index_of(&mut self.lattices, lattice, |a, b| Arc::ptr_eq(&a.0, &b.0));
        if index < before {
            return index;
        }
        let [x, y, z] = lattice.0.lower_left;
        let mut lowered = CsgRectLattice {
            id: index as i32,
            n: lattice.0.shape,
            lower_left: Position::new(x, y, z),
            pitch: lattice.0.pitch,
            universes: Vec::new(),
            outer: None,
        };
        // Reserve the slot: a tile may hold another lattice.
        self.lowered_lattices.push(CsgLattice::Rect(lowered.clone()));
        lowered.universes = lattice.0.universes.iter().map(|u| self.universe(u)).collect();
        lowered.outer = lattice.0.outer.as_ref().map(|u| self.universe(u));
        self.lowered_lattices[index] = CsgLattice::Rect(lowered);
        index
    }
}

impl Geometry {
    /// A geometry whose root universe holds `cells`.
    #[must_use]
    pub fn new(cells: Vec<Cell>) -> Self {
        Geometry { root: Universe::new(cells) }
    }

    /// Lower to the transport's types. Surfaces, materials and nuclides are
    /// numbered in order of first use.
    #[must_use]
    pub fn lower(&self) -> Lowered {
        let mut l = Lowering::default();
        let root_universe = l.universe(&self.root);
        let materials = l
            .materials
            .iter()
            .enumerate()
            .map(|(i, m)| CsgMaterial {
                id: i as i32 + 1,
                name: m.0.name.clone(),
                temperature_kelvin: m.0.temperature_kelvin,
                components: m
                    .0
                    .nuclides
                    .iter()
                    .map(|(name, atom_density)| NuclideComponent::new(index_of(&mut l.nuclide_names, name, |a, b| a == b), *atom_density))
                    .collect(),
            })
            .collect();
        Lowered {
            geometry: CsgGeometry::new(l.surfaces.iter().map(|s| (*s.0).clone()).collect(), l.cells, l.lowered_universes, l.lowered_lattices, root_universe),
            materials,
            nuclide_names: l.nuclide_names,
        }
    }
}

// -------------------------------------------------------------------- model

/// `openmc.Settings`, for a k-eigenvalue run.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Particles per batch.
    pub particles: usize,
    /// All batches, inactive ones included (OpenMC's meaning).
    pub batches: usize,
    pub inactive: usize,
    pub seed: u64,
    /// Sequential or multi-threaded; the result is the same.
    pub compute: ComputeType,
    /// Initial fission source, uniform in this box.
    pub source: SourceBox,
    /// Every other knob (variance reduction, k trigger, ...). The fields above
    /// override it.
    pub options: KeffSettings,
}

impl Settings {
    /// `particles`, `batches` of which `inactive` are discarded, and a
    /// starting source uniform between `lower_left` and `upper_right`.
    #[must_use]
    pub fn new(
        particles: usize,
        batches: usize,
        inactive: usize,
        lower_left: [Length; 3],
        upper_right: [Length; 3],
    ) -> Self {
        let [x0, y0, z0] = lower_left.map(in_cm);
        let [x1, y1, z1] = upper_right.map(in_cm);
        let options = KeffSettings::default();
        Settings {
            particles,
            batches,
            inactive,
            seed: options.seed,
            compute: ComputeType::CpuSingleThread,
            source: SourceBox { lower: Position::new(x0, y0, z0), upper: Position::new(x1, y1, z1) },
            options,
        }
    }

    /// Settings from a [`KeffSettings`] and a source, changing nothing.
    #[must_use]
    pub fn from_keff(options: &KeffSettings, source: SourceBox) -> Self {
        Settings {
            particles: options.n_particles,
            batches: options.n_inactive + options.n_active,
            inactive: options.n_inactive,
            seed: options.seed,
            compute: options.compute,
            source,
            options: options.clone(),
        }
    }

    fn keff_settings(&self) -> KeffSettings {
        KeffSettings {
            n_particles: self.particles,
            n_inactive: self.inactive,
            n_active: self.batches.saturating_sub(self.inactive),
            seed: self.seed,
            compute: self.compute,
            ..self.options.clone()
        }
    }
}

/// `openmc.model.Model`: geometry, materials and settings; then
/// [`Model::run`]. **The one way to run a CSG k-eigenvalue problem.**
#[derive(Debug, Clone)]
pub struct Model {
    pub geometry: CsgGeometry,
    pub materials: Vec<CsgMaterial>,
    /// Nuclide names the materials index, for [`Model::load`]; empty for a
    /// model made with [`Model::from_parts`].
    pub nuclide_names: Vec<String>,
    pub settings: Settings,
    /// Majorants for `TrackingMethod::Delta` regions; empty for none.
    pub majorants: Vec<Majorant>,
    /// Mesh for the Shannon-entropy diagnostic.
    pub entropy_mesh: Option<RegularMesh>,
}

impl Model {
    /// A model of an existing CSG `geometry` and its `materials`, for the run
    /// modes that carry their own settings ([`Model::run_fixed_source`],
    /// [`Model::run_mg`]). Both are copied into the model.
    #[must_use]
    pub fn from_geometry(geometry: &CsgGeometry, materials: &[CsgMaterial]) -> Self {
        let source = SourceBox { lower: Position::ZERO, upper: Position::ZERO };
        Model::from_parts(geometry, materials, source, &KeffSettings::default())
    }

    /// Fixed-source run (`settings.run_mode = "fixed source"`). Deposits into
    /// `tally` if given.
    pub fn run_fixed_source(
        &self,
        nuclides: &[Nuclide],
        source: &FixedSource,
        settings: &FixedSourceSettings,
        tally: Option<&mut Tally>,
    ) -> FixedSourceResult {
        run_fixed_source(&self.geometry, &self.materials, nuclides, source, settings, tally)
    }

    /// [`Model::run_fixed_source`] with track capture (GitHub #271), a surface
    /// source bank and distribcell offset tables; see
    /// [`crate::physics::fixed_source`] for what each records.
    #[allow(clippy::too_many_arguments)]
    pub fn run_fixed_source_traced(
        &self,
        nuclides: &[Nuclide],
        source: &FixedSource,
        settings: &FixedSourceSettings,
        tally: Option<&mut Tally>,
        tracks: Option<&mut TrackRecorder>,
        surface_source: Option<&mut SurfaceSource>,
        offsets: Option<&DistribcellOffsets>,
    ) -> FixedSourceResult {
        run_fixed_source_traced(
            &self.geometry, &self.materials, nuclides, source, settings, tally, tracks,
            surface_source, offsets,
        )
    }

    /// Multigroup k-eigenvalue run (`settings.energy_mode = "multi-group"`):
    /// cell fills index `lib`, and the source starts in `source_box`.
    pub fn run_mg(&self, lib: &MgxsLibrary, source_box: SourceBox, settings: &MgSettings) -> KeffResult {
        run_keff_mg(&self.geometry, lib, source_box, settings)
    }

    /// A model of a `geometry` written with this module's types.
    #[must_use]
    pub fn new(geometry: Geometry, settings: Settings) -> Self {
        let lowered = geometry.lower();
        Model {
            geometry: lowered.geometry,
            materials: lowered.materials,
            nuclide_names: lowered.nuclide_names,
            settings,
            majorants: Vec::new(),
            entropy_mesh: None,
        }
    }

    /// A model of an index-based geometry and its materials.
    #[must_use]
    pub fn from_parts(
        geometry: &CsgGeometry,
        materials: &[CsgMaterial],
        source: SourceBox,
        settings: &KeffSettings,
    ) -> Self {
        Model {
            geometry: geometry.clone(),
            materials: materials.to_vec(),
            nuclide_names: Vec::new(),
            settings: Settings::from_keff(settings, source),
            majorants: Vec::new(),
            entropy_mesh: None,
        }
    }

    /// Run on one thread.
    #[must_use]
    pub fn sequential(mut self) -> Self {
        self.settings.compute = ComputeType::CpuSingleThread;
        self
    }

    /// Run on `threads` threads.
    #[must_use]
    pub fn threads(mut self, threads: ThreadCount) -> Self {
        self.settings.compute = ComputeType::CpuMultiThread(threads);
        self
    }

    #[must_use]
    pub fn majorants(mut self, majorants: &[Majorant]) -> Self {
        self.majorants = majorants.to_vec();
        self
    }

    #[must_use]
    pub fn entropy_mesh(mut self, mesh: Option<&RegularMesh>) -> Self {
        self.entropy_mesh = mesh.cloned();
        self
    }

    /// Load the nuclides [`Model::nuclide_names`] lists.
    ///
    /// # Errors
    ///
    /// The first error `load` returns.
    pub fn load<E>(&self, mut load: impl FnMut(&str) -> Result<Nuclide, E>) -> Result<Vec<Nuclide>, E> {
        let mut nuclides = Vec::with_capacity(self.nuclide_names.len());
        for name in &self.nuclide_names {
            match load(name) {
                Ok(n) => nuclides.push(n),
                Err(e) => return Err(e),
            }
        }
        Ok(nuclides)
    }

    /// `model.run()`.
    ///
    /// # Errors
    ///
    /// [`EmptyFissionBank`] if the fission source dies out or the run loses too
    /// many particles, where OpenMC aborts. Its `partial` field holds the run as
    /// far as it got, which is not an eigenvalue. Every `run*` method is the same.
    pub fn run(&self, nuclides: &[Nuclide]) -> Result<KeffResult, EmptyFissionBank> {
        self.run_tallied(nuclides, None)
    }

    /// [`Model::run`], scoring `tally`.
    pub fn run_tallied(
        &self,
        nuclides: &[Nuclide],
        tally: Option<&mut Tally>,
    ) -> Result<KeffResult, EmptyFissionBank> {
        self.run_full(nuclides, tally, &[], None, |_| {})
    }

    /// [`Model::run_tallied`], reporting each generation as it finishes.
    pub fn run_with_progress<G: FnMut(GenerationProgress) + Send>(
        &self,
        nuclides: &[Nuclide],
        tally: Option<&mut Tally>,
        on_generation: G,
    ) -> Result<KeffResult, EmptyFissionBank> {
        self.run_full(nuclides, tally, &[], None, on_generation)
    }

    /// Everything: a tally, a leakage spectrum on `leak_edges` \[eV\] into
    /// `leak_bins`, and progress.
    pub fn run_full<G: FnMut(GenerationProgress) + Send>(
        &self,
        nuclides: &[Nuclide],
        tally: Option<&mut Tally>,
        leak_edges: &[f64],
        leak_bins: Option<&mut Vec<TallyBin>>,
        on_generation: G,
    ) -> Result<KeffResult, EmptyFissionBank> {
        let result = self.drive(nuclides, tally, leak_edges, leak_bins, on_generation);
        check_fission_bank_survived(&self.settings.keff_settings(), result)
    }

    fn drive<G: FnMut(GenerationProgress) + Send>(
        &self,
        nuclides: &[Nuclide],
        tally: Option<&mut Tally>,
        leak_edges: &[f64],
        leak_bins: Option<&mut Vec<TallyBin>>,
        mut on_generation: G,
    ) -> KeffResult {
        let settings = self.settings.keff_settings();
        let threads = match settings.compute {
            ComputeType::CpuSingleThread => {
                return run_keff_csg_seq_progress(
                    &self.geometry,
                    &self.materials,
                    nuclides,
                    &self.majorants,
                    self.entropy_mesh.as_ref(),
                    self.settings.source,
                    &settings,
                    tally,
                    leak_edges,
                    leak_bins,
                    &mut on_generation,
                );
            }
            ComputeType::CpuMultiThread(threads) => threads,
            // There is no GPU kernel for general CSG geometry.
            ComputeType::Gpu => ThreadCount::Auto,
        };
        run_keff_csg_par_progress(
            &self.geometry,
            &self.materials,
            nuclides,
            &self.majorants,
            self.entropy_mesh.as_ref(),
            self.settings.source,
            &settings,
            tally,
            leak_edges,
            leak_bins,
            threads,
            &mut on_generation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_lower_to_reverse_polish_and_shared_things_are_numbered_once() {
        let fuel = Material::new("fuel").add_nuclide("U235", 4.5e-2).add_nuclide("U238", 2.5e-3);
        let water = Material::new("water").add_nuclide("H1", 6.6e-2);
        let s = Sphere(cm(1.0));
        let p = ZPlane(cm(0.0)).boundary_type(BoundaryType::Reflective);
        let pin = Universe::new(vec![
            Cell::new(&fuel, -&s),
            Cell::new(&water, !(-&s | !&p)),
        ]);
        let geometry = Geometry::new(vec![
            Cell::new(&pin, -&s & !&p),
            Cell::new(&pin, !&s),
            Cell::new(Fill::Void, -&p),
        ]);
        let built = geometry.lower();

        assert_eq!(built.geometry.surfaces.len(), 2);
        assert_eq!(built.geometry.universes.len(), 2, "one root and one shared pin");
        assert_eq!(built.geometry.universes[0].cell_indices, [0, 3, 4]);
        assert_eq!(built.geometry.universes[1].cell_indices, [1, 2]);
        assert_eq!(built.materials.len(), 2);
        assert_eq!(built.nuclide_names, ["U235", "U238", "H1"]);
        let half = |surface_idx, sense| RegionToken::HalfSpace { surface_idx, sense };
        assert_eq!(
            built.geometry.cells[2].region,
            [
                half(0, HalfSpaceSense::Inside),
                half(1, HalfSpaceSense::Outside),
                RegionToken::Union,
                RegionToken::Complement,
            ]
        );
        assert_eq!(built.geometry.cells[3].fill, CellFill::Universe(1));
        assert_eq!(built.geometry.cells[4].fill, CellFill::Void);
    }

    #[test]
    fn a_lattice_lowers_in_natural_order_and_shares_its_universes() {
        let a = Universe::new(vec![Cell::new(Fill::Void, -&Sphere(cm(0.4)))]);
        let b = Universe::new(vec![Cell::new(Fill::Void, !&Sphere(cm(0.4)))]);
        let lattice = RectLattice::new(
            [cm(-1.0), cm(-1.0), cm(-0.5)],
            [cm(1.0); 3],
            [2, 2, 1],
            vec![a.clone(), b.clone(), b.clone(), a.clone()],
        )
        .outer(&b);
        let geometry = Geometry::new(vec![Cell::new(&lattice, -&Sphere(cm(3.0)))]);
        let built = geometry.lower().geometry;
        assert_eq!(built.universes.len(), 3);
        assert_eq!(built.cells[0].fill, CellFill::Lattice(0));
        let CsgLattice::Rect(r) = &built.lattices[0] else {
            panic!("a rect lattice was lowered");
        };
        assert_eq!((r.universes.clone(), r.outer), (vec![1, 2, 2, 1], Some(2)));
    }

    #[test]
    fn a_model_keeps_its_settings_and_reports_the_loader_error() {
        let fuel = Material::new("fuel").add_nuclide("Nope1", 4.5e-2);
        let s = Sphere(cm(8.7));
        let settings = Settings::new(100, 5, 2, [cm(-1.0); 3], [cm(1.0); 3]);
        assert_eq!(settings.keff_settings().n_active, 3);
        let model = Model::new(Geometry::new(vec![Cell::new(&fuel, -&s)]), settings);
        let error = model.load(|n| Err::<Nuclide, String>(n.into())).map(|_| ());
        assert_eq!(error, Err("Nope1".to_string()));
    }
}
