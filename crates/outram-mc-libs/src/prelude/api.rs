//! **OpenMC's Python API, under OpenMC's names** (maintainer, 2026-12-22:
//! "survey the python api of OpenMC, all of it ... and then have it all in
//! Rust").
//!
//! ```
//! use outram_mc_libs::prelude::api::outrammc;
//! let fuel_or = outrammc::ZCylinder(outrammc::cm(0.39));
//! let spectrum = outrammc::stats::Watt(0.988e6, 2.249e-6);
//! # let _ = (-&fuel_or, spectrum);
//! ```
//!
//! Materials, surfaces, regions, cells, universes, geometry and `Model` are
//! the Python-like types of [`crate::pyapi`], which explains how to write a
//! model with them.
//!
//! # Source of the list
//!
//! Every name in the `autosummary` blocks of OpenMC v0.16.0's
//! `docs/source/pythonapi/*.rst` (`upstream/openmc`, `617d35a`), one row each
//! in [`COVERAGE`]. A test checks the table against those files.
//!
//! # What "in Rust" means here, honestly
//!
//! - [`Status::Aliased`]: the Rust item is exported below under OpenMC's name.
//!   **The name matches; the fields, arguments and methods need not**, and
//!   [`outrammc::run`] runs a CSG k-eigenvalue problem only.
//! - [`Status::Equivalent`]: the job is done another way; the row says how.
//!   No alias, because the shapes differ too much for one to be honest.
//! - [`Status::Missing`]: **not ported.** Nothing here pretends otherwise.
//!
//! Nothing was renamed, so existing code is unaffected.

/// Upstream's names, in upstream's module layout.
pub mod outrammc {
    /// **Assemblies described by what they are made of**: material recipes,
    /// isotopes and masses, shapes, pebble beds and subassemblies, data
    /// loading, run presets, diagnostics and reports. Not an OpenMC namespace.
    ///
    /// ~~`outram_mc_libs::outrammc::assembly`~~ **MOVED here 2026-12-24** (maintainer:
    /// `outrammc` is the one public layer). Its `Model` and `Material` are
    /// still separate types from `outrammc::Model` and `outrammc::Material`.
    pub mod assembly {
        pub use crate::model::*;
    }

    pub use crate::pyapi::create_triso_lattice;
    pub use crate::pyapi::hex_levels;
    pub use crate::pyapi::{model_xml, Materials, XmlExportError};
    #[cfg(feature = "std")]
    pub use crate::pyapi::XmlImportError;
    pub use crate::pyapi::{at_kelvin, cm, cm_exact, Centimetres, rectangular_prism, BoundaryType, Fill, Lowered, Model, RunMode, RunTalliesError, Source, SphereAt, TrackingMode, ZCylinderAt};
    pub use crate::dh_universe::DhTreatment;
    pub use crate::geometry::lattice::HexOrientation;
    pub use crate::physics::physics_mg::Mgxs as XSdata;
    pub use crate::physics::physics_mg::MgxsLibrary as MGXSLibrary;
    pub use crate::particle::particle::ParticleType;
    pub use crate::source::source::IndependentSource;
    pub use crate::source::extra::FileSource;
    pub use crate::source::extra::MeshSource;
    pub use crate::geometry::volume_calc::VolumeCalculation;
    pub use crate::pyapi::{Cutoff, Settings};
    pub use crate::pyapi::BareSphere;
    pub use crate::pyapi::Material;
    pub use crate::material::composition::{DensityUnits, Enrichment, PercentType};
    pub use crate::material::atomic_mass::atomic_mass;
    #[cfg(feature = "std")]
    pub use crate::plotter::xs::plot_xs;
    pub use crate::pyapi::Plane;
    pub use crate::pyapi::XPlane;
    pub use crate::pyapi::YPlane;
    pub use crate::pyapi::ZPlane;
    pub use crate::pyapi::XCylinder;
    pub use crate::pyapi::YCylinder;
    pub use crate::pyapi::ZCylinder;
    pub use crate::pyapi::Sphere;
    pub use crate::pyapi::XCone;
    pub use crate::pyapi::YCone;
    pub use crate::pyapi::ZCone;
    pub use crate::pyapi::Quadric;
    pub use crate::pyapi::XTorus;
    pub use crate::pyapi::YTorus;
    pub use crate::pyapi::ZTorus;
    pub use crate::geometry::cell::RegionToken as Halfspace;
    pub use crate::geometry::volume_calc::BoundingBox;
    pub use crate::pyapi::Cell;
    pub use crate::pyapi::Universe;
    pub use crate::pyapi::{LatticeCm, LatticeLength, LatticeUniverses, RectLattice};
    pub use crate::pyapi::HexLattice;
    pub use crate::pyapi::Geometry;
    pub use crate::pyapi::Surface;
    pub use crate::pyapi::Region;
    pub use crate::prelude::Lattice;
    pub use crate::tally::filter::Filter;
    pub use crate::tally::filter::UniverseFilter;
    pub use crate::tally::filter::MaterialFilter;
    pub use crate::tally::filter_extra::MaterialFromFilter;
    pub use crate::tally::filter::CellFilter;
    pub use crate::tally::filter_extra::CellFromFilter;
    pub use crate::tally::filter_extra::CellBornFilter;
    pub use crate::tally::filter_extra::CellInstanceFilter;
    pub use crate::tally::filter_extra::CollisionFilter;
    pub use crate::tally::filter::SurfaceFilter;
    pub use crate::tally::filter::MeshFilter;
    pub use crate::tally::filter_extra::MeshBornFilter;
    pub use crate::tally::filter_extra::MeshMaterialFilter;
    pub use crate::tally::filter_extra::MeshSurfaceFilter;
    pub use crate::tally::filter::EnergyFilter;
    pub use crate::tally::filter::EnergyOutFilter as EnergyoutFilter;
    pub use crate::tally::filter_extra::ParticleProductionFilter;
    pub use crate::tally::filter::MuFilter;
    pub use crate::tally::filter_extra::MuSurfaceFilter;
    pub use crate::tally::filter::PolarFilter;
    pub use crate::tally::filter::AzimuthalFilter;
    pub use crate::tally::filter_extra::DistribcellFilter;
    pub use crate::tally::filter::DelayedGroupFilter;
    pub use crate::tally::filter_extra::EnergyFunctionFilter;
    pub use crate::tally::filter_extra::LegendreFilter;
    pub use crate::tally::filter::SpatialLegendreFilter;
    pub use crate::tally::filter::SphericalHarmonicsFilter;
    pub use crate::tally::filter::TimeFilter;
    pub use crate::tally::filter_extra::WeightFilter;
    pub use crate::tally::filter::ZernikeFilter;
    pub use crate::tally::filter_extra::ParentNuclideFilter;
    pub use crate::tally::filter::ParticleFilter;
    pub use crate::tally::filter_extra::ReactionFilter;
    pub use crate::tally::trigger::Trigger;
    pub use crate::tally::derivative::{DerivativeVariable, TallyDerivative};
    pub use crate::tally::tally::Tally;
    pub use crate::tally::mesh::RegularMesh;
    pub use outram_blender::spatial_mesh::RectilinearMesh;
    pub use outram_blender::spatial_mesh::CylindricalMesh;
    pub use outram_blender::spatial_mesh::SphericalMesh;
    pub use crate::tally::mesh_unstructured::UnstructuredMesh;
    pub use crate::geometry::plot::SlicePlot;
    pub use crate::geometry::plot::WireframeRayTracePlot;
    pub use crate::geometry::plot::SolidRayTracePlot;
    pub use crate::physics::search::search_for_keff;
    pub use crate::particle::particle::Particle;
    #[cfg(feature = "std")]
    pub use crate::physics::state_point::StatePoint;
    pub use crate::physics::track_output::Track;
    pub use crate::physics::weight_windows::WeightWindows;

    pub use crate::geometry::position::{Direction, Position};
    pub use crate::physics::transport_csg::SourceBox;
    pub use crate::tally::filter::{FilterKind, NuclideFilter, TransformedMeshFilter};
    pub use crate::tally::mesh::MeshKind;
    pub use crate::tally::tally::ScoreType;
    pub use crate::tally::trigger::TriggerMetric;
    pub use crate::tally::filter::OpenMcSphericalHarmonicsFilter;
    /// `Tally.hybrid_product` and `Tally.summation`.
    pub use crate::tally::hybrid::{Axis, LabelledTally, Product};
    /// The search behind `openmc.search_keyword` (GRsecant).
    #[cfg(feature = "std")]
    pub use crate::physics::search_grsecant::{grsecant_search_for_keff, GrSecantSettings};

    /// OpenMC's surface classes as plain records, with coefficients in cm: for
    /// a value the `uom` builders cannot take exactly (a 16-digit radius moves
    /// by one bit through metres).
    pub mod surfaces {
        pub use crate::geometry::surface::{
            Plane, Quadric, Sphere, SurfaceKind, XCone, XCylinder, XPlane, XTorus, YCone, YCylinder, YPlane,
            YTorus, ZCone, ZCylinder, ZPlane, ZTorus,
        };
    }

    /// `openmc.lib` and the engine settings the Python API reaches through
    /// XML: stepping a run, its source bank, particle tracks and fixed sources.
    pub mod lib {
        pub use crate::geometry::cell::{HalfSpaceSense, SurfaceToken};
        pub use crate::geometry::crossing::SurfaceKindExt;
        pub use crate::physics::fixed_source::FixedSource;
        pub use crate::physics::keff::KeffSettings;
        pub use crate::physics::track_output::{TrackLog, TrackRecorder, TrackState};
        pub use crate::physics::transport_csg::{BankedSite, CsgPowerIteration};
        pub use crate::physics::lost::LostParticle;
        pub use crate::physics::variance_reduction::VarianceReduction;
        pub use crate::physics::collision_track::CollisionTrackConfig;
        pub use crate::physics::state_point::StatePointSlot;
        pub use crate::physics::compute::ThreadCount;
        pub use crate::physics::transport_csg::ExtraScoring;
        pub use crate::source::extra::{CellCrossing, SurfaceCrossing, SurfaceSource};
        pub use crate::source::mcpl::{encode_mcpl, mcpl_source_sites, write_mcpl_source_point, ParticleSite};
        pub use crate::tally::filter_extra::Interpolation;
        pub use crate::tally::tally::TallyEstimator;
        /// The engine's geometry and material, as `Model::lower` gives them
        /// and the depletion operator takes them.
        pub use crate::geometry::geometry::Geometry as CsgGeometry;
        pub use crate::material::material::Material as CsgMaterial;
    }

    /// `openmc.data`.
    pub mod data {
            /// The chemical element (`openmc.data.isotopes`: `natural_abundance`).
            #[cfg(feature = "std")]
            pub use crate::model::isotope::Element;
        pub use crate::material::nuclide::Nuclide;
        pub use crate::physics::scatter::ResonanceScatteringMethod;
        #[cfg(feature = "std")]
        pub use njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide_selected;
        #[cfg(feature = "std")]
        pub use crate::data_library::{DataError, DataLibrary, ResonanceScattering, TemperatureSettings};
        #[cfg(feature = "std")]
        pub use njoy_outram_park_fork::hdf5::thermal_read::read_thermal_selected;
        pub use njoy_outram_park_fork::wmp::WindowedMultipole;
        #[cfg(feature = "std")]
        pub use njoy_outram_park_fork::wmp::WmpLibrary;
        #[cfg(feature = "std")]
        pub use njoy_outram_park_fork::hdf5::nuclide_read::ReadNuclide;
        pub use crate::material::thermal::ThermalScattering;
        pub use njoy_outram_park_fork::thermr::mf7::CoherentElastic;
        pub use njoy_outram_park_fork::thermr::mf7::IncoherentElastic;
        #[cfg(feature = "std")]
        pub use crate::plotter::endf_tables::gnds_name;
        #[cfg(feature = "std")]
        pub use crate::plotter::endf_tables::zam;
        #[cfg(feature = "std")]
        pub use crate::plotter::function1d::Function1D;
        #[cfg(feature = "std")]
        pub use crate::plotter::function1d::Tabulated1D;
        #[cfg(feature = "std")]
        pub use crate::plotter::function1d::Polynomial;
        #[cfg(feature = "std")]
        pub use njoy_outram_park_fork::hdf5::nuclide_laws::AngleEnergy;
        pub use crate::physics::nbody::NBodyPhaseSpace;
        #[cfg(feature = "std")]
        pub use njoy_outram_park_fork::hdf5::nuclide_laws::AngleDistribution;
    }

    /// `openmc.deplete`.
    pub mod deplete {
        #[cfg(feature = "std")]
        pub use crate::depletion::coupled_operator::CoupledOperator;
        #[cfg(feature = "std")]
        pub use crate::depletion::coupled_operator::{ChainNuclideData, CoupledNormalization};
        pub use crate::depletion::microxs::{NuclideReaction, ReactionTable};
        #[cfg(feature = "std")]
        pub use crate::depletion::microxs_transport::{get_microxs_and_flux_collapsed, get_microxs_and_flux_direct};
        #[cfg(feature = "std")]
        pub use crate::depletion::microxs_transport::get_microxs_and_flux;
        #[cfg(feature = "std")]
        pub use crate::depletion::chain::DepletionChain as Chain;
        pub use crate::depletion::microxs::MultigroupMicroXs as MicroXS;
        pub use crate::depletion::independent::{
            CECMIntegrator, CELIIntegrator, CF4Integrator, Depletion, EPCRK4Integrator, IndependentOperator,
            LEQIIntegrator, NormalizationMode, PredictorIntegrator, Results, SICELIIntegrator, SILEQIIntegrator,
            StepResult,
        };
        #[cfg(feature = "std")]
        pub use petir::depletion::integrators::OperatorResult;
        #[cfg(feature = "std")]
        pub use crate::depletion::ReactionRates;
        pub mod cram {
            #[cfg(feature = "std")]
            pub use crate::depletion::cram::cram16 as CRAM16;
            #[cfg(feature = "std")]
            pub use crate::depletion::cram::cram48 as CRAM48;
            /// The IPF CRAM solver with substeps (`Cram16Solver`/`Cram48Solver`).
            #[cfg(feature = "std")]
            pub use petir::depletion::cram::CramSolver as IPFCramSolver;
        }
        /// `openmc.deplete.helpers`: fission-yield helpers.
        pub mod helpers {
            #[cfg(feature = "std")]
            pub use crate::depletion::helpers::{chain_fission_energy, energy_normalization_factor, source_rate_factor};
            #[cfg(feature = "std")]
            pub use crate::depletion::helpers::{
                averaged_yields, constant_yields, cutoff_weighted, cutoff_yields, CutoffYields, YieldTable,
            };
        }
        /// The chain XML as written (`openmc.deplete.Chain.from_xml` and its
        /// `Nuclide`s), before conversion to [`Chain`].
        #[cfg(feature = "std")]
        pub use njoy_outram_park_fork::hdf5::depletion_chain_xml::DepletionChainXml as ChainXml;
        pub mod transfer_rates {
            #[cfg(feature = "std")]
            pub use crate::depletion::external_rates::{deplete_with_external_rates, MassRateUnit, RateUnit};
            #[cfg(feature = "std")]
            pub use crate::depletion::MicroRate;
            #[cfg(feature = "std")]
            pub use crate::depletion::external_rates::ExternalSourceRates;
            #[cfg(feature = "std")]
            pub use crate::depletion::external_rates::TransferRates;
        }
        pub mod abc {
            #[cfg(feature = "std")]
            pub use petir::depletion::integrators::TransportOperator;
            #[cfg(feature = "std")]
            pub use petir::depletion::integrators::Integrator;
            #[cfg(feature = "std")]
            pub use petir::depletion::cram::DepSystemSolver;
            #[cfg(feature = "std")]
            pub use petir::depletion::integrators::{AverageRates, DepletionIntegrator, Keff};
            #[cfg(feature = "std")]
            pub use petir::depletion::matrix::DepletionMatrix;
            #[cfg(feature = "std")]
            pub use petir::Result as SolverResult;
        }
    }

    /// `openmc.model`.
    pub mod model {
        pub use crate::geometry::composite::ConicalFrustum;
        pub use crate::geometry::composite::CruciformPrism;
        pub use crate::geometry::composite::CylinderSector;
        pub use crate::geometry::composite::IsogonalOctagon;
        pub use crate::geometry::composite::Polygon;
        pub use crate::geometry::composite::RectangularPrism;
        pub use crate::geometry::composite::Vessel;
        pub use crate::geometry::triso_particle::TrisoParticle as TRISO;
        pub use crate::pebble_beds::triso_lattice::create_triso_lattice;
        pub use crate::pebble_beds::sphere_packing::pack_spheres;
        pub use crate::pyapi::Model;
    }

    /// `openmc.stats`.
    pub mod stats {
        // `openmc.stats` spatial, angular and energy distributions as the
        // source takes them.
        pub use crate::source::angle::{AngleKind, IsotropicAngle, MonodirectionalAngle};
        pub use crate::source::energy::{EnergyKind, Monoenergetic, WattSpectrum};
        pub use crate::source::spatial::{BoxSource, PointSource, SpatialKind};
        pub use crate::source::distribution::Tabular;
        pub use crate::source::distribution::Legendre;
        pub use crate::source::distribution::Mixture;
        pub use crate::source::angle::{PolarAzimuthalAngle, PolarAzimuthalDistributions, ScalarDist};
        pub use crate::source::distribution::{Distribution, SpatialDistribution, TabularInterp};

        // Constructors with Python's names and argument order, returning the
        // crate's `Distribution` enum (OpenMC's `Univariate`).

        /// `openmc.stats.Point(xyz)`.
        #[allow(non_snake_case)]
        #[must_use]
        pub fn Point(xyz: [f64; 3]) -> SpatialKind {
            SpatialKind::Point(PointSource { r: crate::geometry::position::Position::new(xyz[0], xyz[1], xyz[2]) })
        }

        /// `openmc.stats.Box(lower_left, upper_right)`, in cm.
        #[allow(non_snake_case)]
        #[must_use]
        pub fn Box(lower_left: [f64; 3], upper_right: [f64; 3]) -> SpatialKind {
            let [a, b] = [lower_left, upper_right].map(|p| crate::geometry::position::Position::new(p[0], p[1], p[2]));
            SpatialKind::Box(BoxSource { lower_left: a, upper_right: b })
        }

        /// `openmc.stats.Isotropic()`.
        #[allow(non_snake_case)]
        #[must_use]
        pub fn Isotropic() -> AngleKind {
            AngleKind::Isotropic(IsotropicAngle)
        }

        /// `openmc.stats.Discrete(x, p)`.
        #[allow(non_snake_case)]
        #[must_use]
        pub fn Discrete(x: &[f64], p: &[f64]) -> Distribution {
            Distribution::discrete(x, p)
        }

        /// `openmc.stats.delta_function(value)`: one line at `value`.
        #[must_use]
        pub fn delta_function(value: f64) -> Distribution {
            Distribution::discrete(&[value], &[1.0])
        }

        /// `openmc.stats.Uniform(a, b)`.
        #[allow(non_snake_case)]
        #[must_use]
        pub fn Uniform(a: f64, b: f64) -> Distribution {
            Distribution::uniform(a, b)
        }

        /// `openmc.stats.PowerLaw(a, b, n)`.
        #[allow(non_snake_case)]
        #[must_use]
        pub fn PowerLaw(a: f64, b: f64, n: f64) -> Distribution {
            Distribution::power_law(a, b, n)
        }

        /// `openmc.stats.Maxwell(theta)`, `theta` in eV.
        #[allow(non_snake_case)]
        #[must_use]
        pub fn Maxwell(theta: f64) -> Distribution {
            Distribution::maxwell(theta)
        }

        /// `openmc.stats.Watt(a, b)`, `a` in eV and `b` in 1/eV.
        #[allow(non_snake_case)]
        #[must_use]
        pub fn Watt(a: f64, b: f64) -> Distribution {
            Distribution::watt(a, b)
        }

        /// `openmc.stats.Normal(mean_value, std_dev)`, untruncated.
        ///
        /// # Errors
        ///
        /// As [`Distribution::normal`].
        #[allow(non_snake_case)]
        pub fn Normal(mean_value: f64, std_dev: f64) -> Result<Distribution, alloc::string::String> {
            Distribution::normal(mean_value, std_dev, -f64::MAX, f64::MAX)
        }
    }
}

/// How one OpenMC name stands in this port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Exported under OpenMC's name in [`outrammc`].
    Aliased,
    /// Done another way; [`Entry::rust`] says how.
    Equivalent,
    /// Not ported.
    Missing,
}

/// One row of [`COVERAGE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// Upstream module, e.g. `openmc.stats`.
    pub module: &'static str,
    /// Upstream name within it.
    pub name: &'static str,
    pub status: Status,
    /// The Rust path (aliased) or how to do it (equivalent); empty if missing.
    pub rust: &'static str,
}

/// Every name of OpenMC's documented Python API.
///
/// | module | aliased | equivalent | missing |
/// |---|---|---|---|
/// | `openmc` | 84 | 16 | 27 |
/// | `openmc.lib` | 0 | 58 | 24 |
/// | `openmc.data` | 13 | 29 | 52 |
/// | `openmc.deplete` | 24 | 1 | 24 |
/// | `openmc.examples` | 0 | 0 | 7 |
/// | `openmc.mgxs` | 0 | 11 | 20 |
/// | `openmc.model` | 11 | 3 | 7 |
/// | `openmc.openmoc_compatible` | 0 | 0 | 12 |
/// | `openmc.stats` | 10 | 13 | 5 |
/// | **total (451)** | 131 | 140 | 180 |
pub const COVERAGE: &[Entry] = &[
    Entry { module: "openmc", name: "XSdata", status: Status::Aliased, rust: "crate::physics::physics_mg::Mgxs" },
    Entry { module: "openmc", name: "MGXSLibrary", status: Status::Aliased, rust: "crate::physics::physics_mg::MgxsLibrary" },
    Entry { module: "openmc", name: "ParticleType", status: Status::Aliased, rust: "crate::particle::particle::ParticleType" },
    Entry { module: "openmc", name: "SourceBase", status: Status::Equivalent, rust: "the `FixedSource` / `SourceBox` enums and structs" },
    Entry { module: "openmc", name: "IndependentSource", status: Status::Aliased, rust: "crate::source::source::IndependentSource" },
    Entry { module: "openmc", name: "FileSource", status: Status::Aliased, rust: "crate::source::extra::FileSource" },
    Entry { module: "openmc", name: "CompiledSource", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "MeshSource", status: Status::Aliased, rust: "crate::source::extra::MeshSource" },
    Entry { module: "openmc", name: "TokamakSource", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "SourceParticle", status: Status::Equivalent, rust: "`SourceSite`" },
    Entry { module: "openmc", name: "VolumeCalculation", status: Status::Aliased, rust: "crate::geometry::volume_calc::VolumeCalculation" },
    Entry { module: "openmc", name: "Settings", status: Status::Aliased, rust: "crate::pyapi::Settings" },
    Entry { module: "openmc", name: "read_source_file", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "write_source_file", status: Status::Equivalent, rust: "`njoy_outram_park_fork::hdf5::statepoint_write::write_source`" },
    Entry { module: "openmc", name: "Material", status: Status::Aliased, rust: "crate::pyapi::Material" },
    Entry { module: "openmc", name: "Materials", status: Status::Equivalent, rust: "`Vec<Material>`" },
    Entry { module: "openmc", name: "plot_xs", status: Status::Aliased, rust: "crate::plotter::xs::plot_xs" },
    Entry { module: "openmc", name: "Plane", status: Status::Aliased, rust: "crate::pyapi::Plane" },
    Entry { module: "openmc", name: "XPlane", status: Status::Aliased, rust: "crate::pyapi::XPlane" },
    Entry { module: "openmc", name: "YPlane", status: Status::Aliased, rust: "crate::pyapi::YPlane" },
    Entry { module: "openmc", name: "ZPlane", status: Status::Aliased, rust: "crate::pyapi::ZPlane" },
    Entry { module: "openmc", name: "XCylinder", status: Status::Aliased, rust: "crate::pyapi::XCylinder" },
    Entry { module: "openmc", name: "YCylinder", status: Status::Aliased, rust: "crate::pyapi::YCylinder" },
    Entry { module: "openmc", name: "ZCylinder", status: Status::Aliased, rust: "crate::pyapi::ZCylinder" },
    Entry { module: "openmc", name: "Sphere", status: Status::Aliased, rust: "crate::pyapi::Sphere" },
    Entry { module: "openmc", name: "Cone", status: Status::Equivalent, rust: "the axis cones `XCone`, `YCone`, `ZCone`; no general-axis cone" },
    Entry { module: "openmc", name: "XCone", status: Status::Aliased, rust: "crate::pyapi::XCone" },
    Entry { module: "openmc", name: "YCone", status: Status::Aliased, rust: "crate::pyapi::YCone" },
    Entry { module: "openmc", name: "ZCone", status: Status::Aliased, rust: "crate::pyapi::ZCone" },
    Entry { module: "openmc", name: "Quadric", status: Status::Aliased, rust: "crate::pyapi::Quadric" },
    Entry { module: "openmc", name: "XTorus", status: Status::Aliased, rust: "crate::pyapi::XTorus" },
    Entry { module: "openmc", name: "YTorus", status: Status::Aliased, rust: "crate::pyapi::YTorus" },
    Entry { module: "openmc", name: "ZTorus", status: Status::Aliased, rust: "crate::pyapi::ZTorus" },
    Entry { module: "openmc", name: "Halfspace", status: Status::Aliased, rust: "crate::geometry::cell::RegionToken" },
    Entry { module: "openmc", name: "Intersection", status: Status::Equivalent, rust: "the `&`, `|` and `!` operators on `Region`" },
    Entry { module: "openmc", name: "Union", status: Status::Equivalent, rust: "the `&`, `|` and `!` operators on `Region`" },
    Entry { module: "openmc", name: "Complement", status: Status::Equivalent, rust: "the `&`, `|` and `!` operators on `Region`" },
    Entry { module: "openmc", name: "BoundingBox", status: Status::Aliased, rust: "crate::geometry::volume_calc::BoundingBox" },
    Entry { module: "openmc", name: "Cell", status: Status::Aliased, rust: "crate::pyapi::Cell" },
    Entry { module: "openmc", name: "Universe", status: Status::Aliased, rust: "crate::pyapi::Universe" },
    Entry { module: "openmc", name: "DAGMCUniverse", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "RectLattice", status: Status::Aliased, rust: "crate::pyapi::RectLattice" },
    Entry { module: "openmc", name: "HexLattice", status: Status::Aliased, rust: "crate::pyapi::HexLattice" },
    Entry { module: "openmc", name: "Geometry", status: Status::Aliased, rust: "crate::pyapi::Geometry" },
    Entry { module: "openmc", name: "Surface", status: Status::Aliased, rust: "crate::pyapi::Surface" },
    Entry { module: "openmc", name: "Region", status: Status::Aliased, rust: "crate::pyapi::Region" },
    Entry { module: "openmc", name: "Lattice", status: Status::Aliased, rust: "crate::prelude::Lattice" },
    Entry { module: "openmc", name: "Filter", status: Status::Aliased, rust: "crate::tally::filter::Filter" },
    Entry { module: "openmc", name: "UniverseFilter", status: Status::Aliased, rust: "crate::tally::filter::UniverseFilter" },
    Entry { module: "openmc", name: "MaterialFilter", status: Status::Aliased, rust: "crate::tally::filter::MaterialFilter" },
    Entry { module: "openmc", name: "MaterialFromFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::MaterialFromFilter" },
    Entry { module: "openmc", name: "CellFilter", status: Status::Aliased, rust: "crate::tally::filter::CellFilter" },
    Entry { module: "openmc", name: "CellFromFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::CellFromFilter" },
    Entry { module: "openmc", name: "CellBornFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::CellBornFilter" },
    Entry { module: "openmc", name: "CellInstanceFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::CellInstanceFilter" },
    Entry { module: "openmc", name: "CollisionFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::CollisionFilter" },
    Entry { module: "openmc", name: "SurfaceFilter", status: Status::Aliased, rust: "crate::tally::filter::SurfaceFilter" },
    Entry { module: "openmc", name: "MeshFilter", status: Status::Aliased, rust: "crate::tally::filter::MeshFilter" },
    Entry { module: "openmc", name: "MeshBornFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::MeshBornFilter" },
    Entry { module: "openmc", name: "MeshMaterialFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::MeshMaterialFilter" },
    Entry { module: "openmc", name: "MeshSurfaceFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::MeshSurfaceFilter" },
    Entry { module: "openmc", name: "EnergyFilter", status: Status::Aliased, rust: "crate::tally::filter::EnergyFilter" },
    Entry { module: "openmc", name: "EnergyoutFilter", status: Status::Aliased, rust: "crate::tally::filter::EnergyOutFilter" },
    Entry { module: "openmc", name: "ParticleProductionFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::ParticleProductionFilter" },
    Entry { module: "openmc", name: "MuFilter", status: Status::Aliased, rust: "crate::tally::filter::MuFilter" },
    Entry { module: "openmc", name: "MuSurfaceFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::MuSurfaceFilter" },
    Entry { module: "openmc", name: "PolarFilter", status: Status::Aliased, rust: "crate::tally::filter::PolarFilter" },
    Entry { module: "openmc", name: "AzimuthalFilter", status: Status::Aliased, rust: "crate::tally::filter::AzimuthalFilter" },
    Entry { module: "openmc", name: "DistribcellFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::DistribcellFilter" },
    Entry { module: "openmc", name: "DelayedGroupFilter", status: Status::Aliased, rust: "crate::tally::filter::DelayedGroupFilter" },
    Entry { module: "openmc", name: "EnergyFunctionFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::EnergyFunctionFilter" },
    Entry { module: "openmc", name: "LegendreFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::LegendreFilter" },
    Entry { module: "openmc", name: "SpatialLegendreFilter", status: Status::Aliased, rust: "crate::tally::filter::SpatialLegendreFilter" },
    Entry { module: "openmc", name: "SphericalHarmonicsFilter", status: Status::Aliased, rust: "crate::tally::filter::SphericalHarmonicsFilter" },
    Entry { module: "openmc", name: "TimeFilter", status: Status::Aliased, rust: "crate::tally::filter::TimeFilter" },
    Entry { module: "openmc", name: "WeightFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::WeightFilter" },
    Entry { module: "openmc", name: "ZernikeFilter", status: Status::Aliased, rust: "crate::tally::filter::ZernikeFilter" },
    Entry { module: "openmc", name: "ZernikeRadialFilter", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "ParentNuclideFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::ParentNuclideFilter" },
    Entry { module: "openmc", name: "ParticleFilter", status: Status::Aliased, rust: "crate::tally::filter::ParticleFilter" },
    Entry { module: "openmc", name: "ReactionFilter", status: Status::Aliased, rust: "crate::tally::filter_extra::ReactionFilter" },
    Entry { module: "openmc", name: "MeshMaterialVolumes", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "Trigger", status: Status::Aliased, rust: "crate::tally::trigger::Trigger" },
    Entry { module: "openmc", name: "TallyDerivative", status: Status::Aliased, rust: "crate::tally::derivative::TallyDerivative" },
    Entry { module: "openmc", name: "Tally", status: Status::Aliased, rust: "crate::tally::tally::Tally" },
    Entry { module: "openmc", name: "Tallies", status: Status::Equivalent, rust: "`Vec<Tally>`" },
    Entry { module: "openmc", name: "RegularMesh", status: Status::Aliased, rust: "crate::tally::mesh::RegularMesh" },
    Entry { module: "openmc", name: "RectilinearMesh", status: Status::Aliased, rust: "outram_blender::spatial_mesh::RectilinearMesh" },
    Entry { module: "openmc", name: "CylindricalMesh", status: Status::Aliased, rust: "outram_blender::spatial_mesh::CylindricalMesh" },
    Entry { module: "openmc", name: "SphericalMesh", status: Status::Aliased, rust: "outram_blender::spatial_mesh::SphericalMesh" },
    Entry { module: "openmc", name: "UnstructuredMesh", status: Status::Aliased, rust: "crate::tally::mesh_unstructured::UnstructuredMesh" },
    Entry { module: "openmc", name: "SlicePlot", status: Status::Aliased, rust: "crate::geometry::plot::SlicePlot" },
    Entry { module: "openmc", name: "VoxelPlot", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "WireframeRayTracePlot", status: Status::Aliased, rust: "crate::geometry::plot::WireframeRayTracePlot" },
    Entry { module: "openmc", name: "SolidRayTracePlot", status: Status::Aliased, rust: "crate::geometry::plot::SolidRayTracePlot" },
    Entry { module: "openmc", name: "Plots", status: Status::Equivalent, rust: "`Vec` of plots" },
    Entry { module: "openmc", name: "run", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "calculate_volumes", status: Status::Equivalent, rust: "`VolumeCalculation::run`" },
    Entry { module: "openmc", name: "plot_geometry", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "plot_inline", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "search_for_keff", status: Status::Aliased, rust: "crate::physics::search::search_for_keff" },
    Entry { module: "openmc", name: "Particle", status: Status::Aliased, rust: "crate::particle::particle::Particle" },
    Entry { module: "openmc", name: "ParticleList", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "ParticleTrack", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "StatePoint", status: Status::Aliased, rust: "crate::physics::state_point::StatePoint" },
    Entry { module: "openmc", name: "Summary", status: Status::Equivalent, rust: "`RunSummary` of `physics::state_point`" },
    Entry { module: "openmc", name: "Track", status: Status::Aliased, rust: "crate::physics::track_output::Track" },
    Entry { module: "openmc", name: "Tracks", status: Status::Equivalent, rust: "`TrackRecorder` of `physics::track_output`" },
    Entry { module: "openmc", name: "read_collision_track_file", status: Status::Equivalent, rust: "`njoy_outram_park_fork::hdf5::collision_track::read_collision_track_h5`" },
    Entry { module: "openmc", name: "read_collision_track_hdf5", status: Status::Equivalent, rust: "`njoy_outram_park_fork::hdf5::collision_track::read_collision_track_h5`" },
    Entry { module: "openmc", name: "read_collision_track_mcpl", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "voxel_to_vtk", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "ZernikeRadial", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "legendre_from_expcoef", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "arithmetic.CrossScore", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "arithmetic.CrossNuclide", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "arithmetic.CrossFilter", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "arithmetic.AggregateScore", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "arithmetic.AggregateNuclide", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "arithmetic.AggregateFilter", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "WeightWindows", status: Status::Aliased, rust: "crate::physics::weight_windows::WeightWindows" },
    Entry { module: "openmc", name: "WeightWindowsList", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "WeightWindowGenerator", status: Status::Equivalent, rust: "`crate::physics::weight_windows::WeightWindows::update_magic` (MAGIC only, no FW-CADIS)" },
    Entry { module: "openmc", name: "hdf5_to_wws", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "wwinp_to_wws", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "cmfd.CMFDMesh", status: Status::Missing, rust: "" },
    Entry { module: "openmc", name: "cmfd.CMFDRun", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "calculate_volumes", status: Status::Equivalent, rust: "`VolumeCalculation::run`" },
    Entry { module: "openmc.lib", name: "current_batch", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "export_properties", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "export_weight_windows", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "finalize", status: Status::Equivalent, rust: "dropping the Rust value; nothing to finalise" },
    Entry { module: "openmc.lib", name: "find_cell", status: Status::Equivalent, rust: "`Geometry::locate`" },
    Entry { module: "openmc.lib", name: "find_material", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "dagmc_universe_cell_ids", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "global_bounding_box", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "global_tallies", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "hard_reset", status: Status::Equivalent, rust: "dropping the Rust value; nothing to finalise" },
    Entry { module: "openmc.lib", name: "id_map", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "import_properties", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "import_weight_windows", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "init", status: Status::Equivalent, rust: "`CsgPowerIteration::new`" },
    Entry { module: "openmc.lib", name: "is_statepoint_batch", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "iter_batches", status: Status::Equivalent, rust: "`CsgPowerIteration::step`" },
    Entry { module: "openmc.lib", name: "keff", status: Status::Equivalent, rust: "`CsgGenerationReport::k`" },
    Entry { module: "openmc.lib", name: "load_nuclide", status: Status::Equivalent, rust: "the `Nuclide` constructors" },
    Entry { module: "openmc.lib", name: "master", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "next_batch", status: Status::Equivalent, rust: "`CsgPowerIteration::step`" },
    Entry { module: "openmc.lib", name: "num_realizations", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "plot_geometry", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "property_map", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "reset", status: Status::Equivalent, rust: "dropping the Rust value; nothing to finalise" },
    Entry { module: "openmc.lib", name: "reset_timers", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "run", status: Status::Equivalent, rust: "`Model::run`" },
    Entry { module: "openmc.lib", name: "run_in_memory", status: Status::Equivalent, rust: "dropping the Rust value; nothing to finalise" },
    Entry { module: "openmc.lib", name: "run_random_ray", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "sample_external_source", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "slice_data", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "slice_data_overlap_count", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "slice_data_overlap_info", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "simulation_finalize", status: Status::Equivalent, rust: "dropping the Rust value; nothing to finalise" },
    Entry { module: "openmc.lib", name: "simulation_init", status: Status::Equivalent, rust: "`CsgPowerIteration::new`" },
    Entry { module: "openmc.lib", name: "source_bank", status: Status::Equivalent, rust: "`CsgPowerIteration::source_sites`" },
    Entry { module: "openmc.lib", name: "statepoint_load", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "statepoint_write", status: Status::Missing, rust: "" },
    Entry { module: "openmc.lib", name: "AzimuthalFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "Cell", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "CellFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "CellInstanceFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "CellbornFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "CellfromFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "CollisionFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "CylindricalMesh", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "DelayedGroupFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "DistribcellFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "EnergyFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "EnergyFunctionFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "EnergyoutFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "Filter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "LegendreFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "Material", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "MaterialFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "MaterialFromFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "Mesh", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "MeshFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "MeshBornFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "MeshSurfaceFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "MuFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "Nuclide", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "ParentNuclideFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "ParticleFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "ParticleProductionFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "PolarFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "ReactionFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "RectilinearMesh", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "RegularMesh", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "SpatialLegendreFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "SphericalHarmonicsFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "SphericalMesh", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "SolidRayTracePlot", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "SurfaceFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "Tally", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "TemporarySession", status: Status::Equivalent, rust: "dropping the Rust value; nothing to finalise" },
    Entry { module: "openmc.lib", name: "UniverseFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "UnstructuredMesh", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "WeightFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "WeightWindows", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "ZernikeFilter", status: Status::Equivalent, rust: "the `openmc` type of the same name (no separate C-API handle)" },
    Entry { module: "openmc.lib", name: "ZernikeRadialFilter", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "IncidentNeutron", status: Status::Equivalent, rust: "`material::nuclide::Nuclide`" },
    Entry { module: "openmc.data", name: "Reaction", status: Status::Equivalent, rust: "`material::reaction` and `hdf5::nuclide_laws::Product`" },
    Entry { module: "openmc.data", name: "Product", status: Status::Equivalent, rust: "`material::reaction` and `hdf5::nuclide_laws::Product`" },
    Entry { module: "openmc.data", name: "FissionEnergyRelease", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "DataLibrary", status: Status::Equivalent, rust: "`data::DataLibrary` (`Model::load_data`); `interface::NuclearDataLibrary`" },
    Entry { module: "openmc.data", name: "Decay", status: Status::Equivalent, rust: "`hdf5::depletion_chain_from_endf` records" },
    Entry { module: "openmc.data", name: "FissionProductYields", status: Status::Equivalent, rust: "`hdf5::depletion_chain_from_endf` records" },
    Entry { module: "openmc.data", name: "WindowedMultipole", status: Status::Aliased, rust: "njoy_outram_park_fork::wmp::WindowedMultipole" },
    Entry { module: "openmc.data", name: "ProbabilityTables", status: Status::Equivalent, rust: "`purr::UrrProbabilityTables`" },
    Entry { module: "openmc.data", name: "IncidentPhoton", status: Status::Equivalent, rust: "the `punggol` crate (photon transport), not a dependency here" },
    Entry { module: "openmc.data", name: "PhotonReaction", status: Status::Equivalent, rust: "the `punggol` crate (photon transport), not a dependency here" },
    Entry { module: "openmc.data", name: "AtomicRelaxation", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ThermalScattering", status: Status::Aliased, rust: "crate::material::thermal::ThermalScattering" },
    Entry { module: "openmc.data", name: "ThermalScatteringReaction", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "CoherentElastic", status: Status::Aliased, rust: "njoy_outram_park_fork::thermr::mf7::CoherentElastic" },
    Entry { module: "openmc.data", name: "IncoherentElastic", status: Status::Aliased, rust: "njoy_outram_park_fork::thermr::mf7::IncoherentElastic" },
    Entry { module: "openmc.data", name: "atomic_mass", status: Status::Aliased, rust: "crate::material::atomic_mass::atomic_mass" },
    Entry { module: "openmc.data", name: "atomic_weight", status: Status::Equivalent, rust: "`NuclearData::atomic_masses` (from each tape's AWR, not the AME table)" },
    Entry { module: "openmc.data", name: "combine_distributions", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "decay_constant", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "decay_energy", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "decay_photon_energy", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "dose_coefficients", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "gnds_name", status: Status::Aliased, rust: "crate::plotter::endf_tables::gnds_name" },
    Entry { module: "openmc.data", name: "half_life", status: Status::Equivalent, rust: "the `half_life` method of the table in `waste`" },
    Entry { module: "openmc.data", name: "isotopes", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "kalbach_slope", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "linearize", status: Status::Equivalent, rust: "`reconr::linearize`, `resxsr` thinning" },
    Entry { module: "openmc.data", name: "mass_attenuation_coefficient", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "mass_energy_absorption_coefficient", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "thin", status: Status::Equivalent, rust: "`reconr::linearize`, `resxsr` thinning" },
    Entry { module: "openmc.data", name: "water_density", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "zam", status: Status::Aliased, rust: "crate::plotter::endf_tables::zam" },
    Entry { module: "openmc.data", name: "Function1D", status: Status::Aliased, rust: "crate::plotter::function1d::Function1D" },
    Entry { module: "openmc.data", name: "Tabulated1D", status: Status::Aliased, rust: "crate::plotter::function1d::Tabulated1D" },
    Entry { module: "openmc.data", name: "Polynomial", status: Status::Aliased, rust: "crate::plotter::function1d::Polynomial" },
    Entry { module: "openmc.data", name: "Combination", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "Sum", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "Regions1D", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ResonancesWithBackground", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "AngleEnergy", status: Status::Aliased, rust: "njoy_outram_park_fork::hdf5::nuclide_laws::AngleEnergy" },
    Entry { module: "openmc.data", name: "KalbachMann", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "CorrelatedAngleEnergy", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "UncorrelatedAngleEnergy", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "NBodyPhaseSpace", status: Status::Aliased, rust: "crate::physics::nbody::NBodyPhaseSpace" },
    Entry { module: "openmc.data", name: "LaboratoryAngleEnergy", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "AngleDistribution", status: Status::Aliased, rust: "njoy_outram_park_fork::hdf5::nuclide_laws::AngleDistribution" },
    Entry { module: "openmc.data", name: "EnergyDistribution", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ArbitraryTabulated", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "GeneralEvaporation", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "MaxwellEnergy", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "Evaporation", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "WattEnergy", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "MadlandNix", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "DiscretePhoton", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "LevelInelastic", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ContinuousTabular", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "CoherentElasticAE", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "IncoherentElasticAE", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "IncoherentElasticAEDiscrete", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "IncoherentInelasticAEDiscrete", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "MixedElasticAE", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "Resonances", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ResonanceRange", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "SingleLevelBreitWigner", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "MultiLevelBreitWigner", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ReichMoore", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "RMatrixLimited", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ResonanceCovariances", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ResonanceCovarianceRange", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "SingleLevelBreitWignerCovariance", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "MultiLevelBreitWignerCovariance", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ReichMooreCovariance", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ParticlePair", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "SpinGroup", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "Unresolved", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ace.Library", status: Status::Equivalent, rust: "`njoy_outram_park_fork::acer::read::RawAceTable`" },
    Entry { module: "openmc.data", name: "ace.Table", status: Status::Equivalent, rust: "`njoy_outram_park_fork::acer::read::RawAceTable`" },
    Entry { module: "openmc.data", name: "ace.TableType", status: Status::Equivalent, rust: "`njoy_outram_park_fork::acer::read::RawAceTable`" },
    Entry { module: "openmc.data", name: "ace.ascii_to_binary", status: Status::Equivalent, rust: "`njoy_outram_park_fork::acer::read::RawAceTable`" },
    Entry { module: "openmc.data", name: "ace.get_libraries_from_xsdir", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "ace.get_libraries_from_xsdata", status: Status::Missing, rust: "" },
    Entry { module: "openmc.data", name: "endf.Evaluation", status: Status::Equivalent, rust: "`njoy_outram_park_fork::endf::tape::Tape`" },
    Entry { module: "openmc.data", name: "endf.float_endf", status: Status::Equivalent, rust: "`njoy_outram_park_fork::endf` record parsers" },
    Entry { module: "openmc.data", name: "endf.get_cont_record", status: Status::Equivalent, rust: "`njoy_outram_park_fork::endf` record parsers" },
    Entry { module: "openmc.data", name: "endf.get_evaluations", status: Status::Equivalent, rust: "`njoy_outram_park_fork::endf` record parsers" },
    Entry { module: "openmc.data", name: "endf.get_head_record", status: Status::Equivalent, rust: "`njoy_outram_park_fork::endf` record parsers" },
    Entry { module: "openmc.data", name: "endf.get_tab1_record", status: Status::Equivalent, rust: "`njoy_outram_park_fork::endf` record parsers" },
    Entry { module: "openmc.data", name: "endf.get_tab2_record", status: Status::Equivalent, rust: "`njoy_outram_park_fork::endf` record parsers" },
    Entry { module: "openmc.data", name: "endf.get_text_record", status: Status::Equivalent, rust: "`njoy_outram_park_fork::endf` record parsers" },
    Entry { module: "openmc.data", name: "njoy.run", status: Status::Equivalent, rust: "`njoy_outram_park_fork::process` (a port, not a call to NJOY)" },
    Entry { module: "openmc.data", name: "njoy.make_pendf", status: Status::Equivalent, rust: "`njoy_outram_park_fork::process` (a port, not a call to NJOY)" },
    Entry { module: "openmc.data", name: "njoy.make_ace", status: Status::Equivalent, rust: "`njoy_outram_park_fork::process` (a port, not a call to NJOY)" },
    Entry { module: "openmc.data", name: "njoy.make_ace_thermal", status: Status::Equivalent, rust: "`njoy_outram_park_fork::process` (a port, not a call to NJOY)" },
    Entry { module: "openmc.deplete", name: "PredictorIntegrator", status: Status::Aliased, rust: "crate::depletion::independent::PredictorIntegrator" },
    Entry { module: "openmc.deplete", name: "CECMIntegrator", status: Status::Aliased, rust: "crate::depletion::independent::CECMIntegrator" },
    Entry { module: "openmc.deplete", name: "CELIIntegrator", status: Status::Aliased, rust: "crate::depletion::independent::CELIIntegrator" },
    Entry { module: "openmc.deplete", name: "CF4Integrator", status: Status::Aliased, rust: "crate::depletion::independent::CF4Integrator" },
    Entry { module: "openmc.deplete", name: "EPCRK4Integrator", status: Status::Aliased, rust: "crate::depletion::independent::EPCRK4Integrator" },
    Entry { module: "openmc.deplete", name: "LEQIIntegrator", status: Status::Aliased, rust: "crate::depletion::independent::LEQIIntegrator" },
    Entry { module: "openmc.deplete", name: "SICELIIntegrator", status: Status::Aliased, rust: "crate::depletion::independent::SICELIIntegrator" },
    Entry { module: "openmc.deplete", name: "SILEQIIntegrator", status: Status::Aliased, rust: "crate::depletion::independent::SILEQIIntegrator" },
    Entry { module: "openmc.deplete", name: "CoupledOperator", status: Status::Aliased, rust: "crate::depletion::coupled_operator::CoupledOperator" },
    Entry { module: "openmc.deplete", name: "IndependentOperator", status: Status::Aliased, rust: "crate::depletion::independent::IndependentOperator" },
    Entry { module: "openmc.deplete", name: "get_microxs_and_flux", status: Status::Aliased, rust: "crate::depletion::microxs_transport::get_microxs_and_flux" },
    Entry { module: "openmc.deplete", name: "Chain", status: Status::Aliased, rust: "crate::depletion::chain::DepletionChain" },
    Entry { module: "openmc.deplete", name: "DecayTuple", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "Nuclide", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "ReactionTuple", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "FissionYieldDistribution", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "FissionYield", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "AtomNumber", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "MicroXS", status: Status::Aliased, rust: "crate::depletion::microxs::MultigroupMicroXs" },
    Entry { module: "openmc.deplete", name: "OperatorResult", status: Status::Aliased, rust: "PETIR::OperatorResult" },
    Entry { module: "openmc.deplete", name: "ReactionRates", status: Status::Aliased, rust: "crate::depletion::ReactionRates" },
    Entry { module: "openmc.deplete", name: "Results", status: Status::Aliased, rust: "crate::depletion::independent::Results" },
    Entry { module: "openmc.deplete", name: "StepResult", status: Status::Aliased, rust: "crate::depletion::independent::StepResult" },
    Entry { module: "openmc.deplete", name: "cram.IPFCramSolver", status: Status::Equivalent, rust: "`petir::depletion::cram` (IPF CRAM)" },
    Entry { module: "openmc.deplete", name: "cram.CRAM16", status: Status::Aliased, rust: "crate::depletion::cram::cram16" },
    Entry { module: "openmc.deplete", name: "cram.CRAM48", status: Status::Aliased, rust: "crate::depletion::cram::cram48" },
    Entry { module: "openmc.deplete", name: "pool.deplete", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "helpers.AveragedFissionYieldHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "helpers.ChainFissionHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "helpers.ConstantFissionYieldHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "helpers.DirectReactionRateHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "helpers.EnergyScoreHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "helpers.FissionYieldCutoffHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "helpers.FluxCollapseHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "transfer_rates.ExternalSourceRates", status: Status::Aliased, rust: "crate::depletion::external_rates::ExternalSourceRates" },
    Entry { module: "openmc.deplete", name: "transfer_rates.TransferRates", status: Status::Aliased, rust: "crate::depletion::external_rates::TransferRates" },
    Entry { module: "openmc.deplete", name: "helpers.TalliedFissionYieldHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "openmc_operator.OpenMCOperator", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "abc.TransportOperator", status: Status::Aliased, rust: "PETIR::TransportOperator" },
    Entry { module: "openmc.deplete", name: "abc.NormalizationHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "abc.FissionYieldHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "abc.ReactionRateHelper", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "abc.Integrator", status: Status::Aliased, rust: "PETIR::Integrator" },
    Entry { module: "openmc.deplete", name: "abc.SIIntegrator", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "abc.DepSystemSolver", status: Status::Aliased, rust: "PETIR::DepSystemSolver" },
    Entry { module: "openmc.deplete", name: "R2SManager", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "d1s.prepare_tallies", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "d1s.time_correction_factors", status: Status::Missing, rust: "" },
    Entry { module: "openmc.deplete", name: "d1s.apply_time_correction", status: Status::Missing, rust: "" },
    Entry { module: "openmc.examples", name: "random_ray_pin_cell", status: Status::Missing, rust: "" },
    Entry { module: "openmc.examples", name: "random_ray_three_region_cube_with_detectors", status: Status::Missing, rust: "" },
    Entry { module: "openmc.examples", name: "slab_mg", status: Status::Missing, rust: "" },
    Entry { module: "openmc.examples", name: "sphere_with_shielded_pocket", status: Status::Missing, rust: "" },
    Entry { module: "openmc.examples", name: "pwr_pin_cell", status: Status::Missing, rust: "" },
    Entry { module: "openmc.examples", name: "pwr_assembly", status: Status::Missing, rust: "" },
    Entry { module: "openmc.examples", name: "pwr_core", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "convert_flux_groups", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "EnergyGroups", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "MGXS", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.mgxs", name: "MatrixMGXS", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.mgxs", name: "AbsorptionXS", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.mgxs", name: "CaptureXS", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.mgxs", name: "Chi", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.mgxs", name: "Current", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "DiffusionCoefficient", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "FissionXS", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.mgxs", name: "InverseVelocity", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "KappaFissionXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "MultiplicityMatrixXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "NuFissionMatrixXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "ReducedAbsorptionXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "ScatterXS", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.mgxs", name: "ScatterMatrixXS", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.mgxs", name: "ScatterProbabilityMatrix", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "TotalXS", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.mgxs", name: "TransportXS", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.mgxs", name: "ArbitraryXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "ArbitraryMatrixXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "MeshSurfaceMGXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "MDGXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "MatrixMDGXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "ChiDelayed", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "DelayedNuFissionXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "DelayedNuFissionMatrixXS", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "Beta", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "DecayRate", status: Status::Missing, rust: "" },
    Entry { module: "openmc.mgxs", name: "Library", status: Status::Equivalent, rust: "the `tally` MGXS columns and `physics::physics_mg`" },
    Entry { module: "openmc.model", name: "borated_water", status: Status::Missing, rust: "" },
    Entry { module: "openmc.model", name: "subdivide", status: Status::Missing, rust: "" },
    Entry { module: "openmc.model", name: "pin", status: Status::Missing, rust: "" },
    Entry { module: "openmc.model", name: "ConicalFrustum", status: Status::Aliased, rust: "crate::geometry::composite::ConicalFrustum" },
    Entry { module: "openmc.model", name: "CruciformPrism", status: Status::Aliased, rust: "crate::geometry::composite::CruciformPrism" },
    Entry { module: "openmc.model", name: "CylinderSector", status: Status::Aliased, rust: "crate::geometry::composite::CylinderSector" },
    Entry { module: "openmc.model", name: "HexagonalPrism", status: Status::Missing, rust: "" },
    Entry { module: "openmc.model", name: "IsogonalOctagon", status: Status::Aliased, rust: "crate::geometry::composite::IsogonalOctagon" },
    Entry { module: "openmc.model", name: "OrthogonalBox", status: Status::Missing, rust: "" },
    Entry { module: "openmc.model", name: "Polygon", status: Status::Aliased, rust: "crate::geometry::composite::Polygon" },
    Entry { module: "openmc.model", name: "RectangularParallelepiped", status: Status::Missing, rust: "" },
    Entry { module: "openmc.model", name: "RectangularPrism", status: Status::Aliased, rust: "crate::geometry::composite::RectangularPrism" },
    Entry { module: "openmc.model", name: "RightCircularCylinder", status: Status::Missing, rust: "" },
    Entry { module: "openmc.model", name: "Vessel", status: Status::Aliased, rust: "crate::geometry::composite::Vessel" },
    Entry { module: "openmc.model", name: "XConeOneSided", status: Status::Equivalent, rust: "`geometry::composite::ConeOneSided` with its axis" },
    Entry { module: "openmc.model", name: "YConeOneSided", status: Status::Equivalent, rust: "`geometry::composite::ConeOneSided` with its axis" },
    Entry { module: "openmc.model", name: "ZConeOneSided", status: Status::Equivalent, rust: "`geometry::composite::ConeOneSided` with its axis" },
    Entry { module: "openmc.model", name: "TRISO", status: Status::Aliased, rust: "crate::geometry::triso_particle::TrisoParticle" },
    Entry { module: "openmc.model", name: "create_triso_lattice", status: Status::Aliased, rust: "crate::pyapi::create_triso_lattice" },
    Entry { module: "openmc.model", name: "pack_spheres", status: Status::Aliased, rust: "crate::pebble_beds::sphere_packing::pack_spheres" },
    Entry { module: "openmc.model", name: "Model", status: Status::Aliased, rust: "crate::pyapi::Model" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmoc_material", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmc_material", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmoc_surface", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmc_surface", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmoc_cell", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmc_cell", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmoc_universe", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmc_universe", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmoc_lattice", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmc_lattice", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmoc_geometry", status: Status::Missing, rust: "" },
    Entry { module: "openmc.openmoc_compatible", name: "get_openmc_geometry", status: Status::Missing, rust: "" },
    Entry { module: "openmc.stats", name: "Univariate", status: Status::Equivalent, rust: "`source::distribution::Distribution`" },
    Entry { module: "openmc.stats", name: "Discrete", status: Status::Aliased, rust: "crate::prelude::api::outrammc::stats::Discrete" },
    Entry { module: "openmc.stats", name: "Uniform", status: Status::Aliased, rust: "crate::prelude::api::outrammc::stats::Uniform" },
    Entry { module: "openmc.stats", name: "PowerLaw", status: Status::Aliased, rust: "crate::prelude::api::outrammc::stats::PowerLaw" },
    Entry { module: "openmc.stats", name: "Maxwell", status: Status::Aliased, rust: "crate::prelude::api::outrammc::stats::Maxwell" },
    Entry { module: "openmc.stats", name: "Watt", status: Status::Aliased, rust: "crate::prelude::api::outrammc::stats::Watt" },
    Entry { module: "openmc.stats", name: "Tabular", status: Status::Aliased, rust: "crate::source::distribution::Tabular" },
    Entry { module: "openmc.stats", name: "Legendre", status: Status::Aliased, rust: "crate::source::distribution::Legendre" },
    Entry { module: "openmc.stats", name: "Mixture", status: Status::Aliased, rust: "crate::source::distribution::Mixture" },
    Entry { module: "openmc.stats", name: "Normal", status: Status::Aliased, rust: "crate::prelude::api::outrammc::stats::Normal" },
    Entry { module: "openmc.stats", name: "DecaySpectrum", status: Status::Missing, rust: "" },
    Entry { module: "openmc.stats", name: "delta_function", status: Status::Aliased, rust: "crate::prelude::api::outrammc::stats::delta_function" },
    Entry { module: "openmc.stats", name: "fusion_neutron_spectrum", status: Status::Missing, rust: "" },
    Entry { module: "openmc.stats", name: "muir", status: Status::Missing, rust: "" },
    Entry { module: "openmc.stats", name: "UnitSphere", status: Status::Equivalent, rust: "`source::angle::AngleKind`" },
    Entry { module: "openmc.stats", name: "PolarAzimuthal", status: Status::Equivalent, rust: "`source::angle::AngleKind`" },
    Entry { module: "openmc.stats", name: "Isotropic", status: Status::Equivalent, rust: "`source::angle::AngleKind`" },
    Entry { module: "openmc.stats", name: "Monodirectional", status: Status::Equivalent, rust: "`source::angle::AngleKind`" },
    Entry { module: "openmc.stats", name: "Spatial", status: Status::Equivalent, rust: "`source::spatial::SpatialKind` / `distribution::SpatialDistribution`" },
    Entry { module: "openmc.stats", name: "CartesianIndependent", status: Status::Equivalent, rust: "`source::spatial::SpatialKind` / `distribution::SpatialDistribution`" },
    Entry { module: "openmc.stats", name: "CylindricalIndependent", status: Status::Equivalent, rust: "`source::spatial::SpatialKind` / `distribution::SpatialDistribution`" },
    Entry { module: "openmc.stats", name: "SphericalIndependent", status: Status::Equivalent, rust: "`source::spatial::SpatialKind` / `distribution::SpatialDistribution`" },
    Entry { module: "openmc.stats", name: "Box", status: Status::Equivalent, rust: "`source::spatial::SpatialKind` / `distribution::SpatialDistribution`" },
    Entry { module: "openmc.stats", name: "Point", status: Status::Equivalent, rust: "`source::spatial::SpatialKind` / `distribution::SpatialDistribution`" },
    Entry { module: "openmc.stats", name: "MeshSpatial", status: Status::Equivalent, rust: "`source::spatial::SpatialKind` / `distribution::SpatialDistribution`" },
    Entry { module: "openmc.stats", name: "PointCloud", status: Status::Equivalent, rust: "`SpatialDistribution::point_cloud`" },
    Entry { module: "openmc.stats", name: "spherical_uniform", status: Status::Missing, rust: "" },
    Entry { module: "openmc.stats", name: "cylindrical_uniform", status: Status::Missing, rust: "" },
];

#[cfg(test)]
mod tests {
    use super::outrammc::stats;
    use super::{Status, COVERAGE};
    use crate::source::distribution::Distribution;

    /// Each Python-named constructor builds the distribution its crate-named
    /// counterpart builds.
    #[test]
    fn stats_constructors_match_the_crate_constructors() {
        assert_eq!(stats::Discrete(&[1.0, 2.0], &[0.25, 0.75]), Distribution::discrete(&[1.0, 2.0], &[0.25, 0.75]));
        assert_eq!(stats::delta_function(3.0), Distribution::discrete(&[3.0], &[1.0]));
        assert_eq!(stats::Uniform(1.0, 2.0), Distribution::uniform(1.0, 2.0));
        assert_eq!(stats::PowerLaw(1.0, 2.0, 0.5), Distribution::power_law(1.0, 2.0, 0.5));
        assert_eq!(stats::Maxwell(1.3e6), Distribution::maxwell(1.3e6));
        assert_eq!(stats::Watt(0.988e6, 2.249e-6), Distribution::watt(0.988e6, 2.249e-6));
        match (stats::Normal(1.0, 0.1), Distribution::normal(1.0, 0.1, -f64::MAX, f64::MAX)) {
            (Ok(a), Ok(b)) => assert_eq!(a, b),
            (a, b) => panic!("an untruncated normal must build: {a:?} {b:?}"),
        }
    }

    /// The table lists exactly the names in the `autosummary` blocks of the
    /// pinned OpenMC reference. Skips, saying so, without the submodule.
    #[test]
    fn coverage_table_lists_every_name_of_openmcs_python_api_reference() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../upstream/openmc/docs/source/pythonapi");
        let Ok(entries) = std::fs::read_dir(dir) else {
            eprintln!("SKIPPED: upstream/openmc is not checked out ({dir})");
            return;
        };
        let mut upstream = 0usize;
        for entry in entries.flatten() {
            let text = match std::fs::read_to_string(entry.path()) {
                Ok(t) => t,
                Err(e) => panic!("an upstream .rst file must be readable: {e}"),
            };
            let mut inside = false;
            for line in text.lines() {
                if line.contains(".. autosummary::") {
                    inside = true;
                } else if inside && !line.trim().is_empty() {
                    if !line.starts_with(' ') {
                        inside = false;
                    } else if !line.trim().starts_with(':') {
                        upstream += 1;
                        let name = line.trim();
                        assert!(
                            COVERAGE.iter().any(|e| name.ends_with(e.name)),
                            "{name} is in upstream's reference and not in COVERAGE"
                        );
                    }
                }
            }
        }
        assert_eq!(upstream, COVERAGE.len());
        assert!(COVERAGE.iter().all(|e| (e.status == Status::Missing) == e.rust.is_empty()));
    }
}
