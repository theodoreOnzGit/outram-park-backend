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
//! beginner [`model`](crate::model) API has those). ~~No hex lattices, and no
//! S(alpha, beta) by name: bind the table in the loader given to
//! [`Model::load`].~~ **CORRECTED 2026-12-24:** [`HexLattice`] is here, and
//! [`Material::add_s_alpha_beta`] with [`Model::load_with_thermal`] binds a
//! table by name.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::geometry::surface as SurfaceStruct;
use crate::material::composition::{expand_element, nuclide_atom_densities, DensityUnits, Enrichment, PercentType};
use crate::physics::derivative_run::{run_fixed_source_derivative, run_keff_derivative, DerivativeResult, DerivativeSpec};
use crate::physics::fixed_source::{run_fixed_source_flux_derivative, FluxDerivativeResult};
use crate::physics::reactor_physics::{run_keff_reactor_physics, ReactorPhysicsConfig, ReactorPhysicsError, ReactorPhysicsReport};
pub use crate::tally::derivative::{DerivativeVariable, TallyDerivative};
use crate::physics::keff::{run_keff, run_keff_event_cpu_mirror_reports, EventGenerationReport};
#[cfg(all(feature = "std", not(target_os = "android")))]
use crate::gpu::GpuContext;
#[cfg(all(feature = "std", not(target_os = "android")))]
use crate::physics::keff::{run_keff_gpu_batched, run_keff_gpu_event, run_keff_gpu_event_reports};
use alloc::sync::Arc;
use core::ops::{BitAnd, BitOr, Neg, Not};

use uom::si::f64::{Length, ThermodynamicTemperature};
use uom::si::length::centimeter;
use uom::si::f64::Volume;
use uom::si::volume::cubic_centimeter;
use uom::si::thermodynamic_temperature::kelvin;

use crate::geometry::cell::{Cell as CsgCell, CellFill, HalfSpaceSense, RegionToken, TrackingMethod};
use crate::geometry::geometry::Geometry as CsgGeometry;
use crate::geometry::lattice::{
    HexLattice as CsgHexLattice, HexOrientation, Lattice as CsgLattice, RectLattice as CsgRectLattice,
};
use crate::geometry::position::Position;
use crate::geometry::surface::SurfaceKind;
use crate::geometry::universe::Universe as CsgUniverse;
use crate::material::material::{Material as CsgMaterial, NuclideComponent};
use crate::material::nuclide::Nuclide;
use crate::material::material_sab::{assign_material_sab, MaterialSab};
use crate::material::thermal::ThermalScattering;
pub use crate::physics::keff::KNormalisation;
use crate::physics::keff::{KeffResult, KeffSettings};
use crate::physics::compute::{ComputeType, ThreadCount};
use crate::physics::delta_tracking::Majorant;
use crate::dh_universe::DhTreatment;
use crate::geometry::distribcell::DistribcellOffsets;
use crate::physics::fixed_source::{
    run_fixed_source, run_fixed_source_traced, FixedSource, FixedSourceResult, FixedSourceSettings,
};
use crate::physics::physics_mg::{run_keff_mg, MgSettings, MgxsLibrary};
use crate::physics::track_output::TrackRecorder;
use crate::source::extra::SurfaceSource;
use crate::source::source::IndependentSource;
use crate::physics::transport_csg::ExtraScoring;
use crate::physics::transport_csg::{run_keff_csg_par_progress, run_keff_csg_seq_progress};
use crate::physics::transport_csg::{
    check_fission_bank_survived, EmptyFissionBank, GenerationProgress, SourceBox,
};
use crate::tally::filter::CellFilter;
pub use crate::tally::filter::{EnergyFilter, EnergyOutFilter, FilterKind, MaterialFilter, MeshFilter, TransformedMeshFilter};
pub use crate::tally::mesh::{MeshKind, RegularMesh};
pub use crate::tally::tally::{ScoreType, Tally};
pub use crate::particle::particle::ParticleType;
pub use crate::tally::filter_extra::ParticleProductionFilter;
use crate::tally::tally::TallyBin;

pub use crate::geometry::surface::BoundaryType;

/// A length in centimetres.
#[must_use]
pub fn cm(value: f64) -> Length {
    Length::new::<centimeter>(value)
}

fn in_cm(value: Length) -> f64 {
    as_written(value.get::<centimeter>(), |x| Length::new::<centimeter>(x).value == value.value)
}

/// A surface coordinate in centimetres: a `uom` [`Length`] (`cm(0.39)`), or
/// [`cm_exact`]'s number kept bit for bit.
#[derive(Debug, Clone, Copy)]
pub struct Centimetres(f64);

impl From<Length> for Centimetres {
    fn from(value: Length) -> Self {
        Centimetres(in_cm(value))
    }
}

/// A length in centimetres kept exactly as written.
///
/// [`Length`] is stored in metres, so a value needing all 17 digits (such as
/// `2.598076211353316`) can come back one rounding step off, which moves a
/// surface and changes particle tracks (gh:#2201). Use this for such numbers;
/// `cm(x)` is exact for short decimals.
#[must_use]
pub fn cm_exact(value: f64) -> Centimetres {
    Centimetres(value)
}

/// A temperature in kelvin, for `Cell::temperature`.
#[must_use]
pub fn at_kelvin(value: f64) -> ThermodynamicTemperature {
    ThermodynamicTemperature::new::<uom::si::thermodynamic_temperature::kelvin>(value)
}

/// The number a caller wrote, back from `uom`'s base unit.
///
/// `uom` stores metres, and `-7.0 cm` read back is `-7.000000000000001`: a
/// surface one rounding step from where the OpenMC deck puts it, and a
/// different particle track (found 2026-12-24 against `complex_cell`,
/// gh:#2201). Of the neighbouring floats that construct the same quantity
/// (`same`), the one with the shortest decimal form is returned, which is the
/// written value for any short decimal. A value needing all 17 digits can
/// still come back one step off.
fn as_written(converted: f64, same: impl Fn(f64) -> bool) -> f64 {
    let mut best = converted;
    let mut digits = alloc::format!("{converted:e}").len();
    let (mut down, mut up) = (converted, converted);
    for _ in 0..2 {
        down = down.next_down();
        up = up.next_up();
        for candidate in [down, up] {
            let length = alloc::format!("{candidate:e}").len();
            if length < digits && same(candidate) {
                best = candidate;
                digits = length;
            }
        }
    }
    best
}

pub(crate) mod xml_export;
#[cfg(feature = "std")]
pub(crate) mod xml_import;
#[cfg(feature = "std")]
pub use xml_import::XmlImportError;
pub use xml_export::{model_xml, Materials, XmlExportError};

// ---------------------------------------------------------------- materials

/// `openmc.Material`: the transport material itself ([`crate::material::material::Material`]).
/// Built by nuclide name here; `components` are filled when it is bound to a
/// nuclide list ([`Material::bind`], lowering). Cloning shares the
/// composition, so the same material in two cells is one material in the
/// lowered model.
pub use crate::material::material::{Composition, Material};

impl Material {
    /// An empty material at 293.6 K (OpenMC's default).
    #[must_use]
    pub fn new(name: &str) -> Self {
        let composition = Composition { serial: next_serial(), ..Composition::default() };
        Material {
            id: 1,
            name: name.into(),
            components: Vec::new(),
            temperature_kelvin: 293.6,
            isotropic_in_lab: Vec::new(),
            composition: Arc::new(composition),
        }
    }

    /// `openmc.Material(material_id=..)`. Unset, the material takes its
    /// position in the lowered model.
    #[must_use]
    pub fn id(mut self, id: i32) -> Self {
        Arc::make_mut(&mut self.composition).id = Some(id);
        self.id = id;
        self
    }

    /// `material.add_nuclide(nuclide, percent)`: an atom percent (`'ao'`).
    /// Until [`Material::set_density`] is called the percents are atom
    /// densities in atom/barn-cm, OpenMC's `'sum'` units.
    #[must_use]
    pub fn add_nuclide(self, nuclide: &str, percent: f64) -> Self {
        self.add_nuclide_percent(nuclide, percent, PercentType::Ao)
    }

    /// `material.add_nuclide(nuclide, percent, percent_type)`.
    #[must_use]
    pub fn add_nuclide_percent(mut self, nuclide: &str, percent: f64, percent_type: PercentType) -> Self {
        let data = Arc::make_mut(&mut self.composition);
        data.final_densities = false;
        data.nuclides.push((nuclide.into(), percent));
        data.percent_types.push(percent_type);
        self
    }

    /// `material.add_element(element, percent, percent_type, enrichment...)`:
    /// the element's natural isotopes, or the enriched mixture. See
    /// [`crate::material::composition`] for the one difference from OpenMC.
    ///
    /// # Panics
    ///
    /// Where OpenMC raises: no natural isotope, or a disallowed enrichment.
    #[must_use]
    pub fn add_element(self, element: &str, percent: f64, percent_type: PercentType, enrichment: Enrichment<'_>) -> Self {
        match expand_element(element, percent, percent_type, enrichment) {
            Ok(isotopes) => isotopes
                .iter()
                .fold(self, |m, (name, share)| m.add_nuclide_percent(name, *share, percent_type)),
            // A wrong element or enrichment is a mistake in the model's text,
            // where OpenMC raises `ValueError`.
            Err(e) => panic!("add_element: {e}"),
        }
    }

    /// [`Material::add_nuclide`] with an S(alpha, beta) table that applies to
    /// **this entry alone**, so one material can hold a nuclide both bound and
    /// as a free gas (the HTTR control-rod absorber: graphite carbon beside
    /// B4C carbon).
    ///
    /// **OpenMC has no equivalent**: its `add_s_alpha_beta` applies to every
    /// entry of the nuclides the table covers. Such a material can only be
    /// bound with [`Material::bind_slots`]; lowering, loading and XML export
    /// refuse it.
    #[must_use]
    pub fn add_nuclide_bound(mut self, nuclide: &str, percent: f64, table: &str) -> Self {
        let entry = self.composition.nuclides.len();
        Arc::make_mut(&mut self.composition).bound.push((entry, table.into()));
        self.add_nuclide(nuclide, percent)
    }

    /// The thermal table of entry `entry`, if [`Material::add_nuclide_bound`]
    /// gave it one.
    #[must_use]
    pub fn bound_table(&self, entry: usize) -> Option<&str> {
        self.composition.bound.iter().find(|(e, _)| *e == entry).map(|(_, t)| t.as_str())
    }

    /// The loaded form against a nuclide list where each position holds one
    /// nuclide with one thermal treatment: `slot(nuclide, table)` gives the
    /// position, `table` being the one that applies to the entry and `None`
    /// for a free-gas entry.
    ///
    /// An entry's table is its own ([`Material::add_nuclide_bound`]) or else
    /// the material's ([`Material::add_s_alpha_beta`]) that `slot` accepts for
    /// that nuclide, so `slot` must answer `None` for a nuclide a table does
    /// not cover.
    ///
    /// # Errors
    ///
    /// An entry `slot` does not know; a material-wide table that covers no
    /// entry (as one with a fraction other than 1 does here) or shares an entry
    /// with another table; or isotropic nuclides, which a slot list does not
    /// express.
    pub fn bind_slots(&self, mut slot: impl FnMut(&str, Option<&str>) -> Option<usize>) -> Result<CsgMaterial, String> {
        self.bind_slots_fraction(|nuclide, table, fraction| if fraction == 1.0 { slot(nuclide, table) } else { None })
    }

    /// [`Material::bind_slots`] for a list that holds partly bound nuclides:
    /// `slot` also gets the table's fraction (1 for a free-gas entry).
    ///
    /// # Errors
    ///
    /// As [`Material::bind_slots`], except that `slot` decides which fractions
    /// it holds.
    pub fn bind_slots_fraction(&self, mut slot: impl FnMut(&str, Option<&str>, f64) -> Option<usize>) -> Result<CsgMaterial, String> {
        let tables = &self.composition.s_alpha_beta;
        if !self.composition.isotropic.is_empty() {
            return Err(format!("material '{}' has isotropic nuclides", self.name));
        }
        let mut used = alloc::vec![false; tables.len()];
        let mut components = Vec::new();
        for (entry, (name, density)) in self.atom_densities().iter().enumerate() {
            let mut index = None;
            if let Some(table) = self.bound_table(entry) {
                index = slot(name, Some(table), 1.0);
            } else {
                for (k, (table, fraction)) in tables.iter().enumerate() {
                    let Some(found) = slot(name, Some(table), *fraction) else { continue };
                    if index.is_some() {
                        return Err(format!("material '{}': two thermal tables cover {name}", self.name));
                    }
                    index = Some(found);
                    used[k] = true;
                }
                index = index.or_else(|| slot(name, None, 1.0));
            }
            match index {
                Some(index) => components.push(NuclideComponent::new(index, *density)),
                None => return Err(format!("material '{}': no slot for {name} with table {:?}", self.name, self.bound_table(entry))),
            }
        }
        if let Some(k) = used.iter().position(|u| !u) {
            return Err(format!("material '{}': thermal table {} covers none of its nuclides", self.name, tables[k].0));
        }
        Ok(CsgMaterial {
            id: self.composition.id.unwrap_or(1),
            name: self.name.clone(),
            temperature_kelvin: self.temperature_kelvin,
            composition: Arc::clone(&self.composition),
            components,
            isotropic_in_lab: Vec::new(),
        })
    }

    /// `(table, fraction)` for every [`Material::add_s_alpha_beta`], in order.
    #[must_use]
    pub fn s_alpha_beta_tables(&self) -> &[(String, f64)] {
        &self.composition.s_alpha_beta
    }

    /// `openmc.lib.Material.set_densities(nuclides, densities)`: the
    /// material's nuclides and their final atom densities
    /// \[atoms/barn-cm\], stored as given (`Material::set_densities`,
    /// `src/material.cpp`). Use it for densities read back from OpenMC;
    /// [`Material::add_nuclide`] normalises as `units="sum"` does, which can
    /// move the last bit.
    ///
    /// The XML export has no way to state "as given" (OpenMC reads it as
    /// `sum`), so an exported copy of such a material can differ in that bit.
    #[must_use]
    pub fn set_densities(mut self, nuclides: &[&str], densities: &[f64]) -> Self {
        assert_eq!(nuclides.len(), densities.len(), "set_densities: one density per nuclide");
        let data = Arc::make_mut(&mut self.composition);
        data.nuclides = nuclides.iter().zip(densities).map(|(n, &d)| ((*n).into(), d)).collect();
        data.percent_types = vec![PercentType::Ao; nuclides.len()];
        let sum = densities.iter().sum();
        data.density = Some((DensityUnits::AtomPerBarnCm, sum));
        data.final_densities = true;
        self
    }

    /// `material.set_density(units, density)`.
    #[must_use]
    pub fn set_density(mut self, units: DensityUnits, density: f64) -> Self {
        let data = Arc::make_mut(&mut self.composition);
        data.final_densities = false;
        data.density = Some((units, density));
        self
    }

    /// `material.make_isotropic_in_lab()`: every nuclide of the material
    /// scatters isotropically in the laboratory frame.
    #[must_use]
    pub fn make_isotropic_in_lab(self) -> Self {
        let names: Vec<String> = self.composition.nuclides.iter().map(|(name, _)| name.clone()).collect();
        names.iter().fold(self, |m, name| m.isotropic(name))
    }

    /// `<isotropic>`: one nuclide that scatters isotropically in the
    /// laboratory frame.
    #[must_use]
    pub fn isotropic(mut self, nuclide: &str) -> Self {
        Arc::make_mut(&mut self.composition).isotropic.push(nuclide.into());
        self
    }

    /// `material.add_s_alpha_beta(table)`. The table is loaded and bound by
    /// [`Model::load_with_thermal`].
    #[must_use]
    pub fn add_s_alpha_beta(self, table: &str) -> Self {
        self.add_s_alpha_beta_fraction(table, 1.0)
    }

    /// `material.add_s_alpha_beta(table, fraction)`.
    #[must_use]
    pub fn add_s_alpha_beta_fraction(mut self, table: &str, fraction: f64) -> Self {
        Arc::make_mut(&mut self.composition).s_alpha_beta.push((table.into(), fraction));
        self
    }

    /// `material.volume`, which depletion needs.
    #[must_use]
    pub fn volume(mut self, volume: Volume) -> Self {
        let cm3 = as_written(volume.get::<cubic_centimeter>(), |x| Volume::new::<cubic_centimeter>(x).value == volume.value);
        Arc::make_mut(&mut self.composition).volume_cm3 = Some(cm3);
        self
    }

    /// The material's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// This material as transport reads it, against `nuclides` as already
    /// loaded: each nuclide is found by name, so no caller keeps positions.
    /// The first entry of a name is taken.
    ///
    /// The id is the material's own, or 1.
    ///
    /// # Errors
    ///
    /// A nuclide that is not in `nuclides`, or an S(alpha, beta) table, which
    /// needs bound copies of nuclides ([`Model::load_with_thermal`]).
    pub fn bind(&self, nuclides: &[Nuclide]) -> Result<CsgMaterial, String> {
        let names: Vec<&str> = nuclides.iter().map(|n| n.name.as_str()).collect();
        self.bind_names(&names)
    }

    /// [`Material::bind`] against the names alone: the order a nuclide list
    /// will have, before (or without) loading it.
    ///
    /// # Errors
    ///
    /// As [`Material::bind`].
    pub fn bind_names(&self, names: &[&str]) -> Result<CsgMaterial, String> {
        if !self.composition.bound.is_empty() {
            return Err(format!("material '{}' binds tables per entry: use Material::bind_slots", self.name));
        }
        if let Some((table, _)) = self.composition.s_alpha_beta.first() {
            return Err(format!("material '{}' names the thermal table {table}: load it with Model::load_with_thermal", self.name));
        }
        let mut missing: Option<String> = None;
        let mut material = self.components_indexed(1, |name| match names.iter().position(|n| *n == name) {
            Some(index) => index,
            None => {
                missing.get_or_insert_with(|| name.into());
                0
            }
        });
        if let Some(name) = missing {
            return Err(format!("material '{}' holds {name}, which is not loaded", self.name));
        }
        let names: Vec<String> = names.iter().map(|n| (*n).into()).collect();
        material.isotropic_in_lab = self.isotropic_indices(&names);
        Ok(material)
    }

    /// The loaded form with `index_of` numbering each nuclide. The only
    /// conversion: [`Self::bind`] and `Geometry::lower` both use it.
    /// `isotropic_in_lab` is left empty (see [`Self::isotropic_indices`]).
    fn components_indexed(&self, default_id: i32, mut index_of: impl FnMut(&str) -> usize) -> CsgMaterial {
        assert!(
            !self.composition.nuclides.is_empty() || self.components.is_empty(),
            "material '{}' was made from list positions and has no nuclide names",
            self.name
        );
        assert!(
            self.composition.bound.is_empty(),
            "material '{}' binds tables per entry (Material::add_nuclide_bound): only Material::bind_slots can place it",
            self.name
        );
        CsgMaterial {
            id: self.composition.id.unwrap_or(default_id),
            name: self.name.clone(),
            temperature_kelvin: self.temperature_kelvin,
            composition: Arc::clone(&self.composition),
            components: self
                .atom_densities()
                .iter()
                .map(|(name, atom_density)| NuclideComponent::new(index_of(name), *atom_density))
                .collect(),
            isotropic_in_lab: Vec::new(),
        }
    }

    /// The positions in `names` of the nuclides that scatter isotropically.
    fn isotropic_indices(&self, names: &[String]) -> Vec<usize> {
        self.composition.isotropic.iter().filter_map(|n| names.iter().position(|x| x == n)).collect()
    }

    /// `material.get_nuclide_atom_densities()`: `(nuclide, atom/b-cm)`, in
    /// the order added.
    ///
    /// # Panics
    ///
    /// Where OpenMC raises: a weight percent or mass density naming a nuclide
    /// with no atomic mass.
    #[must_use]
    pub fn atom_densities(&self) -> Vec<(String, f64)> {
        let data = &self.composition;
        if data.final_densities {
            return data.nuclides.clone();
        }
        let all_atom = data.percent_types.iter().all(|&p| p == PercentType::Ao);
        let (units, value) = match data.density {
            Some(set) => set,
            // No density and atom percents is `units="sum"`: the values are
            // the densities, stored as OpenMC stores them on reading that
            // (`Material::normalize_density`, `src/material.cpp`): x / S * S,
            // which differs from x in the last bit for some x.
            None if all_atom => {
                let sum: f64 = data.nuclides.iter().map(|(_, x)| *x).sum();
                return data.nuclides.iter().map(|(name, x)| (name.clone(), x / sum * sum)).collect();
            }
            None => (DensityUnits::Sum, 0.0),
        };
        let entries: Vec<(String, f64, PercentType)> = data
            .nuclides
            .iter()
            .zip(&data.percent_types)
            .map(|((name, percent), &kind)| (name.clone(), *percent, kind))
            .collect();
        match nuclide_atom_densities(&entries, units, value) {
            Ok(densities) => densities,
            Err(e) => panic!("material '{}': {e}", self.name),
        }
    }

    /// The volume in cm^3, if one was set.
    #[must_use]
    pub fn volume_cm3(&self) -> Option<f64> {
        self.composition.volume_cm3
    }
}

// ----------------------------------------------------------------- surfaces

/// A surface as a value. Clones are the same surface.
///
/// The second field is the creation order. Lowering numbers surfaces by it,
/// as OpenMC's automatic surface IDs do (its XML lists surfaces by ID), not
/// by where a cell first uses them.
#[derive(Debug, Clone)]
pub struct Surface(Arc<SurfaceKind>, usize);

/// The creation number of the next material, cell, universe or lattice:
/// OpenMC's automatic ids follow the order objects are made in.
static OBJECTS_CREATED: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

fn next_serial() -> usize {
    OBJECTS_CREATED.fetch_add(1, core::sync::atomic::Ordering::Relaxed)
}

/// The next surface's creation number.
static SURFACES_CREATED: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

impl From<SurfaceKind> for Surface {
    fn from(kind: SurfaceKind) -> Self {
        Surface(Arc::new(kind), SURFACES_CREATED.fetch_add(1, core::sync::atomic::Ordering::Relaxed))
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

    /// Whether `other` is this surface (a clone of it).
    pub(crate) fn same(&self, other: &Surface) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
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
pub fn XPlane(x0: impl Into<Centimetres>) -> Surface {
    SurfaceKind::x_plane(x0.into().0, OPEN).into()
}

/// `openmc.YPlane(y0)`.
#[allow(non_snake_case)]
#[must_use]
pub fn YPlane(y0: impl Into<Centimetres>) -> Surface {
    SurfaceKind::y_plane(y0.into().0, OPEN).into()
}

/// `openmc.ZPlane(z0)`.
#[allow(non_snake_case)]
#[must_use]
pub fn ZPlane(z0: impl Into<Centimetres>) -> Surface {
    SurfaceKind::z_plane(z0.into().0, OPEN).into()
}

/// `openmc.ZCylinder(r=r)`, on the z axis; see [`ZCylinderAt`].
#[allow(non_snake_case)]
#[must_use]
pub fn ZCylinder(r: impl Into<Centimetres>) -> Surface {
    ZCylinderAt(cm_exact(0.0), cm_exact(0.0), r)
}

/// `openmc.ZCylinder(x0=x0, y0=y0, r=r)`.
#[allow(non_snake_case)]
#[must_use]
pub fn ZCylinderAt(x0: impl Into<Centimetres>, y0: impl Into<Centimetres>, r: impl Into<Centimetres>) -> Surface {
    SurfaceKind::z_cylinder(x0.into().0, y0.into().0, r.into().0, OPEN)
        .into()
}

/// `openmc.Sphere(r=r)`, at the origin; see [`SphereAt`].
#[allow(non_snake_case)]
#[must_use]
pub fn Sphere(r: impl Into<Centimetres>) -> Surface {
    SphereAt([cm_exact(0.0); 3], r)
}

/// `openmc.Sphere(x0=.., y0=.., z0=.., r=r)`.
#[allow(non_snake_case)]
#[must_use]
pub fn SphereAt(centre: [impl Into<Centimetres> + Copy; 3], r: impl Into<Centimetres>) -> Surface {
    let [x0, y0, z0] = centre.map(|c| c.into().0);
    SurfaceKind::sphere(x0, y0, z0, r.into().0, OPEN).into()
}

/// `openmc.Plane(a, b, c, d)`. Coefficients are in cm units, as OpenMC writes them.
#[allow(non_snake_case, clippy::too_many_arguments)]
#[must_use]
pub fn Plane(a: f64, b: f64, c: f64, d: impl Into<Centimetres>) -> Surface {
    SurfaceKind::Plane(SurfaceStruct::Plane { a, b, c, d: d.into().0, bc: OPEN }).into()
}

/// `openmc.XCylinder(y0, z0, r)`.
#[allow(non_snake_case, clippy::too_many_arguments)]
#[must_use]
pub fn XCylinder(y0: impl Into<Centimetres>, z0: impl Into<Centimetres>, r: impl Into<Centimetres>) -> Surface {
    SurfaceKind::XCylinder(SurfaceStruct::XCylinder { y0: y0.into().0, z0: z0.into().0, r: r.into().0, bc: OPEN }).into()
}

/// `openmc.YCylinder(x0, z0, r)`.
#[allow(non_snake_case, clippy::too_many_arguments)]
#[must_use]
pub fn YCylinder(x0: impl Into<Centimetres>, z0: impl Into<Centimetres>, r: impl Into<Centimetres>) -> Surface {
    SurfaceKind::YCylinder(SurfaceStruct::YCylinder { x0: x0.into().0, z0: z0.into().0, r: r.into().0, bc: OPEN }).into()
}

/// `openmc.XCone(x0, y0, z0, r_sq)`.
#[allow(non_snake_case, clippy::too_many_arguments)]
#[must_use]
pub fn XCone(x0: impl Into<Centimetres>, y0: impl Into<Centimetres>, z0: impl Into<Centimetres>, r_sq: f64) -> Surface {
    SurfaceKind::XCone(SurfaceStruct::XCone { x0: x0.into().0, y0: y0.into().0, z0: z0.into().0, r_sq, bc: OPEN }).into()
}

/// `openmc.YCone(x0, y0, z0, r_sq)`.
#[allow(non_snake_case, clippy::too_many_arguments)]
#[must_use]
pub fn YCone(x0: impl Into<Centimetres>, y0: impl Into<Centimetres>, z0: impl Into<Centimetres>, r_sq: f64) -> Surface {
    SurfaceKind::YCone(SurfaceStruct::YCone { x0: x0.into().0, y0: y0.into().0, z0: z0.into().0, r_sq, bc: OPEN }).into()
}

/// `openmc.ZCone(x0, y0, z0, r_sq)`.
#[allow(non_snake_case, clippy::too_many_arguments)]
#[must_use]
pub fn ZCone(x0: impl Into<Centimetres>, y0: impl Into<Centimetres>, z0: impl Into<Centimetres>, r_sq: f64) -> Surface {
    SurfaceKind::ZCone(SurfaceStruct::ZCone { x0: x0.into().0, y0: y0.into().0, z0: z0.into().0, r_sq, bc: OPEN }).into()
}

/// `openmc.Quadric(a, b, c, d, e, f, g, h, j, k)`. Coefficients are in cm units, as OpenMC writes them.
#[allow(non_snake_case, clippy::too_many_arguments)]
#[must_use]
pub fn Quadric(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, g: f64, h: f64, j: f64, k: f64) -> Surface {
    SurfaceKind::Quadric(SurfaceStruct::Quadric { a, b, c, d, e, f, g, h, j, k, bc: OPEN }).into()
}

/// `openmc.XTorus(x0, y0, z0, a, b, c)`.
#[allow(non_snake_case, clippy::too_many_arguments)]
#[must_use]
pub fn XTorus(x0: impl Into<Centimetres>, y0: impl Into<Centimetres>, z0: impl Into<Centimetres>, a: impl Into<Centimetres>, b: impl Into<Centimetres>, c: impl Into<Centimetres>) -> Surface {
    SurfaceKind::XTorus(SurfaceStruct::XTorus { x0: x0.into().0, y0: y0.into().0, z0: z0.into().0, a: a.into().0, b: b.into().0, c: c.into().0, bc: OPEN }).into()
}

/// `openmc.YTorus(x0, y0, z0, a, b, c)`.
#[allow(non_snake_case, clippy::too_many_arguments)]
#[must_use]
pub fn YTorus(x0: impl Into<Centimetres>, y0: impl Into<Centimetres>, z0: impl Into<Centimetres>, a: impl Into<Centimetres>, b: impl Into<Centimetres>, c: impl Into<Centimetres>) -> Surface {
    SurfaceKind::YTorus(SurfaceStruct::YTorus { x0: x0.into().0, y0: y0.into().0, z0: z0.into().0, a: a.into().0, b: b.into().0, c: c.into().0, bc: OPEN }).into()
}

/// `openmc.ZTorus(x0, y0, z0, a, b, c)`.
#[allow(non_snake_case, clippy::too_many_arguments)]
#[must_use]
pub fn ZTorus(x0: impl Into<Centimetres>, y0: impl Into<Centimetres>, z0: impl Into<Centimetres>, a: impl Into<Centimetres>, b: impl Into<Centimetres>, c: impl Into<Centimetres>) -> Surface {
    SurfaceKind::ZTorus(SurfaceStruct::ZTorus { x0: x0.into().0, y0: y0.into().0, z0: z0.into().0, a: a.into().0, b: b.into().0, c: c.into().0, bc: OPEN }).into()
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

impl Region {
    /// No region: all of space, as `openmc.Cell` without `region=`.
    #[must_use]
    pub fn all() -> Self {
        Region(Vec::new())
    }
}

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
        // All space ([`Region::all`], no tokens) is the identity.
        if self.0.is_empty() {
            return rhs;
        }
        if rhs.0.is_empty() {
            return self;
        }
        self.0.extend(rhs.0);
        self.0.push(Token::And);
        self
    }
}

impl BitOr for Region {
    type Output = Region;
    fn bitor(mut self, rhs: Region) -> Region {
        // All space unioned with anything is all space.
        if self.0.is_empty() || rhs.0.is_empty() {
            return Region::all();
        }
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
    /// Creation order.
    serial: usize,
}

/// A `lower_left` or `pitch` of a [`RectLattice`]: two components for a 2-D
/// lattice, three for 3-D.
#[derive(Debug, Clone, Copy)]
pub enum LatticeLength {
    Two([Length; 2]),
    Three([Length; 3]),
}

impl From<[Length; 2]> for LatticeLength {
    fn from(v: [Length; 2]) -> Self {
        LatticeLength::Two(v)
    }
}

impl From<[Length; 3]> for LatticeLength {
    fn from(v: [Length; 3]) -> Self {
        LatticeLength::Three(v)
    }
}

/// [`LatticeLength`] in centimetres, for [`RectLattice::from_cm`].
#[derive(Debug, Clone, Copy)]
pub enum LatticeCm {
    Two([f64; 2]),
    Three([f64; 3]),
}

impl From<[f64; 2]> for LatticeCm {
    fn from(v: [f64; 2]) -> Self {
        LatticeCm::Two(v)
    }
}

impl From<[f64; 3]> for LatticeCm {
    fn from(v: [f64; 3]) -> Self {
        LatticeCm::Three(v)
    }
}

/// The `universes` of a [`RectLattice`]: planes (z low to high) of rows (top
/// row first). A list of rows converts to one plane.
#[derive(Debug, Clone)]
pub struct LatticeUniverses(Vec<Vec<Vec<Universe>>>);

impl From<Vec<Vec<Universe>>> for LatticeUniverses {
    fn from(rows: Vec<Vec<Universe>>) -> Self {
        LatticeUniverses(vec![rows])
    }
}

impl From<Vec<Vec<Vec<Universe>>>> for LatticeUniverses {
    fn from(planes: Vec<Vec<Vec<Universe>>>) -> Self {
        LatticeUniverses(planes)
    }
}

/// `openmc.RectLattice`. Clones are the same lattice.
#[derive(Debug, Clone)]
pub struct RectLattice(Arc<LatticeData>);

impl RectLattice {
    /// `openmc.RectLattice`: `universes` as Python writes them, a list of rows
    /// with the **top row (highest y) first**, x increasing along a row
    /// (`lattice.py`, `RectLattice.universes`). A 3-D lattice is a list of such
    /// planes, z increasing. The shape comes from the nesting. A 2-D lattice
    /// takes a 2-component `lower_left` and `pitch`.
    ///
    /// # Panics
    ///
    /// If the rows or planes differ in length.
    #[must_use]
    pub fn new(
        lower_left: impl Into<LatticeLength>,
        pitch: impl Into<LatticeLength>,
        universes: impl Into<LatticeUniverses>,
    ) -> Self {
        let lower_left = match lower_left.into() {
            LatticeLength::Two(v) => {
                let [x, y] = v.map(in_cm);
                LatticeCm::Two([x, y])
            }
            LatticeLength::Three(v) => LatticeCm::Three(v.map(in_cm)),
        };
        let pitch = match pitch.into() {
            LatticeLength::Two(v) => LatticeCm::Two(v.map(in_cm)),
            LatticeLength::Three(v) => LatticeCm::Three(v.map(in_cm)),
        };
        Self::from_cm(lower_left, pitch, universes)
    }

    /// [`Self::new`] with the deck's own centimetre numbers, kept exactly.
    ///
    /// [`Length`] is stored in metres, so a value needing all 17 digits (such
    /// as `-1.8929550000000002`) cannot be read back: the tile boundary moves
    /// by one rounding step and the particle tracks differ from OpenMC's
    /// (gh:#2201).
    ///
    /// # Panics
    ///
    /// If the rows or planes differ in length.
    #[must_use]
    pub fn from_cm(
        lower_left: impl Into<LatticeCm>,
        pitch: impl Into<LatticeCm>,
        universes: impl Into<LatticeUniverses>,
    ) -> Self {
        // A 2-D lattice is one tile high, far beyond any geometry.
        let lower_left = match lower_left.into() {
            LatticeCm::Two([x, y]) => [x, y, -1.0e50],
            LatticeCm::Three(v) => v,
        };
        let pitch = match pitch.into() {
            LatticeCm::Two([x, y]) => [x, y, 2.0e50],
            LatticeCm::Three(v) => v,
        };
        let planes = universes.into().0;
        let nz = planes.len();
        let ny = planes.first().map_or(0, Vec::len);
        let nx = planes.first().and_then(|p| p.first()).map_or(0, Vec::len);
        let mut flat = Vec::with_capacity(nx * ny * nz);
        for plane in planes {
            assert_eq!(plane.len(), ny, "every plane has the same number of rows");
            // Stored y low to high: the reverse of how the rows are written.
            for row in plane.into_iter().rev() {
                assert_eq!(row.len(), nx, "every row has the same number of universes");
                flat.extend(row);
            }
        }
        RectLattice(Arc::new(LatticeData { lower_left, pitch, shape: [nx, ny, nz], universes: flat, outer: None, serial: next_serial() }))
    }

    /// `lattice.outer = universe`.
    #[must_use]
    pub fn outer(mut self, universe: &Universe) -> Self {
        Arc::make_mut(&mut self.0).outer = Some(universe.clone());
        self
    }
}

/// The levels of a stacked [`HexLattice`] from tiles given by their position
/// `(a, b, level)` on the two lattice axes (`a, b` from `-(n_rings - 1)`);
/// positions not named hold `fill`. Returns OpenMC's ring lists.
#[must_use]
pub fn hex_levels(
    n_rings: usize,
    n_levels: usize,
    pitch: f64,
    height: f64,
    tiles: impl IntoIterator<Item = (i32, i32, i32, Universe)>,
    fill: &Universe,
) -> Vec<Vec<Vec<Universe>>> {
    // A lattice of the same shape with numbered tiles says where each goes.
    let ring_sizes = || (0..n_rings).rev().map(|r| if r == 0 { 1 } else { 6 * r });
    let mut next = 0;
    let numbered: Vec<Vec<Vec<usize>>> = (0..n_levels)
        .map(|_| {
            ring_sizes()
                .map(|n| {
                    let ring = (next..next + n).collect();
                    next += n;
                    ring
                })
                .collect()
        })
        .collect();
    let probe = CsgHexLattice::from_rings_3d(0, HexOrientation::Y, Position::ZERO, pitch, height, &numbered, None);
    let mut flat = vec![fill.clone(); next];
    let nr = n_rings as i32;
    for (a, b, level, universe) in tiles {
        let i = [a + nr - 1, b + nr - 1, level];
        debug_assert!(probe.are_valid_indices(i));
        flat[probe.universes[probe.flat_index(i)] as usize] = universe;
    }
    let mut flat = flat.into_iter();
    (0..n_levels)
        .map(|_| ring_sizes().map(|n| flat.by_ref().take(n).collect()).collect())
        .collect()
}

/// The cells of [`create_triso_lattice`] before they are made into universes.
pub(crate) struct TrisoCells {
    /// Per universe of the lattice (the empty one, which is `outer`, first):
    /// its cells, each with whether it is background.
    pub(crate) universes: Vec<Vec<(Cell, bool)>>,
    /// Per tile, natural order (x fastest), the universe it holds.
    pub(crate) tiles: Vec<usize>,
    /// Particles that reach outside the grid; their missing copies are not made.
    pub(crate) partly_outside: usize,
}

/// The binning and cells of [`create_triso_lattice`].
pub(crate) fn triso_cells(
    centres: &[Position],
    radius: f64,
    particle: &Universe,
    lower_left: [f64; 3],
    pitch: [f64; 3],
    shape: [usize; 3],
    background: &Material,
) -> TrisoCells {
    use crate::pebble_beds::triso_lattice as index;
    const PARTICLE: usize = usize::MAX;
    let out = index::create_triso_lattice(
        &index::Trisos { centres: centres.to_vec(), radius, universe: PARTICLE },
        &index::TrisoGrid { lower_left: Position::new(lower_left[0], lower_left[1], lower_left[2]), pitch, shape },
        0,
        None,
        index::TrisoLatticeBase { surface: 0, cell: 0, universe: 0, lattice_id: 0 },
    );
    let surfaces: Vec<Surface> = out
        .surfaces
        .iter()
        .map(|s| match s {
            SurfaceKind::XPlane(p) => XPlane(cm_exact(p.x0)),
            SurfaceKind::Sphere(p) => SphereAt([cm_exact(p.x0), cm_exact(p.y0), cm_exact(p.z0)], cm_exact(p.r)),
            _ => unreachable!("the TRISO lattice adds one x-plane and spheres"),
        })
        .collect();
    let region = |tokens: &[RegionToken]| {
        let mut stack: Vec<Region> = Vec::new();
        for t in tokens {
            let next = match t {
                RegionToken::HalfSpace { surface_idx, sense: HalfSpaceSense::Inside } => -&surfaces[*surface_idx],
                RegionToken::HalfSpace { surface_idx, sense: HalfSpaceSense::Outside } => !&surfaces[*surface_idx],
                RegionToken::Complement => !stack.pop().expect("an operand"),
                RegionToken::Intersection | RegionToken::Union => {
                    let b = stack.pop().expect("an operand");
                    let a = stack.pop().expect("an operand");
                    if matches!(t, RegionToken::Intersection) { a & b } else { a | b }
                }
            };
            stack.push(next);
        }
        stack.pop().unwrap_or_else(Region::all)
    };
    let universes = out
        .universes
        .iter()
        .map(|u| {
            u.cell_indices
                .iter()
                .map(|&ci| {
                    let c = &out.cells[ci];
                    match c.fill {
                        CellFill::Material(_) => (Cell::new(background, region(&c.region)), true),
                        CellFill::Universe(PARTICLE) => (Cell::new(particle, region(&c.region)).translation_at(c.translation), false),
                        _ => unreachable!("the TRISO lattice fills with background or particles"),
                    }
                })
                .collect()
        })
        .collect();
    TrisoCells { universes, tiles: out.lattice.universes, partly_outside: out.partly_outside }
}

/// The [`RectLattice`] over `tiles` (natural order: x fastest, y and z
/// ascending), written as planes of rows, top row first.
pub(crate) fn rect_from_natural(lower_left: [f64; 3], pitch: [f64; 3], shape: [usize; 3], tiles: &[Universe]) -> RectLattice {
    let [nx, ny, _] = shape;
    let planes: Vec<Vec<Vec<Universe>>> = tiles
        .chunks(nx * ny)
        .map(|plane| plane.chunks(nx).rev().map(<[Universe]>::to_vec).collect())
        .collect();
    RectLattice::from_cm(lower_left, pitch, planes)
}

/// `openmc.model.create_triso_lattice`: the tracking lattice for particles of
/// one radius. Each occupied tile is a universe of the background material and
/// the particle copies that overlap it; the lattice's `outer` is background.
///
/// `centres` and `radius` are in the frame of the cell the lattice fills,
/// `particle` is the universe of one particle centred at its origin (OpenMC's
/// `TRISO` fill), and `lower_left`, `pitch` and `shape` are the grid's.
/// Lengths are in cm, kept bit for bit. The binning and the order of
/// surfaces, cells and universes are
/// [`crate::pebble_beds::triso_lattice::create_triso_lattice`]'s.
#[must_use]
pub fn create_triso_lattice(
    centres: &[Position],
    radius: f64,
    particle: &Universe,
    lower_left: [f64; 3],
    pitch: [f64; 3],
    shape: [usize; 3],
    background: &Material,
) -> RectLattice {
    let parts = triso_cells(centres, radius, particle, lower_left, pitch, shape, background);
    let universes: Vec<Universe> = parts
        .universes
        .into_iter()
        .map(|cells| Universe::new(cells.into_iter().map(|c| c.0).collect()))
        .collect();
    let tiles: Vec<Universe> = parts.tiles.iter().map(|&u| universes[u].clone()).collect();
    rect_from_natural(lower_left, pitch, shape, &tiles).outer(&universes[0])
}

#[derive(Debug, Clone)]
struct HexData {
    center: [f64; 3],
    /// `[radial, axial]` \[cm\].
    pitch: [f64; 2],
    orientation: HexOrientation,
    /// Axial levels, bottom first; each is its rings, outermost first.
    levels: Vec<Vec<Vec<Universe>>>,
    outer: Option<Universe>,
    /// Built with a height ([`HexLattice::stacked`]): three-dimensional, also
    /// when it has one level.
    axial: bool,
    /// Creation order.
    serial: usize,
}

/// `openmc.HexLattice`. Clones are the same lattice.
#[derive(Debug, Clone)]
pub struct HexLattice(Arc<HexData>);

impl HexLattice {
    /// A two-dimensional lattice about `center` with flat-to-flat `pitch`.
    /// `universes` is OpenMC's ring order: the outermost ring first, the centre
    /// tile last, each ring clockwise from the top.
    ///
    /// # Panics
    ///
    /// Lowering panics if the ring sizes are not `6(n-1), ..., 6, 1`.
    #[must_use]
    pub fn new(center: [Length; 2], pitch: Length, universes: Vec<Vec<Universe>>) -> Self {
        let [x, y] = center.map(in_cm);
        HexLattice(Arc::new(HexData {
            center: [x, y, 0.0],
            pitch: [in_cm(pitch), 1.0],
            orientation: HexOrientation::Y,
            levels: vec![universes],
            outer: None,
            axial: false,
            serial: next_serial(),
        }))
    }

    /// A stacked (three-dimensional) lattice: `levels` from the **bottom** up,
    /// as [`RectLattice::new`] orders z; each level in [`HexLattice::new`]'s
    /// ring order. `pitch` is `[radial, axial]`.
    #[must_use]
    pub fn stacked(center: [Length; 3], pitch: [Length; 2], levels: Vec<Vec<Vec<Universe>>>) -> Self {
        HexLattice(Arc::new(HexData {
            center: center.map(in_cm),
            pitch: pitch.map(in_cm),
            orientation: HexOrientation::Y,
            levels,
            outer: None,
            axial: true,
            serial: next_serial(),
        }))
    }

    /// [`HexLattice::stacked`] with `center` and `[radial, axial]` `pitch`
    /// given in centimetres and kept bit for bit (computed values, which a
    /// round trip through `uom`'s metres can move by one ulp).
    #[must_use]
    pub fn from_cm(center: [f64; 3], pitch: f64, rings: Vec<Vec<Universe>>) -> Self {
        HexLattice(Arc::new(HexData { center, pitch: [pitch, 0.0], orientation: HexOrientation::Y, levels: vec![rings], outer: None, axial: false, serial: next_serial() }))
    }

    /// A stacked lattice from the deck's own centimetre numbers.
    pub fn stacked_from_cm(center: [f64; 3], pitch: [f64; 2], levels: Vec<Vec<Vec<Universe>>>) -> Self {
        HexLattice(Arc::new(HexData { center, pitch, orientation: HexOrientation::Y, levels, outer: None, axial: true, serial: next_serial() }))
    }

    /// `lattice.orientation = ...`; `Y` unless set, as OpenMC's.
    #[must_use]
    pub fn orientation(mut self, orientation: HexOrientation) -> Self {
        Arc::make_mut(&mut self.0).orientation = orientation;
        self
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
    HexLattice(HexLattice),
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

impl From<&HexLattice> for Fill {
    fn from(l: &HexLattice) -> Self {
        Fill::HexLattice(l.clone())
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
    translation_cm: Option<[f64; 3]>,
    rotation_degrees: Option<[f64; 3]>,
    id: Option<i32>,
    delta_majorant: Option<usize>,
    name: String,
    /// Creation order.
    serial: usize,
}

impl Cell {
    #[must_use]
    pub fn new(fill: impl Into<Fill>, region: Region) -> Self {
        Cell { fill: fill.into(), region, temperature_kelvin: None, translation_cm: None, rotation_degrees: None, id: None, delta_majorant: None, name: String::new(), serial: next_serial() }
    }

    /// **Delta track this cell and everything filling it**, against entry
    /// `majorant` of [`Model::majorants`] (its outer surface is still tracked).
    /// OpenMC has no counterpart. Unlike [`Universe::dh`], whose regions are
    /// numbered and bounded by the model, several cells may share one majorant
    /// and the caller supplies it.
    #[must_use]
    pub fn delta_tracked(mut self, majorant: usize) -> Self {
        self.delta_majorant = Some(majorant);
        self
    }

    /// `openmc.Cell(name=...)`; written to XML, unused in transport.
    #[must_use]
    pub fn name(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }

    /// `openmc.Cell(cell_id=...)`: a name for this cell that a cell tally
    /// filter can ask for ([`Geometry::cell_index`]).
    #[must_use]
    pub fn id(mut self, id: i32) -> Self {
        self.id = Some(id);
        self
    }

    /// `cell.translation = ...`, of a universe or lattice fill.
    #[must_use]
    pub fn translation(mut self, offset: [Length; 3]) -> Self {
        self.translation_cm = Some(offset.map(in_cm));
        self
    }

    /// [`Cell::translation`] given in centimetres as the engine stores it,
    /// for an offset written to more digits than survive `uom`'s metres
    /// (TRISO packing coordinates).
    #[must_use]
    pub fn translation_at(mut self, offset: Position) -> Self {
        self.translation_cm = Some([offset.x, offset.y, offset.z]);
        self
    }

    /// `cell.rotation = (phi, theta, psi)`: angles **in degrees** about `x`,
    /// `y` and `z`, of a universe or lattice fill. Plain numbers rather than
    /// `uom` angles because upstream builds the matrix from the degrees
    /// (`src/cell.cpp:64`), and a round trip through radians would not give the
    /// same bits.
    #[must_use]
    pub fn rotation_degrees(mut self, angles: [f64; 3]) -> Self {
        self.rotation_degrees = Some(angles);
        self
    }

    /// `cell.temperature = ...`, overriding the material's.
    #[must_use]
    pub fn temperature(mut self, temperature: ThermodynamicTemperature) -> Self {
        self.temperature_kelvin = Some(temperature.get::<kelvin>());
        self
    }
}

/// `openmc.Universe(cells=[...])`. Clones are the same universe.
///
/// Which variant it is decides how it is tracked under
/// [`TrackingMode::Hybrid`].
#[derive(Debug, Clone)]
pub enum Universe {
    /// Tracked surface to surface, as every OpenMC universe is.
    SurfaceTrack(SurfaceTrackUniverse),
    /// A double-heterogeneity region (particles in a matrix).
    Dh(DhCellUniverse),
}

/// The payload of [`Universe::SurfaceTrack`].
#[derive(Debug, Clone)]
pub struct SurfaceTrackUniverse(Arc<Vec<Cell>>, Option<i32>, usize);

/// The payload of [`Universe::Dh`]: the cells (usually a lattice of particles)
/// and how the region is transported.
#[derive(Debug, Clone)]
pub struct DhCellUniverse {
    cells: Arc<Vec<Cell>>,
    treatment: DhTreatment,
    id: Option<i32>,
    serial: usize,
}

impl Universe {
    /// A surface-tracked universe.
    #[must_use]
    pub fn new(cells: Vec<Cell>) -> Self {
        Universe::SurfaceTrack(SurfaceTrackUniverse(Arc::new(cells), None, next_serial()))
    }

    /// `openmc.Universe(universe_id=..)`. Unset, the universe takes its
    /// position in the lowered model.
    #[must_use]
    pub fn id(mut self, id: i32) -> Self {
        match &mut self {
            Universe::SurfaceTrack(u) => u.1 = Some(id),
            Universe::Dh(u) => u.id = Some(id),
        }
        self
    }

    fn user_id(&self) -> Option<i32> {
        match self {
            Universe::SurfaceTrack(u) => u.1,
            Universe::Dh(u) => u.id,
        }
    }

    /// A double-heterogeneity universe, delta tracked unless
    /// [`Universe::set_dh_tracking`] says otherwise.
    ///
    /// The delta-tracked region is the cell filled with this universe (its
    /// outer surface is still tracked). Where no cell fills it (the root, or a
    /// lattice tile) each of its own cells is one region.
    #[must_use]
    pub fn dh(cells: Vec<Cell>) -> Self {
        Universe::Dh(DhCellUniverse { cells: Arc::new(cells), treatment: DhTreatment::DeltaTracking, id: None, serial: next_serial() })
    }

    /// Choose the double-heterogeneity treatment of a [`Universe::Dh`].
    ///
    /// # Errors
    ///
    /// If this is not a DH universe, or for any treatment but
    /// [`DhTreatment::DeltaTracking`]: **the CSG transport does not run the
    /// others yet**. [`crate::dh_universe::DhUniverse::keff`] runs them for the
    /// pebble geometries it builds itself.
    pub fn set_dh_tracking(&mut self, treatment: DhTreatment) -> Result<(), String> {
        match self {
            Universe::SurfaceTrack(_) => Err(String::from("set_dh_tracking needs a Universe::dh")),
            Universe::Dh(dh) => match treatment {
                DhTreatment::DeltaTracking => {
                    dh.treatment = treatment;
                    Ok(())
                }
                other => Err(format!(
                    "{other:?} is not implemented in the CSG transport; only DeltaTracking is"
                )),
            },
        }
    }

    /// The DH treatment, or `None` for a surface-tracked universe.
    #[must_use]
    pub fn dh_tracking(&self) -> Option<DhTreatment> {
        match self {
            Universe::SurfaceTrack(_) => None,
            Universe::Dh(dh) => Some(dh.treatment),
        }
    }

    fn serial(&self) -> usize {
        match self {
            Universe::SurfaceTrack(u) => u.2,
            Universe::Dh(u) => u.serial,
        }
    }

    fn cells(&self) -> &Arc<Vec<Cell>> {
        match self {
            Universe::SurfaceTrack(u) => &u.0,
            Universe::Dh(u) => &u.cells,
        }
    }
}

/// `openmc.Geometry([cells])`.
#[derive(Debug, Clone)]
pub struct Geometry {
    root: Universe,
    materials: Vec<Material>,
    periodic: Vec<(Surface, Surface)>,
    albedo: Vec<(Surface, f64)>,
    /// Boundary conditions set after the surfaces are already used in regions.
    boundaries: Vec<(Surface, BoundaryType)>,
    /// Order the lowered cells and universes by their ids, not by traversal.
    id_order: bool,
    /// Parts to lower even where the root does not reach them.
    keep: Keep,
    /// Nuclides numbered before any material's ([`Geometry::nuclide_order`]).
    nuclide_order: Vec<String>,
    /// The thermal table of each position of `nuclide_order`, when it is a
    /// slot list ([`Geometry::nuclide_slots`]); else empty.
    slot_tables: Vec<Option<String>>,
    /// `(position, fraction)` for the partly bound positions of the slot list
    /// ([`Geometry::slot_fraction`]).
    slot_fractions: Vec<(usize, f64)>,
}

/// Surfaces, universes and lattices to lower even where no cell of the root
/// reaches them ([`Geometry::keeping`]).
#[derive(Debug, Clone, Default)]
pub(crate) struct Keep {
    pub(crate) surfaces: Vec<Surface>,
    /// In the order they are numbered: a lattice after any lattice its tiles
    /// hold.
    pub(crate) lattices: Vec<Fill>,
    pub(crate) universes: Vec<Universe>,
}

/// A [`Geometry`] lowered to the index-based types the transport runs.
#[derive(Debug, Clone)]
pub struct Lowered {
    pub geometry: CsgGeometry,
    pub materials: Vec<CsgMaterial>,
    /// `materials[..].components[..].nuclide_idx` indexes this list.
    pub nuclide_names: Vec<String>,
    /// Per delta-tracked DH region `i` (`TrackingMethod::Delta { majorant: i }`),
    /// the `(material, cell temperature)` pairs its majorant must bound.
    pub dh_regions: Vec<Vec<(usize, Option<f64>)>>,
    /// `(material, table, fraction)` for every [`Material::add_s_alpha_beta`].
    pub s_alpha_beta: Vec<(usize, String, f64)>,
    /// The thermal table of each of `nuclide_names` when the geometry was
    /// lowered onto [`Geometry::nuclide_slots`]; else empty.
    pub nuclide_tables: Vec<Option<String>>,
    /// `(position, fraction)` for the partly bound positions.
    pub slot_fractions: Vec<(usize, f64)>,
    /// [`Cell::id`] of each cell of `geometry`, in its order.
    pub cell_ids: Vec<Option<i32>>,
    /// The [`Surface`] each surface of `geometry` came from, in its order.
    pub surfaces: Vec<Surface>,
    /// Which objects each lowered index came from, for the XML export.
    pub(crate) origins: Origins,
}

/// The source object of each lowered index.
#[derive(Debug, Clone, Default)]
pub(crate) struct Origins {
    /// Creation order of each lowered cell.
    pub(crate) cells: Vec<usize>,
    /// [`Material`] identity of each lowered material.
    pub(crate) materials: Vec<usize>,
    /// [`Universe`] identity of each lowered universe.
    pub(crate) universes: Vec<usize>,
}

#[derive(Default)]
struct Lowering {
    surfaces: Vec<Surface>,
    materials: Vec<Material>,
    universes: Vec<Universe>,
    lattices: Vec<Fill>,
    /// Lowered universe index of each DH region.
    dh: Vec<usize>,
    lowered_lattices: Vec<CsgLattice>,
    nuclide_names: Vec<String>,
    cells: Vec<CsgCell>,
    cell_ids: Vec<Option<i32>>,
    cell_serials: Vec<usize>,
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
    /// Sort cells and universes by id (see [`Geometry::in_id_order`]);
    /// returns the root's new index.
    fn order_by_id(&mut self, root: usize) -> usize {
        let mut cells: Vec<usize> = (0..self.cells.len()).collect();
        cells.sort_by_key(|&i| self.cells[i].id);
        let mut universes: Vec<usize> = (0..self.lowered_universes.len()).collect();
        universes.sort_by_key(|&i| self.lowered_universes[i].id);
        let inverse = |order: &[usize]| {
            let mut new = vec![0; order.len()];
            for (n, &old) in order.iter().enumerate() {
                new[old] = n;
            }
            new
        };
        let (cell_at, universe_at) = (inverse(&cells), inverse(&universes));
        self.cell_ids = cells.iter().map(|&i| self.cell_ids[i]).collect();
        self.cell_serials = cells.iter().map(|&i| self.cell_serials[i]).collect();
        self.cells = cells.iter().map(|&i| self.cells[i].clone()).collect();
        for cell in &mut self.cells {
            if let CellFill::Universe(u) = &mut cell.fill {
                *u = universe_at[*u];
            }
        }
        self.lowered_universes = universes.iter().map(|&i| self.lowered_universes[i].clone()).collect();
        self.universes = universes.iter().map(|&i| self.universes[i].clone()).collect();
        for universe in &mut self.lowered_universes {
            for c in &mut universe.cell_indices {
                *c = cell_at[*c];
            }
        }
        for lattice in &mut self.lowered_lattices {
            match lattice {
                CsgLattice::Rect(l) => {
                    l.id += 1;
                    l.universes.iter_mut().chain(l.outer.iter_mut()).for_each(|u| *u = universe_at[*u]);
                }
                CsgLattice::Hex(l) => {
                    l.id += 1;
                    for u in &mut l.universes {
                        if let Ok(old) = usize::try_from(*u) {
                            *u = universe_at[old] as i32;
                        }
                    }
                    l.outer = l.outer.map(|u| universe_at[u]);
                }
            }
        }
        for u in &mut self.dh {
            *u = universe_at[*u];
        }
        universe_at[root]
    }

    /// Renumber the lowered surfaces in creation order (OpenMC's ID order).
    fn number_surfaces_by_creation(&mut self) {
        let mut order: Vec<usize> = (0..self.surfaces.len()).collect();
        order.sort_by_key(|&i| self.surfaces[i].1);
        let mut new_index = vec![0; order.len()];
        for (new, &old) in order.iter().enumerate() {
            new_index[old] = new;
        }
        for token in self.cells.iter_mut().flat_map(|cell| cell.region.iter_mut()) {
            if let RegionToken::HalfSpace { surface_idx, .. } = token {
                *surface_idx = new_index[*surface_idx];
            }
        }
        self.surfaces = order.iter().map(|&i| self.surfaces[i].clone()).collect();
    }

    /// Lower `universe` once, returning its index. The root is 0.
    fn universe(&mut self, universe: &Universe) -> usize {
        let before = self.universes.len();
        let index = index_of(&mut self.universes, universe, |a, b| Arc::ptr_eq(a.cells(), b.cells()));
        if index < before {
            return index;
        }
        self.lowered_universes.push(CsgUniverse { id: universe.user_id().unwrap_or(index as i32), cell_indices: Vec::new() });
        for cell in universe.cells().iter() {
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
            self.cells.push(CsgCell::material(cell.id.unwrap_or(slot as i32 + 1), region, 0, cell.temperature_kelvin));
            self.cell_ids.push(cell.id);
            self.cell_serials.push(cell.serial);
            self.lowered_universes[index].cell_indices.push(slot);
            let fill = match &cell.fill {
                Fill::Material(m) => {
                    CellFill::Material(index_of(&mut self.materials, m, |a, b| Arc::ptr_eq(&a.composition, &b.composition)))
                }
                Fill::Universe(u) => {
                    let inner = self.universe(u);
                    if u.dh_tracking().is_some() {
                        self.cells[slot].tracking = Some(self.delta_region(inner));
                    }
                    CellFill::Universe(inner)
                }
                Fill::Lattice(_) | Fill::HexLattice(_) => CellFill::Lattice(self.lattice(&cell.fill)),
                Fill::Void => CellFill::Void,
            };
            self.cells[slot].fill = fill;
            if let Some(majorant) = cell.delta_majorant {
                self.cells[slot].tracking = Some(TrackingMethod::Delta { majorant });
            }
            let [x, y, z] = cell.translation_cm.unwrap_or_default();
            self.cells[slot].translation = Position::new(x, y, z);
            self.cells[slot].rotation = cell.rotation_degrees.map(crate::geometry::cell::rotation_matrix_from_degrees);
        }
        index
    }

    /// The delta region whose extent holds the universe at `universe`.
    fn delta_region(&mut self, universe: usize) -> TrackingMethod {
        TrackingMethod::Delta { majorant: index_of(&mut self.dh, &universe, |a, b| a == b) }
    }

    /// A universe no cell fills (the root, or a lattice tile): if it is a DH
    /// universe, its own cells are the delta region.
    fn lower_unfilled(&mut self, universe: &Universe) -> usize {
        let index = self.universe(universe);
        if universe.dh_tracking().is_some() {
            let region = self.delta_region(index);
            for &c in &self.lowered_universes[index].cell_indices {
                self.cells[c].tracking = Some(region);
            }
        }
        index
    }

    /// Lower the lattice of `fill` once, returning its index.
    fn lattice(&mut self, fill: &Fill) -> usize {
        let before = self.lattices.len();
        let index = index_of(&mut self.lattices, fill, |a, b| match (a, b) {
            (Fill::Lattice(a), Fill::Lattice(b)) => Arc::ptr_eq(&a.0, &b.0),
            (Fill::HexLattice(a), Fill::HexLattice(b)) => Arc::ptr_eq(&a.0, &b.0),
            _ => false,
        });
        if index < before {
            return index;
        }
        // Reserve the slot: a tile may hold another lattice.
        self.lowered_lattices.push(CsgLattice::Rect(CsgRectLattice::new(
            index as i32,
            [0; 3],
            Position::ZERO,
            [1.0; 3],
            Vec::new(),
        )));
        let lowered = match fill {
            Fill::Lattice(lattice) => {
                let [x, y, z] = lattice.0.lower_left;
                let universes = lattice.0.universes.iter().map(|u| self.lower_unfilled(u)).collect();
                let mut lowered = CsgRectLattice::new(
                    index as i32,
                    lattice.0.shape,
                    Position::new(x, y, z),
                    lattice.0.pitch,
                    universes,
                );
                lowered.outer = lattice.0.outer.as_ref().map(|u| self.lower_unfilled(u));
                CsgLattice::Rect(lowered)
            }
            Fill::HexLattice(lattice) => {
                let data = &lattice.0;
                let mut levels = Vec::with_capacity(data.levels.len());
                for level in &data.levels {
                    let mut rings = Vec::with_capacity(level.len());
                    for ring in level {
                        rings.push(ring.iter().map(|u| self.lower_unfilled(u)).collect::<Vec<_>>());
                    }
                    levels.push(rings);
                }
                let outer = data.outer.as_ref().map(|u| self.lower_unfilled(u));
                let [x, y, z] = data.center;
                let center = Position::new(x, y, z);
                let (id, o, pitch) = (index as i32, data.orientation, data.pitch);
                CsgLattice::Hex(match levels.as_slice() {
                    [plane] if !data.axial => CsgHexLattice::from_rings(id, o, center, pitch[0], plane, outer),
                    stack => CsgHexLattice::from_rings_3d(id, o, center, pitch[0], pitch[1], stack, outer),
                })
            }
            Fill::Material(_) | Fill::Universe(_) | Fill::Void => {
                unreachable!("only lattice fills reach Lowering::lattice")
            }
        };
        self.lowered_lattices[index] = lowered;
        index
    }

    /// The `(material, cell temperature)` pairs inside the universe at `root`.
    fn materials_in(&self, root: usize) -> Vec<(usize, Option<f64>)> {
        let mut found = Vec::new();
        let mut seen = vec![false; self.lowered_universes.len()];
        let mut todo = vec![root];
        while let Some(u) = todo.pop() {
            if core::mem::replace(&mut seen[u], true) {
                continue;
            }
            for &c in &self.lowered_universes[u].cell_indices {
                let cell = &self.cells[c];
                match &cell.fill {
                    CellFill::Material(m) => {
                        index_of(&mut found, &(*m, cell.temperature), |a, b| a == b);
                    }
                    CellFill::Universe(inner) => todo.push(*inner),
                    CellFill::Lattice(l) => match &self.lowered_lattices[*l] {
                        CsgLattice::Rect(l) => todo.extend(l.universes.iter().copied().chain(l.outer)),
                        CsgLattice::Hex(l) => todo.extend(
                            l.universes.iter().filter_map(|&u| usize::try_from(u).ok()).chain(l.outer),
                        ),
                    },
                    CellFill::Void => {}
                }
            }
        }
        found
    }
}

impl Geometry {
    /// A geometry whose root universe holds `cells`.
    #[must_use]
    pub fn new(cells: Vec<Cell>) -> Self {
        Geometry::from_universe(Universe::new(cells))
    }

    /// `openmc.Geometry(universe)`: a geometry rooted at `root`.
    #[must_use]
    pub fn from_universe(root: Universe) -> Self {
        Geometry { root, materials: Vec::new(), periodic: Vec::new(), albedo: Vec::new(), boundaries: Vec::new(), id_order: false, keep: Keep::default(), nuclide_order: Vec::new(), slot_tables: Vec::new(), slot_fractions: Vec::new() }
    }

    /// `openmc.Materials([...])`: number these materials first, in this order.
    /// The order of the nuclides follows it, and OpenMC's URR random streams
    /// depend on that order, so a bit-for-bit comparison needs OpenMC's list.
    #[must_use]
    pub fn materials(mut self, materials: &[&Material]) -> Self {
        self.materials = materials.iter().map(|m| (*m).clone()).collect();
        self
    }

    /// `a.periodic_surface = b`: a particle leaving through one re-enters
    /// through the other. Parallel planes translate it; planes at an angle
    /// about a coordinate axis rotate it. A pair naming a surface no cell
    /// uses is ignored.
    #[must_use]
    pub fn periodic_surfaces(mut self, a: &Surface, b: &Surface) -> Self {
        self.periodic.push((a.clone(), b.clone()));
        self
    }

    /// `surface.albedo = a`: a reflective, white or periodic boundary sends
    /// back the fraction `a` of a particle's weight; the rest leaks.
    #[must_use]
    pub fn albedo(mut self, surface: &Surface, albedo: f64) -> Self {
        self.albedo.push((surface.clone(), albedo));
        self
    }

    /// Give a surface already used in regions its boundary condition (the
    /// assembly builder knows the outermost shape only at the end).
    pub(crate) fn boundary_of(mut self, surface: &Surface, boundary: BoundaryType) -> Self {
        self.boundaries.push((surface.clone(), boundary));
        self
    }

    /// Lower `keep` too: the assembly builder's arrays hold parts the model
    /// does not reach (a ball universe no tile uses, a site with no ball),
    /// and its census indexes them.
    pub(crate) fn keeping(mut self, keep: Keep) -> Self {
        self.keep = keep;
        self
    }

    /// Order the lowered cells and universes by id, and number lattices from
    /// 1, as the assembly builder's own arrays are (OpenMC, too, indexes by
    /// the order its XML lists, which is id order). Every cell and universe
    /// must have a distinct id.
    ///
    /// `openmc.Geometry` has no such option: it writes the XML and OpenMC's
    /// reader does the ordering.
    #[must_use]
    pub fn in_id_order(mut self) -> Self {
        self.id_order = true;
        self
    }

    /// The index a cell tally filter takes for the cell named `id`
    /// ([`Cell::id`]), or `None` if no cell of the geometry has that id.
    #[must_use]
    pub fn cell_index(&self, id: i32) -> Option<usize> {
        self.lower().cell_ids.iter().position(|&c| c == Some(id))
    }

    /// `openmc.SurfaceFilter([...])` over `surfaces`, in that order, or
    /// `None` if the geometry uses no such surface.
    #[must_use]
    pub fn surface_filter(&self, surfaces: &[&Surface]) -> Option<FilterKind> {
        let lowered = self.lower().surfaces;
        let surface_indices = surfaces
            .iter()
            .map(|s| lowered.iter().position(|x| Arc::ptr_eq(&x.0, &s.0)))
            .collect::<Option<Vec<usize>>>()?;
        Some(FilterKind::Surface(crate::tally::filter::SurfaceFilter { surface_indices }))
    }

    /// `openmc.CellFilter([...])` over the cells named `ids`, in that order.
    ///
    /// # Errors
    /// The first id no cell of the geometry has.
    pub fn cell_filter(&self, ids: &[i32]) -> Result<FilterKind, i32> {
        let cell_ids = self.lower().cell_ids;
        let mut indices = Vec::with_capacity(ids.len());
        for &id in ids {
            match cell_ids.iter().position(|&c| c == Some(id)) {
                Some(i) => indices.push(i),
                None => return Err(id),
            }
        }
        Ok(FilterKind::Cell(CellFilter { cell_indices: indices }))
    }

    /// `openmc.UniverseFilter(universes)`, or the position of the first
    /// universe the geometry does not hold.
    ///
    /// # Errors
    /// That position.
    pub fn universe_filter(&self, universes: &[&Universe]) -> Result<FilterKind, usize> {
        let mut l = Lowering::default();
        l.materials = self.materials.clone();
        let _root = l.lower_unfilled(&self.root);
        let mut indices = Vec::with_capacity(universes.len());
        for (n, wanted) in universes.iter().enumerate() {
            match l.universes.iter().position(|u| Arc::ptr_eq(u.cells(), wanted.cells())) {
                Some(i) => indices.push(i),
                None => return Err(n),
            }
        }
        Ok(FilterKind::Universe(crate::tally::filter::UniverseFilter { universe_indices: indices }))
    }

    /// `openmc.DistribcellFilter(id)`: one bin per instance of the cell named
    /// `id`, or `None` if no cell has that id or the universes form a cycle.
    #[must_use]
    pub fn distribcell_filter(&self, id: i32) -> Option<FilterKind> {
        let lowered = self.lower();
        let cell_idx = lowered.cell_ids.iter().position(|&c| c == Some(id))?;
        let offsets = crate::geometry::distribcell::DistribcellOffsets::build(&lowered.geometry, cell_idx).ok()?;
        Some(FilterKind::Distribcell(crate::tally::filter_extra::DistribcellFilter { cell_idx, n_instances: offsets.n_instances }))
    }

    /// `openmc.CellInstanceFilter`: one bin per `(cell id, instance)` pair.
    /// `Err` holds the id no cell has, or that could not be numbered.
    pub fn cell_instance_filter(&self, pairs: &[(i32, usize)]) -> Result<FilterKind, i32> {
        let lowered = self.lower();
        let mut tables: Vec<DistribcellOffsets> = Vec::new();
        let mut indexed = Vec::with_capacity(pairs.len());
        for &(id, instance) in pairs {
            let Some(cell) = lowered.cell_ids.iter().position(|&c| c == Some(id)) else {
                return Err(id);
            };
            if !tables.iter().any(|t| t.target == cell) {
                match DistribcellOffsets::build(&lowered.geometry, cell) {
                    Ok(table) => tables.push(table),
                    Err(_) => return Err(id),
                }
            }
            indexed.push((cell, instance));
        }
        Ok(FilterKind::CellInstance(crate::tally::filter_extra::CellInstanceFilter { pairs: indexed, tables }))
    }

    /// Number the nuclides in this order, before any a material adds. OpenMC
    /// has no counterpart; it keeps a model written by name running the same
    /// bits as one that indexed a fixed nuclide list (the unresolved-range
    /// random stream is keyed by nuclide index). A listed nuclide no material
    /// holds is still loaded.
    #[must_use]
    pub fn nuclide_order(mut self, names: &[&str]) -> Self {
        self.nuclide_order = names.iter().map(|&n| String::from(n)).collect();
        self
    }

    /// The nuclide list the run will be given, where each position holds one
    /// nuclide with one thermal treatment: lowering then places every
    /// material entry by `(nuclide, table)`
    /// ([`Material::bind_slots`]), `None` being the free-gas position.
    ///
    /// OpenMC has no equivalent: it binds tables to a whole material.
    #[must_use]
    pub fn nuclide_slots(mut self, slots: &[(&str, Option<&str>)]) -> Self {
        self.nuclide_order = slots.iter().map(|&(name, _)| String::from(name)).collect();
        self.slot_tables = slots.iter().map(|&(_, table)| table.map(String::from)).collect();
        self
    }

    /// Drop [`Geometry::nuclide_slots`] (and any [`Geometry::nuclide_order`]):
    /// nuclides are numbered as the materials name them and tables are the
    /// materials' own, as data loading needs.
    #[must_use]
    pub fn without_nuclide_slots(mut self) -> Self {
        self.nuclide_order.clear();
        self.slot_tables.clear();
        self.slot_fractions.clear();
        self
    }

    /// Say that position `index` of [`Geometry::nuclide_slots`] has its table
    /// on only `fraction` of the atoms, as in
    /// [`Material::add_s_alpha_beta_fraction`].
    #[must_use]
    pub fn slot_fraction(mut self, index: usize, fraction: f64) -> Self {
        self.slot_fractions.push((index, fraction));
        self
    }

    /// Lower to the transport's types. Surfaces, materials and nuclides are
    /// numbered in order of first use (nuclides after any
    /// [`Geometry::nuclide_order`]).
    #[must_use]
    pub fn lower(&self) -> Lowered {
        let mut l = Lowering::default();
        l.materials = self.materials.clone();
        l.nuclide_names = self.nuclide_order.clone();
        l.surfaces = self.keep.surfaces.clone();
        for lattice in &self.keep.lattices {
            l.lattice(lattice);
        }
        for universe in &self.keep.universes {
            l.universe(universe);
        }
        let root_universe = l.lower_unfilled(&self.root);
        l.number_surfaces_by_creation();
        let root_universe = if self.id_order { l.order_by_id(root_universe) } else { root_universe };
        for (surface, boundary) in &self.boundaries {
            if let Some(i) = l.surfaces.iter().position(|x| x.same(surface)) {
                l.surfaces[i] = l.surfaces[i].clone().boundary_type(*boundary);
            }
        }
        let dh_regions = l.dh.iter().map(|&u| l.materials_in(u)).collect();
        let materials: Vec<CsgMaterial> = if self.slot_tables.is_empty() {
            // Nuclides are numbered as OpenMC numbers them on reading the XML
            // this model writes: materials in id order. The number keys the
            // unresolved-resonance random stream.
            let mut by_id: Vec<usize> = (0..l.materials.len()).collect();
            by_id.sort_by_key(|&i| l.materials[i].composition.id.unwrap_or(i as i32 + 1));
            for i in by_id {
                for (name, _) in l.materials[i].atom_densities() {
                    index_of(&mut l.nuclide_names, &name, |a, b| a == b);
                }
            }
            let mut materials: Vec<CsgMaterial> = l
                .materials
                .iter()
                .enumerate()
                .map(|(i, m)| m.components_indexed(i as i32 + 1, |name| index_of(&mut l.nuclide_names, &String::from(name), |a, b| a == b)))
                .collect();
            // A second pass: a material may scatter isotropically off a nuclide
            // that a later material numbers.
            for (material, written) in materials.iter_mut().zip(&l.materials) {
                material.isotropic_in_lab = written.isotropic_indices(&l.nuclide_names);
            }
            materials
        } else {
            let fraction_of = |i: usize| self.slot_fractions.iter().find(|(k, _)| *k == i).map_or(1.0, |(_, f)| *f);
            let slot = |name: &str, table: Option<&str>, fraction: f64| {
                (0..self.slot_tables.len()).find(|&i| {
                    self.nuclide_order[i] == name && self.slot_tables[i].as_deref() == table && fraction_of(i) == fraction
                })
            };
            l.materials
                .iter()
                .enumerate()
                .map(|(i, m)| match m.bind_slots_fraction(slot) {
                    Ok(mut bound) => {
                        bound.id = m.composition.id.unwrap_or(i as i32 + 1);
                        bound
                    }
                    Err(e) => panic!("{e}"),
                })
                .collect()
        };
        // A material's temperature is its cells', when all of them declare the
        // same one (temperature is set on cells only). Cells that disagree
        // are bound at run time, `material::cell_temperature`.
        let mut materials = materials;
        for (i, material) in materials.iter_mut().enumerate() {
            let mut declared = l.cells.iter().filter(|c| matches!(c.fill, CellFill::Material(m) if m == i)).map(|c| c.temperature);
            let Some(Some(t)) = declared.next() else {
                continue;
            };
            if declared.all(|other| other.is_some_and(|o| o.to_bits() == t.to_bits())) {
                material.temperature_kelvin = t;
                Arc::make_mut(&mut material.composition).temperature_set = true;
            }
        }
        let position = |surfaces: &[Surface], s: &Surface| surfaces.iter().position(|x| Arc::ptr_eq(&x.0, &s.0));
        let pairs: Vec<(usize, usize)> = self
            .periodic
            .iter()
            .filter_map(|(a, b)| Some((position(&l.surfaces, a)?, position(&l.surfaces, b)?)))
            .collect();
        let albedos: Vec<(usize, f64)> =
            self.albedo.iter().filter_map(|(s, a)| Some((position(&l.surfaces, s)?, *a))).collect();
        let surfaces = l.surfaces.clone();
        for (a, b) in pairs {
            for (i, j) in [(a, b), (b, a)] {
                let paired = l.surfaces[i].clone().boundary_type(BoundaryType::PeriodicWith(j));
                l.surfaces[i] = paired;
            }
        }
        let origins = Origins {
            cells: l.cell_serials,
            materials: l.materials.iter().map(|m| Arc::as_ptr(&m.composition) as usize).collect(),
            universes: l.universes.iter().map(|u| Arc::as_ptr(u.cells()) as *const u8 as usize).collect(),
        };
        Lowered {
            origins,
            geometry: albedos.into_iter().fold(
                CsgGeometry::new(l.surfaces.iter().map(|s| (*s.0).clone()).collect(), l.cells, l.lowered_universes, l.lowered_lattices, root_universe),
                |g, (i, a)| g.with_albedo(i, a),
            ),
            materials,
            nuclide_names: l.nuclide_names,
            nuclide_tables: self.slot_tables.clone(),
            slot_fractions: self.slot_fractions.clone(),
            dh_regions,
            surfaces,
            s_alpha_beta: l
                .materials
                .iter()
                .enumerate()
                .flat_map(|(i, m)| m.composition.s_alpha_beta.iter().map(move |(t, fraction)| (i, t.clone(), *fraction)))
                .collect(),
            cell_ids: l.cell_ids,
        }
    }
}

// -------------------------------------------------------------------- model

/// How [`Model::run`] tracks particles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackingMode {
    /// Surface tracking (as OpenMC) everywhere except double-heterogeneity
    /// regions: [`Universe::Dh`] universes, and cells that declare
    /// `TrackingMethod::Delta` themselves. With none of those it is surface
    /// tracking throughout.
    #[default]
    Hybrid,
    /// Delta (Woodcock) tracking in the whole geometry, against one majorant
    /// over every material; every per-region declaration is ignored.
    ///
    /// **Correct, not fast:** the history loop still hands the particle back at
    /// the nearest surface of any level (`physics::delta_tracking::handoff`),
    /// so no surface is skipped yet.
    Delta,
}

/// How a k-eigenvalue run weights its fission sites.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum SourceWeighting {
    /// OpenMC's default: every site at weight 1 (or whatever
    /// `options.variance_reduction` already asks for).
    #[default]
    OpenMc,
    /// Uniform fission site weighting over a mesh (`settings.ufs_mesh`):
    /// more sites where the source is thin, each at a lower weight. Pair it
    /// with [`KNormalisation::SourceWeight`] for an unbiased `k`.
    UniformFissionSite(RegularMesh),
}

/// `openmc.Settings.cutoff`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cutoff {
    /// `'weight'`: roulette below this weight under survival biasing.
    pub weight: f64,
    /// `'weight_avg'`: the weight a roulette survivor is given.
    pub weight_avg: f64,
    /// `'energy_neutron'` \[eV\].
    pub energy_neutron: f64,
    /// `'time_neutron'` \[s\].
    pub time_neutron: f64,
}

/// `openmc.Settings.run_mode` (the two this crate runs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunMode {
    /// `'eigenvalue'`, OpenMC's default.
    #[default]
    Eigenvalue,
    /// `'fixed source'`.
    FixedSource,
}

/// `openmc.Settings.source`. Assign it with `.into()` from a [`SourceBox`], an
/// [`IndependentSource`], a list of them, or a [`FixedSource`].
#[derive(Debug, Clone)]
pub enum Source {
    /// An initial fission source uniform in a box. With
    /// `options.source_only_fissionable` it is kept where the material can
    /// fission (OpenMC's `fissionable` constraint); off by default, as OpenMC.
    /// ~~Always constrained.~~ **CORRECTED 2026-12-26** (gh:#2234): the run
    /// has followed the flag since 2026-12-24.
    /// Eigenvalue runs only: it has no energy distribution.
    Box(SourceBox),
    /// `openmc.IndependentSource`s. An eigenvalue run takes any number, chosen
    /// per particle by strength; a fixed-source run takes exactly one.
    Independent(Vec<IndependentSource>),
    /// A fixed source that is not an `IndependentSource`: a point, a box with
    /// one energy, or a recorded surface source. Fixed-source runs only.
    Fixed(FixedSource),
}

impl From<SourceBox> for Source {
    fn from(source: SourceBox) -> Self {
        Source::Box(source)
    }
}

impl From<IndependentSource> for Source {
    fn from(source: IndependentSource) -> Self {
        Source::Independent(alloc::vec![source])
    }
}

impl From<Vec<IndependentSource>> for Source {
    fn from(sources: Vec<IndependentSource>) -> Self {
        Source::Independent(sources)
    }
}

impl From<FixedSource> for Source {
    fn from(source: FixedSource) -> Self {
        match source {
            FixedSource::Independent(s) => Source::Independent(alloc::vec![(*s).clone()]),
            other => Source::Fixed(other),
        }
    }
}

impl Source {
    /// The box an eigenvalue run starts from. Zero for independent sources,
    /// which the drivers sample instead.
    ///
    /// # Panics
    ///
    /// For a [`Source::Fixed`], which no eigenvalue run can start from: a
    /// mistake in the model, not a condition of the run.
    fn eigenvalue_box(&self) -> SourceBox {
        match self {
            Source::Box(b) => *b,
            Source::Independent(_) => SourceBox { lower: Position::ZERO, upper: Position::ZERO },
            Source::Fixed(source) => panic!("an eigenvalue run cannot start from {source:?}; give a box or IndependentSource"),
        }
    }

    /// What a fixed-source run samples.
    ///
    /// # Panics
    ///
    /// For a box (no energy) or for more or fewer than one independent source,
    /// which the fixed-source driver does not run.
    fn fixed(&self) -> FixedSource {
        match self {
            Source::Fixed(source) => source.clone(),
            Source::Independent(s) if s.len() == 1 => FixedSource::from(s[0].clone()),
            other => panic!("a fixed-source run needs one source with an energy, not {other:?}"),
        }
    }
}

/// `openmc.Settings`, for a k-eigenvalue run.
#[derive(Debug, Clone)]
pub struct Settings {
    /// `openmc.Settings.run_mode`. [`Model::run`] runs an eigenvalue problem,
    /// [`Model::run_fixed_source`] a fixed-source one.
    pub run_mode: RunMode,
    /// Particles per batch.
    pub particles: usize,
    /// All batches, inactive ones included (OpenMC's meaning).
    pub batches: usize,
    pub inactive: usize,
    pub seed: u64,
    /// Sequential or multi-threaded; the result is the same, bit for bit.
    /// [`Settings::new`] takes every logical core, as OpenMC does.
    pub compute: ComputeType,
    /// `openmc.Settings.source`: the initial fission source of an eigenvalue
    /// run, or the source of a fixed-source run.
    pub source: Source,
    pub tracking: TrackingMode,
    /// Clamp continuum inelastic energies to the two-body bound (gh:#2195);
    /// `false` as OpenMC.
    pub two_body_cap: bool,
    /// How fission sites are weighted.
    pub source_weighting: SourceWeighting,
    /// What a generation's `k` is divided by.
    pub k_normalisation: KNormalisation,
    /// Fixed source only: cap on the live fission-secondary bank
    /// (`openmc.Settings.max_secondaries`).
    pub max_secondaries: usize,
    /// Fixed source only: also cap the secondaries transported per source
    /// particle in total (the runaway backstop, gh:#685); `false` is OpenMC.
    pub cumulative_secondary_cap: bool,
    /// Fixed source only: `openmc.Settings.shared_secondary_bank`.
    pub shared_secondary_bank: bool,
    /// `openmc.Settings.ptables`: unresolved-resonance probability tables.
    /// Read by [`Model::load_data`], as are the next two.
    pub ptables: bool,
    /// `openmc.Settings.temperature`.
    #[cfg(feature = "std")]
    pub temperature: crate::data_library::TemperatureSettings,
    /// `openmc.Settings.resonance_scattering`; `None` is off, as OpenMC.
    #[cfg(feature = "std")]
    pub resonance_scattering: Option<crate::data_library::ResonanceScattering>,
    /// `openmc.Settings.survival_biasing`.
    pub survival_biasing: bool,
    /// `openmc.Settings.cutoff`.
    pub cutoff: Cutoff,
    /// `openmc.Settings.create_fission_neutrons` (fixed source).
    pub create_fission_neutrons: bool,
    /// `openmc.Settings.weight_windows` (one set).
    pub weight_windows: Option<alloc::sync::Arc<crate::physics::weight_windows::WeightWindows>>,
    /// `openmc.Settings.weight_window_checkpoints['surface']`.
    pub weight_window_checkpoint_surface: bool,
    /// `openmc.Settings.max_lost_particles`.
    pub max_lost_particles: u64,
    /// `openmc.Settings.rel_max_lost_particles`.
    pub rel_max_lost_particles: f64,
    /// `openmc.Settings.keff_trigger`.
    pub keff_trigger: Option<crate::tally::trigger::Trigger>,
    /// `openmc.Settings.generations_per_batch`.
    pub generations_per_batch: usize,
    /// Every other knob. The fields above override its copies of them, so set
    /// the fields.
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
            compute: ComputeType::CpuMultiThread(ThreadCount::Auto),
            run_mode: RunMode::Eigenvalue,
            source: Source::Box(SourceBox { lower: Position::new(x0, y0, z0), upper: Position::new(x1, y1, z1) }),
            tracking: TrackingMode::Hybrid,
            two_body_cap: options.two_body_cap,
            source_weighting: SourceWeighting::OpenMc,
            k_normalisation: options.k_normalisation,
            max_secondaries: 10_000,
            cumulative_secondary_cap: false,
            shared_secondary_bank: false,
            survival_biasing: options.variance_reduction.survival_biasing,
            cutoff: Cutoff {
                weight: options.variance_reduction.weight_cutoff,
                weight_avg: options.variance_reduction.weight_survive,
                energy_neutron: options.variance_reduction.energy_cutoff_ev,
                time_neutron: options.variance_reduction.time_cutoff_s,
            },
            create_fission_neutrons: options.variance_reduction.create_fission_neutrons,
            weight_windows: options.variance_reduction.weight_windows.clone(),
            weight_window_checkpoint_surface: options.variance_reduction.weight_window_checkpoint_surface,
            max_lost_particles: options.max_lost_particles,
            rel_max_lost_particles: options.rel_max_lost_particles,
            keff_trigger: options.keff_trigger.clone(),
            generations_per_batch: options.generations_per_batch,
            options,
            ptables: true,
            #[cfg(feature = "std")]
            temperature: Default::default(),
            #[cfg(feature = "std")]
            resonance_scattering: None,
        }
    }

    /// Settings from a [`KeffSettings`] and a source, changing nothing.
    #[must_use]
    pub fn from_keff(options: &KeffSettings, source: impl Into<Source>) -> Self {
        Settings {
            run_mode: RunMode::Eigenvalue,
            particles: options.n_particles,
            batches: (options.n_inactive + options.n_active) / options.generations_per_batch.max(1),
            inactive: options.n_inactive / options.generations_per_batch.max(1),
            seed: options.seed,
            compute: options.compute,
            source: source.into(),
            tracking: TrackingMode::Hybrid,
            two_body_cap: options.two_body_cap,
            source_weighting: SourceWeighting::OpenMc,
            k_normalisation: options.k_normalisation,
            max_secondaries: 10_000,
            cumulative_secondary_cap: false,
            shared_secondary_bank: false,
            survival_biasing: options.variance_reduction.survival_biasing,
            cutoff: Cutoff {
                weight: options.variance_reduction.weight_cutoff,
                weight_avg: options.variance_reduction.weight_survive,
                energy_neutron: options.variance_reduction.energy_cutoff_ev,
                time_neutron: options.variance_reduction.time_cutoff_s,
            },
            create_fission_neutrons: options.variance_reduction.create_fission_neutrons,
            weight_windows: options.variance_reduction.weight_windows.clone(),
            weight_window_checkpoint_surface: options.variance_reduction.weight_window_checkpoint_surface,
            max_lost_particles: options.max_lost_particles,
            rel_max_lost_particles: options.rel_max_lost_particles,
            keff_trigger: options.keff_trigger.clone(),
            generations_per_batch: options.generations_per_batch,
            options: options.clone(),
            ptables: true,
            #[cfg(feature = "std")]
            temperature: Default::default(),
            #[cfg(feature = "std")]
            resonance_scattering: None,
        }
    }

    /// `particles` per batch, `batches` of which `inactive` are discarded,
    /// with no starting source yet ([`Settings::source`] sets it).
    #[must_use]
    pub fn eigenvalue(particles: usize, batches: usize, inactive: usize) -> Self {
        let source = SourceBox { lower: Position::ZERO, upper: Position::ZERO };
        let mut settings = Settings::from_keff(&KeffSettings::default(), source);
        settings.particles = particles;
        settings.batches = batches;
        settings.inactive = inactive;
        settings.compute = ComputeType::CpuSingleThread;
        settings
    }

    /// `run_mode = "fixed source"`: `batches` batches of `particles` source
    /// particles each. Set the source with [`Settings::source`].
    #[must_use]
    pub fn fixed_source(particles: usize, batches: usize) -> Self {
        Settings { run_mode: RunMode::FixedSource, ..Settings::eigenvalue(particles, batches, 0) }
    }

    /// `settings.source = ...`.
    #[must_use]
    pub fn source(mut self, source: impl Into<Source>) -> Self {
        self.source = source.into();
        self
    }

    /// The same settings with this random seed.
    #[must_use]
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// Replace every variance-reduction knob at once, the named fields
    /// included.
    pub fn set_variance_reduction(&mut self, vr: crate::physics::variance_reduction::VarianceReduction) {
        self.survival_biasing = vr.survival_biasing;
        self.cutoff = Cutoff {
            weight: vr.weight_cutoff,
            weight_avg: vr.weight_survive,
            energy_neutron: vr.energy_cutoff_ev,
            time_neutron: vr.time_cutoff_s,
        };
        self.create_fission_neutrons = vr.create_fission_neutrons;
        self.weight_windows = vr.weight_windows.clone();
        self.weight_window_checkpoint_surface = vr.weight_window_checkpoint_surface;
        self.options.variance_reduction = vr;
    }

    /// `options.variance_reduction` with the named fields on top.
    fn variance_reduction(&self) -> crate::physics::variance_reduction::VarianceReduction {
        let mut vr = self.options.variance_reduction.clone();
        vr.survival_biasing = self.survival_biasing;
        vr.weight_cutoff = self.cutoff.weight;
        vr.weight_survive = self.cutoff.weight_avg;
        vr.energy_cutoff_ev = self.cutoff.energy_neutron;
        vr.time_cutoff_s = self.cutoff.time_neutron;
        vr.create_fission_neutrons = self.create_fission_neutrons;
        vr.weight_windows = self.weight_windows.clone();
        vr.weight_window_checkpoint_surface = self.weight_window_checkpoint_surface;
        vr
    }

    /// What the fixed-source engine reads.
    pub(crate) fn fixed_source_engine(&self) -> FixedSourceSettings {
        FixedSourceSettings {
            n_particles: self.particles * self.batches,
            n_batches: self.batches,
            seed: self.seed,
            max_secondaries: self.max_secondaries,
            cumulative_secondary_cap: self.cumulative_secondary_cap,
            shared_secondary_bank: self.shared_secondary_bank,
            normalise_tallies: self.options.normalise_tallies,
            variance_reduction: self.variance_reduction(),
            seeding: self.options.seeding,
            two_body_cap: self.two_body_cap,
            tally_batch_log: self.options.tally_batch_log.clone(),
        }
    }

    fn keff_settings(&self) -> KeffSettings {
        let mut variance_reduction = self.variance_reduction();
        if let SourceWeighting::UniformFissionSite(mesh) = &self.source_weighting {
            variance_reduction.ufs_mesh = Some(mesh.clone());
        }
        KeffSettings {
            variance_reduction,
            two_body_cap: self.two_body_cap,
            k_normalisation: self.k_normalisation,
            max_lost_particles: self.max_lost_particles,
            rel_max_lost_particles: self.rel_max_lost_particles,
            keff_trigger: self.keff_trigger.clone(),
            generations_per_batch: self.generations_per_batch,
            n_particles: self.particles,
            // `KeffSettings` counts generations, OpenMC's settings batches.
            n_inactive: self.inactive * self.generations_per_batch.max(1),
            n_active: self.batches.saturating_sub(self.inactive) * self.generations_per_batch.max(1),
            seed: self.seed,
            compute: self.compute,
            external_source: match &self.source {
                Source::Independent(sources) => sources.clone(),
                _ => self.options.external_source.clone(),
            },
            ..self.options.clone()
        }
    }
}

/// A bare homogeneous sphere with a vacuum boundary, solved by the
/// analytic-geometry power iteration (not the CSG transport [`Model`] runs, so
/// the two differ bit for bit). The radius is a plain `f64` in cm so that the
/// bits reaching the solver are the caller's.
#[derive(Debug, Clone)]
pub struct BareSphere {
    pub radius_cm: f64,
    pub material: CsgMaterial,
    pub settings: KeffSettings,
}

impl BareSphere {
    #[must_use]
    pub fn new(radius_cm: f64, material: &CsgMaterial, settings: &KeffSettings) -> Self {
        BareSphere { radius_cm, material: material.clone(), settings: settings.clone() }
    }

    /// On the backend `settings.compute` names.
    #[must_use]
    pub fn run(&self, nuclides: &[Nuclide]) -> KeffResult {
        run_keff(self.radius_cm, &self.material, nuclides, &self.settings)
    }

    /// The event-based loop on the CPU, with a report per generation: the
    /// reference the GPU event loop is checked against.
    #[must_use]
    pub fn run_event_mirror_reports(&self, nuclides: &[Nuclide]) -> (KeffResult, Vec<EventGenerationReport>) {
        run_keff_event_cpu_mirror_reports(self.radius_cm, &self.material, nuclides, &self.settings)
    }

    /// GPU, batched per collision.
    #[cfg(all(feature = "std", not(target_os = "android")))]
    #[must_use]
    pub fn run_gpu_batched(&self, ctx: &GpuContext, nuclides: &[Nuclide]) -> KeffResult {
        run_keff_gpu_batched(ctx, self.radius_cm, &self.material, nuclides, &self.settings)
    }

    /// GPU, fused event loop.
    #[cfg(all(feature = "std", not(target_os = "android")))]
    #[must_use]
    pub fn run_gpu_event(&self, ctx: &GpuContext, nuclides: &[Nuclide]) -> KeffResult {
        run_keff_gpu_event(ctx, self.radius_cm, &self.material, nuclides, &self.settings)
    }

    /// [`Self::run_gpu_event`] with a report per generation.
    #[cfg(all(feature = "std", not(target_os = "android")))]
    #[must_use]
    pub fn run_gpu_event_reports(
        &self,
        ctx: &GpuContext,
        nuclides: &[Nuclide],
    ) -> (KeffResult, Vec<EventGenerationReport>) {
        run_keff_gpu_event_reports(ctx, self.radius_cm, &self.material, nuclides, &self.settings)
    }
}

/// `openmc.model.Model`: geometry, materials and settings; then
/// [`Model::run`]. **The one way to run a CSG k-eigenvalue problem.**
#[derive(Debug, Clone)]
pub struct Model {
    pub geometry: CsgGeometry,
    pub materials: Vec<CsgMaterial>,
    /// Nuclide names the materials index, for [`Model::load`]; empty for a
    /// model the library builds from an already lowered geometry.
    pub nuclide_names: Vec<String>,
    pub settings: Settings,
    /// Majorants for `TrackingMethod::Delta` regions declared in the CSG
    /// geometry itself; empty for none. Ignored when [`Model::dh_regions`] is
    /// not empty or under [`TrackingMode::Delta`]: both build their own.
    majorants: Vec<Majorant>,
    /// [`Lowered::dh_regions`]; empty without [`Universe::Dh`] universes.
    dh_regions: Vec<Vec<(usize, Option<f64>)>>,
    /// Mesh for the Shannon-entropy diagnostic.
    pub entropy_mesh: Option<RegularMesh>,
    /// [`Lowered::s_alpha_beta`].
    pub s_alpha_beta: Vec<(usize, String, f64)>,
    /// `model.tallies`: all scored in one run by [`Model::run_tallies`].
    pub tallies: Vec<Tally>,
    /// [`Lowered::nuclide_tables`].
    nuclide_tables: Vec<Option<String>>,
    /// [`Lowered::slot_fractions`], which data loading refuses.
    partial_slots: Vec<(usize, f64)>,
    /// The geometry as written, for [`Model::model_xml`]; `None` for a model
    /// made with [`Model::from_parts`].
    source_geometry: Option<Geometry>,
}

/// Why [`Model::run_tallies`] did not return a run.
#[derive(Debug, Clone)]
pub enum RunTalliesError {
    /// A combination of tallies and settings the drivers cannot score in one
    /// run (OpenMC can). Run them one at a time with [`Model::run_tallied`].
    NotSupported(String),
    /// As [`Model::run`].
    EmptyFissionBank(Box<EmptyFissionBank>),
}

impl core::fmt::Display for RunTalliesError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotSupported(why) => write!(f, "not supported in one run: {why}"),
            Self::EmptyFissionBank(e) => write!(f, "{e}"),
        }
    }
}

impl Model {
    /// A model of an existing CSG `geometry` and its `materials`, for the run
    /// modes that carry their own settings ([`Model::run_fixed_source`],
    /// [`Model::run_mg`]). Both are copied into the model.
    #[must_use]
    pub(crate) fn from_geometry(geometry: &CsgGeometry, materials: &[CsgMaterial]) -> Self {
        let source = SourceBox { lower: Position::ZERO, upper: Position::ZERO };
        Model::from_parts(geometry, materials, source, &KeffSettings::default())
    }

    /// The same model with `settings.source` replaced.
    #[must_use]
    pub fn with_source(&self, source: impl Into<Source>) -> Self {
        let mut model = self.clone();
        model.settings.source = source.into();
        model
    }

    /// Fixed-source run (`settings.run_mode = "fixed source"`) of
    /// `settings.source`. Deposits into `tally` if given.
    ///
    /// # Panics
    ///
    /// If `settings.source` is not one source with an energy distribution.
    pub fn run_fixed_source(&self, nuclides: &[Nuclide], tally: Option<&mut Tally>) -> FixedSourceResult {
        let (geometry, majorants) = self.tracked(nuclides);
        let settings = &self.settings.fixed_source_engine();
        let source = self.settings.source.fixed();
        run_fixed_source(
            geometry.as_ref().unwrap_or(&self.geometry), &self.materials, nuclides, &source, settings, tally,
            majorants.as_deref().unwrap_or(&self.majorants),
        )
    }

    /// [`Model::run_fixed_source`] with track capture (GitHub #271), a surface
    /// source bank and distribcell offset tables; see
    /// [`crate::physics::fixed_source`] for what each records.
    ///
    /// # Panics
    ///
    /// As [`Model::run_fixed_source`].
    pub fn run_fixed_source_traced(
        &self,
        nuclides: &[Nuclide],
        tally: Option<&mut Tally>,
        tracks: Option<&mut TrackRecorder>,
        surface_source: Option<&mut SurfaceSource>,
        offsets: Option<&DistribcellOffsets>,
    ) -> FixedSourceResult {
        let (geometry, majorants) = self.tracked(nuclides);
        let settings = &self.settings.fixed_source_engine();
        let source = self.settings.source.fixed();
        run_fixed_source_traced(
            geometry.as_ref().unwrap_or(&self.geometry), &self.materials, nuclides, &source, settings, tally,
            tracks, surface_source, offsets, majorants.as_deref().unwrap_or(&self.majorants),
        )
    }

    /// `openmc.run(restart_file=...)`: run `particle` again from its source
    /// site, with its secondaries, recording it on `tracks`. No tally is
    /// scored and `keff` is 1, as upstream
    /// ([`crate::physics::particle_restart`]).
    pub fn run_particle_restart(&self, nuclides: &[Nuclide], particle: &crate::physics::lost::LostParticle, tracks: &mut TrackRecorder) {
        use crate::physics::particle_restart::{run_particle_restart, RestartRun};
        let (geometry, majorants) = self.tracked(nuclides);
        let run = match self.settings.run_mode {
            RunMode::Eigenvalue => RestartRun::Eigenvalue,
            RunMode::FixedSource => RestartRun::FixedSource { shared_secondaries: self.settings.shared_secondary_bank },
        };
        run_particle_restart(
            geometry.as_ref().unwrap_or(&self.geometry), &self.materials, nuclides,
            majorants.as_deref().unwrap_or(&self.majorants), &self.settings.keff_settings(), run,
            self.settings.max_secondaries, particle, tracks,
        );
    }

    /// Three-group reaction rates and the six factors. The power-iteration
    /// settings and the source box come from `config`, not `self.settings`.
    ///
    /// # Errors
    ///
    /// [`ReactorPhysicsError`], as the report documents.
    pub fn run_reactor_physics(
        &self,
        nuclides: &[Nuclide],
        config: &ReactorPhysicsConfig,
    ) -> Result<ReactorPhysicsReport, ReactorPhysicsError> {
        run_keff_reactor_physics(&self.geometry, &self.materials, nuclides, config)
    }

    /// Differential tally derivatives of a fixed-source run (GitHub #260).
    /// Surface tracked, whatever `settings.tracking` says.
    ///
    /// # Errors
    ///
    /// A `spec` the run cannot differentiate.
    pub fn run_fixed_source_derivative(
        &self,
        nuclides: &[Nuclide],
        spec: &DerivativeSpec,
    ) -> Result<DerivativeResult, String> {
        let source = self.settings.source.fixed();
        run_fixed_source_derivative(&self.geometry, &self.materials, nuclides, &source, &self.settings, spec)
    }

    /// The flux score of one material and its derivative, fixed source.
    /// Surface tracked.
    ///
    /// # Errors
    ///
    /// As [`Model::run_fixed_source_derivative`].
    pub fn run_flux_derivative(
        &self,
        nuclides: &[Nuclide],
        derivative: &TallyDerivative,
        score_material: usize,
    ) -> Result<FluxDerivativeResult, String> {
        let source = self.settings.source.fixed();
        run_fixed_source_flux_derivative(
            &self.geometry, &self.materials, nuclides, &source, &self.settings, derivative, score_material,
        )
    }

    /// Differential tally derivatives of a k-eigenvalue run, with the source in
    /// `settings.source` and the model's own [`Model::majorants`].
    ///
    /// # Errors
    ///
    /// As [`Model::run_fixed_source_derivative`].
    pub fn run_keff_derivative(
        &self,
        nuclides: &[Nuclide],
        spec: &DerivativeSpec,
    ) -> Result<DerivativeResult, String> {
        run_keff_derivative(
            &self.geometry, &self.materials, nuclides, &self.majorants, self.settings.source.eigenvalue_box(),
            &self.settings.keff_settings(), spec,
        )
    }

    /// Multigroup k-eigenvalue run (`settings.energy_mode = "multi-group"`):
    /// cell fills index `lib`, and the source starts in `settings.source`.
    pub fn run_mg(&self, lib: &MgxsLibrary) -> KeffResult {
        let settings = &MgSettings {
            n_particles: self.settings.particles,
            n_inactive: self.settings.inactive,
            n_active: self.settings.batches.saturating_sub(self.settings.inactive),
            seed: self.settings.seed,
        };
        let (geometry, regions) = self.delta_regions(lib.materials.len());
        let majorants: Vec<Vec<f64>> = regions
            .iter()
            .map(|pairs| {
                let groups = pairs.first().map_or(0, |&(m, _)| lib.material(m).n_groups);
                (0..groups)
                    .map(|g| pairs.iter().map(|&(m, _)| lib.material(m).total[g]).fold(0.0, f64::max))
                    .collect()
            })
            .collect();
        run_keff_mg(geometry.as_ref().unwrap_or(&self.geometry), lib, self.settings.source.eigenvalue_box(), settings, &majorants)
    }

    /// A model of a `geometry` written with this module's types.
    #[must_use]
    pub fn new(geometry: Geometry, settings: Settings) -> Self {
        let lowered = geometry.clone().lower();
        #[cfg_attr(not(feature = "std"), allow(unused_mut))]
        let mut materials = lowered.materials;
        // `settings.temperature['default']`, for materials and cells that set
        // no temperature.
        #[cfg(feature = "std")]
        for material in materials.iter_mut().filter(|m| !m.composition.temperature_set) {
            material.temperature_kelvin = settings.temperature.default_kelvin;
        }
        Model {
            geometry: lowered.geometry,
            materials,
            nuclide_names: lowered.nuclide_names,
            dh_regions: lowered.dh_regions,
            nuclide_tables: lowered.nuclide_tables,
            partial_slots: lowered.slot_fractions,
            settings,
            majorants: Vec::new(),
            entropy_mesh: None,
            s_alpha_beta: lowered.s_alpha_beta,
            tallies: Vec::new(),
            source_geometry: Some(geometry),
        }
    }

    /// This model running `materials`, which number their nuclides by list
    /// position: for the assembly builder, whose list can hold one nuclide at
    /// two temperatures. The model can then no longer be written as XML,
    /// since the materials it was built from are not the ones it runs.
    #[must_use]
    pub(crate) fn with_transport_materials(mut self, materials: &[CsgMaterial]) -> Self {
        self.materials = materials.to_vec();
        self.source_geometry = None;
        self
    }

    /// A model of an index-based geometry and its materials.
    #[must_use]
    pub(crate) fn from_parts(
        geometry: &CsgGeometry,
        materials: &[CsgMaterial],
        source: SourceBox,
        settings: &KeffSettings,
    ) -> Self {
        Model {
            geometry: geometry.clone(),
            materials: materials.to_vec(),
            nuclide_names: Vec::new(),
            dh_regions: Vec::new(),
            nuclide_tables: Vec::new(),
            partial_slots: Vec::new(),
            settings: Settings::from_keff(settings, source),
            majorants: Vec::new(),
            entropy_mesh: None,
            s_alpha_beta: Vec::new(),
            tallies: Vec::new(),
            source_geometry: None,
        }
    }

    /// The index-based geometry and materials this model runs, with any
    /// S(α,β) substitution [`Self::load_with_thermal`] made.
    #[must_use]
    pub fn parts(&self) -> (&CsgGeometry, &[CsgMaterial]) {
        (&self.geometry, &self.materials)
    }

    /// Load `names` as well as the materials' nuclides, after them, as
    /// OpenMC does for nuclides only a tally names (`Tally::set_nuclides`).
    ///
    /// Call it before [`Self::load`] or [`Self::load_with_thermal`]: the
    /// URR random stream is keyed by nuclide index, and an S(α,β) copy of a
    /// nuclide (which OpenMC does not make) must come after these (gh:#2201).
    #[must_use]
    pub fn also_load(mut self, names: &[&str]) -> Self {
        for name in names {
            if !self.nuclide_names.iter().any(|n| n == name) {
                self.nuclide_names.push((*name).into());
            }
        }
        self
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

    /// The same model with these settings.
    #[must_use]
    pub fn with_settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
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

    /// Load the nuclides [`Model::nuclide_names`] lists, at the temperatures
    /// of the cells, as OpenMC does: `load(name, table, kelvin)` is called once for every temperature
    /// a nuclide is needed at. `table` is the thermal table of the position
    /// for a geometry lowered onto [`Geometry::nuclide_slots`], else `None`. A cell without a temperature keeps its
    /// material's (the default, 293.6 K, when none was set).
    ///
    /// A material used at several temperatures is copied, one copy per extra
    /// temperature, after the written materials; a nuclide needed at several
    /// temperatures takes one position per temperature, in ascending order.
    /// With one temperature everywhere no position moves.
    ///
    /// Call it once, before running. For materials with thermal tables use
    /// [`Model::load_with_thermal`]. A nuclide needed at several temperatures
    /// takes several positions here, where OpenMC keeps one; for bit parity
    /// with OpenMC on such a model use [`Model::load_data`].
    ///
    /// # Errors
    ///
    /// The first error `load` returns, as text; or a material that names a
    /// thermal table.
    pub fn load<E: core::fmt::Display>(
        &mut self,
        load: impl FnMut(&str, Option<&str>, f64) -> Result<Nuclide, E>,
    ) -> Result<Vec<Nuclide>, String> {
        if let Some((_, table, _)) = self.s_alpha_beta.first() {
            return Err(format!("a material names {table}: use load_with_thermal"));
        }
        self.load_with_thermal(load, |table, _| Err::<(ThermalScattering, Vec<String>), _>(format!("no loader for {table}")))
    }

    /// [`Model::load`], then load the S(alpha, beta) tables the materials name
    /// and bind them: `thermal(table, kelvin)` returns a table at that
    /// temperature and the names of the nuclides it binds (`c_H_in_H2O` binds
    /// `H1`). Those a material does not hold are skipped.
    ///
    /// # Errors
    ///
    /// A loader's error, a table that binds no nuclide of its material, or
    /// [`assign_material_sab`]'s.
    pub fn load_with_thermal<E: core::fmt::Display, T: core::fmt::Display>(
        &mut self,
        mut load: impl FnMut(&str, Option<&str>, f64) -> Result<Nuclide, E>,
        mut thermal: impl FnMut(&str, f64) -> Result<(ThermalScattering, Vec<String>), T>,
    ) -> Result<Vec<Nuclide>, String> {
        // One material per (material, temperature) its cells use.
        let written = self.materials.len();
        let mut used: Vec<Vec<(u64, usize)>> = vec![Vec::new(); written];
        for cell in &mut self.geometry.cells {
            let CellFill::Material(m) = cell.fill else {
                continue;
            };
            // `settings.temperature['default']` for a material nothing set one on.
            #[cfg(feature = "std")]
            let unset = if self.materials[m].composition.temperature_set {
                self.materials[m].temperature_kelvin
            } else {
                self.settings.temperature.default_kelvin
            };
            #[cfg(not(feature = "std"))]
            let unset = self.materials[m].temperature_kelvin;
            let t = cell.temperature.unwrap_or(unset);
            let index = match used[m].iter().find(|u| u.0 == t.to_bits()) {
                Some(u) => u.1,
                None => {
                    let index = if used[m].is_empty() {
                        m
                    } else {
                        self.materials.push(self.materials[m].clone());
                        self.materials.len() - 1
                    };
                    self.materials[index].temperature_kelvin = t;
                    used[m].push((t.to_bits(), index));
                    index
                }
            };
            cell.fill = CellFill::Material(index);
            cell.temperature = Some(t);
        }
        // A copy of a material keeps its tables and its delta-tracked regions.
        let copies = |m: usize| used.get(m).into_iter().flatten().map(|u| u.1).filter(move |&i| i != m);
        for (material, table, fraction) in self.s_alpha_beta.clone() {
            self.s_alpha_beta.extend(copies(material).map(|i| (i, table.clone(), fraction)));
        }
        for region in &mut self.dh_regions {
            for (material, temperature) in region.clone() {
                region.extend(copies(material).map(|i| (i, temperature)));
            }
        }
        if !self.partial_slots.is_empty() {
            return Err("a slot list with partly bound positions cannot be loaded from data: state the tables on the materials".into());
        }
        // One nuclide position per (nuclide, temperature).
        let mut temperatures: Vec<Vec<f64>> = vec![Vec::new(); self.nuclide_names.len()];
        for material in &self.materials {
            for c in &material.components {
                let list = &mut temperatures[c.nuclide_idx];
                if !list.iter().any(|t| t.to_bits() == material.temperature_kelvin.to_bits()) {
                    list.push(material.temperature_kelvin);
                }
            }
        }
        let fallback = self.materials.first().map_or(293.6, |m| m.temperature_kelvin);
        let mut names = Vec::new();
        let mut entries: Vec<f64> = Vec::new();
        let mut first = Vec::with_capacity(temperatures.len());
        let mut tables_of: Vec<Option<String>> = Vec::new();
        for (k, (name, list)) in self.nuclide_names.iter().zip(&mut temperatures).enumerate() {
            if list.is_empty() {
                list.push(fallback);
            }
            list.sort_by(f64::total_cmp);
            first.push(entries.len());
            for &t in list.iter() {
                names.push(name.clone());
                entries.push(t);
                tables_of.push(self.nuclide_tables.get(k).cloned().flatten());
            }
        }
        let moved = |k: usize, t: f64| {
            first[k] + temperatures[k].iter().position(|x| x.to_bits() == t.to_bits()).unwrap_or(0)
        };
        for material in &mut self.materials {
            let t = material.temperature_kelvin;
            for c in &mut material.components {
                *c = NuclideComponent::new(moved(c.nuclide_idx, t), c.atom_density);
            }
            for k in &mut material.isotropic_in_lab {
                *k = moved(*k, t);
            }
        }
        let mut nuclides = Vec::with_capacity(names.len());
        for ((name, &t), table) in names.iter().zip(&entries).zip(&tables_of) {
            match load(name, table.as_deref(), t) {
                Ok(n) => nuclides.push(n),
                Err(e) => return Err(format!("{e}")),
            }
        }
        self.nuclide_names = names;
        if !self.nuclide_tables.is_empty() {
            self.nuclide_tables = tables_of;
        }
        // Each table at each temperature its materials are at.
        let mut keys: Vec<(String, u64)> = Vec::new();
        let mut tables = Vec::new();
        let mut bound = Vec::new();
        for (material, table, fraction) in &self.s_alpha_beta {
            let t = self.materials[*material].temperature_kelvin;
            let key = (table.clone(), t.to_bits());
            let index = match keys.iter().position(|k| *k == key) {
                Some(i) => i,
                None => {
                    tables.push(match thermal(table, t) {
                        Ok(loaded) => loaded,
                        Err(e) => return Err(format!("{table} at {t} K: {e}")),
                    });
                    keys.push(key);
                    tables.len() - 1
                }
            };
            let before = bound.len();
            // In the table's order, which fixes the bound copies' positions.
            for bound_name in &tables[index].1 {
                let held = self.materials[*material].components.iter().find(|c| self.nuclide_names[c.nuclide_idx] == *bound_name);
                if let Some(c) = held {
                    bound.push(MaterialSab { material: *material, nuclide: c.nuclide_idx, table: index, fraction: *fraction });
                }
            }
            if bound.len() == before {
                return Err(format!("{table} binds no nuclide of material {material}"));
            }
        }
        if bound.is_empty() {
            return Ok(nuclides);
        }
        let tables: Vec<ThermalScattering> = tables.into_iter().map(|t| t.0).collect();
        match assign_material_sab(&self.materials, &nuclides, &tables, &bound) {
            Ok((materials, nuclides)) => {
                self.materials = materials;
                Ok(nuclides)
            }
            Err(e) => Err(format!("{e}")),
        }
    }

    /// Bind the materials' tables to `nuclides`, one position per
    /// [`Model::nuclide_names`] entry. A nuclide holding several temperatures
    /// stays one position, as in OpenMC; [`Model::load_data`] uses this.
    pub(crate) fn bind_thermal<E: core::fmt::Display>(
        &mut self,
        nuclides: Vec<Nuclide>,
        mut thermal: impl FnMut(&str) -> Result<(ThermalScattering, Vec<String>), E>,
    ) -> Result<Vec<Nuclide>, String> {
        let mut names: Vec<&String> = Vec::new();
        let mut tables = Vec::new();
        let mut entries = Vec::new();
        for (material, table, fraction) in &self.s_alpha_beta {
            let index = match names.iter().position(|n| *n == table) {
                Some(i) => i,
                None => {
                    names.push(table);
                    tables.push(match thermal(table) {
                        Ok(loaded) => loaded,
                        Err(e) => return Err(format!("{table}: {e}")),
                    });
                    tables.len() - 1
                }
            };
            let before = entries.len();
            for bound in &tables[index].1 {
                let Some(nuclide) = self.nuclide_names.iter().position(|n| n == bound) else {
                    continue;
                };
                if self.materials[*material].components.iter().any(|c| c.nuclide_idx == nuclide) {
                    entries.push(MaterialSab { material: *material, nuclide, table: index, fraction: *fraction });
                }
            }
            if entries.len() == before {
                return Err(format!("{table} binds no nuclide of material {material}"));
            }
        }
        let tables: Vec<ThermalScattering> = tables.into_iter().map(|t| t.0).collect();
        match assign_material_sab(&self.materials, &nuclides, &tables, &entries) {
            Ok((materials, nuclides)) => {
                self.materials = materials;
                Ok(nuclides)
            }
            Err(e) => Err(format!("{e}")),
        }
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
        let result = self.drive(nuclides, tally, leak_edges, leak_bins, None, on_generation);
        check_fission_bank_survived(&self.settings.keff_settings(), result)
    }

    /// `model.run()` with `model.tallies`: one run scores every tally, each
    /// with the bits it has when run alone with [`Model::run_tallied`]. Each
    /// tally's bins are reset first and hold the results afterwards.
    ///
    /// One tally may have triggers, an IFP score or a `DistribcellFilter`.
    ///
    /// # Errors
    ///
    /// [`RunTalliesError::NotSupported`] for two such tallies, a tally
    /// derivative, or more than one tally with delta tracking, a state point,
    /// a restart or a batch log; otherwise as [`Model::run`].
    pub fn run_tallies(&mut self, nuclides: &[Nuclide]) -> Result<KeffResult, RunTalliesError> {
        let unsupported = |why: &str| Err(RunTalliesError::NotSupported(why.into()));
        let needs_to_lead = |t: &Tally| {
            !t.triggers.is_empty()
                || t.has_ifp_score()
                || t.filters.iter().any(|f| matches!(f, FilterKind::Distribcell(_)))
        };
        let mut leading = self.tallies.iter().enumerate().filter(|(_, t)| needs_to_lead(t));
        let lead = leading.next().map_or(0, |(i, _)| i);
        if leading.next().is_some() {
            return unsupported("two tallies with triggers, IFP scores or a DistribcellFilter");
        }
        if self.tallies.len() > 1 {
            let s = self.settings.keff_settings();
            if !self.dh_regions.is_empty() || !self.majorants.is_empty() || self.settings.tracking == TrackingMode::Delta {
                return unsupported("several tallies with delta tracking");
            }
            if s.state_point.is_some() || s.restart.is_some() || s.tally_batch_log.is_some() {
                return unsupported("several tallies with a state point, restart or batch log");
            }
            if self.tallies.iter().any(|t| t.derivative.is_some()) {
                return unsupported("a tally derivative");
            }
        }
        let mut tallies = core::mem::take(&mut self.tallies);
        if tallies.is_empty() {
            return match self.run(nuclides) {
                Ok(result) => Ok(result),
                Err(e) => Err(RunTalliesError::EmptyFissionBank(Box::new(e))),
            };
        }
        let mut first = tallies.remove(lead);
        first.bins = vec![TallyBin::default(); first.n_bins()];
        let mut extra = ExtraScoring::new().per_history();
        for tally in tallies {
            extra.add_tally(tally);
        }
        let others = if extra.tallies().is_empty() { None } else { Some(&mut extra) };
        let result = self.drive(nuclides, Some(&mut first), &[], None, others, |_| {});
        let mut tallies = extra.into_tallies();
        tallies.insert(lead, first);
        self.tallies = tallies;
        match check_fission_bank_survived(&self.settings.keff_settings(), result) {
            Ok(result) => Ok(result),
            Err(e) => Err(RunTalliesError::EmptyFissionBank(Box::new(e))),
        }
    }

    /// The geometry `settings.tracking` runs (`None` for the model's own) and,
    /// per delta region it declares, the `(material, temperature)` pairs that
    /// region's majorant must bound.
    #[allow(clippy::type_complexity)]
    fn delta_regions(&self, n_materials: usize) -> (Option<CsgGeometry>, Vec<Vec<(usize, Option<f64>)>>) {
        match self.settings.tracking {
            TrackingMode::Hybrid => (None, self.dh_regions.clone()),
            TrackingMode::Delta => {
                let mut geometry = self.geometry.clone();
                for cell in &mut geometry.cells {
                    cell.tracking = None;
                }
                for &c in &geometry.universes[geometry.root_universe].cell_indices {
                    geometry.cells[c].tracking = Some(TrackingMethod::Delta { majorant: 0 });
                }
                let mut pairs: Vec<(usize, Option<f64>)> = (0..n_materials).map(|m| (m, None)).collect();
                for cell in &self.geometry.cells {
                    if let (CellFill::Material(m), Some(t)) = (&cell.fill, cell.temperature) {
                        pairs.push((*m, Some(t)));
                    }
                }
                (Some(geometry), vec![pairs])
            }
        }
    }

    /// The geometry and majorants of a continuous-energy run on `nuclides`;
    /// `None` for "the model's own".
    fn tracked(&self, nuclides: &[Nuclide]) -> (Option<CsgGeometry>, Option<Vec<Majorant>>) {
        let (geometry, regions) = self.delta_regions(self.materials.len());
        if regions.is_empty() {
            return (geometry, None);
        }
        let majorants = regions
            .iter()
            .map(|pairs| {
                let materials: Vec<CsgMaterial> = pairs
                    .iter()
                    .map(|&(m, temperature)| {
                        let mut material = self.materials[m].clone();
                        if let Some(t) = temperature {
                            material.temperature_kelvin = t;
                        }
                        material
                    })
                    .collect();
                Majorant::bounding(&materials, nuclides, 1.0e-4, 2.0e7, 4096, 32, 0.3)
            })
            .collect();
        (geometry, Some(majorants))
    }

    fn drive<G: FnMut(GenerationProgress) + Send>(
        &self,
        nuclides: &[Nuclide],
        tally: Option<&mut Tally>,
        leak_edges: &[f64],
        leak_bins: Option<&mut Vec<TallyBin>>,
        extra: Option<&mut ExtraScoring>,
        mut on_generation: G,
    ) -> KeffResult {
        let settings = self.settings.keff_settings();
        let (geometry, majorants) = self.tracked(nuclides);
        let geometry = geometry.as_ref().unwrap_or(&self.geometry);
        let majorants = majorants.as_deref().unwrap_or(&self.majorants);
        // Only the sequential driver takes or resumes a state point, so a run
        // that asks for either goes there whatever backend it names.
        let compute = if settings.state_point.is_some() || settings.restart.is_some() {
        // A mistake in the calling program, so a panic: OpenMC would run the
        // fixed-source problem, which this method cannot return.
        assert_eq!(self.settings.run_mode, RunMode::Eigenvalue, "Model::run is an eigenvalue run; use run_fixed_source");
            ComputeType::CpuSingleThread
        } else {
            settings.compute
        };
        let threads = match compute {
            ComputeType::CpuSingleThread => {
                return run_keff_csg_seq_progress(
                    geometry,
                    &self.materials,
                    nuclides,
                    majorants,
                    self.entropy_mesh.as_ref(),
                    self.settings.source.eigenvalue_box(),
                    &settings,
                    tally,
                    leak_edges,
                    leak_bins,
                    extra,
                    &mut on_generation,
                );
            }
            ComputeType::CpuMultiThread(threads) => threads,
            // There is no GPU kernel for general CSG geometry.
            ComputeType::Gpu => ThreadCount::Auto,
        };
        run_keff_csg_par_progress(
            geometry,
            &self.materials,
            nuclides,
            majorants,
            self.entropy_mesh.as_ref(),
            self.settings.source.eigenvalue_box(),
            &settings,
            tally,
            leak_edges,
            leak_bins,
            extra,
            threads,
            &mut on_generation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// gh:#2234: [`Geometry::nuclide_order`] numbers the nuclides before any
    /// material does, and the components follow.
    #[test]
    fn a_nuclide_bound_per_entry_takes_its_own_slot() {
        let absorber = Material::new("absorber").add_nuclide("C12", 2.0).add_nuclide_bound("C12", 3.0, "c_Graphite");
        let slot = |n: &str, t: Option<&str>| match (n, t) {
            ("C12", None) => Some(4),
            ("C12", Some("c_Graphite")) => Some(7),
            _ => None,
        };
        let bound = match absorber.bind_slots(slot) {
            Ok(m) => m,
            Err(e) => panic!("{e}"),
        };
        let got: Vec<(usize, f64)> = bound.components.iter().map(|c| (c.nuclide_idx, c.atom_density)).collect();
        assert_eq!(got, vec![(4, 2.0), (7, 3.0)]);
        assert!(absorber.bind_names(&["C12"]).is_err());
        assert!(absorber.bind_slots(|_, _| None).is_err());
    }

    /// Methodology: one material, no temperature of its own, in two shells
    /// whose cells are at 900 K and 600 K. Pass: the loader is asked for each
    /// nuclide at 600 and 900 K, the material is copied once, and each copy
    /// indexes its own temperature. Result (2026-12-27): as stated.
    #[test]
    fn cell_temperatures_alone_decide_what_is_loaded() {
        use crate::outrammc as openmc;
        use uom::si::thermodynamic_temperature::kelvin;
        let k = |t: f64| uom::si::f64::ThermodynamicTemperature::new::<kelvin>(t);
        let fuel = openmc::Material::new("fuel").add_nuclide("U235", 1.0e-3).add_nuclide("U238", 2.0e-2);
        let inner = openmc::Sphere(openmc::cm(1.0));
        let outer = openmc::Sphere(openmc::cm(2.0)).boundary_type(BoundaryType::Vacuum);
        let hot = openmc::Cell::new(&fuel, -&inner).temperature(k(900.0));
        let cold = openmc::Cell::new(&fuel, !(-&inner) & -&outer).temperature(k(600.0));
        let geometry = openmc::Geometry::new(vec![hot, cold]);
        let settings = openmc::Settings::from_keff(
            &crate::physics::keff::KeffSettings::new(10, 1, 1),
            crate::physics::transport_csg::SourceBox { lower: crate::geometry::position::Position::new(-1.0, -1.0, -1.0), upper: crate::geometry::position::Position::new(1.0, 1.0, 1.0) },
        );
        let mut model = openmc::Model::new(geometry, settings);
        let mut asked = Vec::new();
        let nuclides = match model.load(|name, _, t| {
            asked.push((String::from(name), t));
            Nuclide::from_core(name)
        }) {
            Ok(n) => n,
            Err(e) => panic!("embedded data: {e}"),
        };
        let want = [("U235", 600.0), ("U235", 900.0), ("U238", 600.0), ("U238", 900.0)];
        assert_eq!(asked, want.map(|(n, t)| (String::from(n), t)));
        assert_eq!(nuclides.len(), 4);
        let (geometry, materials) = model.parts();
        let got: Vec<(f64, Vec<usize>)> = materials
            .iter()
            .map(|m| (m.temperature_kelvin, m.components.iter().map(|c| c.nuclide_idx).collect()))
            .collect();
        assert_eq!(got, vec![(900.0, vec![1, 3]), (600.0, vec![0, 2])]);
        let fills: Vec<usize> = geometry
            .cells
            .iter()
            .filter_map(|c| match c.fill {
                CellFill::Material(m) => Some(m),
                _ => None,
            })
            .collect();
        assert_eq!(fills, vec![0, 1]);
    }

    /// Methodology: a material naming `c_Graphite` in cells at two
    /// temperatures. Pass: without a thermal loader it is refused; with one the
    /// table is asked for at each temperature. The loader returns an error, so
    /// no table data is needed. Result (2026-12-27): as stated.
    #[test]
    fn thermal_tables_are_asked_for_at_the_cell_temperature() {
        use crate::outrammc as openmc;
        use uom::si::thermodynamic_temperature::kelvin;
        let k = |t: f64| uom::si::f64::ThermodynamicTemperature::new::<kelvin>(t);
        let block = openmc::Material::new("block").add_nuclide("U235", 1.0e-3).add_s_alpha_beta("c_Graphite");
        let sphere = openmc::Sphere(openmc::cm(1.0)).boundary_type(BoundaryType::Vacuum);
        let geometry = openmc::Geometry::new(vec![openmc::Cell::new(&block, -&sphere).temperature(k(700.0))]);
        let source = crate::physics::transport_csg::SourceBox {
            lower: crate::geometry::position::Position::new(-1.0, -1.0, -1.0),
            upper: crate::geometry::position::Position::new(1.0, 1.0, 1.0),
        };
        let settings = openmc::Settings::from_keff(&crate::physics::keff::KeffSettings::new(10, 1, 1), source);
        let model = openmc::Model::new(geometry, settings);
        assert!(model.clone().load(|n, _, _| Nuclide::from_core(n)).is_err());
        let mut asked = Vec::new();
        let result = model.clone().load_with_thermal(
            |n, _, _| Nuclide::from_core(n),
            |table, t| {
                asked.push((String::from(table), t));
                Err::<(ThermalScattering, Vec<String>), _>("not needed here")
            },
        );
        assert!(result.is_err());
        assert_eq!(asked, vec![(String::from("c_Graphite"), 700.0)]);
    }

    /// Methodology: one nuclide in two slots, free and graphite-bound, at one
    /// cell temperature. Pass: the loader is told each slot's table. Result
    /// (2026-12-27): as stated.
    #[test]
    fn a_slot_geometry_tells_the_loader_each_table() {
        use crate::outrammc as openmc;
        let block = openmc::Material::new("block")
            .add_nuclide("U235", 1.0e-3)
            .add_nuclide_bound("U235", 2.0e-3, "c_Graphite");
        let sphere = openmc::Sphere(openmc::cm(1.0)).boundary_type(BoundaryType::Vacuum);
        let geometry = openmc::Geometry::new(vec![openmc::Cell::new(&block, -&sphere)])
            .nuclide_slots(&[("U235", None), ("U235", Some("c_Graphite"))]);
        let source = crate::physics::transport_csg::SourceBox {
            lower: crate::geometry::position::Position::new(-1.0, -1.0, -1.0),
            upper: crate::geometry::position::Position::new(1.0, 1.0, 1.0),
        };
        let settings = openmc::Settings::from_keff(&crate::physics::keff::KeffSettings::new(10, 1, 1), source);
        let mut asked = Vec::new();
        let loaded = openmc::Model::new(geometry, settings).load(|n, table, t| {
            asked.push((table.map(String::from), t));
            Nuclide::from_core(n)
        });
        assert_eq!(loaded.map(|n| n.len()), Ok(2));
        assert_eq!(asked, vec![(None, 293.6), (Some(String::from("c_Graphite")), 293.6)]);
    }

    /// Nuclides are numbered by material id, as in the XML the model writes,
    /// not by which material the geometry meets first.
    #[test]
    fn nuclides_are_numbered_by_material_id() {
        let first = Material::new("a").id(1).add_nuclide("H1", 1.0);
        let second = Material::new("b").id(2).add_nuclide("O16", 1.0);
        let s = crate::outrammc::Sphere(crate::outrammc::cm(1.0));
        let outer = crate::outrammc::Sphere(crate::outrammc::cm(2.0)).boundary_type(BoundaryType::Vacuum);
        let g = crate::outrammc::Geometry::new(vec![
            crate::outrammc::Cell::new(&second, -&s),
            crate::outrammc::Cell::new(&first, !&s & -&outer),
        ]);
        assert_eq!(g.lower().nuclide_names, ["H1", "O16"]);
    }

    /// Atom densities with no set density are stored as OpenMC stores them
    /// from `<density units="sum"/>`: x / S * S, one bit away for some x.
    #[test]
    fn sum_densities_are_normalised_as_openmc_does() {
        // The HTTR 3.4 wt% kernel: O17 is the value that moves.
        let x = [6.1026e-06, 0.00079888, 0.022405, 0.046386, 1.7633e-05, 1.7299e-07, 6.963064824120604e-07];
        let m = ["U234", "U235", "U238", "O16", "O17", "B10", "B11"].iter().zip(x).fold(Material::new("m"), |m, (n, x)| m.add_nuclide(n, x));
        let sum: f64 = x.iter().sum();
        let got: Vec<u64> = m.atom_densities().iter().map(|(_, d)| d.to_bits()).collect();
        assert_eq!(got, x.map(|x| (x / sum * sum).to_bits()).to_vec());
        assert_ne!(got, x.map(f64::to_bits).to_vec(), "the case must be able to tell the two apart");

        // `set_densities` keeps the values as given, until the material is
        // changed again.
        let names = ["U234", "U235", "U238", "O16", "O17", "B10", "B11"];
        let given = Material::new("g").set_densities(&names, &x);
        let kept: Vec<u64> = given.atom_densities().iter().map(|(_, d)| d.to_bits()).collect();
        assert_eq!(kept, x.map(f64::to_bits).to_vec());
        assert_eq!(given.add_nuclide("H1", 1.0e-3).atom_densities().len(), 8);
    }

    #[test]
    fn nuclide_order_fixes_the_nuclide_indices() {
        let m = Material::new("m").add_nuclide("H1", 2.0).add_nuclide("O16", 1.0);
        let sphere = crate::outrammc::Sphere(crate::outrammc::cm(1.0)).boundary_type(BoundaryType::Vacuum);
        let g = crate::outrammc::Geometry::new(vec![crate::outrammc::Cell::new(&m, -&sphere)]);
        assert_eq!(g.lower().nuclide_names, ["H1", "O16"]);
        let l = g.nuclide_order(&["U235", "O16"]).lower();
        assert_eq!(l.nuclide_names, ["U235", "O16", "H1"]);
        let indices: Vec<usize> = l.materials[0].components.iter().map(|c| c.nuclide_idx).collect();
        assert_eq!(indices, [2, 1]);
    }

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
        // Written top row first; lowered y low to high.
        let lattice = RectLattice::new(
            [cm(-1.0); 2],
            [cm(1.0); 2],
            vec![vec![b.clone(), b.clone()], vec![a.clone(), b.clone()]],
        )
        .outer(&b);
        let geometry = Geometry::new(vec![Cell::new(&lattice, -&Sphere(cm(3.0)))]);
        let built = geometry.lower().geometry;
        assert_eq!(built.universes.len(), 3);
        assert_eq!(built.cells[0].fill, CellFill::Lattice(0));
        let CsgLattice::Rect(r) = &built.lattices[0] else {
            panic!("a rect lattice was lowered");
        };
        assert_eq!((r.universes.clone(), r.outer), (vec![1, 2, 2, 2], Some(2)));
        assert_eq!(r.n, [2, 2, 1]);
    }

    #[test]
    fn a_model_keeps_its_settings_and_reports_the_loader_error() {
        let fuel = Material::new("fuel").add_nuclide("Nope1", 4.5e-2);
        let s = Sphere(cm(8.7));
        let settings = Settings::new(100, 5, 2, [cm(-1.0); 3], [cm(1.0); 3]);
        assert_eq!(settings.keff_settings().n_active, 3);
        let mut model = Model::new(Geometry::new(vec![Cell::new(&fuel, -&s)]), settings);
        let error = model.load(|n, _, _| Err::<Nuclide, String>(n.into())).map(|_| ());
        assert_eq!(error, Err("Nope1".to_string()));
    }

    #[test]
    fn a_dh_universe_declares_delta_on_the_cell_it_fills() {
        let fuel = Material::new("fuel").add_nuclide("U235", 4.5e-2);
        let matrix = Material::new("matrix").add_nuclide("C0", 8.0e-2);
        let (kernel, zone, edge) = (Sphere(cm(0.05)), Sphere(cm(1.0)), Sphere(cm(2.0)));
        let particle = Universe::new(vec![Cell::new(&fuel, -&kernel), Cell::new(&matrix, !(-&kernel))]);
        let lattice = RectLattice::new([cm(-1.0); 3], [cm(2.0); 3], vec![vec![vec![particle]]]);
        let mut grains = Universe::dh(vec![Cell::new(&lattice, -&zone)]);
        assert_eq!(grains.dh_tracking(), Some(DhTreatment::DeltaTracking));
        assert!(grains.set_dh_tracking(DhTreatment::ChordLength).is_err());
        assert!(grains.set_dh_tracking(DhTreatment::DeltaTracking).is_ok());
        let built = Geometry::new(vec![Cell::new(&grains, -&zone), Cell::new(&matrix, !(-&zone) & -&edge)]).lower();
        assert_eq!(built.geometry.cells[0].tracking, Some(TrackingMethod::Delta { majorant: 0 }));
        assert_eq!(built.geometry.cells.iter().filter(|c| c.tracking.is_some()).count(), 1);
        assert_eq!(built.dh_regions.len(), 1);
        assert_eq!(built.dh_regions[0].len(), 2, "fuel and matrix");
    }

    #[test]
    fn a_hex_lattice_lowers_to_the_rings_given() {
        let a = Universe::new(vec![Cell::new(Fill::Void, -&Sphere(cm(0.4)))]);
        let b = Universe::new(vec![Cell::new(Fill::Void, !(-&Sphere(cm(0.4))))]);
        let lattice = HexLattice::new([cm(0.0); 2], cm(1.0), vec![vec![b.clone(); 6], vec![a.clone()]]).outer(&b);
        let built = Geometry::new(vec![Cell::new(&lattice, -&Sphere(cm(3.0)))]).lower().geometry;
        assert_eq!(built.universes.len(), 3);
        let CsgLattice::Hex(hex) = &built.lattices[0] else { panic!("a hex lattice") };
        assert_eq!(hex.universes.iter().filter(|&&u| u >= 0).count(), 7);
    }

}

/// [`Material::bind`] for this crate's tests: panics if a nuclide is not loaded.
#[cfg(test)]
pub(crate) fn bound(material: Material, nuclides: &[Nuclide]) -> CsgMaterial {
    match material.bind(nuclides) {
        Ok(bound) => bound,
        Err(why) => panic!("{why}"),
    }
}

#[cfg(test)]
mod as_written_tests {
    use super::*;

    /// The ids a caller gives a material, universe and cell are the ones the
    /// transport types carry (collision-track records read them).
    #[test]
    fn user_ids_reach_the_lowered_model() {
        let fuel = Material::new("fuel").add_nuclide("U235", 0.05).id(11);
        let surface = Sphere(cm(1.0));
        let inner = Universe::new(vec![Cell::new(&fuel, -&surface).id(22)]).id(77);
        let lowered = Geometry::from_universe(inner).materials(&[&fuel]).lower();
        assert_eq!(lowered.materials[0].id, 11);
        assert_eq!(lowered.geometry.universes[0].id, 77);
        assert_eq!(lowered.geometry.cells[0].id, 22);
    }

    /// Every plane position an OpenMC deck writes to two decimals survives the
    /// round trip through `uom` bit for bit (gh:#2201).
    #[test]
    fn a_length_written_in_centimetres_comes_back_bit_for_bit() {
        for i in -20_000_i32..=20_000 {
            let written = f64::from(i) / 100.0;
            assert_eq!(in_cm(cm(written)).to_bits(), written.to_bits(), "{written}");
        }
    }
}

#[cfg(test)]
mod region_identity_tests {
    use super::*;

    /// All space is the identity of `&` and absorbs `|`. Before 2026-12-26
    /// `Region::all() & r` built an `And` with one operand, a broken cell.
    #[test]
    fn all_space_is_the_identity_of_intersection() {
        let s = Sphere(cm_exact(1.0));
        assert_eq!((Region::all() & -&s).0.len(), (-&s).0.len());
        assert_eq!((-&s & Region::all()).0.len(), (-&s).0.len());
        assert!((-&s | Region::all()).0.is_empty());
    }
}

#[cfg(test)]
mod bind_tests {
    use super::*;

    fn core(name: &str) -> Nuclide {
        match Nuclide::from_core(name) {
            Ok(n) => n,
            Err(e) => panic!("{name}: {e}; the core library carries it"),
        }
    }

    /// By name, against a list in another order than the material's: the
    /// same components as `lower()` gives, renumbered.
    #[test]
    fn bind_finds_nuclides_by_name() {
        let written = Material::new("metal").add_nuclide("U235", 4.4994e-2).add_nuclide("U238", 2.4984e-3);
        let loaded = [core("U238"), core("O16"), core("U235")];
        let material = match written.bind(&loaded) {
            Ok(m) => m,
            Err(e) => panic!("{e}"),
        };
        let got: Vec<(usize, u64)> = material.components.iter().map(|c| (c.nuclide_idx, c.atom_density.to_bits())).collect();
        assert_eq!(got, [(2, 4.4994e-2f64.to_bits()), (0, 2.4984e-3f64.to_bits())]);
        assert_eq!(material.temperature_kelvin, 293.6);
        assert!(material.isotropic_in_lab.is_empty());
    }

    #[test]
    fn bind_refuses_what_it_cannot_bind() {
        let loaded = [core("U235"), core("H1")];
        let absent = Material::new("a").add_nuclide("Pu239", 1.0e-3).bind(&loaded);
        assert!(absent.is_err_and(|e| e.contains("Pu239")));
        let thermal = Material::new("b").add_nuclide("H1", 2.0).add_s_alpha_beta("c_H_in_H2O").bind(&loaded);
        assert!(thermal.is_err_and(|e| e.contains("c_H_in_H2O")));
    }

    /// A material-wide table goes to the nuclides the slot list says it
    /// covers, and every way of not fitting a slot list is refused.
    #[test]
    fn bind_slots_places_material_wide_tables() {
        let slot = |name: &str, table: Option<&str>| match (name, table) {
            ("C12", None) => Some(0),
            ("C12", Some("c_Graphite")) => Some(1),
            ("B10", None) => Some(2),
            _ => None,
        };
        let graphite = Material::new("g").add_nuclide("C12", 2.0).add_nuclide("B10", 1.0).add_s_alpha_beta("c_Graphite");
        let placed = graphite.bind_slots(slot).map(|m| m.components.iter().map(|c| c.nuclide_idx).collect::<Vec<_>>());
        assert_eq!(placed, Ok(alloc::vec![1, 2]));
        assert!(Material::new("b").add_nuclide("B10", 1.0).add_s_alpha_beta("c_Graphite").bind_slots(slot).is_err(), "covers nothing");
        assert!(Material::new("f").add_nuclide("C12", 1.0).add_s_alpha_beta_fraction("c_Graphite", 0.5).bind_slots(slot).is_err(), "fraction");
        let twice = Material::new("t").add_nuclide("C12", 1.0).add_s_alpha_beta("c_Graphite").add_s_alpha_beta("c_Graphite");
        assert!(twice.bind_slots(slot).is_err(), "two tables on one nuclide");
    }


    /// A partial table reaches the slot function with its fraction, and only
    /// the entries it covers are bound.
    #[test]
    fn bind_slots_fraction_passes_the_fraction() {
        let m = Material::new("a").add_nuclide("C12", 2.0).add_nuclide("B10", 1.0).add_s_alpha_beta_fraction("c_Graphite", 0.25);
        let placed = m.bind_slots_fraction(|name, table, fraction| match (name, table, fraction) {
            ("C12", Some("c_Graphite"), 0.25) => Some(3),
            ("B10", None, 1.0) => Some(1),
            _ => None,
        });
        assert_eq!(placed.map(|m| m.components.iter().map(|c| c.nuclide_idx).collect::<Vec<_>>()), Ok(alloc::vec![3, 1]));
    }

}
