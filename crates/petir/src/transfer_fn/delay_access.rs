// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.
//! Read and set a block's dead time after construction.
//!
//! Added 2026-12-14 (gh:#2082) when chem-eng's agentic transfer functions
//! became thin wrappers over this module. chem-eng's `set_dead_time` on its
//! generic first- and second-order enums used to write the `delay` field
//! directly, and a wrapper in another crate cannot reach a `pub(crate)` field.
//! These setters do exactly what that field write did: replace `delay` and
//! touch nothing else. Steps already queued keep the release time they were
//! queued with.
//!
//! They live in their own file so the block files stay as they were moved.

use uom::si::f64::Time;

use super::decaying_exponentials::DecayingSecondOrderExponential;
use super::decaying_sinusoid::DecayingSinusoid;
use super::first_order_transfer_fn::FirstOrderStableTransferFnNoZeroes;
use super::first_order_transfer_fn_with_zeroes::FirstOrderStableTransferFnForZeroes;
use super::second_order_transfer_fn::SecondOrderStableTransferFnNoZeroes;

impl FirstOrderStableTransferFnNoZeroes {
    /// The block's dead time.
    pub fn delay(&self) -> Time {
        self.delay
    }
    /// Replace the block's dead time; nothing else changes.
    pub fn set_delay(&mut self, delay: Time) {
        self.delay = delay;
    }
}

impl FirstOrderStableTransferFnForZeroes {
    /// The block's dead time.
    pub fn delay(&self) -> Time {
        self.delay
    }
    /// Replace the block's dead time; nothing else changes.
    pub fn set_delay(&mut self, delay: Time) {
        self.delay = delay;
    }
}

impl SecondOrderStableTransferFnNoZeroes {
    /// The block's dead time.
    pub fn delay(&self) -> Time {
        self.delay
    }
    /// Replace the block's dead time; nothing else changes.
    pub fn set_delay(&mut self, delay: Time) {
        self.delay = delay;
    }
}

impl DecayingSinusoid {
    /// The block's dead time.
    pub fn delay(&self) -> Time {
        self.delay
    }
    /// Replace the block's dead time; nothing else changes.
    pub fn set_delay(&mut self, delay: Time) {
        self.delay = delay;
    }
}

impl DecayingSecondOrderExponential {
    /// The block's dead time.
    pub fn delay(&self) -> Time {
        self.delay
    }
    /// Replace the block's dead time; nothing else changes.
    pub fn set_delay(&mut self, delay: Time) {
        self.delay = delay;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uom::si::ratio::ratio;
    use uom::si::f64::Ratio;
    use uom::si::time::second;
    use uom::ConstZero;

    #[test]
    fn set_delay_round_trips_and_delays_the_response() {
        let mut block = match FirstOrderStableTransferFnNoZeroes::new(
            Ratio::new::<ratio>(1.0),
            Time::new::<second>(1.0),
            Ratio::ZERO,
            Ratio::ZERO,
            Time::ZERO,
        ) {
            Ok(b) => b,
            Err(e) => panic!("valid first-order block rejected: {e:?}"),
        };
        block.set_delay(Time::new::<second>(2.0));
        assert_eq!(block.delay(), Time::new::<second>(2.0));
        // A unit step at t = 0 must produce no output before t = 2 s.
        let out = match block
            .set_user_input_and_calc_output(Time::ZERO, Ratio::new::<ratio>(1.0))
        {
            Ok(o) => o,
            Err(e) => panic!("step rejected: {e:?}"),
        };
        assert_eq!(out, Ratio::ZERO);
        let later = match block
            .set_user_input_and_calc_output(Time::new::<second>(1.5), Ratio::new::<ratio>(1.0))
        {
            Ok(o) => o,
            Err(e) => panic!("step rejected: {e:?}"),
        };
        assert_eq!(later, Ratio::ZERO);
    }
}
