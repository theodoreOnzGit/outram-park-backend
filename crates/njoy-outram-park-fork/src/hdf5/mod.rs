// SPDX-License-Identifier: AGPL-3.0-only

//! **Read and write for the OpenMC interchange formats.** GitHub #270.
//!
//! Mostly HDF5, plus the two small XML files OpenMC ships beside its HDF5
//! libraries and cannot be used without: the `cross_sections.xml` library index
//! and the depletion chain. They live here because they are nuclear data and
//! the same maintainer direction applies to them.
//!
//! Maintainer direction: HDF5 belongs on the njoy side, for both reading and
//! writing, because it is nuclear data. `outram-mc-libs` stays data-free and
//! file-I/O-free in its inner transport loop and hands structured data to this
//! codec at the run boundary.
//!
//! Reading already existed in `crate::wmp::h5` and
//! `crate::nuclear_data::secondary`. **Writing did not exist anywhere in the
//! workspace** before this module.
//!
//! **Not every writer lives here, though.** `WMP_Library` write is
//! `crate::wmp::h5_write` (a private module; its method is [`crate::wmp::WindowedMultipole::write_h5`]), beside its reader: a reader and writer of one
//! format are the pair most likely to drift, and the round-trip test that stops
//! them drifting has to see both. The formats in this module had no
//! pre-existing reader, which is why their writers are here.
//!
//! [`collision_track`] (gh:#1392) carries its reader beside its writer for
//! the same reason the WMP pair is kept together: the round trip of
//! upstream's own fixtures has to see both.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
#[cfg(feature = "std")]
pub mod collision_track;
#[cfg(feature = "std")]
pub mod cross_sections_xml;
pub mod depletion_chain_from_endf;
pub mod depletion_chain_ops;
pub mod depletion_chain_xml;
pub mod function1d;
#[cfg(feature = "std")]
pub mod from_ace;
#[cfg(feature = "std")]
pub mod from_njoy;
#[cfg(feature = "std")]
pub mod thermal_from_ace;
#[cfg(feature = "std")]
pub mod mgxs_write;
#[cfg(feature = "std")]
pub mod nuclide_laws;
#[cfg(feature = "std")]
pub mod nuclide_read;
#[cfg(feature = "std")]
pub mod nuclide_write;
#[cfg(feature = "std")]
pub mod two_row_attr;
#[cfg(feature = "std")]
pub mod statepoint_write;
#[cfg(feature = "std")]
pub mod thermal_read;
mod xml_scan;
