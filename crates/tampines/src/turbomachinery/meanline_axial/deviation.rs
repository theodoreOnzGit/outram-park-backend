// SPDX-License-Identifier: AGPL-3.0-only
// PORTED from TurboFlow `turboflow/axial_turbine/deviation_model.py` at
// cd4b28b (MIT, (c) 2024 Anderson, Agromayor, Haglind, Nord; full notice in
// `super`'s module header).

//! Subsonic deviation models (gh:#2048): the relative exit flow angle of a
//! cascade below its critical Mach number, as TurboFlow computes it.
//!
//! All three take the metal angle from `arccos(A_throat / A_out)`, which is
//! **unsigned**; the caller applies the sign of the flow angle, as upstream's
//! choking criteria do.

#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use petir::mathf::RealMath;

use super::geometry::{arccosd, arcsind, cosd, CascadeGeometry};

/// Which deviation model. TurboFlow's `deviation_model`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviationModel {
    /// `"aungier"`: Aungier (2006), a fifth-order blend from the
    /// low-speed deviation at Ma = 0.5 to none at the critical Mach number.
    Aungier,
    /// `"ainley_mathieson"`: Ainley & Mathieson (1951), a linear blend.
    AinleyMathieson,
    /// `"zero_deviation"`: the exit angle is the gauging angle.
    ZeroDeviation,
}

impl DeviationModel {
    /// The model named as in TurboFlow's options.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "aungier" => Some(Self::Aungier),
            "ainley_mathieson" => Some(Self::AinleyMathieson),
            "zero_deviation" => Some(Self::ZeroDeviation),
            _ => None,
        }
    }
}

/// `get_subsonic_deviation`: the (unsigned) relative exit flow angle \[deg\]
/// at exit relative Mach number `ma_exit`, given the critical Mach number.
pub fn subsonic_exit_angle(
    ma_exit: f64,
    ma_crit: f64,
    geometry: &CascadeGeometry,
    model: DeviationModel,
) -> f64 {
    let gauging_angle = arccosd(geometry.a_throat / geometry.a_out);
    match model {
        DeviationModel::Aungier => {
            let ma_0 = 0.5;
            let beta_g = 90.0 - gauging_angle.abs();
            let r = beta_g / 90.0;
            let delta_0 = arcsind(cosd(gauging_angle) * (1.0 + (1.0 - cosd(gauging_angle)) * (r * r))) - beta_g;
            let x = (ma_exit - ma_0) / (ma_crit - ma_0);
            let delta = delta_0 * aungier_interpolant(x);
            gauging_angle.abs() - delta
        }
        DeviationModel::AinleyMathieson => {
            let ma_0 = 0.5;
            let delta_0 =
                gauging_angle.abs() - (35.0 + (80.0 - 35.0) / (79.0 - 40.0) * (gauging_angle.abs() - 40.0));
            let x = (ma_exit - ma_0) / (ma_crit - ma_0);
            let delta = delta_0 * ainley_mathieson_interpolant(x);
            gauging_angle.abs() - delta
        }
        DeviationModel::ZeroDeviation => gauging_angle,
    }
}

/// `1 - 10 x^3 + 15 x^4 - 6 x^5`, 1 below 0 and 0 above 1.
fn aungier_interpolant(x: f64) -> f64 {
    if x < 0.0 {
        return 1.0;
    }
    if x > 1.0 {
        return 0.0;
    }
    1.0 - 10.0 * x.r_powf(3.0) + 15.0 * x.r_powf(4.0) - 6.0 * x.r_powf(5.0)
}

/// `1 - x`, 1 below 0 and 0 above 1.
fn ainley_mathieson_interpolant(x: f64) -> f64 {
    if x < 0.0 {
        return 1.0;
    }
    if x > 1.0 {
        return 0.0;
    }
    1.0 - x
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The blends are continuous at their ends and clamp outside.
    #[test]
    fn interpolants_clamp_and_meet_their_ends() {
        assert_eq!(aungier_interpolant(-0.1), 1.0);
        assert_eq!(aungier_interpolant(0.0), 1.0);
        assert_eq!(aungier_interpolant(1.0), 0.0);
        assert_eq!(aungier_interpolant(1.1), 0.0);
        assert!((aungier_interpolant(0.5) - 0.5).abs() < 1e-15);
        assert_eq!(ainley_mathieson_interpolant(0.25), 0.75);
        assert_eq!(ainley_mathieson_interpolant(2.0), 0.0);
        assert_eq!(DeviationModel::from_name("aungier"), Some(DeviationModel::Aungier));
        assert_eq!(DeviationModel::from_name("x"), None);
    }
}
