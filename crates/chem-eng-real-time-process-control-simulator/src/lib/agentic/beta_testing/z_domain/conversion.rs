// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Theodore Kay Chen Ong (OUTRAM PARK workspace)
//
// Ported from the GNU Octave control package ("LTI Syncope"),
// https://github.com/gnu-octave/pkg-control, control 4.2.2+,
// commit f39e2625bffc56864c3af746b4410bb71ce6bbb1:
//   inst/@lti/c2d.m, inst/@lti/d2c.m   (method dispatch and semantics)
//   inst/@tf/__c2d__.m                 (matched pole/zero branch)
//   inst/@tf/__d2c__.m                 (matched pole/zero branch)
//   inst/@ss/__c2d__.m                 (zoh / tustin / prewarp semantics)
//   inst/@ss/__d2c__.m                 (tustin / prewarp semantics)
// Upstream copyright: (C) 2009-2016 Lukas F. Reichlin; inst/@ss/__c2d__.m
// additionally (C) Torsten Lilge. All of the above upstream files are
// GPL-3.0-or-later — the GPLv3 side of the mixed-licence package.
//
// NOT ported: the SLICOT kernels the upstream state-space paths call
// (__sl_mb05nd__ matrix exponential, __sl_ab04md__ bilinear state-space
// transformation), which are the BSD-3-Clause side of the package. The
// zero-order-hold discretisation here is an independent closed-form
// implementation for system order <= 2 (spectral decomposition of the
// companion matrix), and the bilinear/Tustin substitution is carried out
// directly on the transfer-function polynomials. No BSD-3 material is
// reproduced in this file.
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
//
// 2026-12-14 (gh:#2082): the ported logic now lives only in
// `petir::transfer_fn` (PETIR is the maths crate), which carries the same
// upstream attribution. This file keeps the public type, its documented
// signatures and this crate's error type, and forwards to PETIR.

//! Continuous <-> discrete transfer-function conversion (`c2d` / `d2c`).
//!
//! # Methods and their mathematics
//!
//! - **Zero-order hold** ([`C2dMethod::Zoh`]) — the step-invariant
//!   transformation: exact at the sample instants whenever the input is
//!   held constant over each sample interval, which is precisely what a
//!   time-stepping simulator produces. This is the same mathematics as the
//!   O(1) recurrences in `stable_transfer_functions` (see that module's
//!   docs and bead `op-fm5`); here it is computed for a general SISO
//!   transfer function of order <= 2 via the companion-form state-space
//!   `x' = A x + B u`, `Phi = exp(A T)`,
//!   `Gamma = (integral_0^T exp(A s) ds) B`.
//! - **Tustin / bilinear** ([`C2dMethod::Tustin`]) — the substitution
//!   `s = (2/T) (z - 1)/(z + 1)` (the trapezoidal integration rule),
//!   applied directly to the numerator and denominator polynomials. Works
//!   for any order.
//! - **Tustin with prewarping** ([`C2dMethod::TustinPrewarp`]) — bilinear
//!   with `beta = w0 / tan(w0 T / 2)` in place of `2/T`, so the frequency
//!   response is exact at the angular frequency `w0` (upstream
//!   `inst/@ss/__c2d__.m` uses the identical `beta`).
//! - **Matched pole/zero** ([`C2dMethod::MatchedPoleZero`]) — maps every
//!   pole and finite zero through `z = exp(s T)`, fills the excess zeros at
//!   `z = -1` (all but one), and matches the gain at DC (or, if a pole or
//!   zero sits on the imaginary axis near DC, at the first clear frequency)
//!   — a direct port of the matched branch of `inst/@tf/__c2d__.m`.
//!
//! `d2c` supports `Tustin`, `TustinPrewarp` (the inverse substitution
//! `z = (beta + s)/(beta - s)`) and `MatchedPoleZero` (`s = ln(z)/T`).
//! **`d2c` by zero-order hold is deliberately not ported**: upstream
//! computes it with a matrix logarithm (`logm`), a general dense-matrix
//! algorithm out of scope here — tracked as a follow-up bead rather than
//! half-implemented. The same applies to upstream's `foh` (first-order
//! hold) and `impulse` invariant methods on the `c2d` side.
//!
//! # References
//!
//! The zero-order-hold mathematics is the same textbook material cited in
//! `stable_transfer_functions/first_order_transfer_fn.rs` (Astrom &
//! Wittenmark; Seborg, Edgar, Mellichamp & Doyle; Franklin, Powell &
//! Workman; Ogata; Oppenheim & Schafer; Smith). As recorded there and in
//! bead `op-ia5j`, **those citations are unverified against physical
//! copies — no edition, year or page number is given, and none should be
//! added without checking.**

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use uom::si::f64::*;

use super::continuous_tf::ContinuousTransferFn;
use super::discrete_tf::DiscreteTransferFn;
use super::{from_petir, ZDomainError};
use petir::transfer_fn::{C2dMethod as PetirC2d, D2cMethod as PetirD2c};

/// Continuous-to-discrete conversion method (`c2d`).
///
/// Enum dispatch per the workspace Rust design rules (no trait objects).
/// Upstream Octave method strings map as: `"zoh"`/`"std"` -> [`Self::Zoh`],
/// `"tustin"`/`"bilin"` -> [`Self::Tustin`], `"prewarp"` ->
/// [`Self::TustinPrewarp`], `"matched"` -> [`Self::MatchedPoleZero`].
/// Upstream's `"foh"` and `"impulse"` are not ported (see module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum C2dMethod {
    /// Zero-order hold (step-invariant): exact at sample instants for
    /// piecewise-constant input. Requires a proper transfer function of
    /// order <= 2.
    Zoh,
    /// Bilinear (trapezoidal) transformation, `s = (2/T)(z-1)/(z+1)`.
    /// Any order.
    Tustin,
    /// Bilinear transformation with frequency prewarping: the discrete
    /// frequency response is exact at `prewarp_frequency`. Any order.
    TustinPrewarp {
        /// Angular frequency `w0` at which the response is matched, in
        /// rad/s (`uom` `AngularVelocity`). Must satisfy `0 < w0 < pi/T`.
        prewarp_frequency: AngularVelocity,
    },
    /// Matched pole/zero method (`z = exp(s T)` on poles and finite zeros,
    /// excess zeros at `z = -1`, gain matched at DC). Requires order <= 2.
    MatchedPoleZero,
}

/// Discrete-to-continuous conversion method (`d2c`).
///
/// Upstream's `"zoh"` inverse needs a matrix logarithm and is deliberately
/// absent (see module docs and the follow-up bead).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum D2cMethod {
    /// Inverse bilinear transformation, `z = (beta + s)/(beta - s)` with
    /// `beta = 2/T`. Any order.
    Tustin,
    /// Inverse bilinear transformation with prewarping at
    /// `prewarp_frequency` (rad/s); `beta = w0 / tan(w0 T / 2)`.
    TustinPrewarp {
        /// Angular frequency `w0` in rad/s; must satisfy `0 < w0 < pi/T`.
        prewarp_frequency: AngularVelocity,
    },
    /// Matched pole/zero method, `s = ln(z)/T`. Requires order <= 2 and no
    /// pole or zero at `z = 0`.
    MatchedPoleZero,
}

impl ContinuousTransferFn {
    /// Converts this continuous-time transfer function into its
    /// discrete-time equivalent with sample time `sample_time` — the
    /// Octave `c2d` function.
    ///
    /// `sample_time` is a physical time in seconds (strictly positive).
    /// See [`C2dMethod`] for the discretisation methods and their
    /// applicability; [`C2dMethod::Zoh`] and
    /// [`C2dMethod::MatchedPoleZero`] are limited to order <= 2 (a
    /// closed-form eigenvalue computation), while the Tustin variants work
    /// for any order.
    ///
    /// # Errors
    ///
    /// [`ZDomainError::NonPositiveSampleTime`],
    /// [`ZDomainError::UnsupportedOrder`],
    /// [`ZDomainError::ImproperTransferFunction`] (Zoh of a non-proper
    /// system), [`ZDomainError::InvalidPrewarpFrequency`], or
    /// [`ZDomainError::NonFinitePoleOrZero`] (matched method overflow).
    pub fn to_discrete(
        &self,
        sample_time: Time,
        method: C2dMethod,
    ) -> Result<DiscreteTransferFn, ZDomainError> {
        match self.0.to_discrete(sample_time, method.to_petir()) {
            Ok(inner) => Ok(DiscreteTransferFn(inner)),
            Err(e) => Err(from_petir(e)),
        }
    }
}

impl DiscreteTransferFn {
    /// Converts this discrete-time transfer function back into a
    /// continuous-time equivalent — the Octave `d2c` function.
    ///
    /// See [`D2cMethod`]; the zero-order-hold inverse (matrix logarithm)
    /// is deliberately not available.
    ///
    /// # Errors
    ///
    /// [`ZDomainError::UnsupportedOrder`] (matched with order > 2),
    /// [`ZDomainError::MatchedPoleZeroAtOrigin`],
    /// [`ZDomainError::InvalidPrewarpFrequency`], or
    /// [`ZDomainError::ZeroDenominator`] if the inverse map degenerates.
    pub fn to_continuous(&self, method: D2cMethod) -> Result<ContinuousTransferFn, ZDomainError> {
        match self.0.to_continuous(method.to_petir()) {
            Ok(inner) => Ok(ContinuousTransferFn(inner)),
            Err(e) => Err(from_petir(e)),
        }
    }
}

impl C2dMethod {
    /// The PETIR method this one names, variant for variant.
    fn to_petir(self) -> PetirC2d {
        match self {
            C2dMethod::Zoh => PetirC2d::Zoh,
            C2dMethod::Tustin => PetirC2d::Tustin,
            C2dMethod::TustinPrewarp { prewarp_frequency } => {
                PetirC2d::TustinPrewarp { prewarp_frequency }
            }
            C2dMethod::MatchedPoleZero => PetirC2d::MatchedPoleZero,
        }
    }
}

impl D2cMethod {
    /// The PETIR method this one names, variant for variant.
    fn to_petir(self) -> PetirD2c {
        match self {
            D2cMethod::Tustin => PetirD2c::Tustin,
            D2cMethod::TustinPrewarp { prewarp_frequency } => {
                PetirD2c::TustinPrewarp { prewarp_frequency }
            }
            D2cMethod::MatchedPoleZero => PetirD2c::MatchedPoleZero,
        }
    }
}
