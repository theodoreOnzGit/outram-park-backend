// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.
//! First-order lag `K / (1 + tau s)` with dead time.
//!
//! **A same-named wrapper over PETIR** since 2026-12-14 (gh:#2082,
//! maintainer: "PETIR is maths", "Do NOT change the API"). The recurrence,
//! its derivation, citations and verification live in
//! [`petir::transfer_fn::first_order_transfer_fn::FirstOrderStableTransferFnNoZeroes`]; this file keeps
//! the type name, the constructor and stepping signatures, and the
//! `alpha_nightly` error type that this crate has always exposed, so every public path
//! and signature is unchanged. PETIR's errors map through
//! [`super::from_petir`].
//!
//! The analytic reference responses (`FirstOrderResponse` and friends) moved
//! with the recurrence tests to PETIR; nothing in this crate outside those
//! tests used them.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use uom::si::f64::*;

use super::from_petir;
use crate::alpha_nightly::errors::ChemEngProcessControlSimulatorError;

/// Same-named wrapper over [`petir::transfer_fn::first_order_transfer_fn::FirstOrderStableTransferFnNoZeroes`].
#[derive(Debug, PartialEq, PartialOrd, Clone, Default)]
pub struct FirstOrderStableTransferFnNoZeroes(petir::transfer_fn::first_order_transfer_fn::FirstOrderStableTransferFnNoZeroes);

impl FirstOrderStableTransferFnNoZeroes {
    /// See [`petir::transfer_fn::first_order_transfer_fn::FirstOrderStableTransferFnNoZeroes::new`].
    pub fn new(
        process_gain: Ratio,
        process_time: Time,
        initial_input: Ratio,
        initial_value: Ratio,
        delay: Time,
    ) -> Result<Self, ChemEngProcessControlSimulatorError> {
        match petir::transfer_fn::first_order_transfer_fn::FirstOrderStableTransferFnNoZeroes::new(process_gain, process_time, initial_input, initial_value, delay) {
            Ok(inner) => Ok(Self(inner)),
            Err(e) => Err(from_petir(e)),
        }
    }

    /// See [`petir::transfer_fn::first_order_transfer_fn::FirstOrderStableTransferFnNoZeroes::new_filter`].
    pub fn new_filter(
        process_time: Time,
        initial_input: Ratio,
        initial_value: Ratio,
    ) -> Result<Self, ChemEngProcessControlSimulatorError> {
        match petir::transfer_fn::first_order_transfer_fn::FirstOrderStableTransferFnNoZeroes::new_filter(process_time, initial_input, initial_value) {
            Ok(inner) => Ok(Self(inner)),
            Err(e) => Err(from_petir(e)),
        }
    }

    /// Advance to `current_time` with `current_input` held since the last
    /// call, and return the output. See PETIR's method of the same name.
    pub fn set_user_input_and_calc_output(
        &mut self,
        current_time: Time,
        current_input: Ratio,
    ) -> Result<Ratio, ChemEngProcessControlSimulatorError> {
        match self.0.set_user_input_and_calc_output(current_time, current_input) {
            Ok(out) => Ok(out),
            Err(e) => Err(from_petir(e)),
        }
    }

    /// The block's dead time.
    #[cfg(test)]
    #[allow(dead_code)] // read only by the second-order set_dead_time tests
    pub(crate) fn delay(&self) -> Time {
        self.0.delay()
    }

    /// Replace the block's dead time; nothing else changes (what the old
    /// direct write to the `delay` field did).
    pub(crate) fn set_delay(&mut self, delay: Time) {
        self.0.set_delay(delay);
    }
}
