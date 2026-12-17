// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.
//! Checks on the `z_domain` wrappers over PETIR (gh:#2082).
//!
//! # Methodology
//!
//! The wrappers only forward, so the claim to check is that forwarding loses
//! nothing: the same inputs through this crate's types and through PETIR's
//! give bit-identical coefficients and samples, every method variant maps to
//! its PETIR twin, and every PETIR error maps to the variant of the same
//! name. The numerics themselves are verified in PETIR
//! (`petir/src/transfer_fn/verification_tests.rs` and `conversion.rs`),
//! where the port now lives.
//!
//! # Results
//!
//! 2026-12-14: bit-identical on every case below (the assertions are `==` on
//! `f64`, no tolerance); all ten error variants map by name.

use uom::si::angular_velocity::radian_per_second;
use uom::si::f64::*;
use uom::si::ratio::ratio;
use uom::si::time::second;

use super::{from_petir, C2dMethod, ContinuousTransferFn, D2cMethod, DiscreteTransferFn, ZDomainError};
use petir::transfer_fn as p;

fn ok<T, E: core::fmt::Debug>(r: Result<T, E>, what: &str) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("{what} failed: {e:?}"),
    }
}

/// Every method this crate exposes, paired with PETIR's.
fn methods() -> [(C2dMethod, p::C2dMethod); 4] {
    let w0 = AngularVelocity::new::<radian_per_second>(2.0);
    [
        (C2dMethod::Zoh, p::C2dMethod::Zoh),
        (C2dMethod::Tustin, p::C2dMethod::Tustin),
        (
            C2dMethod::TustinPrewarp { prewarp_frequency: w0 },
            p::C2dMethod::TustinPrewarp { prewarp_frequency: w0 },
        ),
        (C2dMethod::MatchedPoleZero, p::C2dMethod::MatchedPoleZero),
    ]
}

#[test]
fn c2d_and_stepping_are_bit_identical_to_petir() {
    let gain = Ratio::new::<ratio>(1.7);
    let tau = Time::new::<second>(0.8);
    let zeta = Ratio::new::<ratio>(0.4);
    let dt = Time::new::<second>(0.1);
    let ours_list = [
        ok(ContinuousTransferFn::first_order(gain, tau), "first_order"),
        ok(ContinuousTransferFn::second_order(gain, tau, zeta), "second_order"),
    ];
    let theirs_list = [
        ok(p::ContinuousTransferFn::first_order(gain, tau), "petir first_order"),
        ok(p::ContinuousTransferFn::second_order(gain, tau, zeta), "petir second_order"),
    ];
    for (ours, theirs) in ours_list.iter().zip(theirs_list.iter()) {
        assert_eq!(ours.numerator_ascending_s(), theirs.numerator_ascending_s());
        assert_eq!(ours.denominator_ascending_s(), theirs.denominator_ascending_s());
        assert_eq!(ours.order(), theirs.order());
        assert_eq!(ours.steady_state_gain(), theirs.steady_state_gain());
        for (m_ours, m_theirs) in methods() {
            let mut d_ours = ok(ours.to_discrete(dt, m_ours), "to_discrete");
            let mut d_theirs = ok(theirs.to_discrete(dt, m_theirs), "petir to_discrete");
            assert_eq!(d_ours.numerator_z_inverse(), d_theirs.numerator_z_inverse());
            assert_eq!(d_ours.denominator_z_inverse(), d_theirs.denominator_z_inverse());
            assert_eq!(d_ours.sample_time(), d_theirs.sample_time());
            assert_eq!(d_ours.state_size(), d_theirs.state_size());
            for k in 0..50 {
                let u = Ratio::new::<ratio>(if k < 10 { 1.0 } else { 0.3 });
                assert_eq!(d_ours.advance_one_sample(u), d_theirs.advance_one_sample(u));
            }
            d_ours.reset();
            d_theirs.reset();
            let u = Ratio::new::<ratio>(1.0);
            assert_eq!(d_ours.advance_one_sample(u), d_theirs.advance_one_sample(u));
        }
    }
}

#[test]
fn d2c_and_discrete_constructors_are_bit_identical_to_petir() {
    let dt = Time::new::<second>(0.1);
    let w0 = AngularVelocity::new::<radian_per_second>(2.0);
    let ours = ok(
        DiscreteTransferFn::from_z_inverse_coefficients(vec![0.2, 0.1], vec![1.0, -0.7], dt),
        "from_z_inverse",
    );
    let theirs = ok(
        p::DiscreteTransferFn::from_z_inverse_coefficients(vec![0.2, 0.1], vec![1.0, -0.7], dt),
        "petir from_z_inverse",
    );
    let pairs = [
        (D2cMethod::Tustin, p::D2cMethod::Tustin),
        (
            D2cMethod::TustinPrewarp { prewarp_frequency: w0 },
            p::D2cMethod::TustinPrewarp { prewarp_frequency: w0 },
        ),
        (D2cMethod::MatchedPoleZero, p::D2cMethod::MatchedPoleZero),
    ];
    for (m_ours, m_theirs) in pairs {
        let c_ours = ok(ours.to_continuous(m_ours), "to_continuous");
        let c_theirs = ok(theirs.to_continuous(m_theirs), "petir to_continuous");
        assert_eq!(c_ours.numerator_ascending_s(), c_theirs.numerator_ascending_s());
        assert_eq!(c_ours.denominator_ascending_s(), c_theirs.denominator_ascending_s());
    }
    let desc_ours = ok(
        DiscreteTransferFn::from_z_descending_coefficients(vec![0.2, 0.1], vec![1.0, -0.7], dt),
        "from_z_descending",
    );
    let desc_theirs = ok(
        p::DiscreteTransferFn::from_z_descending_coefficients(vec![0.2, 0.1], vec![1.0, -0.7], dt),
        "petir from_z_descending",
    );
    assert_eq!(desc_ours.numerator_z_inverse(), desc_theirs.numerator_z_inverse());
    assert_eq!(desc_ours.denominator_z_inverse(), desc_theirs.denominator_z_inverse());
    let generic = ok(ContinuousTransferFn::new(vec![1.0], vec![1.0, 2.0]), "new");
    let generic_theirs = ok(p::ContinuousTransferFn::new(vec![1.0], vec![1.0, 2.0]), "petir new");
    assert_eq!(generic.denominator_ascending_s(), generic_theirs.denominator_ascending_s());
}

#[test]
fn every_petir_error_maps_to_the_variant_of_the_same_name() {
    let cases = [
        (p::ZDomainError::ZeroDenominator, ZDomainError::ZeroDenominator),
        (p::ZDomainError::NonPositiveTimeConstant, ZDomainError::NonPositiveTimeConstant),
        (p::ZDomainError::NonPositiveDampingRatio, ZDomainError::NonPositiveDampingRatio),
        (p::ZDomainError::NonPositiveSampleTime, ZDomainError::NonPositiveSampleTime),
        (p::ZDomainError::AcausalSystem, ZDomainError::AcausalSystem),
        (
            p::ZDomainError::UnsupportedOrder { order: 3 },
            ZDomainError::UnsupportedOrder { order: 3 },
        ),
        (p::ZDomainError::ImproperTransferFunction, ZDomainError::ImproperTransferFunction),
        (p::ZDomainError::MatchedPoleZeroAtOrigin, ZDomainError::MatchedPoleZeroAtOrigin),
        (p::ZDomainError::NonFinitePoleOrZero, ZDomainError::NonFinitePoleOrZero),
        (p::ZDomainError::InvalidPrewarpFrequency, ZDomainError::InvalidPrewarpFrequency),
    ];
    for (theirs, ours) in cases {
        assert_eq!(from_petir(theirs), ours);
    }
    // And end to end, through the wrappers' own error paths.
    assert_eq!(
        ContinuousTransferFn::new(vec![1.0], vec![0.0]),
        Err(ZDomainError::ZeroDenominator)
    );
    assert_eq!(
        ContinuousTransferFn::first_order(Ratio::new::<ratio>(1.0), Time::new::<second>(0.0)),
        Err(ZDomainError::NonPositiveTimeConstant)
    );
}
