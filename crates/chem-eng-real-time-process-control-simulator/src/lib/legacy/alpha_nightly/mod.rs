// Copyright [2023] [Theodore Kay Chen Ong, Professor Per F. Peterson,
// University of California, Berkeley
// Thermal Hydraulics Lab, Repository Contributors and 
// Singapore Nuclear Research and Safety Initiative (SNRSI)]
// 
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//! **`alpha_nightly`: UNVERIFIED AND UNVALIDATED** (maintainer, 2026-12-14,
//! gh:#2082). The experimental tier: expect changes, and do not quote a
//! number from it as verified or validated. Kept separate from
//! [`beta_testing`](super::beta_testing), which is the stabilised tier.
//!
//! (Comment added 2026-12-14; the code below is v0.1.1 as published.)

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
pub mod prelude;
pub(crate) mod stable_transfer_functions;
pub mod controllers;
pub mod errors;
pub mod transfer_fn_wrapper_and_enums;


use uom::si::{Quantity, ISQ, SI};
use uom::typenum::*;
pub(crate) type TimeSquared = 
Quantity<ISQ<Z0, Z0, P2, Z0, Z0, Z0, Z0>, SI<f64>, f64>;

// Time squared unit for use in second order functions

#[test]
pub fn timesq_test(){
    // this just tests the time squared unit
    use uom::si::{time::second, f64::Time};

    let a = Time::new::<second>(1.0);
    let a_sq: TimeSquared = a*a;
    assert_eq!(a*a, a_sq);
}

