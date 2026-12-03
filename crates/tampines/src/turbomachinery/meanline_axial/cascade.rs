// SPDX-License-Identifier: AGPL-3.0-only
// PORTED from TurboFlow `turboflow/axial_turbine/flow_model.py`
// (`evaluate_cascade_inlet`, `evaluate_cascade_exit`,
// `evaluate_cascade_throat`, `evaluate_cascade_interspace`, the velocity
// triangles and `compute_blockage_boundary_layer`) at cd4b28b (MIT, (c) 2024
// Anderson, Agromayor, Haglind, Nord; full notice in `super`'s module header).

//! The flow model of one cascade (gh:#2047): velocity triangles, the inlet,
//! exit and throat planes, the interspace between cascades, and the blockage
//! factor.
//!
//! A [`Plane`] carries what TurboFlow's plane dictionary carries: the
//! velocity triangle, the static, stagnation (`...0`) and relative stagnation
//! (`...0_rel`) fluid states, the Mach and Reynolds numbers, the mass flow and
//! the rothalpy, plus, on exit and throat planes, the loss breakdown, the
//! blockage factor and the isentropic enthalpy. [`Plane::get`] answers every
//! numeric column of upstream's `plane` table by its name.

#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use petir::mathf::RealMath;

use super::fluid::{FluidProperties, TurboFluid};
use super::geometry::{arctand, cosd, sind, CascadeGeometry};
use super::losses::{evaluate_loss_model, LossFlow, LossOptions, Losses};
use crate::TampinesError;

/// The blockage model. TurboFlow's `blockage_model`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlockageModel {
    /// `"flat_plate_turbulent"`: twice the turbulent flat-plate displacement
    /// thickness `0.048 Re^(-1/5) 0.9 c` over the opening.
    FlatPlateTurbulent,
    /// A fixed blockage factor in `[0, 1]` (upstream's numeric option; its
    /// `None` is `Fixed(0.0)`).
    Fixed(f64),
}

/// `compute_blockage_boundary_layer`.
pub fn blockage_factor(model: BlockageModel, re: f64, chord: f64, opening: f64) -> f64 {
    match model {
        BlockageModel::FlatPlateTurbulent => {
            let displacement_thickness = 0.048 / re.r_powf(1.0 / 5.0) * 0.9 * chord;
            2.0 * displacement_thickness / opening
        }
        BlockageModel::Fixed(b) => b,
    }
}

/// A velocity triangle: TurboFlow's `vel_in` / `vel_out` dictionary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VelocityTriangle {
    /// Blade speed \[m/s\].
    pub blade_speed: f64,
    /// Absolute velocity \[m/s\].
    pub v: f64,
    /// Its meridional component \[m/s\].
    pub v_m: f64,
    /// Its tangential component \[m/s\].
    pub v_t: f64,
    /// Absolute flow angle \[deg\].
    pub alpha: f64,
    /// Relative velocity \[m/s\].
    pub w: f64,
    /// Its meridional component \[m/s\].
    pub w_m: f64,
    /// Its tangential component \[m/s\].
    pub w_t: f64,
    /// Relative flow angle \[deg\].
    pub beta: f64,
}

/// `evaluate_velocity_triangle_in`: from the absolute velocity and angle.
pub fn velocity_triangle_in(blade_speed: f64, v: f64, alpha: f64) -> VelocityTriangle {
    let v_t = v * sind(alpha);
    let v_m = v * cosd(alpha);
    let w_t = v_t - blade_speed;
    let w_m = v_m;
    let w = (w_t * w_t + w_m * w_m).sqrt();
    let beta = arctand(w_t / w_m);
    VelocityTriangle { blade_speed, v, v_m, v_t, alpha, w, w_m, w_t, beta }
}

/// `evaluate_velocity_triangle_out`: from the relative velocity and angle.
pub fn velocity_triangle_out(blade_speed: f64, w: f64, beta: f64) -> VelocityTriangle {
    let w_t = w * sind(beta);
    let w_m = w * cosd(beta);
    let v_t = w_t + blade_speed;
    let v_m = w_m;
    let v = (v_t * v_t + v_m * v_m).sqrt();
    let alpha = arctand(v_t / v_m);
    VelocityTriangle { blade_speed, v, v_m, v_t, alpha, w, w_m, w_t, beta }
}

/// One plane of a cascade: TurboFlow's plane dictionary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    /// The velocity triangle.
    pub velocity: VelocityTriangle,
    /// Static state.
    pub static_state: FluidProperties,
    /// Stagnation state (`...0`).
    pub stagnation: FluidProperties,
    /// Relative stagnation state (`...0_rel`).
    pub relative_stagnation: FluidProperties,
    /// Absolute Mach number.
    pub ma: f64,
    /// Relative Mach number.
    pub ma_rel: f64,
    /// Reynolds number on the chord and the relative velocity.
    pub re: f64,
    /// Mass flow rate \[kg/s\].
    pub mass_flow: f64,
    /// Rothalpy \[J/kg\].
    pub rothalpy: f64,
    /// Loss breakdown (exit and throat planes only).
    pub losses: Option<Losses>,
    /// Blockage factor (exit and throat planes only).
    pub blockage: Option<f64>,
    /// Enthalpy at the plane's pressure and the inlet entropy (exit and
    /// throat planes only) \[J/kg\].
    pub h_is: Option<f64>,
}

impl Plane {
    /// The column of upstream's `plane` table named `key`: the velocity
    /// triangle, `Ma`, `Ma_rel`, `Re`, `mass_flow`, `rothalpy`, the losses,
    /// `blockage`, `h_is`, then any fluid property by name, with a `0`
    /// suffix for the stagnation state and `0_rel` for the relative one.
    /// `None` for a column the plane does not carry (an inlet plane's
    /// losses, an unknown key).
    pub fn get(&self, key: &str) -> Option<f64> {
        let t = &self.velocity;
        let v = match key {
            "blade_speed" => t.blade_speed,
            "v" => t.v,
            "v_m" => t.v_m,
            "v_t" => t.v_t,
            "alpha" => t.alpha,
            "w" => t.w,
            "w_m" => t.w_m,
            "w_t" => t.w_t,
            "beta" => t.beta,
            "Ma" => self.ma,
            "Ma_rel" => self.ma_rel,
            "Re" => self.re,
            "mass_flow" => self.mass_flow,
            "rothalpy" => self.rothalpy,
            "blockage" => return self.blockage,
            "h_is" => return self.h_is,
            _ => {
                if key.starts_with("loss_") {
                    return match &self.losses {
                        Some(l) => l.get(key),
                        None => None,
                    };
                }
                if let Some(base) = key.strip_suffix("0_rel") {
                    return self.relative_stagnation.get(base);
                }
                if let Some(base) = key.strip_suffix('0') {
                    return self.stagnation.get(base);
                }
                return self.static_state.get(key);
            }
        };
        Some(v)
    }
}

/// `evaluate_cascade_inlet`: the inlet plane from the stagnation enthalpy,
/// entropy, absolute velocity and angle.
///
/// # Errors
///
/// A failed fluid flash.
pub fn evaluate_cascade_inlet(
    h0: f64,
    s: f64,
    v: f64,
    alpha: f64,
    fluid: &TurboFluid,
    geometry: &CascadeGeometry,
    angular_speed: f64,
) -> Result<Plane, TampinesError> {
    let blade_speed = geometry.radius_mean_in * angular_speed;
    let velocity = velocity_triangle_in(blade_speed, v, alpha);
    let w = velocity.w;
    let w_m = velocity.w_m;
    let h = h0 - 0.5 * (v * v);
    let static_state = match fluid.props_hs(h, s) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let rho = static_state.rhomass;
    let mu = static_state.viscosity;
    let a = static_state.speed_sound;
    let stagnation = match fluid.props_hs(h0, s) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let h0_rel = h + 0.5 * (w * w);
    let relative_stagnation = match fluid.props_hs(h0_rel, s) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let ma = v / a;
    let ma_rel = w / a;
    let re = rho * w * geometry.chord / mu;
    let mass_flow = rho * w_m * geometry.a_in;
    let rothalpy = h0_rel - 0.5 * (blade_speed * blade_speed);
    Ok(Plane {
        velocity,
        static_state,
        stagnation,
        relative_stagnation,
        ma,
        ma_rel,
        re,
        mass_flow,
        rothalpy,
        losses: None,
        blockage: None,
        h_is: None,
    })
}

/// Which outlet plane [`evaluate_cascade_outlet`] evaluates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutletPlane {
    /// `evaluate_cascade_exit`: mean exit radius, `A_out`, and the mass flow
    /// on the meridional velocity.
    Exit,
    /// `evaluate_cascade_throat`: throat radius, `A_throat`, and the mass flow
    /// on the **whole** relative velocity (upstream's choice).
    Throat,
}

/// `evaluate_cascade_exit` and `evaluate_cascade_throat`: an outlet plane
/// from the relative velocity, angle and entropy and the rothalpy, with its
/// losses.
///
/// # Errors
///
/// A failed fluid flash, or a loss model that refuses (Moustapha's range
/// checks).
#[allow(clippy::too_many_arguments)]
pub fn evaluate_cascade_outlet(
    which: OutletPlane,
    w: f64,
    beta: f64,
    s: f64,
    rothalpy: f64,
    fluid: &TurboFluid,
    geometry: &CascadeGeometry,
    inlet_plane: &Plane,
    angular_speed: f64,
    blockage: BlockageModel,
    loss_options: &LossOptions,
) -> Result<Plane, TampinesError> {
    let (area, radius) = match which {
        OutletPlane::Exit => (geometry.a_out, geometry.radius_mean_out),
        OutletPlane::Throat => (geometry.a_throat, geometry.radius_mean_throat),
    };
    let blade_speed = angular_speed * radius;
    let velocity = velocity_triangle_out(blade_speed, w, beta);
    let v = velocity.v;
    let w_m = velocity.w_m;
    let h = rothalpy + 0.5 * (blade_speed * blade_speed) - 0.5 * (w * w);
    let static_state = match fluid.props_hs(h, s) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let rho = static_state.rhomass;
    let mu = static_state.viscosity;
    let a = static_state.speed_sound;
    let h0 = h + 0.5 * (v * v);
    let stagnation = match fluid.props_hs(h0, s) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let h0_rel = h + 0.5 * (w * w);
    let relative_stagnation = match fluid.props_hs(h0_rel, s) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let ma = v / a;
    let ma_rel = w / a;
    let re = rho * w * geometry.chord / mu;
    let rothalpy_out = h0_rel - 0.5 * (blade_speed * blade_speed);
    let s_in = inlet_plane.static_state.smass;
    let rel_stag_is = match fluid.props_hs(h0_rel, s_in) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let rel_static_is = match fluid.props_ps(static_state.p, s_in) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    let blockage_factor = blockage_factor(blockage, re, geometry.chord, geometry.opening);
    let mass_flow = match which {
        OutletPlane::Exit => rho * w_m * area * (1.0 - blockage_factor),
        OutletPlane::Throat => rho * w * area * (1.0 - blockage_factor),
    };
    let min_val = 0.001;
    let flow = LossFlow {
        p0_rel_in: inlet_plane.relative_stagnation.p,
        p0_rel_out: relative_stagnation.p,
        p_in: inlet_plane.static_state.p,
        p_out: static_state.p,
        h_out: static_state.hmass,
        beta_out: beta,
        w_out: w,
        beta_in: inlet_plane.velocity.beta,
        ma_rel_in: py_max(min_val, inlet_plane.ma_rel),
        ma_rel_out: py_max(min_val, ma_rel),
        re_in: py_max(min_val, inlet_plane.re),
        re_out: py_max(min_val, re),
        gamma_out: static_state.gamma,
        p0_rel_is: rel_stag_is.p,
        h_is: rel_static_is.hmass,
    };
    let losses = match evaluate_loss_model(loss_options, &flow, geometry) {
        Ok(l) => l,
        Err(e) => return Err(e),
    };
    Ok(Plane {
        velocity,
        static_state,
        stagnation,
        relative_stagnation,
        ma,
        ma_rel,
        re,
        mass_flow,
        rothalpy: rothalpy_out,
        losses: Some(losses),
        blockage: Some(blockage_factor),
        h_is: Some(rel_static_is.hmass),
    })
}

/// Python's `max(a, b)`: `b` if `b > a`, else `a` (so NaN in `b` is dropped
/// and NaN in `a` kept, as in Python).
pub(crate) fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// The inlet of the next cascade: `(h0_in, s_in, alpha_in, v_in)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InterspaceOutlet {
    /// Stagnation enthalpy \[J/kg\].
    pub h0: f64,
    /// Entropy \[J/(kg K)\].
    pub s: f64,
    /// Absolute flow angle \[deg\].
    pub alpha: f64,
    /// Absolute velocity \[m/s\].
    pub v: f64,
}

/// `evaluate_cascade_interspace`: conserve angular momentum and mass across
/// the gap, at the exit density.
///
/// # Errors
///
/// A failed `(rho, h)` flash.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_cascade_interspace(
    h0_exit: f64,
    v_m_exit: f64,
    v_t_exit: f64,
    rho_exit: f64,
    radius_exit: f64,
    area_exit: f64,
    blockage_exit: f64,
    radius_inlet: f64,
    area_inlet: f64,
    fluid: &TurboFluid,
) -> Result<InterspaceOutlet, TampinesError> {
    let h0_in = h0_exit;
    let v_t_in = v_t_exit * radius_exit / radius_inlet;
    let v_m_in = v_m_exit * area_exit / area_inlet * (1.0 - blockage_exit);
    let v_in = (v_t_in * v_t_in + v_m_in * v_m_in).sqrt();
    let alpha_in = arctand(v_t_in / v_m_in);
    let h_in = h0_in - 0.5 * (v_in * v_in);
    let props = match fluid.props_dh(rho_exit, h_in) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    Ok(InterspaceOutlet { h0: h0_in, s: props.smass, alpha: alpha_in, v: v_in })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two velocity triangles invert each other.
    #[test]
    fn velocity_triangles_are_consistent() {
        let a = velocity_triangle_in(120.0, 200.0, 30.0);
        let b = velocity_triangle_out(120.0, a.w, a.beta);
        assert!((b.v - 200.0).abs() < 1e-12, "{}", b.v);
        assert!((b.alpha - 30.0).abs() < 1e-12, "{}", b.alpha);
        assert_eq!(py_max(0.001, f64::NAN), 0.001);
        assert_eq!(blockage_factor(BlockageModel::Fixed(0.1), 1e5, 1.0, 1.0), 0.1);
        let bl = blockage_factor(BlockageModel::FlatPlateTurbulent, 1e5, 0.02, 0.01);
        let want = 2.0 * (0.048 / 1e5_f64.powf(0.2) * 0.9 * 0.02) / 0.01;
        assert!((bl - want).abs() < 1e-15 * want.abs() + 1e-18);
    }
}
