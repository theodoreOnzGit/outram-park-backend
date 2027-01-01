// SPDX-License-Identifier: AGPL-3.0-only
// Ported from NJOY2016 `broadr.f90`, `subroutine bsigma` (the three
// `sbt(i)=sbt(i)±...` accumulations), Copyright (c) 2016-2026 Los Alamos
// National Security, LLC; modified BSD-3-Clause (see `LICENSE.njoy`).

//! One panel's contribution to `bsigma`'s running sum, in Fortran's operation
//! order.

/// `sbt(i) = sbt(i) + s*s1 + slope*s2`, evaluated left to right as Fortran
/// does: `(sbt + s*s1) + slope*s2`.
///
/// Rust's `sbt += s * s1 + slope * s2` adds the two terms to each other first,
/// which rounds differently. Over the hundreds of panels of one integral that
/// was enough to move a printed 7th figure on U-235 MT=810 at 2500 K
/// (GitHub #2255). A subtracting panel passes `-s` and `-slope`, which is the
/// same IEEE operation.
#[inline]
pub(super) fn add_panel(sbt: f64, s: f64, s1: f64, slope: f64, s2: f64) -> f64 {
    let first = sbt + s * s1;
    first + slope * s2
}

#[cfg(test)]
mod tests {
    use super::add_panel;

    /// Methodology: terms of `2^-53` on a sum of 1 are lost one at a time but
    /// survive when added together first, so the two orders differ by one ulp.
    /// Result (2027-01-01): `add_panel` gives 1.0, as NJOY2016's order does;
    /// the compound form gives `1 + 2^-52`.
    #[test]
    fn accumulates_left_to_right_like_fortran() {
        let half_ulp = f64::EPSILON / 2.0;
        assert_eq!(add_panel(1.0, half_ulp, 1.0, half_ulp, 1.0), 1.0);
        let mut compound = 1.0;
        compound += half_ulp * 1.0 + half_ulp * 1.0;
        assert_eq!(compound, 1.0 + f64::EPSILON);
        assert_eq!(add_panel(1.0, -0.25, 1.0, -0.25, 1.0), 0.5);
    }
}
