// SPDX-License-Identifier: AGPL-3.0-only
// PORTED (the property set and the generalized quality) from TurboFlow
// `turboflow/properties/fluid_properties.py` at cd4b28b, `Fluid.set_state`
// and `compute_properties_1phase` (MIT, (c) 2024 Anderson, Agromayor,
// Haglind, Nord; full notice in `super`'s module header). TurboFlow reads
// every property from CoolProp; here they come from
// `outram-park-fork-coolprop`.

//! The fluid-property layer (gh:#2046): TurboFlow's `Fluid.get_props` on
//! `outram-park-fork-coolprop`.
//!
//! TurboFlow asks CoolProp for a state by one of five input pairs, then reads
//! a fixed set of properties from it (`compute_properties_1phase`). This
//! module gives the same set from the same pairs:
//!
//! | Upstream input pair | Here | How |
//! |---|---|---|
//! | `PT_INPUTS` | [`TurboFluid::props_pt`] | the fork's `density_pt` |
//! | `PSmass_INPUTS` | [`TurboFluid::props_ps`] | the fork's `state_ps` |
//! | `HmassP_INPUTS` | [`TurboFluid::props_hp`] | the fork's `state_ph` |
//! | `DmassHmass_INPUTS` | [`TurboFluid::props_dh`] | the fork's `flash::state_hrho` |
//! | `HmassSmass_INPUTS` | [`TurboFluid::props_hs`] | **new here**: the fork has no `(h, s)` flash. A Newton iteration on the pressure along the isentrope, `h(p, s) = h`, with the exact `(dh/dp)_s = 1/rho`; each step is the fork's `state_ps` |
//!
//! Every property is then evaluated at the resulting `(T, rho)` from the
//! Helmholtz energy, as CoolProp does. The air equation of state agrees with
//! CoolProp 6.8.0 within 5e-16 relative at `(T, rho)` (gh:#2046 pre-check,
//! 2026-12-03).
//!
//! **Two-phase states are refused** ([`TampinesError::Unphysical`]): TurboFlow's
//! `compute_properties_2phase` is not ported. The references are single phase
//! (the steam case stays superheated, generalized quality 1.07 to 1.13).

#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use outram_park_fork_coolprop::flash::{density_pt, state_hrho, state_ph, state_ps, FlashError};
use outram_park_fork_coolprop::props::state_trho;
use outram_park_fork_coolprop::transport::{conductivity, viscosity};
use outram_park_fork_coolprop::vle::{saturation_at_temperature, saturation_temperature};
use outram_park_fork_coolprop::Fluid;

use crate::TampinesError;

/// A working fluid for the mean-line model: TurboFlow's `Fluid` object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurboFluid {
    /// The fork's fluid.
    pub fluid: Fluid,
}

/// Every property TurboFlow's `compute_properties_1phase` reads, in SI mass
/// units. Field names follow upstream's keys.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluidProperties {
    /// `T` \[K\].
    pub t: f64,
    /// `p` \[Pa\].
    pub p: f64,
    /// `rhomass` (`d`, `rho`) \[kg/m^3\].
    pub rhomass: f64,
    /// `umass` \[J/kg\].
    pub umass: f64,
    /// `hmass` \[J/kg\].
    pub hmass: f64,
    /// `smass` \[J/(kg K)\].
    pub smass: f64,
    /// `gibbsmass` \[J/kg\], `h - T s`.
    pub gibbsmass: f64,
    /// `cvmass` \[J/(kg K)\].
    pub cvmass: f64,
    /// `cpmass` \[J/(kg K)\].
    pub cpmass: f64,
    /// `gamma`, `cp / cv`.
    pub gamma: f64,
    /// `compressibility_factor` `Z = 1 + delta alpha^r_delta`.
    pub compressibility_factor: f64,
    /// `speed_sound` \[m/s\].
    pub speed_sound: f64,
    /// `isentropic_bulk_modulus`, `rho a^2` \[Pa\].
    pub isentropic_bulk_modulus: f64,
    /// `isentropic_compressibility`, `1 / (rho a^2)` \[1/Pa\].
    pub isentropic_compressibility: f64,
    /// `isothermal_bulk_modulus`, `1 / kappa_T` \[Pa\].
    pub isothermal_bulk_modulus: f64,
    /// `isothermal_compressibility` `kappa_T = 1 / (rho (dp/drho)_T)` \[1/Pa\].
    pub isothermal_compressibility: f64,
    /// `isobaric_expansion_coefficient` `(dp/dT)_rho / (rho (dp/drho)_T)` \[1/K\].
    pub isobaric_expansion_coefficient: f64,
    /// `viscosity` (`mu`) \[Pa s\]. NaN where the fork has no transport model.
    pub viscosity: f64,
    /// `conductivity` (`k`) \[W/(m K)\]. NaN where the fork has none.
    pub conductivity: f64,
    /// `Q`, TurboFlow's generalized quality: `(h - h_l(p)) / (h_v(p) - h_l(p))`
    /// below the critical pressure for a pure fluid, a pseudo-critical band
    /// above it, and NaN for a pseudo-pure fluid such as air (CoolProp's
    /// `fluid_param_string("pure") == "false"`).
    pub q: f64,
}

impl FluidProperties {
    /// The property under upstream's key or alias (`PROPERTY_ALIAS`). `None`
    /// for a key this set does not carry.
    pub fn get(&self, key: &str) -> Option<f64> {
        let v = match key {
            "T" => self.t,
            "p" | "P" => self.p,
            "rhomass" | "rho" | "d" => self.rhomass,
            "umass" | "u" => self.umass,
            "hmass" | "h" => self.hmass,
            "smass" | "s" => self.smass,
            "gibbsmass" => self.gibbsmass,
            "cvmass" | "cv" => self.cvmass,
            "cpmass" | "cp" => self.cpmass,
            "gamma" => self.gamma,
            "compressibility_factor" | "Z" => self.compressibility_factor,
            "speed_sound" | "a" => self.speed_sound,
            "isentropic_bulk_modulus" => self.isentropic_bulk_modulus,
            "isentropic_compressibility" => self.isentropic_compressibility,
            "isothermal_bulk_modulus" => self.isothermal_bulk_modulus,
            "isothermal_compressibility" => self.isothermal_compressibility,
            "isobaric_expansion_coefficient" => self.isobaric_expansion_coefficient,
            "viscosity" | "mu" => self.viscosity,
            "conductivity" | "k" => self.conductivity,
            "Q" => self.q,
            "quality_mass" | "quality_volume" => f64::NAN,
            _ => return None,
        };
        Some(v)
    }
}

/// The fork's flash error as this crate's.
fn flash_error(pair: &str, a: f64, b: f64, e: FlashError) -> TampinesError {
    TampinesError::Numerical(format!("meanline fluid: {pair} flash at ({a:e}, {b:e}) failed: {e:?}"))
}

impl TurboFluid {
    /// TurboFlow's `fluid_name` (`"air"`, `"water"`, ...), resolved to the
    /// fork's fluid. Only air and water are mapped so far: they are the
    /// fluids the references and the Kofskey validation use.
    ///
    /// # Errors
    ///
    /// [`TampinesError::InvalidInput`] for another name.
    pub fn from_name(name: &str) -> Result<Self, TampinesError> {
        let fluid = match name.to_ascii_lowercase().as_str() {
            "air" => Fluid::Air,
            "water" => Fluid::Water,
            other => {
                return Err(TampinesError::InvalidInput(format!(
                    "meanline fluid '{other}' is not mapped (air and water are)"
                )))
            }
        };
        Ok(Self { fluid })
    }

    /// Whether CoolProp treats the fluid as pure, so that the generalized
    /// quality is computed. Air is pseudo-pure (a mixture fitted as one
    /// fluid), so CoolProp reports it as not pure and TurboFlow's `Q` is NaN.
    fn is_pure(&self) -> bool {
        !matches!(self.fluid, Fluid::Air)
    }

    /// Every property at `(T, rho)`: `compute_properties_1phase`.
    ///
    /// # Errors
    ///
    /// [`TampinesError::Unphysical`] for a state inside the two-phase dome
    /// (not ported), and the saturation solve's failure for the quality.
    pub fn props_trho(&self, t: f64, rho: f64) -> Result<FluidProperties, TampinesError> {
        let eos = self.fluid.eos();
        let st = state_trho(self.fluid, t, rho);
        let r_mass = eos.gas_constant / eos.molar_mass;
        let delta = rho / eos.molar_mass / eos.rho_reducing;
        let tau = eos.t_reducing / t;
        let res = eos.residual_derivs(delta, tau);
        // CoolProp's first partials of p, mass basis.
        let dp_drho_t = r_mass * t * (1.0 + 2.0 * delta * res.ad + delta * delta * res.add);
        let dp_dt_rho = rho * r_mass * (1.0 + delta * res.ad - delta * tau * res.adt);
        let isothermal_compressibility = 1.0 / (rho * dp_drho_t);
        let isobaric_expansion_coefficient = dp_dt_rho / (rho * dp_drho_t);
        let compressibility_factor = 1.0 + delta * res.ad;
        let gamma = st.cp / st.cv;
        let isentropic_bulk_modulus = rho * st.speed_of_sound * st.speed_of_sound;
        let q = match self.generalized_quality(st.pressure, st.enthalpy) {
            Ok(q) => q,
            Err(e) => return Err(e),
        };
        Ok(FluidProperties {
            t,
            p: st.pressure,
            rhomass: rho,
            umass: st.internal_energy,
            hmass: st.enthalpy,
            smass: st.entropy,
            gibbsmass: st.enthalpy - t * st.entropy,
            cvmass: st.cv,
            cpmass: st.cp,
            gamma,
            compressibility_factor,
            speed_sound: st.speed_of_sound,
            isentropic_bulk_modulus,
            isentropic_compressibility: 1.0 / isentropic_bulk_modulus,
            isothermal_bulk_modulus: 1.0 / isothermal_compressibility,
            isothermal_compressibility,
            isobaric_expansion_coefficient,
            viscosity: viscosity(self.fluid, t, rho).unwrap_or(f64::NAN),
            conductivity: conductivity(self.fluid, t, rho).unwrap_or(f64::NAN),
            q,
        })
    }

    /// TurboFlow's generalized quality at `(p, h)`. Below the critical
    /// pressure: `(h - h_l) / (h_v - h_l)` at the saturation state at `p`,
    /// and a two-phase state (`0 < Q < 1`) is refused. At or above it: the
    /// pseudo-critical band `(h - 0.95 h_c) / (1.05 h_c - 0.95 h_c)`, with
    /// `h_c` the enthalpy at the critical density and `p`.
    fn generalized_quality(&self, p: f64, h: f64) -> Result<f64, TampinesError> {
        if !self.is_pure() {
            return Ok(f64::NAN);
        }
        let eos = self.fluid.eos();
        if p < eos.p_critical {
            let t_sat = match saturation_temperature(self.fluid, p) {
                Some(t) => t,
                None => {
                    return Err(TampinesError::Numerical(format!(
                        "meanline fluid: no saturation temperature at {p:e} Pa"
                    )))
                }
            };
            let sat = match saturation_at_temperature(self.fluid, t_sat) {
                Some(s) => s,
                None => {
                    return Err(TampinesError::Numerical(format!(
                        "meanline fluid: no saturation state at {t_sat} K"
                    )))
                }
            };
            let h_liq = state_trho(self.fluid, t_sat, sat.rho_liquid).enthalpy;
            let h_vap = state_trho(self.fluid, t_sat, sat.rho_vapour).enthalpy;
            let q = (h - h_liq) / (h_vap - h_liq);
            if q > 0.0 && q < 1.0 {
                return Err(TampinesError::Unphysical(format!(
                    "meanline fluid: state at p = {p:e} Pa, h = {h:e} J/kg is two-phase (Q = {q}); \
                     TurboFlow's two-phase properties are not ported"
                )));
            }
            Ok(q)
        } else {
            let h_c = match state_ph_at_density(self.fluid, eos.rho_critical, p) {
                Ok(h) => h,
                Err(e) => return Err(e),
            };
            Ok((h - 0.95 * h_c) / (1.05 * h_c - 0.95 * h_c))
        }
    }

    /// `PT_INPUTS`: the fork's `density_pt` for a start, then polished.
    ///
    /// # Errors
    ///
    /// The fork's flash failure, [`Self::polish`]'s, or [`Self::props_trho`]'s.
    pub fn props_pt(&self, p: f64, t: f64) -> Result<FluidProperties, TampinesError> {
        let rho = match density_pt(self.fluid, t, p) {
            Ok(rho) => rho,
            Err(e) => return Err(flash_error("PT", p, t, e)),
        };
        match self.polish(Target::PressureTemperature { p, t }, t, rho) {
            Ok((t, rho)) => self.props_trho(t, rho),
            Err(e) => Err(e),
        }
    }

    /// `PSmass_INPUTS`: the fork's `state_ps` for a start, then polished.
    ///
    /// # Errors
    ///
    /// The fork's flash failure, [`Self::polish`]'s, or [`Self::props_trho`]'s.
    pub fn props_ps(&self, p: f64, s: f64) -> Result<FluidProperties, TampinesError> {
        let st = match state_ps(self.fluid, p, s) {
            Ok(st) => st,
            Err(e) => return Err(flash_error("PS", p, s, e)),
        };
        match self.polish(Target::PressureEntropy { p, s }, st.temperature, st.density) {
            Ok((t, rho)) => self.props_trho(t, rho),
            Err(e) => Err(e),
        }
    }

    /// `HmassP_INPUTS`: the fork's `state_ph` for a start, then polished.
    ///
    /// # Errors
    ///
    /// The fork's flash failure, [`Self::polish`]'s, or [`Self::props_trho`]'s.
    pub fn props_hp(&self, h: f64, p: f64) -> Result<FluidProperties, TampinesError> {
        let st = match state_ph(self.fluid, p, h) {
            Ok(st) => st,
            Err(e) => return Err(flash_error("HP", h, p, e)),
        };
        match self.polish(Target::EnthalpyPressure { h, p }, st.temperature, st.density) {
            Ok((t, rho)) => self.props_trho(t, rho),
            Err(e) => Err(e),
        }
    }

    /// `DmassHmass_INPUTS`: the fork's `state_hrho` for a start, then
    /// polished.
    ///
    /// # Errors
    ///
    /// The fork's flash failure, [`Self::polish`]'s, or [`Self::props_trho`]'s.
    pub fn props_dh(&self, rho: f64, h: f64) -> Result<FluidProperties, TampinesError> {
        let st = match state_hrho(self.fluid, rho, h) {
            Ok(st) => st,
            Err(e) => return Err(flash_error("DH", rho, h, e)),
        };
        match self.polish(Target::DensityEnthalpy { rho, h }, st.temperature, st.density) {
            Ok((t, rho)) => self.props_trho(t, rho),
            Err(e) => Err(e),
        }
    }

    /// `HmassSmass_INPUTS`, new here (the fork has no `(h, s)` flash).
    ///
    /// The start is a Newton iteration on the pressure along the isentrope
    /// `s`: find `p` with `h(p, s) = h`, using the identity
    /// `(dh/dp)_s = 1/rho`, so the step is `dp = -(h(p, s) - h) rho`. Each
    /// evaluation is the fork's `state_ps`. The first pressure is the first of
    /// 1 bar, 10 bar, 100 bar and 0.1 bar where `state_ps` returns a
    /// single-phase state (at 1 bar, a superheated steam entropy can fall
    /// inside the dome, which the fork refuses). A step that would drop `p`
    /// below a tenth of its value is cut to that. The pass stops at
    /// `|dp| <= 1e-10 p`, because the fork's `state_ps` converges its
    /// temperature only to `1e-11 T` (`flash.rs`, `solve_pt_outer`), so a
    /// tighter stop would chase that noise. [`Self::polish`] then converges
    /// `(T, rho)` to round-off.
    ///
    /// # Errors
    ///
    /// [`TampinesError::Numerical`] if no start pressure works or the start
    /// pass does not converge; [`Self::polish`]'s and [`Self::props_trho`]'s.
    pub fn props_hs(&self, h: f64, s: f64) -> Result<FluidProperties, TampinesError> {
        if !(h.is_finite() && s.is_finite()) {
            return Err(TampinesError::InvalidInput(format!(
                "meanline fluid: HS flash needs finite inputs, got ({h}, {s})"
            )));
        }
        let mut p = f64::NAN;
        for p0 in [1.0e5, 1.0e6, 1.0e7, 1.0e4] {
            if state_ps(self.fluid, p0, s).is_ok() {
                p = p0;
                break;
            }
        }
        if p.is_nan() {
            return Err(TampinesError::Numerical(format!(
                "meanline fluid: HS flash at h = {h:e} J/kg, s = {s:e} J/(kg K): no start pressure \
                 gives a single-phase state"
            )));
        }
        let mut start = None;
        let mut st = match state_ps(self.fluid, p, s) {
            Ok(st) => st,
            Err(e) => return Err(flash_error("PS (inside HS)", p, s, e)),
        };
        for _ in 0..100 {
            let dp = -(st.enthalpy - h) * st.density;
            let mut p_new = if p + dp > 0.1 * p { p + dp } else { 0.1 * p };
            if (p_new - p).abs() <= 1e-10 * p {
                start = Some((st.temperature, st.density));
                break;
            }
            // A step that lands in the two-phase dome (or anywhere the PS
            // flash refuses) is halved towards the last good pressure.
            let mut next = None;
            for _ in 0..40 {
                match state_ps(self.fluid, p_new, s) {
                    Ok(x) => {
                        next = Some(x);
                        break;
                    }
                    Err(_) => p_new = 0.5 * (p + p_new),
                }
            }
            st = match next {
                Some(x) => x,
                None => {
                    return Err(TampinesError::Numerical(format!(
                        "meanline fluid: HS flash at h = {h:e} J/kg, s = {s:e} J/(kg K): no single-phase \
                         step from p = {p:e} Pa"
                    )))
                }
            };
            p = p_new;
        }
        let (t, rho) = match start {
            Some(x) => x,
            None => {
                return Err(TampinesError::Numerical(format!(
                    "meanline fluid: HS flash at h = {h:e} J/kg, s = {s:e} J/(kg K): \
                     the isentrope pass did not converge in 100 steps"
                )))
            }
        };
        match self.polish(Target::EnthalpyEntropy { h, s }, t, rho) {
            Ok((t, rho)) => self.props_trho(t, rho),
            Err(e) => Err(e),
        }
    }

    /// Newton in the Helmholtz variables `(T, rho)` from a start close to the
    /// answer, to round-off. Every input pair is a pair of equations in
    /// `(T, rho)` (one equation when one of the pair is `T` or `rho` itself),
    /// with the analytic partials
    ///
    /// ```text
    /// (dp/dT)_rho, (dp/drho)_T                    from the residual Helmholtz energy
    /// (dh/dT)_rho = c_v + (dp/dT)_rho / rho
    /// (dh/drho)_T = ((dp/drho)_T - T (dp/dT)_rho / rho) / rho
    /// (ds/dT)_rho = c_v / T
    /// (ds/drho)_T = -(dp/dT)_rho / rho^2
    /// ```
    ///
    /// It keeps the iterate with the smallest scaled residual and stops when
    /// the steps fall to 4 ulp, or after 30 steps. CoolProp works in the
    /// same variables, which is why this layer can agree with it to
    /// round-off.
    ///
    /// # Errors
    ///
    /// [`TampinesError::Numerical`] if the best scaled residual stays above
    /// `1e-12`.
    fn polish(&self, target: Target, t0: f64, rho0: f64) -> Result<(f64, f64), TampinesError> {
        let eos = self.fluid.eos();
        let r_mass = eos.gas_constant / eos.molar_mass;
        let (mut t, mut rho) = (t0, rho0);
        let mut best = (t, rho, f64::INFINITY);
        for _ in 0..31 {
            let st = state_trho(self.fluid, t, rho);
            let delta = rho / eos.molar_mass / eos.rho_reducing;
            let tau = eos.t_reducing / t;
            let res = eos.residual_derivs(delta, tau);
            let dp_drho = r_mass * t * (1.0 + 2.0 * delta * res.ad + delta * delta * res.add);
            let dp_dt = rho * r_mass * (1.0 + delta * res.ad - delta * tau * res.adt);
            let dh = (st.cv + dp_dt / rho, (dp_drho - t * dp_dt / rho) / rho);
            let ds = (st.cv / t, -dp_dt / (rho * rho));
            let dp = (dp_dt, dp_drho);
            // Residuals (absolute) and their scales, and the Newton step.
            let scaled = |f: f64, x: f64| (f / x.abs().max(1.0)).abs();
            let (resid, dt, drho) = match target {
                Target::EnthalpyEntropy { h, s } => {
                    let (f1, f2) = (st.enthalpy - h, st.entropy - s);
                    let (dt, drho) = solve2(dh, ds, f1, f2);
                    (scaled(f1, h) + scaled(f2, s), dt, drho)
                }
                Target::PressureEntropy { p, s } => {
                    let (f1, f2) = (st.pressure - p, st.entropy - s);
                    let (dt, drho) = solve2(dp, ds, f1, f2);
                    (scaled(f1, p) + scaled(f2, s), dt, drho)
                }
                Target::EnthalpyPressure { h, p } => {
                    let (f1, f2) = (st.enthalpy - h, st.pressure - p);
                    let (dt, drho) = solve2(dh, dp, f1, f2);
                    (scaled(f1, h) + scaled(f2, p), dt, drho)
                }
                Target::PressureTemperature { p, t: t_fixed } => {
                    let f = st.pressure - p;
                    (scaled(f, p) + scaled(t - t_fixed, t_fixed), t_fixed - t, -f / dp_drho)
                }
                Target::DensityEnthalpy { rho: rho_fixed, h } => {
                    let f = st.enthalpy - h;
                    (scaled(f, h) + scaled(rho - rho_fixed, rho_fixed), -f / dh.0, rho_fixed - rho)
                }
            };
            if resid < best.2 {
                best = (t, rho, resid);
            }
            let small = dt.abs() <= 4.0 * f64::EPSILON * t && drho.abs() <= 4.0 * f64::EPSILON * rho;
            if small || !(dt.is_finite() && drho.is_finite()) || !(t + dt > 0.0 && rho + drho > 0.0) {
                break;
            }
            t += dt;
            rho += drho;
        }
        if best.2 > 1e-12 {
            return Err(TampinesError::Numerical(format!(
                "meanline fluid: {target:?} polish left a scaled residual {:e}",
                best.2
            )));
        }
        Ok((best.0, best.1))
    }
}

/// An input pair, as the equations [`TurboFluid::polish`] solves.
#[derive(Debug, Clone, Copy)]
enum Target {
    /// `HmassSmass_INPUTS`.
    EnthalpyEntropy { h: f64, s: f64 },
    /// `PSmass_INPUTS`.
    PressureEntropy { p: f64, s: f64 },
    /// `HmassP_INPUTS`.
    EnthalpyPressure { h: f64, p: f64 },
    /// `PT_INPUTS`.
    PressureTemperature { p: f64, t: f64 },
    /// `DmassHmass_INPUTS`.
    DensityEnthalpy { rho: f64, h: f64 },
}

/// The Newton step `(dT, drho)` for two equations with gradients `g1`, `g2`
/// (each `(d/dT, d/drho)`) and residuals `f1`, `f2`, by Cramer's rule. NaN
/// for a singular system, which ends the polish.
fn solve2(g1: (f64, f64), g2: (f64, f64), f1: f64, f2: f64) -> (f64, f64) {
    let det = g1.0 * g2.1 - g1.1 * g2.0;
    if det == 0.0 {
        return (f64::NAN, f64::NAN);
    }
    (-(f1 * g2.1 - g1.1 * f2) / det, -(g1.0 * f2 - g2.0 * f1) / det)
}

/// The enthalpy of `fluid` at mass density `rho` and pressure `p`
/// (CoolProp's `DmassP_INPUTS`, used only for the supercritical quality):
/// a Newton iteration on the temperature, `p(T, rho) = p`, with the
/// analytic `(dp/dT)_rho`.
fn state_ph_at_density(fluid: Fluid, rho: f64, p: f64) -> Result<f64, TampinesError> {
    let eos = fluid.eos();
    let r_mass = eos.gas_constant / eos.molar_mass;
    let delta = rho / eos.molar_mass / eos.rho_reducing;
    let mut t = eos.t_critical;
    for _ in 0..100 {
        let tau = eos.t_reducing / t;
        let res = eos.residual_derivs(delta, tau);
        let p_t = rho * r_mass * t * (1.0 + delta * res.ad);
        let dp_dt = rho * r_mass * (1.0 + delta * res.ad - delta * tau * res.adt);
        let dt = -(p_t - p) / dp_dt;
        t += dt;
        if dt.abs() <= 4.0 * f64::EPSILON * t {
            return Ok(state_trho(fluid, t, rho).enthalpy);
        }
    }
    Err(TampinesError::Numerical(format!(
        "meanline fluid: no temperature at rho = {rho}, p = {p:e} Pa in 100 steps"
    )))
}

#[cfg(test)]
#[path = "fluid_tests.rs"]
mod tests;
