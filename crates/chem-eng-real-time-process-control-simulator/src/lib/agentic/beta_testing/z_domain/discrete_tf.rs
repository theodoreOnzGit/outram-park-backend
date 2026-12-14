// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 Theodore Kay Chen Ong (OUTRAM PARK workspace)
//
// Ported in part from the GNU Octave control package ("LTI Syncope"),
// https://github.com/gnu-octave/pkg-control, control 4.2.2+,
// commit f39e2625bffc56864c3af746b4410bb71ce6bbb1: inst/filt.m (the
// DSP-format discrete transfer-function surface, SISO subset). Upstream is
// Copyright (C) 2009-2016 Lukas F. Reichlin, GPL-3.0-or-later.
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

//! SISO discrete-time transfer functions in DSP (`z^-1`) form, advanced by
//! an O(1) fixed-state recurrence — the `filt` surface of the Octave port.
//!
//! The stepping recurrence is the direct-form-II-transposed realisation of
//! the difference equation, which carries exactly `max(deg num, deg den)`
//! state values — a fixed number. This deliberately matches the crate-wide
//! rule that a block must never accumulate a growing history of its inputs
//! (bead `op-fm5`).

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use uom::si::f64::*;

use super::{from_petir, ZDomainError};
use petir::transfer_fn::DiscreteTransferFn as PetirDiscrete;

/// A SISO discrete-time transfer function with sample time `T`, stored in
/// DSP format (Octave `filt` convention — ascending powers of `z^-1`):
///
/// ```text
///             b0 + b1 z^-1 + b2 z^-2 + ...
/// G(z^-1) = --------------------------------,   a0 = 1 after normalisation
///             a0 + a1 z^-1 + a2 z^-2 + ...
/// ```
///
/// equivalent to the difference equation (with `u` the input samples and
/// `y` the output samples)
///
/// ```text
/// y[n] = b0 u[n] + b1 u[n-1] + ... - a1 y[n-1] - a2 y[n-2] - ...
/// ```
///
/// # Physical quantity
///
/// Maps a dimensionless input sample stream to a dimensionless output
/// sample stream (`uom` `Ratio` both ways), one sample per `sample_time`.
/// The z-polynomial coefficients are genuinely dimensionless, so they are
/// plain `f64` by design; the sample time is a physical `uom`
/// [`Time`](uom::si::f64::Time) in seconds.
///
/// # Valid ranges and assumptions
///
/// - `sample_time` must be strictly positive.
/// - The `z^0` denominator coefficient `a0` must be nonzero (otherwise the
///   difference equation would need future inputs — an acausal system) and
///   is normalised to 1 on construction.
/// - Samples must be fed at the fixed sample interval; unlike the
///   continuous-time blocks in `stable_transfer_functions`, a discrete
///   transfer function has no meaning between samples and cannot absorb an
///   irregular timestep. If your simulator steps irregularly, keep using
///   the continuous blocks.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscreteTransferFn(pub(crate) PetirDiscrete);

impl DiscreteTransferFn {
    /// Builds a discrete transfer function from coefficients in **ascending
    /// powers of `z^-1`** (DSP format — Octave's `filt` convention).
    ///
    /// Octave's own docstring example, `filt([0, 3], [1, 4, 2])`, is
    ///
    /// ```text
    ///                 3 z^-1
    /// H(z^-1) = -------------------
    ///           1 + 4 z^-1 + 2 z^-2
    /// ```
    ///
    /// # Parameters
    ///
    /// - `num` — `b0, b1, ...`, dimensionless.
    /// - `den` — `a0, a1, ...`, dimensionless; `a0` must be nonzero and the
    ///   stored coefficients are normalised by it.
    /// - `sample_time` — `T` in seconds; strictly positive. (Octave allows
    ///   an "unspecified" sample time of -1; this port does not — a block
    ///   that will be stepped in a real-time simulator needs a real `T`.)
    ///
    /// # Errors
    ///
    /// [`ZDomainError::NonPositiveSampleTime`],
    /// [`ZDomainError::ZeroDenominator`], or
    /// [`ZDomainError::AcausalSystem`] (zero `a0`).
    pub fn from_z_inverse_coefficients(
        num: Vec<f64>,
        den: Vec<f64>,
        sample_time: Time,
    ) -> Result<Self, ZDomainError> {
        match PetirDiscrete::from_z_inverse_coefficients(num, den, sample_time) {
            Ok(inner) => Ok(Self(inner)),
            Err(e) => Err(from_petir(e)),
        }
    }

    /// Builds a discrete transfer function from coefficients in
    /// **descending powers of `z`** (Octave's `tf(num, den, tsam)`
    /// convention): `num[0]` multiplies the highest power.
    ///
    /// The polynomials are converted to `z^-1` form by dividing through by
    /// `z^N` (`N` the larger degree), which left-pads the lower-degree
    /// polynomial with zeros. A numerator of higher degree than the
    /// denominator is acausal and rejected.
    ///
    /// # Errors
    ///
    /// [`ZDomainError::NonPositiveSampleTime`],
    /// [`ZDomainError::ZeroDenominator`], or
    /// [`ZDomainError::AcausalSystem`] (numerator degree exceeds
    /// denominator degree).
    pub fn from_z_descending_coefficients(
        num_descending_z: Vec<f64>,
        den_descending_z: Vec<f64>,
        sample_time: Time,
    ) -> Result<Self, ZDomainError> {
        match PetirDiscrete::from_z_descending_coefficients(num_descending_z, den_descending_z, sample_time) {
            Ok(inner) => Ok(Self(inner)),
            Err(e) => Err(from_petir(e)),
        }
    }

    /// Advances the block by exactly one sample interval, applying the
    /// input sample `u[n]` and returning the output sample `y[n]`.
    ///
    /// Input and output are dimensionless (`Ratio`). Cost is O(1) in the
    /// number of samples taken so far: one pass over the fixed-length
    /// coefficient arrays (direct-form-II-transposed update); no history is
    /// stored (bead `op-fm5` discipline).
    pub fn advance_one_sample(&mut self, input: Ratio) -> Ratio {
        self.0.advance_one_sample(input)
    }

    /// Resets the internal state to zero (a block at rest with zero past
    /// inputs and outputs).
    pub fn reset(&mut self) {
        self.0.reset();
    }

    /// Numerator coefficients in ascending powers of `z^-1` (dimensionless;
    /// `a0`-normalised).
    pub fn numerator_z_inverse(&self) -> &[f64] {
        self.0.numerator_z_inverse()
    }

    /// Denominator coefficients in ascending powers of `z^-1`
    /// (dimensionless; leading coefficient is exactly 1).
    pub fn denominator_z_inverse(&self) -> &[f64] {
        self.0.denominator_z_inverse()
    }

    /// The sample interval `T` (seconds).
    pub fn sample_time(&self) -> Time {
        self.0.sample_time()
    }

    /// Number of state values the block carries. Fixed at construction
    /// (`max(deg num, deg den)`); regression tests assert it never grows
    /// with the sample index.
    pub fn state_size(&self) -> usize {
        self.0.state_size()
    }
}
