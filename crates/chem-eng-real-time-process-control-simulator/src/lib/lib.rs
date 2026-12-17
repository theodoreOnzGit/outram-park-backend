// Copyright [2023] [Theodore Kay Chen Ong, Professor Per F. Peterson,
// University of California, Berkeley
// Thermal Hydraulics Lab, Repository Contributors and
// Singapore Nuclear Research and Safety Initiative (SNRSI)]
//
// SPDX-License-Identifier: GPL-3.0-only
//
// Relicensed from Apache-2.0 to GPL-3.0-only on 2026-08-11 by the sole
// copyright holder (maintainer-directed) — see the crate NOTICE file.
// Versions of this crate published to crates.io before the relicense
// remain available under Apache-2.0.
//
// This program is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, version 3 of the License.
//
// This program is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// General Public License for more details.
//
// You should have received a copy of the GNU General Public License along
// with this program.  If not, see <https://www.gnu.org/licenses/>.
// `no_std` + `alloc` without the default `std` feature (gh:#1612, epic
// gh:#1585). Unit tests always build with `std`.
#![cfg_attr(not(any(feature = "std", test)), no_std)]
#![cfg_attr(not(feature = "std"), allow(dead_code, unused_imports))]

extern crate alloc;
extern crate thiserror_nostd as thiserror;

/// What the `std` prelude gives every module and a `no_std` build has to
/// import: the `alloc` types and macros, and `petir::real::Real` for the
/// float methods `core` lacks (`sqrt`, `floor`, ...). Glob-imported by each
/// module in `no_std` builds only, so a `std` build resolves every name, and
/// computes every number, exactly as before.
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
pub(crate) mod nostd_prelude {
    pub(crate) use alloc::borrow::ToOwned;
    pub(crate) use alloc::boxed::Box;
    pub(crate) use alloc::format;
    pub(crate) use alloc::string::{String, ToString};
    pub(crate) use alloc::vec;
    pub(crate) use alloc::vec::Vec;
    pub(crate) use petir::real::Real;
}
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use nostd_prelude::*;

/// Agentic code (since 2026-08-11), which the public API re-exports. See the
/// module docs (gh:#2082).
pub(crate) mod agentic;
/// Legacy, pre-agentic code: v0.1.1 (2026-06-19), restored as ground truth
/// with only mechanical `no_std` edits. Not part of the public API; it is
/// exercised by its own tests and compared against [`agentic`] (gh:#2082).
pub(crate) mod legacy;

/// Agentic copy against the legacy ground truth (gh:#2082).
#[cfg(test)]
mod legacy_vs_agentic;

pub use agentic::alpha_nightly;
pub use agentic::beta_testing;
pub use agentic::stable;

/// Convenience re-exports: `use chem_eng_real_time_process_control_simulator::prelude::*;`
///
/// The tiered preludes (`alpha_nightly::prelude`, `beta_testing::prelude`,
/// `stable::prelude`) remain available for callers who want to pin one. This
/// module exists because the *plain* path is what a caller writes first, and
/// without it that path did not resolve at all — the crate's own examples all
/// reach for `alpha_nightly::prelude::*`, which is not a name anyone guesses.
///
/// It forwards to `alpha_nightly`, which is currently the only populated tier.
/// When `beta_testing` or `stable` is filled in, re-point this at the most
/// stable populated tier rather than adding a fourth thing to choose between.
///
/// ```
/// use chem_eng_real_time_process_control_simulator::prelude::*;
///
/// // Transfer-function types resolve from the prelude alone.
/// fn takes_tf(_: &TransferFn, _: &TransferFnFirstOrder, _: &TransferFnSecondOrder) {}
/// ```
pub mod prelude {
    pub use crate::alpha_nightly::prelude::*;
}
