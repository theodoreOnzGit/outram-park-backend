// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.
//! # Legacy (PRE-AGENTIC) decay heat: three-to-seven hand-coded groups
//!
//! **This module is pre-agentic code, kept as ground truth** (maintainer,
//! 2026-12-14, gh:#2087: "the legacy decay heat should live under a legacy
//! decay heat module in teh-o-prke, comment that it is pre-agentic"). It is
//! `src/decay_heat.rs` as the maintainer wrote it, at `8a048d327`
//! (2026-06-19, the v0.1 release; identical at `d58e02867`), before
//! `734a53075` (2026-08-11) replaced it with the 23-group ANS model now in
//! [`crate::decay_heat`].
//!
//! Its consumer is the hand-coded FHR simulator v2
//! (`outram-park-digital-twin-engine/examples/hand-coded-fhr-sim-v2`), which
//! calls groups 1 to 3 (half-lives 0.2 h, 8 h, 30 d; 4 %, 4 % and 2 % of
//! fission power). **Do not fix, modernise or reformat it.** Record a defect
//! here and fix it in [`crate::decay_heat`]. New work uses that module.
//!
//! Edits from the original, all mechanical: `std::f64::consts::LN_2` became
//! `core::f64::consts::LN_2` (this crate is `no_std` + `alloc`), the
//! `no_std` prelude glob below, this header, a lint `allow`, and the test at
//! the end of the file.

#![allow(missing_docs, clippy::needless_return)]

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use core::f64::consts::LN_2;
use uom::si::time::{day, hour, second, year};
use uom::si::{f64::*, ratio::ratio};
use uom::ConstZero;
/// this struct helps to manage decay heat calculations
///
/// similar to how delayed neutron precursors are handled,
/// I have some groups for decay heat precursors. 
/// These are loosely coupled (semi-implicit)
///
///
/// i think this is slightly buggy, need to change code
///
/// the precursors are energy units, not power...
#[derive(Clone, Debug, Copy)]
pub struct DecayHeat {
    decay_heat_precursor1: Energy,
    pub decay_heat_precursor1_half_life: Time,
    decay_heat_precursor2: Energy,
    pub decay_heat_precursor2_half_life: Time,
    decay_heat_precursor3: Energy,
    pub decay_heat_precursor3_half_life: Time,
    decay_heat_precursor4: Energy,
    pub decay_heat_precursor4_half_life: Time,
    decay_heat_precursor5: Energy,
    pub decay_heat_precursor5_half_life: Time,
    decay_heat_precursor6: Energy,
    pub decay_heat_precursor6_half_life: Time,
    decay_heat_precursor7: Energy,
    pub decay_heat_precursor7_half_life: Time,
}

impl DecayHeat {
    pub fn add_decay_heat_precursor1(&mut self, 
        decay_precursor_power: Power,
        timestep: Time){

        self.decay_heat_precursor1 += decay_precursor_power * timestep;
    }
    pub fn add_decay_heat_precursor2(&mut self, 
        decay_precursor_power: Power,
        timestep: Time){

        self.decay_heat_precursor2 += decay_precursor_power * timestep;
    }
    pub fn add_decay_heat_precursor3(&mut self, 
        decay_precursor_power: Power,
        timestep: Time){

        self.decay_heat_precursor3 += decay_precursor_power * timestep;
    }
    pub fn add_decay_heat_precursor4(&mut self, 
        decay_precursor_power: Power,
        timestep: Time){

        self.decay_heat_precursor4 += decay_precursor_power * timestep;
    }
    pub fn add_decay_heat_precursor5(&mut self, 
        decay_precursor_power: Power,
        timestep: Time){

        self.decay_heat_precursor5 += decay_precursor_power * timestep;
    }
    pub fn add_decay_heat_precursor6(&mut self, 
        decay_precursor_power: Power,
        timestep: Time){

        self.decay_heat_precursor6 += decay_precursor_power * timestep;
    }
    pub fn add_decay_heat_precursor7(&mut self, 
        decay_precursor_power: Power,
        timestep: Time){

        self.decay_heat_precursor7 += decay_precursor_power * timestep;
    }


    /// basically 
    ///
    /// (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
    pub fn calc_decay_heat_power_1(&mut self,
        timestep: Time) -> Power {

        let decay_constant: Frequency = 
            LN_2/self.decay_heat_precursor1_half_life;
        // (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
        //
        // E_decay^(t + Delta t) (1 + lambda_i * Delta t) = E_decay^t
        //

        let e_decay_t = self.decay_heat_precursor1;
        let coeff = Ratio::new::<ratio>(1.0) + decay_constant * timestep;

        let e_decay_t_plus_delta_t = e_decay_t / coeff;

        self.decay_heat_precursor1 = e_decay_t_plus_delta_t;
        
        return (e_decay_t_plus_delta_t - e_decay_t)/timestep;

        

    }
    /// basically 
    ///
    /// (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
    pub fn calc_decay_heat_power_2(&mut self,
        timestep: Time) -> Power {

        let decay_constant: Frequency = 
            LN_2/self.decay_heat_precursor2_half_life;
        // (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
        //
        // E_decay^(t + Delta t) (1 + lambda_i * Delta t) = E_decay^t
        //

        let e_decay_t = self.decay_heat_precursor2;
        let coeff = Ratio::new::<ratio>(1.0) + decay_constant * timestep;

        let e_decay_t_plus_delta_t = e_decay_t / coeff;

        self.decay_heat_precursor2 = e_decay_t_plus_delta_t;

        return (e_decay_t_plus_delta_t - e_decay_t)/timestep;

        

    }
    /// basically 
    ///
    /// (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
    pub fn calc_decay_heat_power_3(&mut self,
        timestep: Time) -> Power {

        let decay_constant: Frequency = 
            LN_2/self.decay_heat_precursor3_half_life;
        // (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
        //
        // E_decay^(t + Delta t) (1 + lambda_i * Delta t) = E_decay^t
        //

        let e_decay_t = self.decay_heat_precursor3;
        let coeff = Ratio::new::<ratio>(1.0) + decay_constant * timestep;

        let e_decay_t_plus_delta_t = e_decay_t / coeff;

        self.decay_heat_precursor3 = e_decay_t_plus_delta_t;

        return (e_decay_t_plus_delta_t - e_decay_t)/timestep;

        

    }
    /// basically 
    ///
    /// (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
    pub fn calc_decay_heat_power_4(&mut self,
        timestep: Time) -> Power {

        let decay_constant: Frequency = 
            LN_2/self.decay_heat_precursor4_half_life;
        // (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
        //
        // E_decay^(t + Delta t) (1 + lambda_i * Delta t) = E_decay^t
        //

        let e_decay_t = self.decay_heat_precursor4;
        let coeff = Ratio::new::<ratio>(1.0) + decay_constant * timestep;

        let e_decay_t_plus_delta_t = e_decay_t / coeff;

        self.decay_heat_precursor4 = e_decay_t_plus_delta_t;

        return (e_decay_t_plus_delta_t - e_decay_t)/timestep;

        

    }
    /// basically 
    ///
    /// (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
    pub fn calc_decay_heat_power_5(&mut self,
        timestep: Time) -> Power {

        let decay_constant: Frequency = 
            LN_2/self.decay_heat_precursor5_half_life;
        // (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
        //
        // E_decay^(t + Delta t) (1 + lambda_i * Delta t) = E_decay^t
        //

        let e_decay_t = self.decay_heat_precursor5;
        let coeff = Ratio::new::<ratio>(1.0) + decay_constant * timestep;

        let e_decay_t_plus_delta_t = e_decay_t / coeff;

        self.decay_heat_precursor5 = e_decay_t_plus_delta_t;

        return (e_decay_t_plus_delta_t - e_decay_t)/timestep;

        

    }
    /// basically 
    ///
    /// (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
    pub fn calc_decay_heat_power_6(&mut self,
        timestep: Time) -> Power {

        let decay_constant: Frequency = 
            LN_2/self.decay_heat_precursor6_half_life;
        // (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
        //
        // E_decay^(t + Delta t) (1 + lambda_i * Delta t) = E_decay^t
        //

        let e_decay_t = self.decay_heat_precursor6;
        let coeff = Ratio::new::<ratio>(1.0) + decay_constant * timestep;

        let e_decay_t_plus_delta_t = e_decay_t / coeff;

        self.decay_heat_precursor6 = e_decay_t_plus_delta_t;

        return (e_decay_t_plus_delta_t - e_decay_t)/timestep;

        

    }
    /// basically 
    ///
    /// (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
    pub fn calc_decay_heat_power_7(&mut self,
        timestep: Time) -> Power {

        let decay_constant: Frequency = 
            LN_2/self.decay_heat_precursor7_half_life;
        // (E_decay^(t + Delta t) - E_decay^t)/ Delta t = - lambda_i E_decay^(t + Delta t)
        //
        // E_decay^(t + Delta t) (1 + lambda_i * Delta t) = E_decay^t
        //

        let e_decay_t = self.decay_heat_precursor7;
        let coeff = Ratio::new::<ratio>(1.0) + decay_constant * timestep;

        let e_decay_t_plus_delta_t = e_decay_t / coeff;

        self.decay_heat_precursor7 = e_decay_t_plus_delta_t;

        return (e_decay_t_plus_delta_t - e_decay_t)/timestep;

        

    }

}

/// default is half lives of 
///
/// 0.2 hrs
/// 8 hrs 
/// 30 days 
///
/// then fission power ratio is:
/// 30 days -> 2%
/// 8 hrs -> 4% 
/// 0.2 hrs -> 4%
impl Default for DecayHeat {
    fn default() -> Self {

        Self { 
            decay_heat_precursor1: Energy::ZERO, 
            decay_heat_precursor1_half_life: Time::new::<hour>(0.2), 
            decay_heat_precursor2: Energy::ZERO, 
            decay_heat_precursor2_half_life: Time::new::<hour>(8.0), 
            decay_heat_precursor3: Energy::ZERO, 
            decay_heat_precursor3_half_life: Time::new::<day>(30.0),
            decay_heat_precursor4: Energy::ZERO, 
            decay_heat_precursor4_half_life: Time::new::<year>(1.0),
            decay_heat_precursor5: Energy::ZERO, 
            decay_heat_precursor5_half_life: Time::new::<year>(30.0),
            decay_heat_precursor6: Energy::ZERO, 
            decay_heat_precursor6_half_life: Time::new::<year>(1000.0),
            decay_heat_precursor7: Energy::ZERO, 
            decay_heat_precursor7_half_life: Time::new::<second>(1.0),
        }
    }
}


/// Pins the legacy backward-Euler group update against its closed form
/// (added 2026-12-14 with the module; the only non-mechanical addition).
///
/// Methodology: put 1 MJ into group 1 (half-life 0.2 h) and take one 10 s
/// step. The update the module's own comment states,
/// `E(t+dt) = E(t) / (1 + lambda dt)` with `lambda = ln 2 / t_half`, gives
/// power `(E(t+dt) - E(t)) / dt`, negative because energy leaves the group.
/// Pass: equal to the closed form to 1e-12 relative. Result 2026-12-14: passes.
#[cfg(test)]
mod tests {
    use super::*;
    use uom::si::energy::megajoule;
    use uom::si::power::watt;

    #[test]
    fn group_one_is_one_backward_euler_step() {
        let mut heat = DecayHeat::default();
        let dt = Time::new::<second>(10.0);
        // add 1 MJ: 0.1 MW held for 10 s
        heat.add_decay_heat_precursor1(Power::new::<watt>(1.0e5), dt);
        let power = heat.calc_decay_heat_power_1(dt).get::<watt>();
        let lambda = LN_2 / (0.2 * 3600.0);
        let e0 = Energy::new::<megajoule>(1.0).get::<uom::si::energy::joule>();
        let expected = (e0 / (1.0 + lambda * 10.0) - e0) / 10.0;
        assert!(((power - expected) / expected).abs() < 1e-12, "{power} vs {expected}");
    }
}
