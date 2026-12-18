//! Ready-made cases: the boundary conditions, solver settings and
//! diagnostics of a named flow, shared by V&V tests and demos.
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
pub mod double_pipe;
pub mod helical_coil;
pub mod laminar_pipe;
/// The pimpleFoam lid-driven cavity and its Ghia (1982) reference (gh:#2085).
/// Reads the case folder, so `std` only.
#[cfg(feature = "std")]
pub mod lid_driven_cavity;
