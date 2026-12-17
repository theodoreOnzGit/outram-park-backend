// SPDX-License-Identifier: AGPL-3.0-only
// PORTED from TurboFlow `turboflow/axial_turbine/flow_model.py`
// (`evaluate_axial_turbine`, `evaluate_cascade`, `compute_stage_performance`,
// `compute_overall_performance`) and `performance_analysis.py`
// (`CascadesNonlinearSystemProblem.update_boundary_conditions`,
// `scale_values`) at cd4b28b (MIT, (c) 2024 Anderson, Agromayor, Haglind,
// Nord; full notice in `super`'s module header).

//! The whole turbine (gh:#2050): boundary conditions and reference values,
//! the scaled unknowns, the residual system, stage and overall performance,
//! and a Newton solve.
//!
//! # The solver is not upstream's
//!
//! TurboFlow solves the residual system with SciPy's `root` (MINPACK's
//! `hybr` by default), from an initial guess built by a randomised
//! Latin-hypercube heuristic. Neither is reproduced: the workspace has no
//! `hybrd` port, and a random start cannot be compared. [`MeanlineProblem::solve`]
//! is a Newton iteration with a forward-difference Jacobian (PETIR's
//! [`fdjacobian`], a GSL port) and a backtracking line search on the
//! residual norm. Gate G4 (`verification_and_validation/turboflow_meanline/PLAN.md`)
//! compares where it converges with TurboFlow's root, starting from a point
//! 3 % off that root. The root does not depend on the solver; the path does.

#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use petir::linalg::{lu_decomp, lu_solve, Matrix};
use petir::mathf::RealMath;
use petir::multiroots::{fdjacobian, GSL_SQRT_DBL_EPSILON};

use super::cascade::{
    evaluate_cascade_inlet, evaluate_cascade_interspace, evaluate_cascade_outlet, BlockageModel, OutletPlane, Plane,
};
use super::choking::{evaluate_choking, ChokingCriterion, ChokingUnknowns, CriticalState};
use super::deviation::DeviationModel;
use super::fluid::TurboFluid;
use super::geometry::TurbineGeometry;
use super::losses::{LossOptions, Losses};
use crate::TampinesError;

/// Every model option: TurboFlow's `simulation_options` minus the solver.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelOptions {
    /// Loss model and coefficient.
    pub loss: LossOptions,
    /// Subsonic deviation model.
    pub deviation: DeviationModel,
    /// Choking criterion.
    pub choking: ChokingCriterion,
    /// Blockage model.
    pub blockage: BlockageModel,
    /// `rel_step_fd`, the relative step of the critical-mass-flow Jacobian.
    pub rel_step_fd: f64,
}

/// An operating point: TurboFlow's `operation_point`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OperatingPoint {
    /// Working fluid.
    pub fluid: TurboFluid,
    /// Inlet stagnation pressure \[Pa\].
    pub p0_in: f64,
    /// Inlet stagnation temperature \[K\].
    pub t0_in: f64,
    /// Exit static pressure \[Pa\].
    pub p_out: f64,
    /// Inlet absolute flow angle \[deg\].
    pub alpha_in: f64,
    /// Angular speed \[rad/s\].
    pub omega: f64,
}

/// The reference values that scale the unknowns and residuals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReferenceValues {
    /// `s_isenthalpic - s_in` \[J/(kg K)\].
    pub s_range: f64,
    /// `s_in` \[J/(kg K)\].
    pub s_min: f64,
    /// Spouting velocity `sqrt(2 (h0_in - h_out_s))` \[m/s\].
    pub v0: f64,
    /// Isentropic exit enthalpy \[J/kg\].
    pub h_out_s: f64,
    /// Isentropic exit density \[kg/m^3\].
    pub d_out_s: f64,
    /// `A_out(last) v0 d_out_s` \[kg/s\].
    pub mass_flow_ref: f64,
    /// 180 deg.
    pub angle_range: f64,
    /// -90 deg.
    pub angle_min: f64,
}

impl ReferenceValues {
    /// The value under upstream's key.
    pub fn get(&self, key: &str) -> Option<f64> {
        let v = match key {
            "s_range" => self.s_range,
            "s_min" => self.s_min,
            "v0" => self.v0,
            "h_out_s" => self.h_out_s,
            "d_out_s" => self.d_out_s,
            "mass_flow_ref" => self.mass_flow_ref,
            "angle_range" => self.angle_range,
            "angle_min" => self.angle_min,
            _ => return None,
        };
        Some(v)
    }
}

/// One row of upstream's `cascade` table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CascadeResult {
    /// The exit losses.
    pub losses: Losses,
    /// The choking criterion's critical state.
    pub critical: CriticalState,
    /// `dh_s`: exit enthalpy minus the isentropic one at the exit pressure.
    pub dh_s: f64,
    /// `incidence`: inlet relative angle minus the leading-edge angle \[deg\].
    pub incidence: f64,
}

impl CascadeResult {
    /// The column named `key`.
    pub fn get(&self, key: &str) -> Option<f64> {
        match key {
            "dh_s" => Some(self.dh_s),
            "incidence" => Some(self.incidence),
            _ => match self.losses.get(key) {
                Some(v) => Some(v),
                None => self.critical.get(key),
            },
        }
    }
}

/// Overall performance: upstream's `overall` table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverallPerformance {
    /// Values in upstream's key order ([`OVERALL_KEYS`]).
    pub values: [f64; 22],
}

/// The keys of [`OverallPerformance`], in upstream's order.
pub const OVERALL_KEYS: [&str; 22] = [
    "PR_tt",
    "PR_ts",
    "mass_flow_rate",
    "efficiency_tt",
    "efficiency_ts",
    "efficiency_ts_drop_kinetic",
    "efficiency_ts_drop_losses",
    "power",
    "torque",
    "angular_speed",
    "exit_flow_angle",
    "exit_velocity",
    "spouting_velocity",
    "last_blade_velocity",
    "blade_jet_ratio",
    "h0_in",
    "h0_out",
    "h_out_s",
    "specific_speed",
    "blade_jet_ratio_hub",
    "blade_jet_ratio_mean",
    "blade_jet_ratio_tip",
];

impl OverallPerformance {
    /// The value under upstream's key.
    pub fn get(&self, key: &str) -> Option<f64> {
        match OVERALL_KEYS.iter().position(|k| *k == key) {
            Some(i) => Some(self.values[i]),
            None => None,
        }
    }
}

/// The result of one evaluation of the residual system.
#[derive(Debug, Clone, PartialEq)]
pub struct TurbineEvaluation {
    /// Planes in upstream's order: inlet, exit of cascade 1, inlet, exit of
    /// cascade 2, ...
    pub planes: Vec<Plane>,
    /// One row per cascade.
    pub cascades: Vec<CascadeResult>,
    /// Named residuals, in upstream's order.
    pub residuals: Vec<(String, f64)>,
    /// Stage reactions.
    pub stage_reaction: Vec<f64>,
    /// Overall performance.
    pub overall: OverallPerformance,
}

impl TurbineEvaluation {
    /// The residual values, in order.
    pub fn residual_vector(&self) -> Vec<f64> {
        self.residuals.iter().map(|(_, v)| *v).collect()
    }
}

/// A converged (or abandoned) solve.
#[derive(Debug, Clone, PartialEq)]
pub struct MeanlineSolution {
    /// The scaled unknowns at the end.
    pub x: Vec<f64>,
    /// The evaluation there.
    pub evaluation: TurbineEvaluation,
    /// Newton iterations taken.
    pub iterations: usize,
    /// Largest absolute residual at the end.
    pub max_residual: f64,
    /// Whether `max_residual <= tolerance`.
    pub converged: bool,
}

/// A turbine at an operating point under a set of model options: TurboFlow's
/// `CascadesNonlinearSystemProblem`.
#[derive(Debug, Clone, PartialEq)]
pub struct MeanlineProblem {
    /// Geometry.
    pub geometry: TurbineGeometry,
    /// Operating point.
    pub operating_point: OperatingPoint,
    /// Model options.
    pub options: ModelOptions,
    /// Inlet stagnation enthalpy from `(p0_in, T0_in)` \[J/kg\].
    pub h0_in: f64,
    /// Inlet entropy from `(p0_in, T0_in)` \[J/(kg K)\].
    pub s_in: f64,
    /// Reference values.
    pub reference: ReferenceValues,
}

impl MeanlineProblem {
    /// `update_boundary_conditions`: the inlet state and reference values.
    ///
    /// # Errors
    ///
    /// A failed flash, or a geometry with no cascades.
    pub fn new(
        geometry: TurbineGeometry,
        operating_point: OperatingPoint,
        options: ModelOptions,
    ) -> Result<Self, TampinesError> {
        let fluid = operating_point.fluid;
        let state_in = match fluid.props_pt(operating_point.p0_in, operating_point.t0_in) {
            Ok(p) => p,
            Err(e) => return Err(e),
        };
        let h0_in = state_in.hmass;
        let s_in = state_in.smass;
        let out_s = match fluid.props_ps(operating_point.p_out, s_in) {
            Ok(p) => p,
            Err(e) => return Err(e),
        };
        let out_h = match fluid.props_hp(h0_in, operating_point.p_out) {
            Ok(p) => p,
            Err(e) => return Err(e),
        };
        let a_out_last = match geometry.cascades.last() {
            Some(c) => c.a_out,
            None => return Err(TampinesError::InvalidInput("meanline: no cascades".into())),
        };
        let v0 = (2.0 * (h0_in - out_s.hmass)).sqrt();
        let reference = ReferenceValues {
            s_range: out_h.smass - s_in,
            s_min: s_in,
            v0,
            h_out_s: out_s.hmass,
            d_out_s: out_s.rhomass,
            mass_flow_ref: a_out_last * v0 * out_s.rhomass,
            angle_range: 180.0,
            angle_min: -90.0,
        };
        Ok(Self { geometry, operating_point, options, h0_in, s_in, reference })
    }

    /// The scaled unknowns' names, in the order [`Self::evaluate`] takes
    /// them: per cascade `w_out`, `s_out`, `beta_out` and the choking
    /// criterion's unknowns, suffixed `_1`, `_2`, ..., then `v_in`
    /// (upstream's initial-guess order).
    pub fn variable_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for i in 0..self.geometry.number_of_cascades() {
            for base in ["w_out", "s_out", "beta_out"].iter().chain(self.options.choking.unknowns().iter()) {
                names.push(format!("{base}_{}", i + 1));
            }
        }
        names.push("v_in".into());
        names
    }

    /// `scale_values(to_normalized=False)` for one unknown: velocities
    /// (`v...`, `w...`) times `v0`, entropies (`s...`) over the entropy range,
    /// angles (`b...`) over 180 deg from -90.
    pub fn unscale(&self, name: &str, x: f64) -> f64 {
        let r = &self.reference;
        if name.starts_with('v') || name.starts_with('w') {
            x * r.v0
        } else if name.starts_with('s') {
            x * r.s_range + r.s_min
        } else if name.starts_with('b') {
            x * r.angle_range + r.angle_min
        } else {
            x
        }
    }

    /// `scale_values(to_normalized=True)`, the inverse of [`Self::unscale`].
    pub fn scale(&self, name: &str, value: f64) -> f64 {
        let r = &self.reference;
        if name.starts_with('v') || name.starts_with('w') {
            value / r.v0
        } else if name.starts_with('s') {
            (value - r.s_min) / r.s_range
        } else if name.starts_with('b') {
            (value - r.angle_min) / r.angle_range
        } else {
            value
        }
    }

    /// `evaluate_axial_turbine` at the scaled unknowns `x`
    /// ([`Self::variable_names`] order).
    ///
    /// # Errors
    ///
    /// A wrong length, a failed flash, or a loss model that refuses.
    pub fn evaluate(&self, x: &[f64]) -> Result<TurbineEvaluation, TampinesError> {
        let n_cascades = self.geometry.number_of_cascades();
        let per = 3 + self.options.choking.unknowns().len();
        if x.len() != n_cascades * per + 1 {
            return Err(TampinesError::InvalidInput(format!(
                "meanline: {} unknowns given, {} expected",
                x.len(),
                n_cascades * per + 1
            )));
        }
        let r = &self.reference;
        let fluid = &self.operating_point.fluid;
        let mut h0_in = self.h0_in;
        let mut s_in = self.s_in;
        let mut alpha_in = self.operating_point.alpha_in;
        let mut v_in = x[x.len() - 1] * r.v0;
        let mut planes = Vec::with_capacity(2 * n_cascades);
        let mut cascades = Vec::with_capacity(n_cascades);
        let mut residuals: Vec<(String, f64)> = Vec::new();
        for (i, geometry) in self.geometry.cascades.iter().enumerate() {
            let angular_speed = self.operating_point.omega * (i % 2) as f64;
            let xi = &x[i * per..(i + 1) * per];
            let w_out = xi[0] * r.v0;
            let s_out = xi[1] * r.s_range + r.s_min;
            let beta_out = xi[2] * r.angle_range + r.angle_min;
            let unknowns = match self.options.choking {
                ChokingCriterion::CriticalMassFlowRate => {
                    ChokingUnknowns { v_crit_in: xi[3], w_crit_throat: xi[4], s_crit_throat: xi[5] }
                }
                ChokingCriterion::CriticalMachNumber => {
                    ChokingUnknowns { v_crit_in: f64::NAN, w_crit_throat: xi[3], s_crit_throat: xi[4] }
                }
                ChokingCriterion::CriticalIsentropicThroat => {
                    ChokingUnknowns { v_crit_in: f64::NAN, w_crit_throat: xi[3], s_crit_throat: f64::NAN }
                }
            };
            // `evaluate_cascade`.
            let inlet = match evaluate_cascade_inlet(h0_in, s_in, v_in, alpha_in, fluid, geometry, angular_speed) {
                Ok(p) => p,
                Err(e) => return Err(e),
            };
            let exit = match evaluate_cascade_outlet(
                OutletPlane::Exit,
                w_out,
                beta_out,
                s_out,
                inlet.rothalpy,
                fluid,
                geometry,
                &inlet,
                angular_speed,
                self.options.blockage,
                &self.options.loss,
            ) {
                Ok(p) => p,
                Err(e) => return Err(e),
            };
            let props_is = match fluid.props_ps(exit.static_state.p, inlet.static_state.smass) {
                Ok(p) => p,
                Err(e) => return Err(e),
            };
            let dh_is = exit.static_state.hmass - props_is.hmass;
            let (critical_residuals, critical) = match evaluate_choking(
                &unknowns,
                &inlet,
                &exit,
                fluid,
                geometry,
                angular_speed,
                &self.options,
                r,
            ) {
                Ok(c) => c,
                Err(e) => return Err(e),
            };
            let losses = match exit.losses {
                Some(l) => l,
                None => return Err(TampinesError::Numerical("meanline: exit plane without losses".into())),
            };
            let suffix = i + 1;
            residuals.push((format!("loss_error_exit_{suffix}"), losses.error));
            residuals.push((
                format!("mass_error_exit_{suffix}"),
                (inlet.mass_flow - exit.mass_flow) / r.mass_flow_ref,
            ));
            for (name, value) in self.options.choking.residual_names().iter().zip(critical_residuals.iter()) {
                residuals.push((format!("{name}_{suffix}"), *value));
            }
            cascades.push(CascadeResult {
                losses,
                critical,
                dh_s: dh_is,
                incidence: inlet.velocity.beta - geometry.leading_edge_angle,
            });
            planes.push(inlet);
            planes.push(exit);
            if i + 1 != n_cascades {
                let next = &self.geometry.cascades[i + 1];
                let gap = match evaluate_cascade_interspace(
                    exit.stagnation.hmass,
                    exit.velocity.v_m,
                    exit.velocity.v_t,
                    exit.static_state.rhomass,
                    geometry.radius_mean_out,
                    geometry.a_out,
                    exit.blockage.unwrap_or(0.0),
                    next.radius_mean_in,
                    next.a_in,
                    fluid,
                ) {
                    Ok(g) => g,
                    Err(e) => return Err(e),
                };
                h0_in = gap.h0;
                s_in = gap.s;
                alpha_in = gap.alpha;
                v_in = gap.v;
            }
        }
        let p_calc = planes[planes.len() - 1].static_state.p;
        residuals.push(("p_out".into(), (p_calc - self.operating_point.p_out) / self.operating_point.p0_in));
        let stage_reaction = self.stage_reaction(&planes);
        let overall = self.overall_performance(&planes);
        Ok(TurbineEvaluation { planes, cascades, residuals, stage_reaction, overall })
    }

    /// `compute_stage_performance`: `R = (h_1 - h_3) / (h_0 - h_3)` over
    /// each stage's four planes.
    fn stage_reaction(&self, planes: &[Plane]) -> Vec<f64> {
        let h = |k: usize| planes[k].static_state.hmass;
        (0..self.geometry.number_of_stages)
            .map(|i| (h(i * 4 + 1) - h(i * 4 + 3)) / (h(i * 4) - h(i * 4 + 3)))
            .collect()
    }

    /// `compute_overall_performance`, including upstream's
    /// `efficiency_ts_drop_losses = 1 - efficiency_ts - drop_kinetic`, which
    /// subtracts a percentage from a fraction (ported as it is; gh:#2050).
    fn overall_performance(&self, planes: &[Plane]) -> OverallPerformance {
        let angular_speed = self.operating_point.omega;
        let r = &self.reference;
        let first = &planes[0];
        let last = &planes[planes.len() - 1];
        let v_out = last.velocity.v;
        let u_out = last.velocity.blade_speed;
        let mass_flow = last.mass_flow;
        let exit_flow_angle = last.velocity.alpha;
        let pr_tt = first.stagnation.p / last.stagnation.p;
        let pr_ts = first.stagnation.p / last.static_state.p;
        let h0_in = first.stagnation.hmass;
        let h0_out = last.stagnation.hmass;
        let efficiency_tt = (h0_in - h0_out) / (h0_in - r.h_out_s - 0.5 * (v_out * v_out)) * 100.0;
        let efficiency_ts = (h0_in - h0_out) / (h0_in - r.h_out_s) * 100.0;
        let drop_kinetic = 0.5 * (v_out * v_out) / (h0_in - r.h_out_s);
        let drop_losses = 1.0 - efficiency_ts - drop_kinetic;
        let power = mass_flow * (h0_in - h0_out);
        let torque = power / angular_speed;
        let specific_speed =
            angular_speed * (mass_flow / r.d_out_s).r_powf(0.5) / (h0_in - r.h_out_s).r_powf(0.75);
        let lastg = &self.geometry.cascades[self.geometry.cascades.len() - 1];
        OverallPerformance {
            values: [
                pr_tt,
                pr_ts,
                mass_flow,
                efficiency_tt,
                efficiency_ts,
                drop_kinetic,
                drop_losses,
                power,
                torque,
                angular_speed,
                exit_flow_angle,
                v_out,
                r.v0,
                u_out,
                u_out / r.v0,
                h0_in,
                h0_out,
                r.h_out_s,
                specific_speed,
                angular_speed * lastg.radius_hub_out / r.v0,
                angular_speed * lastg.radius_mean_out / r.v0,
                angular_speed * lastg.radius_tip_out / r.v0,
            ],
        }
    }

    /// Solve the residual system from the scaled start `x0` by Newton's
    /// method with a forward-difference Jacobian and a backtracking line
    /// search, until every residual is at most `tolerance` in magnitude or
    /// `max_iterations` is reached (module doc: not upstream's solver).
    ///
    /// # Errors
    ///
    /// A failed evaluation at the start, a singular Jacobian, or a line
    /// search that finds no step reducing the residual.
    pub fn solve(&self, x0: &[f64], tolerance: f64, max_iterations: usize) -> Result<MeanlineSolution, TampinesError> {
        let mut x = x0.to_vec();
        let mut evaluation = match self.evaluate(&x) {
            Ok(e) => e,
            Err(e) => return Err(e),
        };
        let mut f = evaluation.residual_vector();
        let n = x.len();
        let mut iterations = 0;
        while max_abs(&f) > tolerance && iterations < max_iterations {
            iterations += 1;
            let mut jac = match Matrix::zeros(n, n) {
                Ok(m) => m,
                Err(e) => return Err(TampinesError::Numerical(format!("meanline Jacobian: {e:?}"))),
            };
            let residual_or_nan = |xx: &[f64], out: &mut [f64]| match self.evaluate(xx) {
                Ok(ev) => {
                    for (o, v) in out.iter_mut().zip(ev.residual_vector()) {
                        *o = v;
                    }
                }
                Err(_) => {
                    for o in out.iter_mut() {
                        *o = f64::NAN;
                    }
                }
            };
            match fdjacobian(residual_or_nan, &x, &f, GSL_SQRT_DBL_EPSILON, &mut jac) {
                Ok(_) => {}
                Err(e) => return Err(TampinesError::Numerical(format!("meanline Jacobian: {e:?}"))),
            }
            let perm = match lu_decomp(&mut jac) {
                Ok(p) => p,
                Err(e) => return Err(TampinesError::Numerical(format!("meanline LU: {e:?}"))),
            };
            let step = match lu_solve(&jac, &perm, &f) {
                Ok(s) => s,
                Err(e) => return Err(TampinesError::Numerical(format!("meanline LU solve: {e:?}"))),
            };
            let norm0 = norm2(&f);
            let mut lambda = 1.0;
            let mut accepted = false;
            for _ in 0..30 {
                let trial: Vec<f64> = x.iter().zip(step.iter()).map(|(xi, si)| xi - lambda * si).collect();
                match self.evaluate(&trial) {
                    Ok(ev) => {
                        let ft = ev.residual_vector();
                        if ft.iter().all(|v| v.is_finite()) && norm2(&ft) < norm0 {
                            x = trial;
                            f = ft;
                            evaluation = ev;
                            accepted = true;
                            break;
                        }
                    }
                    Err(_) => {}
                }
                lambda *= 0.5;
            }
            if !accepted {
                return Err(TampinesError::Numerical(format!(
                    "meanline Newton: no descent step at iteration {iterations}, max |residual| {:e}",
                    max_abs(&f)
                )));
            }
        }
        let max_residual = max_abs(&f);
        Ok(MeanlineSolution { x, evaluation, iterations, max_residual, converged: max_residual <= tolerance })
    }
}

/// Largest magnitude (NaN propagates as infinity).
fn max_abs(v: &[f64]) -> f64 {
    v.iter().fold(0.0, |m, x| if x.is_nan() { f64::INFINITY } else if x.abs() > m { x.abs() } else { m })
}

/// Euclidean norm.
fn norm2(v: &[f64]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}
