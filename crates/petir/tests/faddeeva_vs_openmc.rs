//! SPDX-License-Identifier: AGPL-3.0-only
//! [`petir::specfunc::faddeeva`] against OpenMC's `faddeeva`, bit for bit
//! (gh:#2201: windowed multipole).
//!
//! # Methodology
//!
//! Both codes evaluate the same grid of complex arguments: 229 magnitudes
//! (zero, 1e-12 to 6e7, each side of every branch of `Faddeeva::w`), each with
//! both signs on both axes. The reference is `openmc::faddeeva` in OpenMC
//! v0.16.0's `libopenmc.so` with PETIR's maths shim preloaded, printed as a
//! point count and an FNV-1a digest of every bit pattern, by
//! `outram-mc-libs/verification_and_validation/faddeeva_vs_openmc/openmc_inputs/faddeeva_ref.py`.
//! Pass: the same digest.
//!
//! # Results (2026-12-25)
//!
//! All 209,764 points are bit-identical (digest `28dc76906b7efb25`).

use petir::specfunc::faddeeva::faddeeva_integral_form;

#[test]
fn matches_openmc_bit_for_bit() {
    let mut axis = vec![
        0.0, 1e-12, 3e-5, 4.9e-4, 5.1e-4, 0.01, 0.3, 1.0, 2.5, 4.9, 5.1, 5.99, 6.01, 6.9, 7.1, 8.5, 9.99, 10.5,
        27.9, 28.1, 44.0, 46.0, 49.0, 51.0, 300.0, 3999.0, 4001.0, 2e7, 6e7,
    ];
    axis.extend((0..200).map(|i| 0.05 * f64::from(i) + 0.013));

    let (mut digest, mut n) = (0xcbf2_9ce4_8422_2325_u64, 0_u64);
    for &x in &axis {
        for re in [x, -x] {
            for &im in &axis {
                for sign in [1.0, -1.0] {
                    let (a, b) = faddeeva_integral_form(re, sign * im);
                    for byte in a.to_le_bytes().into_iter().chain(b.to_le_bytes()) {
                        digest = (digest ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
                    }
                    n += 1;
                }
            }
        }
    }
    assert_eq!((n, digest), (209_764, 0x28dc_7690_6b7e_fb25), "digest {digest:016x} over {n} points");
}
