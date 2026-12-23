//! Pebble-bed reactor specialization — the doubly-heterogeneous transport slice.
//!
//! This module is where `outram-mc-libs` deliberately specializes. The fork's target
//! application is the **pebble-bed reactor**, whose geometry is *doubly
//! heterogeneous*: thousands of sub-millimetre TRISO fuel particles are packed in a
//! graphite matrix to form a pebble, and tens of thousands of pebbles are packed
//! into the core. A pebble holds O(10⁴) TRISO kernels; a core holds O(10⁵) pebbles —
//! so a naive surface-tracking transport sweep would spend all its time computing
//! distances to an astronomical number of spherical shells.
//!
//! Two families of technique make this tractable, and both live here:
//!
//! - **[`delta_tracking`]** — Woodcock (delta) tracking. Instead of finding the
//!   next material boundary, sample a flight on a *majorant* cross section that
//!   bounds every material, then accept the landing as a real collision with
//!   probability Σ_t(local)/Σ_maj (else it is a virtual collision and the flight
//!   continues). The neutron never needs to know how many TRISO surfaces it flew
//!   past — the dominant win for doubly-heterogeneous media.
//! - **[`sphere_packing`]** — generating and sampling the random packed geometry
//!   itself. Random Sequential Addition (RSA) is implemented
//!   ([`sphere_packing::pack_spheres`]); the RSA–DEM/ODR–DEM high-density hybrids
//!   are future work. See the [`references`] bibliography.
//! - **[`dem_bed`]** — a pebble bed **settled by granular DEM**
//!   (`outram-park-fork-liggghts`, a dependency since 2026-10-02) converted to
//!   pebble centres in cm, with monodispersity enforced and the soft-sphere
//!   overlap measured and reported. It does not yet build a CSG geometry.
//! - **[`triso_lattice`]** — randomly packed particles placed in a CSG
//!   tracking lattice (a port of OpenMC's `create_triso_lattice`), so a
//!   random packing can be surface- or delta-tracked through the ordinary CSG
//!   geometry; the beginner `model::DhRegion` lowers to it.
//! - **[`keff_delta`]** — the assembly: a fission-source k-eigenvalue power
//!   iteration over a reflective cube of packed kernels, with every history
//!   streamed by delta tracking ([`keff_delta::run_keff_delta_in`]). This is the
//!   doubly-heterogeneous k-eff the other two modules exist to make tractable.
//!
//! # See also: the stochastic-media research track
//!
//! Chord Length Sampling (CLS), Semi-Implicit CLS (SCLS) and the Dynamic Inclusion
//! Sphere live in [`crate::stochastic`], **not** here. Those methods apply to any
//! binary random medium — dispersion fuel, burnable-poison particles — not just pebble
//! beds, so filing them under this reactor-specific module would misplace them. The
//! link back is [`crate::stochastic::medium::RsaMedium`], which wraps the
//! [`sphere_packing`] packing generated here as its exact reference model.
//!
//! # Why a dedicated module
//!
//! The rest of the crate is a faithful, application-neutral port of OpenMC. The
//! physics and geometry primitives it provides (surfaces, cells, universes,
//! lattices, the transport loop) are reused unchanged. What is *specialized* — the
//! majorant construction, the delta-tracking flight, and the stochastic-media
//! geometry generators optimized for high TRISO packing fractions — is quarantined
//! here so the specialization intent is explicit and the general port stays general.
//!
//! # References
//!
//! The stochastic-media geometry work draws on Zhe Chuan Tan et al.'s dispersion-fuel
//! papers in the RMC code; the machine-readable citations are in [`references`].

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
pub mod crp_packing;
pub mod delta_tracking;
#[cfg(feature = "std")]
pub mod dem_bed;
pub mod fhr_pebble;
pub mod htr10;
pub mod keff_delta;
pub mod packing_fraction;
pub mod references;
#[cfg(feature = "std")]
pub mod region_bed;
pub mod sphere_packing;
pub mod triso_lattice;
