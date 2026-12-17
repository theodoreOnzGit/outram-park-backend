// SPDX-License-Identifier: AGPL-3.0-only
// PORTED from TurboFlow `turboflow/axial_turbine/loss_model.py`,
// `loss_model_benner.py`, `loss_model_kacker_okapuu.py` and
// `loss_model_moustapha.py`, and `turboflow/math.py` (`smooth_minimum`,
// logsumexp), at cd4b28b (MIT, (c) 2024 Anderson, Agromayor, Haglind, Nord;
// full notice in `super`'s module header).

//! Loss models (gh:#2049): Kacker & Okapuu (1982), Benner et al. (2006) and
//! Moustapha et al. (1990), as TurboFlow implements them, and the two loss
//! coefficient definitions.
//!
//! The three models share the Ainley–Mathieson–Dunham–Came / Kacker–Okapuu
//! building blocks (profile loss from the nozzle and impulse blade charts,
//! trailing-edge loss, tip clearance, the compressibility corrections); each
//! is written once here and called by the models that use it, as upstream's
//! three files repeat it.
//!
//! **Operation order follows upstream line by line**, including numpy's
//! summation order for its eight-term polynomial (`np.sum`, pairwise in
//! blocks of eight) and `np.interp`'s formula, so that the port differs from
//! TurboFlow only by round-off in the transcendental functions.
//!
//! # Upstream defects, ported as they are (gh:#2049 records them)
//!
//! 1. **Benner's incidence sign.** `loss_model_benner.get_incidence_loss`
//!    sets `cascade_type = ['cascade_type']`, a list literal, instead of
//!    `geometry['cascade_type']`. `get_incidence_parameter` then compares a
//!    list with `'rotor'`, which is always false, so the sign factor is `-1`
//!    for **every** cascade, rotors included. The port reproduces this in
//!    [`LossModel::Benner`]; [`LossModel::BennerRotorSignCorrected`] is the
//!    corrected route beside it, using the cascade's own type.
//! 2. **Tuning factors do not reach the total.** `evaluate_loss_model`
//!    multiplies the component losses by the tuning factors after the model
//!    has summed them into `loss_total`, so the total, and the loss error the
//!    solver drives to zero, ignore the factors. Reproduced; with every factor
//!    at 1 (all the references) it changes nothing.
//! 3. **Moustapha's range checks** raise Python's `Warning` as an exception
//!    (`raise Warning(...)`), which aborts the evaluation. Here they return
//!    [`TampinesError::Unphysical`].

#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use petir::mathf::RealMath;

use super::geometry::{arccosd, arctand, cosd, tand, CascadeGeometry, CascadeType};
use crate::TampinesError;

/// Which loss model. TurboFlow's `loss_model.model`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LossModel {
    /// `"kacker_okapuu"`.
    KackerOkapuu,
    /// `"moustapha"`.
    Moustapha,
    /// `"benner"`, as upstream computes it (see the module doc, defect 1).
    Benner,
    /// Benner with the incidence sign taken from the cascade's own type, the
    /// fix of defect 1. **Not in TurboFlow**: new here, and not compared with
    /// it.
    BennerRotorSignCorrected,
    /// `"isentropic"`: every loss zero.
    Isentropic,
    /// `"custom"`: every component zero and the total `custom_value`.
    Custom(f64),
}

/// How the loss coefficient is defined. TurboFlow's `loss_coefficient`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LossCoefficient {
    /// `(p0_rel,is - p0_rel,out) / (p0_rel,out - p_out)`.
    StagnationPressure,
    /// `(h_out - h_is) / (w_out^2 / 2)`.
    KineticEnergy,
}

/// The loss options of a simulation: TurboFlow's `loss_model` block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LossOptions {
    /// The model.
    pub model: LossModel,
    /// The coefficient definition.
    pub coefficient: LossCoefficient,
    /// Benner's `inlet_displacement_thickness_height_ratio`.
    pub inlet_displacement_thickness_height_ratio: f64,
    /// Tuning factors on `[profile, incidence, secondary, clearance,
    /// trailing]` (upstream defect 2: they do not reach the total).
    pub tuning_profile: f64,
    /// Incidence tuning factor.
    pub tuning_incidence: f64,
    /// Secondary tuning factor.
    pub tuning_secondary: f64,
    /// Clearance tuning factor.
    pub tuning_clearance: f64,
    /// Trailing-edge tuning factor.
    pub tuning_trailing: f64,
}

/// The flow inputs of a loss evaluation: TurboFlow's `loss_model_input['flow']`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LossFlow {
    /// Relative stagnation pressure at the cascade inlet \[Pa\].
    pub p0_rel_in: f64,
    /// Relative stagnation pressure at the plane evaluated \[Pa\].
    pub p0_rel_out: f64,
    /// Static pressure at the inlet \[Pa\].
    pub p_in: f64,
    /// Static pressure at the plane \[Pa\].
    pub p_out: f64,
    /// Static enthalpy at the plane \[J/kg\].
    pub h_out: f64,
    /// Relative flow angle at the plane \[deg\].
    pub beta_out: f64,
    /// Relative velocity at the plane \[m/s\].
    pub w_out: f64,
    /// Relative flow angle at the inlet \[deg\].
    pub beta_in: f64,
    /// Relative Mach number at the inlet, floored at 0.001 by the caller.
    pub ma_rel_in: f64,
    /// Relative Mach number at the plane, floored at 0.001.
    pub ma_rel_out: f64,
    /// Reynolds number at the inlet, floored at 0.001.
    pub re_in: f64,
    /// Reynolds number at the plane, floored at 0.001.
    pub re_out: f64,
    /// `cp/cv` at the plane.
    pub gamma_out: f64,
    /// Pressure at the plane's relative stagnation enthalpy and the inlet
    /// entropy \[Pa\].
    pub p0_rel_is: f64,
    /// Enthalpy at the plane's static pressure and the inlet entropy \[J/kg\].
    pub h_is: f64,
}

/// The loss breakdown: TurboFlow's `loss_dict`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Losses {
    /// `loss_profile`.
    pub profile: f64,
    /// `loss_incidence`.
    pub incidence: f64,
    /// `loss_trailing`.
    pub trailing: f64,
    /// `loss_secondary`.
    pub secondary: f64,
    /// `loss_clearance`.
    pub clearance: f64,
    /// `loss_total`, as the model summed it (before tuning, defect 2).
    pub total: f64,
    /// `loss_error`: the defined coefficient minus `loss_total`.
    pub error: f64,
}

impl Losses {
    /// The loss under upstream's key (`loss_profile`, ...).
    pub fn get(&self, key: &str) -> Option<f64> {
        let v = match key {
            "loss_profile" => self.profile,
            "loss_incidence" => self.incidence,
            "loss_trailing" => self.trailing,
            "loss_secondary" => self.secondary,
            "loss_clearance" => self.clearance,
            "loss_total" => self.total,
            "loss_error" => self.error,
            _ => return None,
        };
        Some(v)
    }
}

/// `evaluate_loss_model`: the model, the tuning factors, then the loss error
/// against the chosen coefficient definition.
///
/// # Errors
///
/// [`TampinesError::Unphysical`] where Moustapha's incidence parameters
/// leave their range (upstream raises).
pub fn evaluate_loss_model(
    options: &LossOptions,
    flow: &LossFlow,
    geometry: &CascadeGeometry,
) -> Result<Losses, TampinesError> {
    let (profile, incidence, trailing, secondary, clearance, total) = match options.model {
        LossModel::KackerOkapuu => kacker_okapuu(flow, geometry),
        LossModel::Moustapha => match moustapha(flow, geometry) {
            Ok(l) => l,
            Err(e) => return Err(e),
        },
        LossModel::Benner => benner(flow, geometry, options, false),
        LossModel::BennerRotorSignCorrected => benner(flow, geometry, options, true),
        LossModel::Isentropic => (0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
        LossModel::Custom(v) => (0.0, 0.0, 0.0, 0.0, 0.0, v),
    };
    // `apply_tuning_factors`: components only, after the total (defect 2).
    let profile = profile * options.tuning_profile;
    let incidence = incidence * options.tuning_incidence;
    let secondary = secondary * options.tuning_secondary;
    let clearance = clearance * options.tuning_clearance;
    let trailing = trailing * options.tuning_trailing;
    let y_definition = match options.coefficient {
        LossCoefficient::StagnationPressure => {
            (flow.p0_rel_is - flow.p0_rel_out) / (flow.p0_rel_out - flow.p_out)
        }
        LossCoefficient::KineticEnergy => (flow.h_out - flow.h_is) / (0.5 * (flow.w_out * flow.w_out)),
    };
    Ok(Losses { profile, incidence, trailing, secondary, clearance, total, error: y_definition - total })
}

// --- shared building blocks -------------------------------------------------

/// `x ** y` as Python evaluates it for floats: the C `pow`.
fn pw(x: f64, y: f64) -> f64 {
    x.r_powf(y)
}

/// `np.interp(x, xp, fp)` for a scalar `x` and increasing `xp`: clamps
/// outside, returns `fp[last]` at `xp[last]`, else
/// `slope (x - xp[j]) + fp[j]` with `slope = (fp[j+1] - fp[j]) / (xp[j+1] - xp[j])`.
pub(crate) fn interp(x: f64, xp: &[f64], fp: &[f64]) -> f64 {
    let n = xp.len();
    if x <= xp[0] {
        return fp[0];
    }
    if x >= xp[n - 1] {
        return fp[n - 1];
    }
    let mut j = 0;
    while j + 1 < n && xp[j + 1] <= x {
        j += 1;
    }
    let slope = (fp[j + 1] - fp[j]) / (xp[j + 1] - xp[j]);
    slope * (x - xp[j]) + fp[j]
}

/// numpy's summation of exactly eight terms (`np.sum`, pairwise unrolled):
/// `((a0 + a1) + (a2 + a3)) + ((a4 + a5) + (a6 + a7))`.
fn np_sum8(a: &[f64; 8]) -> f64 {
    ((a[0] + a[1]) + (a[2] + a[3])) + ((a[4] + a[5]) + (a[6] + a[7]))
}

/// `get_hub_to_mean_mach_ratio`.
fn hub_to_mean_mach_ratio(r_ht: f64, cascade_type: CascadeType) -> f64 {
    let r_ht = if r_ht < 0.5 { 0.5 } else { r_ht };
    let r_ht_data = [0.5, 0.6, 0.7, 0.8, 0.9, 1.0];
    match cascade_type {
        CascadeType::Stator => interp(r_ht, &r_ht_data, &[1.4, 1.18, 1.05, 1.0, 1.0, 1.0]),
        CascadeType::Rotor => interp(r_ht, &r_ht_data, &[2.15, 1.7, 1.35, 1.12, 1.0, 1.0]),
    }
}

/// `get_compressible_correction_factors`: `(Kp, K2, K1)`.
fn compressible_correction_factors(ma_rel_in: f64, ma_rel_out: f64) -> (f64, f64, f64) {
    let k1 = if ma_rel_out < 0.2 {
        1.0
    } else if ma_rel_out > 0.2 && ma_rel_out < 1.0 {
        1.0 - 1.25 * (ma_rel_out - 0.2)
    } else {
        0.0
    };
    let r = ma_rel_in / ma_rel_out;
    let k2 = r * r;
    let kp = 1.0 - k2 * (1.0 - k1);
    (kp.max(0.1), k2, k1)
}

/// `nozzle_blades` (Ainley–Mathieson reaction blades).
fn nozzle_blades(r_sc: f64, angle_out: f64) -> f64 {
    let phi = 90.0 - angle_out;
    let r_sc_min = if phi < 30.0 { 0.46 + phi / 77.0 } else { 0.614 + phi / 130.0 };
    let x = r_sc - r_sc_min;
    let a = if phi < 27.0 { 0.025 + (27.0 - phi) / 530.0 } else { 0.025 + (27.0 - phi) / 3085.0 };
    let b = 0.1583 - phi / 1640.0;
    let pr = phi / 30.0;
    let c = 0.08 * (pr * pr - 1.0);
    let n = 1.0 + phi / 30.0;
    if phi < 30.0 {
        a + b * (x * x) + c * pw(x, 3.0)
    } else {
        a + b * pw(x.abs(), n)
    }
}

/// `impulse_blades` (Ainley–Mathieson impulse blades).
fn impulse_blades(r_sc: f64, angle_out: f64) -> f64 {
    let phi = 90.0 - angle_out;
    let r90 = phi / 90.0;
    let r_sc_min = 0.224 + 1.575 * r90 - r90 * r90;
    let x = r_sc - r_sc_min;
    let r127 = phi / 127.0;
    let a = 0.242 - phi / 151.0 + r127 * r127;
    let b = if phi < 30.0 { 0.3 + (30.0 - phi) / 50.0 } else { 0.3 + (30.0 - phi) / 275.0 };
    let r728 = phi / 72.8;
    let c = 0.88 - phi / 42.4 + r728 * r728;
    a + b * (x * x) - c * pw(x, 3.0)
}

/// `get_profile_loss`, identical in the three upstream files.
fn profile_loss(f: &LossFlow, g: &CascadeGeometry) -> f64 {
    let re = f.re_out;
    let f_re = if re < 200000.0 {
        pw(re / 200000.0, -0.4)
    } else if re <= 1000000.0 {
        1.0
    } else {
        pw(re / 1000000.0, -0.2)
    };
    let f_ma = if f.ma_rel_out > 1.0 {
        let d = f.ma_rel_out - 1.0;
        1.0 + 60.0 * (d * d)
    } else {
        1.0
    };
    let f_hub = hub_to_mean_mach_ratio(g.hub_tip_ratio_in, g.cascade_type);
    let a = (f_hub * f.ma_rel_in - 0.4).max(0.0);
    let y_shock = 0.75 * pw(a, 1.75) * g.hub_tip_ratio_in * (f.p0_rel_is - f.p_in) / (f.p0_rel_out - f.p_out);
    let y_shock = y_shock.max(0.0);
    let (kp, _k2, _k1) = compressible_correction_factors(f.ma_rel_in, f.ma_rel_out);
    let angle_out_bis = f.beta_out.abs().max(40.0);
    let yp_reaction = nozzle_blades(g.pitch / g.chord, angle_out_bis);
    let yp_impulse = impulse_blades(g.pitch / g.chord, angle_out_bis);
    let ratio = g.leading_edge_angle / f.beta_out;
    let y_p = yp_reaction - ratio.abs() * ratio * (yp_impulse - yp_reaction);
    let y_p = y_p.max(0.8 * yp_reaction);
    let aa = (-g.leading_edge_angle / f.beta_out).max(0.0);
    let y_p = y_p * pw(g.maximum_thickness / g.chord / 0.2, aa);
    let y_p = 0.914 * (2.0 / 3.0 * y_p * kp + y_shock);
    f_re * f_ma * y_p
}

/// `get_trailing_edge_loss`, identical in the three upstream files.
fn trailing_edge_loss(f: &LossFlow, g: &CascadeGeometry) -> f64 {
    let r_to_data = [0.0, 0.2, 0.4];
    let r_to = (g.trailing_edge_thickness / g.opening).min(0.4);
    let d_reaction = interp(r_to, &r_to_data, &[0.0, 0.045, 0.15]);
    let d_impulse = interp(r_to, &r_to_data, &[0.0, 0.025, 0.075]);
    let ratio = g.leading_edge_angle / f.beta_out;
    let d_phi2 = d_reaction - ratio.abs() * ratio * (d_impulse - d_reaction);
    let d_phi2 = d_phi2.max(d_impulse / 2.0);
    1.0 / (1.0 - d_phi2) - 1.0
}

/// The blade-loading parameter `Z` and mean angle of the tip-clearance and
/// secondary losses: `angle_m = atan((tan b_in + tan b_out) / 2)`,
/// `Z = 4 (tan b_in - tan b_out)^2 cos^2 b_out / cos angle_m`.
fn loading_parameter(beta_in: f64, beta_out: f64) -> f64 {
    let angle_m = arctand((tand(beta_in) + tand(beta_out)) / 2.0);
    let d = tand(beta_in) - tand(beta_out);
    let c = cosd(beta_out);
    4.0 * (d * d) * (c * c) / cosd(angle_m)
}

/// `get_tip_clearance_loss`, identical in the three upstream files.
fn tip_clearance_loss(f: &LossFlow, g: &CascadeGeometry) -> f64 {
    let z = loading_parameter(f.beta_in, f.beta_out);
    let b = match g.cascade_type {
        CascadeType::Stator => 0.0,
        CascadeType::Rotor => 0.37,
    };
    b * z * g.chord / g.height * pw(g.tip_clearance / g.height, 0.78)
}

/// Kacker–Okapuu's (and Moustapha's) `get_secondary_loss`.
fn secondary_loss_ko(f: &LossFlow, g: &CascadeGeometry) -> f64 {
    let (kp, _k2, _k1) = compressible_correction_factors(f.ma_rel_in, f.ma_rel_out);
    let bh = g.axial_chord / g.height;
    let k3 = bh * bh;
    let ks = (1.0 - k3 * (1.0 - kp)).max(0.1);
    let z = loading_parameter(f.beta_in, f.beta_out);
    let ar = g.height / g.chord;
    let far = if ar < 2.0 { (1.0 - 0.25 * (2.0 - ar).abs().sqrt()) / ar } else { 1.0 / ar };
    1.2 * ks * 0.0334 * far * z * cosd(f.beta_out) / cosd(g.leading_edge_angle)
}

/// `convert_kinetic_energy_coefficient`.
fn convert_kinetic_energy_coefficient(d_phi: f64, gamma: f64, ma_rel_out: f64) -> f64 {
    let m2 = ma_rel_out * ma_rel_out;
    let expo = -gamma / (gamma - 1.0);
    let denom = 1.0 - pw(1.0 + (gamma - 1.0) / 2.0 * m2, expo);
    let numer = pw(1.0 - (gamma - 1.0) / 2.0 * m2 * (1.0 / (1.0 - d_phi) - 1.0), expo) - 1.0;
    numer / denom
}

// --- Kacker & Okapuu ---------------------------------------------------------

/// `loss_model_kacker_okapuu.compute_losses`: `(profile, incidence,
/// trailing, secondary, clearance, total)`.
fn kacker_okapuu(f: &LossFlow, g: &CascadeGeometry) -> (f64, f64, f64, f64, f64, f64) {
    let y_p = profile_loss(f, g);
    let y_s = secondary_loss_ko(f, g);
    let y_cl = tip_clearance_loss(f, g);
    let y_te = trailing_edge_loss(f, g);
    (y_p, 0.0, y_te, y_s, y_cl, y_p + y_te + y_s + y_cl)
}

// --- Moustapha ---------------------------------------------------------------

/// `loss_model_moustapha.compute_losses`.
fn moustapha(f: &LossFlow, g: &CascadeGeometry) -> Result<(f64, f64, f64, f64, f64, f64), TampinesError> {
    let y_p = profile_loss(f, g);
    let y_s = secondary_loss_ko(f, g);
    let y_cl = tip_clearance_loss(f, g);
    let y_te = trailing_edge_loss(f, g);
    let y_inc = match moustapha_incidence_loss(f, g) {
        Ok(y) => y,
        Err(e) => return Err(e),
    };
    let y_corr = match moustapha_secondary_correction(f, g) {
        Ok(y) => y,
        Err(e) => return Err(e),
    };
    let y_s = y_s * y_corr;
    Ok((y_p, y_inc, y_te, y_s, y_cl, y_p + y_te + y_inc + y_s + y_cl))
}

/// Moustapha's `get_incidence_loss`. The sign factor uses the cascade's
/// own type (correct here, unlike Benner's).
fn moustapha_incidence_loss(f: &LossFlow, g: &CascadeGeometry) -> Result<f64, TampinesError> {
    let sign_factor = match g.cascade_type {
        CascadeType::Rotor => 1.0,
        CascadeType::Stator => -1.0,
    };
    let theta_in = g.leading_edge_angle;
    let theta_out = g.gauging_angle;
    let chi = pw(g.leading_edge_diameter / g.pitch, -1.6)
        * pw(cosd(theta_in) / cosd(theta_out), -2.0)
        * sign_factor
        * (f.beta_in - theta_in);
    if chi.abs() > 800.0 {
        return Err(TampinesError::Unphysical(format!(
            "Moustapha incidence parameter out of range: chi = {chi} (upstream raises)"
        )));
    }
    let d_phi = if chi >= 0.0 {
        7.78e-06 * chi + 5.6e-08 * pw(chi, 2.0) + 4e-11 * pw(chi, 3.0) + 2.054e-19 * pw(chi, 6.0)
    } else {
        -5.1734e-06 * chi + 7.6902e-09 * pw(chi, 2.0)
    };
    Ok(convert_kinetic_energy_coefficient(d_phi, f.gamma_out, f.ma_rel_out))
}

/// Moustapha's `get_secondary_loss_correction_factor`.
fn moustapha_secondary_correction(f: &LossFlow, g: &CascadeGeometry) -> Result<f64, TampinesError> {
    let theta_in = g.leading_edge_angle;
    let theta_out = g.gauging_angle;
    let chi = (f.beta_in.abs() - theta_in.abs()) / (180.0 - (theta_in + theta_out))
        * pw(cosd(theta_in) / cosd(theta_out), -1.5)
        * pw(g.leading_edge_diameter / g.chord, -0.3);
    if !(-0.4 < chi && chi < 0.3) {
        return Err(TampinesError::Unphysical(format!(
            "Moustapha secondary incidence parameter out of range: chi = {chi} (upstream raises)"
        )));
    }
    if chi >= 0.0 {
        Ok((0.9 * chi).r_exp() + 13.0 * pw(chi, 2.0) + 400.0 * pw(chi, 4.0))
    } else {
        Ok((0.9 * chi).r_exp())
    }
}

// --- Benner ------------------------------------------------------------------

/// `loss_model_benner.compute_losses`. `sign_corrected` selects the fix of
/// upstream defect 1 (module doc).
fn benner(
    f: &LossFlow,
    g: &CascadeGeometry,
    options: &LossOptions,
    sign_corrected: bool,
) -> (f64, f64, f64, f64, f64, f64) {
    let beta_des = g.leading_edge_angle;
    let delta_height =
        options.inlet_displacement_thickness_height_ratio * pw(f.re_in / 300000.0, -1.0 / 7.0);
    let y_p = profile_loss(f, g);
    let y_te = trailing_edge_loss(f, g);
    let y_s = benner_secondary_loss(f, g, delta_height);
    let y_cl = tip_clearance_loss(f, g);
    let y_inc = benner_incidence_loss(f, g, beta_des, sign_corrected);
    let z_te = benner_penetration_depth(f, g, delta_height);
    let y_p = y_p * (1.0 - z_te);
    let y_te = y_te * (1.0 - z_te);
    let y_inc = y_inc * (1.0 - z_te);
    (y_p, y_inc, y_te, y_s, y_cl, y_p + y_te + y_inc + y_s + y_cl)
}

/// Benner's `get_secondary_loss`.
fn benner_secondary_loss(f: &LossFlow, g: &CascadeGeometry, delta_height: f64) -> f64 {
    let ar = g.height / g.chord;
    let cr = cosd(f.beta_in) / cosd(f.beta_out);
    let c_st = cosd(g.stagger_angle);
    if ar <= 2.0 {
        let denom = c_st.sqrt() * cr * pw(ar, 0.55) * pw(cosd(f.beta_out) / c_st, 0.55);
        (0.038 + 0.41 * (1.2 * delta_height).r_tanh()) / denom
    } else {
        let denom = c_st.sqrt() * cr * ar * pw(cosd(f.beta_out) / c_st, 0.55);
        (0.052 + 0.56 * (1.2 * delta_height).r_tanh()) / denom
    }
}

/// Benner's `get_incidence_loss`.
fn benner_incidence_loss(f: &LossFlow, g: &CascadeGeometry, beta_des: f64, sign_corrected: bool) -> f64 {
    let theta_out = arccosd(g.a_throat / g.a_out);
    // Upstream: always -1 (defect 1). Corrected: +1 for a rotor.
    let sign_factor = if sign_corrected && g.cascade_type == CascadeType::Rotor { 1.0 } else { -1.0 };
    let chi = pw(g.leading_edge_diameter / g.pitch, -0.05)
        * pw(g.leading_edge_wedge_angle, -0.2)
        * pw(cosd(g.leading_edge_angle) / cosd(theta_out), -1.4)
        * sign_factor
        * (f.beta_in - beta_des);
    let d_phip = incidence_profile_loss_increment(chi);
    convert_kinetic_energy_coefficient(d_phip, f.gamma_out, f.ma_rel_out)
}

/// Benner's `get_incidence_profile_loss_increment`, with upstream's defaults
/// `chi_extrapolation = 5` and `loss_limit = 0.5`.
fn incidence_profile_loss_increment(chi: f64) -> f64 {
    // `coeffs_1[::-1]`, the coefficient of chi^1 first.
    let c1 = [-6.149e-05, 0.001327, -0.0002506, -0.0001542, 9.017e-05, 1.106e-05, -5.318e-06, 3.711e-07];
    let func_1 = |x: f64| {
        let mut terms = [0.0; 8];
        for (i, a) in c1.iter().enumerate() {
            terms[i] = a * pw(x, (i + 1) as f64);
        }
        np_sum8(&terms)
    };
    // `coeffs_2[::-1]`.
    let c2 = [-0.000872, 0.0001358];
    let func_2 = |x: f64| 0.0 + c2[0] * pw(x, 1.0) + c2[1] * pw(x, 2.0);
    let loss_poly = if chi >= 0.0 { func_1(chi) } else { func_2(chi) };
    // The linear extrapolation beyond chi = 5, from the polynomial's value and
    // slope there. Upstream evaluates these with the integer 5, exactly.
    let x5 = 5.0_f64;
    let loss = {
        let mut terms = [0.0; 8];
        let mut p = 1.0;
        for (i, a) in c1.iter().enumerate() {
            p *= x5; // 5^(i+1), exact
            terms[i] = a * p;
        }
        np_sum8(&terms)
    };
    let slope = {
        let mut terms = [0.0; 8];
        let mut p = 1.0; // 5^(i), exact
        for (i, a) in c1.iter().enumerate() {
            let coeff = (i + 1) as f64 * a;
            terms[i] = coeff * p;
            p *= x5;
        }
        np_sum8(&terms)
    };
    let loss_extrap = loss + slope * (chi - x5);
    let increment = if chi > x5 { loss_extrap } else { loss_poly };
    smooth_minimum_logsumexp(increment, 0.5, 25.0)
}

/// `math.smooth_minimum(x1, x2, method='logsumexp', alpha)`:
/// `(log(sum(exp(a (x - shift)))) + a shift) / a` with `a = -alpha` and
/// `shift = min(x1, x2)`.
pub(crate) fn smooth_minimum_logsumexp(x1: f64, x2: f64, alpha: f64) -> f64 {
    let a = -alpha.abs();
    // shift = sign(a) * max(sign(a) * x) = -max(-x1, -x2).
    let shift = -((-x1).max(-x2));
    let e1 = (a * (x1 - shift)).r_exp();
    let e2 = (a * (x2 - shift)).r_exp();
    let log_sum = (0.0 + e1 + e2).r_ln();
    (log_sum + a * shift) / a
}

/// Benner's `get_penetration_depth`.
fn benner_penetration_depth(f: &LossFlow, g: &CascadeGeometry, delta_height: f64) -> f64 {
    let cr = cosd(f.beta_in) / cosd(f.beta_out);
    let bsx = g.axial_chord / g.pitch;
    let ar = g.height / g.chord;
    let ft = benner_f_t(bsx, f.beta_in, f.beta_out);
    let z_te = 0.1 * pw(ft, 0.79) / cr.sqrt() / pw(ar, 0.55) + 32.7 * (delta_height * delta_height);
    z_te.min(0.99)
}

/// Benner's `F_t`.
fn benner_f_t(bsx: f64, beta_in: f64, beta_out: f64) -> f64 {
    let a_m = arctand(0.5 * (tand(beta_in) + tand(beta_out)));
    let c = cosd(a_m);
    2.0 * 1.0 / bsx * (c * c) * (tand(beta_in).abs() + tand(beta_out).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `np.interp` and the logsumexp smooth minimum follow upstream's
    /// formulas (hand values).
    #[test]
    fn interp_and_smooth_minimum_follow_numpy() {
        let xp = [0.0, 0.2, 0.4];
        let fp = [0.0, 0.045, 0.15];
        assert_eq!(interp(-1.0, &xp, &fp), 0.0);
        assert_eq!(interp(0.4, &xp, &fp), 0.15);
        assert_eq!(interp(1.0, &xp, &fp), 0.15);
        let want = (0.15 - 0.045) / (0.4 - 0.2) * (0.3 - 0.2) + 0.045;
        assert_eq!(interp(0.3, &xp, &fp), want);
        // Far apart, the smooth minimum is the minimum; equal inputs give
        // x - ln(2)/alpha.
        assert!((smooth_minimum_logsumexp(0.1, 5.0, 25.0) - 0.1).abs() < 1e-12);
        let s = smooth_minimum_logsumexp(0.5, 0.5, 25.0);
        assert!((s - (0.5 - core::f64::consts::LN_2 / 25.0)).abs() < 1e-15, "{s}");
    }
}
