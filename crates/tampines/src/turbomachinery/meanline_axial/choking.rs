// SPDX-License-Identifier: AGPL-3.0-only
// PORTED from TurboFlow `turboflow/axial_turbine/choking_criterion.py` at
// cd4b28b (MIT, (c) 2024 Anderson, Agromayor, Haglind, Nord; full notice in
// `super`'s module header), and the two-point forward difference of SciPy
// 1.17.1's `scipy.optimize._numdiff.approx_derivative` (BSD-3-Clause) that
// `compute_critical_jacobian` calls.

//! Choking criteria (gh:#2050): the extra unknowns and residuals that decide
//! whether a cascade is choked and, below choking, its exit angle.
//!
//! # `critical_mass_flow_rate` reads the last finite-difference state
//!
//! Upstream's `compute_critical_values` stores the critical inlet and throat
//! planes in a shared dictionary each time it is called, and SciPy's
//! difference calls it once per column, in order, after the base point. So
//! the critical Mach number and mass flow it then reads, and every
//! `critical_*` column it reports, belong to the point with the **third**
//! unknown (the throat entropy) perturbed, not to `x_crit`. The port
//! reproduces this, so the critical state differs from the one at `x_crit`
//! by a relative step of `rel_step_fd`; recorded on gh:#2050.

#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;


use super::cascade::{evaluate_cascade_inlet, evaluate_cascade_outlet, OutletPlane, Plane};
use super::deviation::subsonic_exit_angle;
use super::geometry::{arccosd, cosd, CascadeGeometry};
use super::turbine::{ModelOptions, ReferenceValues};
use super::fluid::TurboFluid;
use crate::TampinesError;

/// Which choking criterion. TurboFlow's `choking_criterion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChokingCriterion {
    /// `"critical_mass_flow_rate"`: the throat state maximises the mass flow
    /// (a Lagrange condition on a finite-difference Jacobian). Unknowns
    /// `v_crit_in`, `w_crit_throat`, `s_crit_throat` per cascade.
    CriticalMassFlowRate,
    /// `"critical_mach_number"`: the critical Mach number from the throat
    /// efficiency (`get_mach_crit`). Unknowns `w_crit_throat`,
    /// `s_crit_throat`.
    CriticalMachNumber,
    /// `"critical_isentropic_throat"`: an isentropic throat whose Mach
    /// number follows the exit's up to 1. Unknown `w_crit_throat`.
    CriticalIsentropicThroat,
}

impl ChokingCriterion {
    /// The criterion named as in TurboFlow's options.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "critical_mass_flow_rate" => Some(Self::CriticalMassFlowRate),
            "critical_mach_number" => Some(Self::CriticalMachNumber),
            "critical_isentropic_throat" => Some(Self::CriticalIsentropicThroat),
            _ => None,
        }
    }

    /// The per-cascade unknowns this criterion adds, after `w_out`, `s_out`,
    /// `beta_out` (upstream's `valid_keys_3/4/5`).
    pub fn unknowns(&self) -> &'static [&'static str] {
        match self {
            Self::CriticalMassFlowRate => &["v_crit_in", "w_crit_throat", "s_crit_throat"],
            Self::CriticalMachNumber => &["w_crit_throat", "s_crit_throat"],
            Self::CriticalIsentropicThroat => &["w_crit_throat"],
        }
    }

    /// The per-cascade residuals this criterion adds, in upstream's order.
    pub fn residual_names(&self) -> &'static [&'static str] {
        match self {
            Self::CriticalMassFlowRate => &["m*", "Y*", "L*", "choking"],
            Self::CriticalMachNumber => &["m*", "Y*", "choking"],
            Self::CriticalIsentropicThroat => &["m*", "choking"],
        }
    }
}

/// The scaled choking unknowns of one cascade (absent ones `NaN`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChokingUnknowns {
    /// `v_crit_in`, scaled by `v0`.
    pub v_crit_in: f64,
    /// `w_crit_throat`, scaled by `v0`.
    pub w_crit_throat: f64,
    /// `s_crit_throat`, scaled by the entropy range.
    pub s_crit_throat: f64,
}

/// The critical state a criterion reports in the cascade table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CriticalState {
    /// `critical_mach_number`: `critical_mach` and the throat plane
    /// (`..._throat` columns).
    Mach {
        /// The critical Mach number.
        critical_mach: f64,
        /// The throat plane.
        throat: Plane,
    },
    /// `critical_mass_flow_rate`: the critical inlet and throat planes
    /// (`critical_..._in`, `critical_..._throat`), from the last difference
    /// evaluation (module doc).
    MassFlow {
        /// The critical inlet plane.
        inlet: Plane,
        /// The critical throat plane.
        throat: Plane,
    },
    /// `critical_isentropic_throat`: the throat plane.
    IsentropicThroat {
        /// The throat plane.
        throat: Plane,
    },
}

impl CriticalState {
    /// The cascade-table column `key` this state supplies.
    pub fn get(&self, key: &str) -> Option<f64> {
        match self {
            CriticalState::Mach { critical_mach, throat } => {
                if key == "critical_mach" {
                    return Some(*critical_mach);
                }
                match key.strip_suffix("_throat") {
                    Some(base) => throat.get(base),
                    None => None,
                }
            }
            CriticalState::MassFlow { inlet, throat } => {
                let rest = match key.strip_prefix("critical_") {
                    Some(r) => r,
                    None => return None,
                };
                if let Some(base) = rest.strip_suffix("_throat") {
                    return throat.get(base);
                }
                match rest.strip_suffix("_in") {
                    Some(base) => inlet.get(base),
                    None => None,
                }
            }
            CriticalState::IsentropicThroat { throat } => match key.strip_suffix("_throat") {
                Some(base) => throat.get(base),
                None => None,
            },
        }
    }
}

/// `np.sign`: -1, 0 or 1 (NaN stays NaN).
pub(crate) fn np_sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        x * 0.0
    }
}

/// `get_mach_crit`: the critical Mach number at throat efficiency `eta`.
pub fn mach_crit(gamma: f64, eta: f64) -> f64 {
    let alpha = gamma / (gamma - 1.0);
    let t_hat_crit = (2.0 * alpha + eta - 3.0
        + ((1.0 + eta) * (1.0 + eta) + 4.0 * alpha * (1.0 + alpha - 3.0 * eta)).sqrt())
        / (4.0 * alpha - 2.0);
    (2.0 / (gamma - 1.0) * (1.0 / t_hat_crit - 1.0)).sqrt()
}

/// `evaluate_choking`: the criterion's residuals, in
/// [`ChokingCriterion::residual_names`] order, and its critical state.
///
/// # Errors
///
/// A failed flash or loss evaluation.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_choking(
    unknowns: &ChokingUnknowns,
    inlet_plane: &Plane,
    exit_plane: &Plane,
    fluid: &TurboFluid,
    geometry: &CascadeGeometry,
    angular_speed: f64,
    options: &ModelOptions,
    reference: &ReferenceValues,
) -> Result<(Vec<f64>, CriticalState), TampinesError> {
    match options.choking {
        ChokingCriterion::CriticalMachNumber => {
            critical_mach_number(unknowns, inlet_plane, exit_plane, fluid, geometry, angular_speed, options, reference)
        }
        ChokingCriterion::CriticalMassFlowRate => {
            critical_mass_flow_rate(unknowns, inlet_plane, exit_plane, fluid, geometry, angular_speed, options, reference)
        }
        ChokingCriterion::CriticalIsentropicThroat => critical_isentropic_throat(
            unknowns,
            inlet_plane,
            exit_plane,
            fluid,
            geometry,
            angular_speed,
            options,
            reference,
        ),
    }
}

/// `critical_mach_number`.
#[allow(clippy::too_many_arguments)]
fn critical_mach_number(
    u: &ChokingUnknowns,
    inlet_plane: &Plane,
    exit_plane: &Plane,
    fluid: &TurboFluid,
    geometry: &CascadeGeometry,
    angular_speed: f64,
    options: &ModelOptions,
    reference: &ReferenceValues,
) -> Result<(Vec<f64>, CriticalState), TampinesError> {
    let w = u.w_crit_throat * reference.v0;
    let s = u.s_crit_throat * reference.s_range + reference.s_min;
    let beta = np_sign(exit_plane.velocity.beta) * arccosd(geometry.a_throat / geometry.a_out);
    let throat = match evaluate_cascade_outlet(
        OutletPlane::Throat,
        w,
        beta,
        s,
        inlet_plane.rothalpy,
        fluid,
        geometry,
        inlet_plane,
        angular_speed,
        options.blockage,
        &options.loss,
    ) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let h0_rel = throat.relative_stagnation.hmass;
    let h = throat.static_state.hmass;
    let h_is = throat.h_is.unwrap_or(f64::NAN);
    let eta = (h0_rel - h) / (h0_rel - h_is);
    let critical_mach = mach_crit(throat.static_state.gamma, eta);
    let choking_residual = if exit_plane.ma_rel <= critical_mach {
        let beta_model = np_sign(exit_plane.velocity.beta)
            * subsonic_exit_angle(exit_plane.ma_rel, critical_mach, geometry, options.deviation);
        cosd(beta_model) - cosd(exit_plane.velocity.beta)
    } else {
        throat.ma_rel - critical_mach
    };
    let loss_error = match &throat.losses {
        Some(l) => l.error,
        None => f64::NAN,
    };
    let residuals = vec![
        (inlet_plane.mass_flow - throat.mass_flow) / reference.mass_flow_ref,
        loss_error,
        choking_residual,
    ];
    Ok((residuals, CriticalState::Mach { critical_mach, throat }))
}

/// `critical_isentropic_throat`.
#[allow(clippy::too_many_arguments)]
fn critical_isentropic_throat(
    u: &ChokingUnknowns,
    inlet_plane: &Plane,
    exit_plane: &Plane,
    fluid: &TurboFluid,
    geometry: &CascadeGeometry,
    angular_speed: f64,
    options: &ModelOptions,
    reference: &ReferenceValues,
) -> Result<(Vec<f64>, CriticalState), TampinesError> {
    let w = u.w_crit_throat * reference.v0;
    let beta = np_sign(exit_plane.velocity.beta) * arccosd(geometry.a_throat / geometry.a_out);
    let throat = match evaluate_cascade_outlet(
        OutletPlane::Throat,
        w,
        beta,
        inlet_plane.static_state.smass,
        inlet_plane.rothalpy,
        fluid,
        geometry,
        inlet_plane,
        angular_speed,
        options.blockage,
        &options.loss,
    ) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    // Python's `min(exit Ma_rel, 1)`.
    let cap = if 1.0 < exit_plane.ma_rel { 1.0 } else { exit_plane.ma_rel };
    let choking_residual = throat.ma_rel - cap;
    let residuals = vec![(inlet_plane.mass_flow - throat.mass_flow) / reference.mass_flow_ref, choking_residual];
    Ok((residuals, CriticalState::IsentropicThroat { throat }))
}

/// `compute_critical_values`: `[throat mass flow, mass error, loss error]`
/// and the two planes.
#[allow(clippy::too_many_arguments)]
fn critical_values(
    x: &[f64; 3],
    inlet_plane: &Plane,
    fluid: &TurboFluid,
    geometry: &CascadeGeometry,
    angular_speed: f64,
    options: &ModelOptions,
    reference: &ReferenceValues,
) -> Result<([f64; 3], Plane, Plane), TampinesError> {
    let v_in = x[0] * reference.v0;
    let w_throat = x[1] * reference.v0;
    let s_throat = x[2] * reference.s_range + reference.s_min;
    // Upstream reads the plane's own `s`, `h0` and `alpha` columns: the
    // flashes' outputs, not the inputs that produced them.
    let critical_inlet = match evaluate_cascade_inlet(
        inlet_plane.stagnation.hmass,
        inlet_plane.static_state.smass,
        v_in,
        inlet_plane.velocity.alpha,
        fluid,
        geometry,
        angular_speed,
    ) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let beta = np_sign(geometry.gauging_angle) * arccosd(geometry.a_throat / geometry.a_out);
    let critical_throat = match evaluate_cascade_outlet(
        OutletPlane::Throat,
        w_throat,
        beta,
        s_throat,
        critical_inlet.rothalpy,
        fluid,
        geometry,
        &critical_inlet,
        angular_speed,
        options.blockage,
        &options.loss,
    ) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let loss_error = match &critical_throat.losses {
        Some(l) => l.error,
        None => f64::NAN,
    };
    let out = [
        critical_throat.mass_flow,
        (critical_inlet.mass_flow - critical_throat.mass_flow) / reference.mass_flow_ref,
        loss_error,
    ];
    Ok((out, critical_inlet, critical_throat))
}

/// SciPy's `approx_derivative(method='2-point', abs_step=h)` step: `h`, or,
/// where `(x + h) - x` is zero, `sqrt(eps) sign(x) max(1, |x|)` with
/// `sign(0) = +1`.
pub(crate) fn scipy_two_point_step(x: f64, abs_step: f64) -> f64 {
    let dx = (x + abs_step) - x;
    if dx == 0.0 {
        let sign_x0 = if x >= 0.0 { 1.0 } else { -1.0 };
        let ax = x.abs();
        f64::EPSILON.sqrt() * sign_x0 * if ax > 1.0 { ax } else { 1.0 }
    } else {
        abs_step
    }
}

/// `critical_mass_flow_rate`.
#[allow(clippy::too_many_arguments)]
fn critical_mass_flow_rate(
    u: &ChokingUnknowns,
    inlet_plane: &Plane,
    exit_plane: &Plane,
    fluid: &TurboFluid,
    geometry: &CascadeGeometry,
    angular_speed: f64,
    options: &ModelOptions,
    reference: &ReferenceValues,
) -> Result<(Vec<f64>, CriticalState), TampinesError> {
    let x_crit = [u.v_crit_in, u.w_crit_throat, u.s_crit_throat];
    let (f0, mut last_inlet, mut last_throat) =
        match critical_values(&x_crit, inlet_plane, fluid, geometry, angular_speed, options, reference) {
            Ok(r) => r,
            Err(e) => return Err(e),
        };
    // `compute_critical_jacobian`: SciPy's forward difference, columns in
    // order, each call overwriting the stored critical state.
    let mut jac = [[0.0_f64; 3]; 3];
    for i in 0..3 {
        let h = scipy_two_point_step(x_crit[i], options.rel_step_fd * x_crit[i]);
        let mut x1 = x_crit;
        x1[i] = x_crit[i] + h;
        let dx = x1[i] - x_crit[i];
        let (f1, inlet_i, throat_i) =
            match critical_values(&x1, inlet_plane, fluid, geometry, angular_speed, options, reference) {
                Ok(r) => r,
                Err(e) => return Err(e),
            };
        for r in 0..3 {
            jac[r][i] = (f1[r] - f0[r]) / dx;
        }
        last_inlet = inlet_i;
        last_throat = throat_i;
    }
    let (a11, a12, a21, a22, b1, b2) = (jac[1][0], jac[2][0], jac[1][2], jac[2][2], -jac[0][0], -jac[0][2]);
    let determinant = a11 * a22 - a12 * a21;
    let l1_det = a22 * b1 - a12 * b2;
    let l2_det = a11 * b2 - a21 * b1;
    let (df, dg1, dg2) = (jac[0][1], jac[1][1], jac[2][1]);
    let grad = (determinant * df + l1_det * dg1 + l2_det * dg2) / reference.mass_flow_ref;
    let critical_mach = last_throat.ma_rel;
    let critical_mass_flow = last_throat.mass_flow;
    let beta_model = if exit_plane.ma_rel <= critical_mach {
        np_sign(exit_plane.velocity.beta)
            * subsonic_exit_angle(exit_plane.ma_rel, critical_mach, geometry, options.deviation)
    } else {
        np_sign(exit_plane.velocity.beta)
            * arccosd(critical_mass_flow / exit_plane.static_state.rhomass / exit_plane.velocity.w / geometry.a_out)
    };
    let choking_residual = cosd(beta_model) - cosd(exit_plane.velocity.beta);
    let residuals = vec![f0[1], f0[2], grad, choking_residual];
    Ok((residuals, CriticalState::MassFlow { inlet: last_inlet, throat: last_throat }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `get_mach_crit` gives Ma = 1 for an isentropic throat, and the SciPy
    /// step falls back where the relative step vanishes.
    #[test]
    fn mach_crit_and_step_rules() {
        for gamma in [1.1_f64, 1.4, 1.67] {
            let m = mach_crit(gamma, 1.0);
            assert!((m - 1.0).abs() < 1e-14, "gamma {gamma}: {m}");
        }
        assert!(mach_crit(1.4, 0.9) < 1.0);
        assert_eq!(scipy_two_point_step(2.0, 1e-4), 1e-4);
        assert_eq!(scipy_two_point_step(0.0, 0.0), f64::EPSILON.sqrt());
        assert_eq!(scipy_two_point_step(-3.0, 0.0), -3.0 * f64::EPSILON.sqrt());
        assert_eq!(np_sign(-2.0), -1.0);
        assert_eq!(np_sign(0.0), 0.0);
        assert_eq!(ChokingCriterion::from_name("critical_mach_number"), Some(ChokingCriterion::CriticalMachNumber));
        assert_eq!(ChokingCriterion::CriticalMassFlowRate.unknowns().len(), 3);
        assert_eq!(ChokingCriterion::CriticalIsentropicThroat.residual_names(), &["m*", "choking"]);
    }
}
