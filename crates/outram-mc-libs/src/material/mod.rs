//! Materials and the nuclear data behind them.
//!
//! - [`nuclide`]: one nuclide's cross sections and secondary-particle laws
//!   ([`Nuclide`](nuclide::Nuclide)), from embedded, ENDF, ACE or HDF5 data.
//! - [`cell_temperature`]: a cell's temperature selects its material's
//!   lookup temperature, as OpenMC (GitHub #313).
//! - [`material`]: a mixture of nuclides at atom densities, and the
//!   macroscopic cross sections of that mixture.
//! - [`processed`]: a nuclide's RECONR/BROADR/PURR products as plain
//!   numbers, to share the expensive half of building it (gh:#786).
//! - [`thermal`]: bound-atom S(alpha,beta) thermal scattering.
//! - [`reaction`]: reaction identifiers used across the above.
//! - [`speed`]: [`SpeedTier`](speed::SpeedTier), trading accuracy for speed in
//!   nuclear-data processing and cross-section lookup.
//! - [`temperature_interpolation`]: OpenMC's stochastic choice between tables
//!   at bracketing temperatures (GitHub #947). Not on a transport path yet.
//!
//! Geometry, sources and tallies live in their own modules; transport itself
//! is in [`crate::physics`].
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
pub mod atomic_mass;
pub mod cell_temperature;
pub mod composition;
pub mod log_grid;
pub mod material;
pub mod material_sab;
pub mod nuclide;
pub mod processed;
pub mod reaction;
pub mod speed;
pub mod temperature_interpolation;
pub mod thermal;
