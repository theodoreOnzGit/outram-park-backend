// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// Monte Carlo setup/run driver over `outram-mc-libs`. Contains no transport
// physics of its own — the k-eigenvalue calculation and its references live in
// `outram-mc-libs` and `njoy-outram-park-fork`. No upstream source was copied.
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

//! Monte Carlo **simulation setup + run** — the backend the **MC Studio** egui
//! app (`dhoby-ghaut`'s `examples/mc_studio`) drives.
//!
//! ~~outram-blender `sim` (feature `mc-export`)~~ **MOVED here 2026-10-02**
//! (GitHub #486): outram-mc-libs takes its CSG description from
//! outram-blender, so outram-blender may not depend on outram-mc-libs, and
//! this driver, which needs both, sits in the coupling crate.
//!
//! [`crate::blender_bridge`] turns authored geometry into an `outram-mc-libs`
//! [`Geometry`]. This module is the rest of "set up and run a *basic* Monte
//! Carlo simulation": build **materials** from a friendly nuclide-name + density
//! spec, bundle geometry + materials + source + run settings into an
//! [`McSimSetup`], and [`McSimSetup::run`] a **k-eigenvalue** (criticality)
//! calculation, returning `k_eff ± σ`.
//!
//! Scope is deliberately "basic": `outram-mc-libs` implements a **k-eigenvalue**
//! solver only (no fixed-source), so this backend targets criticality problems —
//! a bare homogeneous sphere (the validated `run_keff` driver) or a general CSG
//! model authored in outram-blender (`outrammc::Model::run`, with an optional cell/flux
//! tally). Cross sections come from the embedded offline data
//! ([`Nuclide::from_core`]) — no downloads, no HDF5.
//!
//! > Offline demonstration / education / research / V&V only, per the workspace
//! > `RESPONSIBLE_USE.md` — **not** for reactor operation, licensing, or
//! > safety-critical decisions.
//!
//! # Recipe
//!
//! ```no_run
//! use outram_blender::primitives::uv_sphere;
//! use nee_soon::sim::{MaterialSpec, McSimSetup, SimGeometry, atom_density};
//! use nee_soon::sim::KeffSettings;
//!
//! // 1. A material: Godiva HEU by atom density [atoms/barn·cm].
//! let heu = MaterialSpec {
//!     name: "Godiva HEU".into(),
//!     temperature_k: 293.6,
//!     nuclides: vec![
//!         ("U234".into(), 4.9184e-4),
//!         ("U235".into(), 4.4994e-2),
//!         ("U238".into(), 2.4984e-3),
//!     ],
//! };
//!
//! // 2. Set up and run a bare-sphere criticality at the Godiva radius.
//! let sim = McSimSetup {
//!     geometry: SimGeometry::BareSphere { radius_cm: 8.7407 },
//!     materials: vec![heu],
//!     settings: KeffSettings { n_particles: 2000, n_inactive: 20, n_active: 50, ..Default::default() },
//! };
//! let result = sim.run().unwrap();
//! println!("k_eff = {:.5} ± {:.5}", result.k_mean, result.k_std);
//! ```

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::blender_bridge::to_mc_geometry;
use outram_blender::export::ExportError;
use outram_blender::mesh::Mesh;
use crate::hash::HashMap;

use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::outrammc as openmc;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::geometry::cell::{HalfSpaceSense, RegionToken};
use outram_mc_libs::geometry::surface::{BoundaryType, SurfaceKind};
use outram_mc_libs::prelude::Tally;

// Re-export the run-configuration and result types so a GUI/consumer needs only
// `nee_soon::sim::*`, not a direct outram-mc-libs dependency.
pub use outram_mc_libs::physics::compute::{ComputeType, ThreadCount};
pub use outram_mc_libs::physics::keff::{KeffResult, KeffSettings};
pub use outram_mc_libs::physics::transport_csg::SourceBox;

/// Avogadro's number [1/mol].
const AVOGADRO: f64 = 6.022_140_76e23;

/// A material specification in friendly terms: a name, a temperature, and its
/// nuclides as `(name, atom density)` pairs.
///
/// `atom density` is in **atoms/barn·cm** (the unit `outram-mc-libs` materials
/// use). Use [`atom_density`] to convert from a mass density if that is what you
/// have. Nuclide names are the `njoy-outram-park-fork` CORE-library keys, e.g.
/// `"U235"`, `"U238"`, `"H1"`, `"O16"`.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialSpec {
    /// Human-readable material name (e.g. `"Godiva HEU"`, `"UO2 fuel"`).
    pub name: String,
    /// Temperature [K], fed to the Doppler-broadened cross-section lookup.
    pub temperature_k: f64,
    /// `(nuclide name, atom density [atoms/barn·cm])` pairs.
    pub nuclides: Vec<(String, f64)>,
}

/// Number density of a nuclide from a **mass density**.
///
/// `N = ρ · w · N_A / M`, converted to **atoms/barn·cm** (the `1e-24` barn
/// factor). `mass_density_g_cc` is ρ [g/cm³], `molar_mass_g_mol` is the nuclide's
/// molar mass M [g/mol], `weight_fraction` is its mass fraction `w` in the
/// material (`1.0` for a pure element/isotope). `outram-mc-libs` has no such
/// helper, so this fills the gap for GUI/user input given in g/cm³.
///
/// # Example
/// ```
/// use nee_soon::sim::atom_density;
/// // Pure U-235 metal at 18.74 g/cm³, M ≈ 235.04 g/mol → ~4.8e-2 atoms/b·cm.
/// let n = atom_density(18.74, 235.04, 1.0);
/// assert!((n - 4.8e-2).abs() < 2e-3);
/// ```
pub fn atom_density(mass_density_g_cc: f64, molar_mass_g_mol: f64, weight_fraction: f64) -> f64 {
    mass_density_g_cc * weight_fraction * AVOGADRO / molar_mass_g_mol / 1.0e24
}

/// Errors from building or running a [`McSimSetup`].
#[derive(Debug)]
pub enum SimError {
    /// A nuclide name was not found in the embedded CORE data library.
    Nuclide(String),
    /// The setup has no materials (need at least one).
    NoMaterial,
    /// A `material_idx` referenced a material that does not exist.
    BadMaterialIndex(usize),
    /// The mesh could not be exported to `outram-mc-libs` geometry.
    Export(ExportError),
}

impl core::fmt::Display for SimError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SimError::Nuclide(m) => {
                write!(f, "nuclide not available in the CORE data library: {m}")
            }
            SimError::NoMaterial => write!(f, "simulation has no materials (need at least one)"),
            SimError::BadMaterialIndex(i) => write!(f, "material index {i} out of range"),
            SimError::Export(e) => write!(f, "geometry export failed: {e}"),
        }
    }
}
impl core::error::Error for SimError {}

impl From<ExportError> for SimError {
    fn from(e: ExportError) -> Self {
        SimError::Export(e)
    }
}

/// Build the `(nuclides, materials)` arrays `outram-mc-libs` needs from a list of
/// [`MaterialSpec`]s.
///
/// Nuclide names are deduplicated into one shared `Vec<Nuclide>` (cross sections
/// loaded once from the embedded CORE library); each returned [`Material`]
/// references them by index, matching the `outram-mc-libs` convention. Material
/// ids are assigned `1, 2, …` in spec order.
pub fn build_materials(specs: &[MaterialSpec]) -> Result<(Vec<Nuclide>, Vec<Material>), SimError> {
    // Deduplicate nuclide names, preserving first-seen order.
    let mut order: Vec<String> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for s in specs {
        for (name, _) in &s.nuclides {
            index.entry(name.clone()).or_insert_with(|| {
                order.push(name.clone());
                order.len() - 1
            });
        }
    }

    let mut nuclides = Vec::with_capacity(order.len());
    for name in &order {
        let n = Nuclide::from_core(name).map_err(|e| SimError::Nuclide(format!("{name}: {e}")))?;
        nuclides.push(n);
    }

    let names: Vec<&str> = order.iter().map(String::as_str).collect();
    let materials = specs
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let written = s.nuclides.iter().fold(
                openmc::Material::new(&s.name).id((i + 1) as i32),
                |m, (n, d)| m.add_nuclide(n, *d),
            );
            match written.bind_names(&names) {
                Ok(mut m) => {
                    m.temperature_kelvin = s.temperature_k;
                    m
                }
                Err(e) => panic!("every name of the specs is in `order`: {e}"),
            }
        })
        .collect();

    Ok((nuclides, materials))
}

/// What geometry a [`McSimSetup`] runs on.
pub enum SimGeometry {
    /// A bare homogeneous sphere of radius `radius_cm` [cm], vacuum outside — the
    /// validated `run_keff` driver. Uses the setup's **first** material.
    BareSphere {
        /// Sphere radius [cm].
        radius_cm: f64,
    },
    /// A general CSG model (authored geometry via [`csg_from_mesh`], or built by
    /// hand) run with `outrammc::Model::run`. `source` bounds the initial fission-source
    /// sampling box and must overlap the fissile region.
    Csg {
        /// The `outram-mc-libs` CSG geometry (cells reference material indices).
        geometry: openmc::Geometry,
        /// Initial source sampling box [cm].
        source: SourceBox,
    },
}

/// A complete **k-eigenvalue** simulation: geometry + materials + run settings.
/// The GUI (or any caller) builds one of these and calls [`McSimSetup::run`].
pub struct McSimSetup {
    /// What to run on.
    pub geometry: SimGeometry,
    /// Material specs. For [`SimGeometry::BareSphere`], the first is used; for
    /// [`SimGeometry::Csg`], cells index into this list (spec order = index).
    pub materials: Vec<MaterialSpec>,
    /// Power-iteration settings (histories/generation, inactive/active counts,
    /// seed, compute backend). [`KeffSettings::default`] is a sensible start.
    pub settings: KeffSettings,
}

impl McSimSetup {
    /// Run the criticality calculation, returning `k_eff` (mean ± standard error)
    /// and the per-generation eigenvalue history.
    pub fn run(&self) -> Result<KeffResult, SimError> {
        self.run_inner(None)
    }

    /// Run with a track-length [`Tally`] attached (CSG geometry only; the
    /// bare-sphere driver ignores tallies). The tally's `bins` are accumulated
    /// in place over the active generations.
    pub fn run_with_tally(&self, tally: &mut Tally) -> Result<KeffResult, SimError> {
        self.run_inner(Some(tally))
    }

    fn run_inner(&self, tally: Option<&mut Tally>) -> Result<KeffResult, SimError> {
        if self.materials.is_empty() {
            return Err(SimError::NoMaterial);
        }
        let (nuclides, materials) = build_materials(&self.materials)?;
        match &self.geometry {
            SimGeometry::BareSphere { radius_cm } => {
                // run_keff takes a single homogeneous material; no tally support.
                Ok(outram_mc_libs::outrammc::BareSphere::new(*radius_cm, &materials[0], &self.settings).run(&nuclides))
            }
            SimGeometry::Csg { geometry, source } => {
                let src = SourceBox {
                    lower: source.lower,
                    upper: source.upper,
                };
                let mut model = outram_mc_libs::outrammc::Model::new(geometry.clone(), outram_mc_libs::outrammc::Settings::from_keff(&self.settings, src));
                model.materials = materials.clone();
                Ok(match model.run_tallied(&nuclides, tally) { Ok(r) => r, Err(e) => panic!("{e}") })
            }
        }
    }
}

/// The exporter's cells as `openmc.Geometry`, each filled with material
/// `material_idx`.
///
/// The exported body is the WHOLE model: nothing lies outside its surfaces, so
/// they are vacuum boundaries. The export tags them Transmissive (it cannot
/// know), and since gh:#699 a particle leaving through a Transmissive surface
/// into no cell is a LOST particle (OpenMC `mark_as_lost`) that aborts the run
/// past the lost-particle limit, instead of the silent leak it used to be.
fn openmc_geometry_of(exported: &outram_mc_libs::prelude::Geometry, material_idx: usize) -> openmc::Geometry {
    let surfaces: Vec<openmc::Surface> = exported
        .surfaces
        .iter()
        .map(|surface| {
            let mut surface = surface.clone();
            match &mut surface {
                SurfaceKind::XPlane(x) => x.bc = BoundaryType::Vacuum,
                SurfaceKind::YPlane(x) => x.bc = BoundaryType::Vacuum,
                SurfaceKind::ZPlane(x) => x.bc = BoundaryType::Vacuum,
                SurfaceKind::Plane(x) => x.bc = BoundaryType::Vacuum,
                SurfaceKind::Sphere(x) => x.bc = BoundaryType::Vacuum,
                SurfaceKind::ZCylinder(x) => x.bc = BoundaryType::Vacuum,
                _ => {}
            }
            openmc::Surface::from(surface)
        })
        .collect();
    // One placeholder per index up to the body's own.
    let materials: Vec<openmc::Material> = (0..=material_idx).map(|_| openmc::Material::new("")).collect();
    let cells = exported
        .cells
        .iter()
        .map(|cell| openmc::Cell::new(&materials[material_idx], region_of(&cell.region, &surfaces)))
        .collect();
    openmc::Geometry::new(cells).materials(&materials.iter().collect::<Vec<_>>())
}

/// The reverse-Polish region `tokens` as an `openmc.Region`.
fn region_of(tokens: &[RegionToken], surfaces: &[openmc::Surface]) -> openmc::Region {
    let mut stack: Vec<openmc::Region> = Vec::new();
    for token in tokens {
        let region = match token {
            RegionToken::HalfSpace { surface_idx, sense: HalfSpaceSense::Inside } => -&surfaces[*surface_idx],
            RegionToken::HalfSpace { surface_idx, sense: HalfSpaceSense::Outside } => !&surfaces[*surface_idx],
            RegionToken::Intersection | RegionToken::Union => match (stack.pop(), stack.pop()) {
                (Some(b), Some(a)) if matches!(token, RegionToken::Union) => a | b,
                (Some(b), Some(a)) => a & b,
                _ => panic!("the exporter wrote a region with a missing operand"),
            },
            RegionToken::Complement => match stack.pop() {
                Some(a) => !a,
                None => panic!("the exporter wrote a region with a missing operand"),
            },
        };
        stack.push(region);
    }
    stack.pop().unwrap_or_else(openmc::Region::all)
}

/// Build a [`SimGeometry::Csg`] from an authored [`Mesh`], assigning
/// `material_idx` (an index into a [`McSimSetup::materials`] list) to its cell.
///
/// The mesh is exported via [`to_mc_geometry`] (box / sphere / Z-cylinder /
/// convex-faceted), the single placeholder `Void` cell is filled with the chosen
/// material, and an initial source box is fitted to the mesh's vertex bounds
/// (inflated slightly so it overlaps the body). Returns [`SimError::Export`] for
/// a mesh that is not a fittable primitive (e.g. a non-convex solid).
pub fn csg_from_mesh(mesh: &Mesh, material_idx: usize) -> Result<SimGeometry, SimError> {
    let geometry = openmc_geometry_of(&to_mc_geometry(mesh)?, material_idx);

    // Source box = the mesh's bounding box (a fissile body sits inside it).
    let verts = mesh.positions();
    let (mut lo, mut hi) = (
        Position::new(f64::MAX, f64::MAX, f64::MAX),
        Position::new(f64::MIN, f64::MIN, f64::MIN),
    );
    for v in &verts {
        lo = Position::new(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
        hi = Position::new(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
    }
    Ok(SimGeometry::Csg {
        geometry,
        source: SourceBox {
            lower: lo,
            upper: hi,
        },
    })
}

/// Build a track-length **cell tally** scoring flux and ν-fission over the given
/// cell indices, ready to attach via [`McSimSetup::run_with_tally`]. Bins are
/// pre-sized to `cell_indices.len() × 2` and laid out `[cell * 2 + score]`
/// (score 0 = flux, 1 = ν-fission). After the run, read a bin with
/// [`tally_value`].
pub fn cell_flux_tally(cell_indices: Vec<usize>) -> Tally {
    use outram_mc_libs::prelude::ScoreType;
    use outram_mc_libs::tally::filter::FilterKind;
    let scores = vec![ScoreType::Flux, ScoreType::NuFission];
    let _n_bins = cell_indices.len() * scores.len();
    // `Tally::filters` is `Vec<FilterKind>`, not `Vec<Box<dyn Filter>>`: outram-mc
    // moved filters to enum dispatch, per the workspace rule against trait
    // objects. Boxing here compiled until that landed (bn:op-sb2t).
    let filter = FilterKind::cell(cell_indices);
    Tally::new(1, "cell flux", vec![filter], scores)
}

/// Read one bin of a tally built by [`cell_flux_tally`] as `(mean, rel_std_dev)`
/// over `n_active` generations. `cell` indexes the tally's cell list; `score` is
/// `0` (flux) or `1` (ν-fission). Returns `None` if the bin index is out of range.
pub fn tally_value(tally: &Tally, cell: usize, score: usize, n_active: u64) -> Option<(f64, f64)> {
    let i = cell * tally.scores.len() + score;
    tally
        .bins
        .get(i)
        .map(|b| (b.mean(n_active), b.rel_std_dev(n_active)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mesh export's surfaces and regions survive the trip through
    /// `openmc.Geometry`, with vacuum on every surface.
    #[test]
    fn openmc_geometry_of_keeps_the_exported_surfaces_and_region() {
        for mesh in [outram_blender::primitives::cube(4.0), outram_blender::primitives::uv_sphere(32, 16, 8.7407)] {
            let exported = to_mc_geometry(&mesh).expect("exports");
            let lowered = openmc_geometry_of(&exported, 0).lower().geometry;
            assert_eq!(format!("{:?}", lowered.cells[0].region), format!("{:?}", exported.cells[0].region));
            assert_eq!(lowered.surfaces.len(), exported.surfaces.len());
            for (ours, theirs) in lowered.surfaces.iter().zip(&exported.surfaces) {
                assert_eq!(format!("{ours:?}"), format!("{theirs:?}").replace("Transmissive", "Vacuum"));
            }
        }
    }

    /// V&V — the atom-density conversion matches the Godiva HEU U-235 number
    /// density. Methodology: pure U-235 metal component, ρ_eff for the U-235
    /// weight in HEU. Here we check the formula against a known pure-isotope
    /// value: U-235 at 18.74 g/cm³ → N = ρ·N_A/M ≈ 4.80e-2 atoms/b·cm.
    #[test]
    fn atom_density_formula_is_correct() {
        let n = atom_density(18.74, 235.043_93, 1.0);
        assert!((n - 4.802e-2).abs() < 1e-4, "N = {n}");
    }

    /// V&V — material building deduplicates nuclides and indexes correctly.
    /// Methodology: two materials sharing U-235; the shared nuclide array should
    /// have each name once, and each material's components should point at the
    /// right shared index.
    #[test]
    fn build_materials_dedups_and_indexes() {
        let specs = vec![
            MaterialSpec {
                name: "fuel".into(),
                temperature_k: 900.0,
                nuclides: vec![("U235".into(), 1e-2), ("O16".into(), 2e-2)],
            },
            MaterialSpec {
                name: "moderator".into(),
                temperature_k: 600.0,
                nuclides: vec![("H1".into(), 6e-2), ("O16".into(), 3e-2)],
            },
        ];
        let (nuclides, materials) = build_materials(&specs).expect("CORE nuclides available");
        // U235, O16, H1 — three unique nuclides.
        assert_eq!(nuclides.len(), 3, "deduplicated nuclide count");
        assert_eq!(materials.len(), 2);
        assert_eq!(materials[0].components.len(), 2);
        // O16 is shared: material 0's O16 index == material 1's O16 index.
        let o16_in_fuel = materials[0].components[1].nuclide_idx;
        let o16_in_mod = materials[1].components[1].nuclide_idx;
        assert_eq!(o16_in_fuel, o16_in_mod, "shared nuclide has one index");
        // gh:#2234: written by name, the densities, ids and temperatures
        // are the spec's to the bit.
        for (i, (spec, m)) in specs.iter().zip(&materials).enumerate() {
            assert_eq!((m.id, m.temperature_kelvin.to_bits()), (i as i32 + 1, spec.temperature_k.to_bits()));
            for ((_, d), c) in spec.nuclides.iter().zip(&m.components) {
                assert_eq!(c.atom_density.to_bits(), d.to_bits());
            }
        }
    }

    /// An empty material list is rejected.
    #[test]
    fn no_materials_is_an_error() {
        let sim = McSimSetup {
            geometry: SimGeometry::BareSphere { radius_cm: 8.0 },
            materials: vec![],
            settings: KeffSettings::default(),
        };
        assert!(matches!(sim.run(), Err(SimError::NoMaterial)));
    }

    /// Godiva HEU material spec (HEU-MET-FAST-001 atom densities).
    fn godiva_heu() -> MaterialSpec {
        MaterialSpec {
            name: "Godiva HEU".into(),
            temperature_k: 293.6,
            nuclides: vec![
                ("U234".into(), 4.9184e-4),
                ("U235".into(), 4.4994e-2),
                ("U238".into(), 2.4984e-3),
            ],
        }
    }

    /// V&V — end-to-end pipeline sanity (light, in-suite). Methodology: run the
    /// Godiva bare HEU sphere (r = 8.7407 cm) at a small history count through the
    /// backend and check the result is a physically sane near-critical
    /// eigenvalue. Pass criterion: 0.90 < k_eff < 1.15 with a finite standard
    /// error and one entry per active generation. (The full-fidelity
    /// benchmark comparison — k ≈ 1.0115 ± 0.0028 at 3000×[25+75] — is in the
    /// `mc_godiva_keff` example's V&V block; this test only proves the pipeline
    /// runs and returns sane physics.)
    #[test]
    fn godiva_bare_sphere_is_near_critical() {
        let sim = McSimSetup {
            geometry: SimGeometry::BareSphere { radius_cm: 8.7407 },
            materials: vec![godiva_heu()],
            settings: KeffSettings { compute: ComputeType::CpuMultiThread(ThreadCount::Auto), ..KeffSettings::new(800, 15, 35) },
        };
        let r = sim.run().expect("Godiva bare-sphere run");
        assert!(
            r.k_mean.is_finite() && r.k_std.is_finite(),
            "finite result: {} ± {}",
            r.k_mean,
            r.k_std
        );
        assert!(
            r.k_mean > 0.90 && r.k_mean < 1.15,
            "near-critical k_eff, got {}",
            r.k_mean
        );
        assert!(
            !r.k_by_generation.is_empty(),
            "per-generation eigenvalue history recorded"
        );
    }

    /// V&V — the authoring→export→simulate bridge runs. Methodology: build a
    /// uv-sphere primitive in outram-blender at the Godiva radius, export it to
    /// outram-mc CSG with `csg_from_mesh`, assign the HEU material, and run.
    /// Pass criterion: same near-critical band as the bare-sphere path, proving
    /// the authored-geometry route reaches a real k_eff.
    #[test]
    fn authored_sphere_csg_runs_and_is_near_critical() {
        use outram_blender::primitives::uv_sphere;
        let mesh = uv_sphere(24, 12, 8.7407);
        let geometry = csg_from_mesh(&mesh, 0).expect("uv-sphere exports to CSG");
        let sim = McSimSetup {
            geometry,
            materials: vec![godiva_heu()],
            settings: KeffSettings { compute: ComputeType::CpuMultiThread(ThreadCount::Auto), ..KeffSettings::new(800, 15, 35) },
        };
        let r = sim.run().expect("authored CSG run");
        assert!(
            r.k_mean > 0.90 && r.k_mean < 1.20,
            "authored sphere near-critical k_eff, got {}",
            r.k_mean
        );
    }

    /// V&V — a cell flux tally accumulates. Methodology: authored Godiva sphere
    /// (single cell 0), attach a `cell_flux_tally([0])`, run, and read the flux
    /// score. Pass criterion: the flux mean is strictly positive (the fissile
    /// cell is sampled) with a finite relative error.
    #[test]
    fn cell_flux_tally_accumulates() {
        use outram_blender::primitives::uv_sphere;
        let mesh = uv_sphere(24, 12, 8.7407);
        let geometry = csg_from_mesh(&mesh, 0).expect("export");
        let n_active = 35u64;
        let sim = McSimSetup {
            geometry,
            materials: vec![godiva_heu()],
            settings: KeffSettings { compute: ComputeType::CpuMultiThread(ThreadCount::Auto), ..KeffSettings::new(800, 15, n_active as usize) },
        };
        let mut tally = cell_flux_tally(vec![0]);
        sim.run_with_tally(&mut tally).expect("tallied run");
        let (flux, rel) = tally_value(&tally, 0, 0, n_active).expect("flux bin");
        assert!(
            flux > 0.0 && flux.is_finite(),
            "positive flux score, got {flux}"
        );
        assert!(rel.is_finite(), "finite relative error, got {rel}");
    }
}
