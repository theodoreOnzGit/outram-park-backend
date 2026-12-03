// SPDX-License-Identifier: AGPL-3.0-only
//! Gate G5 of `verification_and_validation/turboflow_meanline/PLAN.md`: the
//! port against the Kofskey (1972) measurements, with TurboFlow beside it.
//!
//! # Methodology
//!
//! Data: `reference/kofskey_validation.json`, written by
//! `dev/turboflow_reference/kofskey_validation.py`. It holds the digitised
//! measurements TurboFlow ships (Kofskey & Nusbaum 1972, NASA TN D-6967, one
//! and two stage, speed lines 70, 90, 100, 110 %; Kofskey et al. 1974, NASA
//! TM X-2961, speed lines 70, 90, 100, 105 %), one operating point per
//! measured `(PR_ts, speed)`, and TurboFlow's own result at each.
//!
//! The port uses the geometry and model options of the matching design-point
//! reference (`point_k1_design`, `point_k2_design`). Along each speed line,
//! in increasing pressure ratio, [`MeanlineProblem::solve`] (max |residual|
//! <= 1e-10, 50 iterations) starts from the previous converged point,
//! carried over in physical units. The first point of a line starts from the
//! design root. If a solve fails, the speed is approached from the
//! design speed in five steps.
//!
//! Errors, TurboFlow's measures: mass flow and torque `(exp - sim) / exp` in
//! %; efficiency in percentage points; exit angle in degrees, and also as
//! TurboFlow's `(cos exp - cos sim) / cos exp` in %. Per speed line it
//! reports the mean |error|, the worst, and the share within 2.5, 5 and 10 %.
//! It also reports the port against TurboFlow at every point where both
//! converged (PLAN prediction 1: 1e-5).
//!
//! **Not a pass/fail gate.** The test asserts only prediction 1 (the port
//! and TurboFlow agree where both converge), which G4 already establishes.
//! Every other number goes to the README with the predictions beside it.
//!
//! # Results
//!
//! `verification_and_validation/turboflow_meanline/README.md`, G5.

use std::string::String;
use std::vec::Vec;

use super::reference_loader::load;
use super::turbine::{MeanlineProblem, OperatingPoint};
use super::turbine_tests::problem_from_reference;

/// One measured point and the port's result there.
struct Row {
    speed: i64,
    pr: f64,
    exp: serde_json::Value,
    tf: serde_json::Value,
    /// `(mass_flow, torque, efficiency_ts, exit_flow_angle)` from the port.
    port: Option<[f64; 4]>,
    p_out: f64,
    omega: f64,
}

/// Re-express scaled unknowns from one problem in another's scaling.
fn rescale(from: &MeanlineProblem, to: &MeanlineProblem, x: &[f64]) -> Vec<f64> {
    from.variable_names()
        .iter()
        .zip(x.iter())
        .map(|(n, xi)| to.scale(n, from.unscale(n, *xi)))
        .collect()
}

fn problem_at(design: &MeanlineProblem, p_out: f64, omega: f64) -> MeanlineProblem {
    let op = OperatingPoint { p_out, omega, ..design.operating_point };
    match MeanlineProblem::new(design.geometry.clone(), op, design.options) {
        Ok(p) => p,
        Err(e) => panic!("operating point: {e}"),
    }
}

/// Solve at `(p_out, omega)` from `start` (scaled in `start_problem`), or,
/// failing that, by five steps in speed from the design root.
fn solve_point(
    design: &MeanlineProblem,
    design_x: &[f64],
    start_problem: &MeanlineProblem,
    start: &[f64],
    p_out: f64,
    omega: f64,
) -> Option<(MeanlineProblem, Vec<f64>, [f64; 4])> {
    let target = problem_at(design, p_out, omega);
    let x0 = rescale(start_problem, &target, start);
    if let Ok(s) = target.solve(&x0, 1e-10, 50) {
        if s.converged {
            let o = &s.evaluation.overall;
            let g = |k: &str| o.get(k).unwrap_or(f64::NAN);
            let v = [g("mass_flow_rate"), g("torque"), g("efficiency_ts"), g("exit_flow_angle")];
            return Some((target, s.x, v));
        }
    }
    // Fallback 1: eight steps in exit pressure from the previous point.
    {
        let mut prob = start_problem.clone();
        let mut x = start.to_vec();
        let p_start = start_problem.operating_point.p_out;
        let w_start = start_problem.operating_point.omega;
        let mut ok = true;
        for k in 1..=8 {
            let f = k as f64 / 8.0;
            let next = problem_at(design, p_start + f * (p_out - p_start), w_start + f * (omega - w_start));
            let xn = rescale(&prob, &next, &x);
            match next.solve(&xn, 1e-10, 50) {
                Ok(s) if s.converged => {
                    x = s.x;
                    prob = next;
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            if let Ok(ev) = prob.evaluate(&x) {
                let g = |k: &str| ev.overall.get(k).unwrap_or(f64::NAN);
                let v = [g("mass_flow_rate"), g("torque"), g("efficiency_ts"), g("exit_flow_angle")];
                return Some((prob, x, v));
            }
        }
    }
    // Fallback 2: walk the speed (then the pressure) from the design root.
    let mut prob = design.clone();
    let mut x = design_x.to_vec();
    let w0 = design.operating_point.omega;
    let p0 = design.operating_point.p_out;
    for k in 1..=5 {
        let f = k as f64 / 5.0;
        let next = problem_at(design, p0 + f * (p_out - p0), w0 + f * (omega - w0));
        let xn = rescale(&prob, &next, &x);
        match next.solve(&xn, 1e-10, 50) {
            Ok(s) if s.converged => {
                x = s.x;
                prob = next;
            }
            _ => return None,
        }
    }
    let ev = match prob.evaluate(&x) {
        Ok(e) => e,
        Err(_) => return None,
    };
    let g = |k: &str| ev.overall.get(k).unwrap_or(f64::NAN);
    let v = [g("mass_flow_rate"), g("torque"), g("efficiency_ts"), g("exit_flow_angle")];
    Some((prob, x, v))
}

/// The port's max |residual| at TurboFlow's own unknowns for a row (infinite
/// where the reference does not store them).
fn tf_root_residual(design: &MeanlineProblem, r: &Row) -> f64 {
    let keys: Vec<String> = match r.tf["keys"].as_array() {
        Some(a) => a.iter().map(|k| k.as_str().unwrap_or("").to_string()).collect(),
        None => return f64::INFINITY,
    };
    let x: Vec<f64> = match r.tf["x"].as_array() {
        Some(a) => a.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect(),
        None => return f64::INFINITY,
    };
    let problem = problem_at(design, r.p_out, r.omega);
    if problem.variable_names() != keys {
        return f64::INFINITY;
    }
    match problem.evaluate(&x) {
        Ok(ev) => ev.residual_vector().iter().fold(0.0_f64, |m, v| if v.is_nan() { f64::INFINITY } else { m.max(v.abs()) }),
        Err(_) => f64::INFINITY,
    }
}

fn stats(errors: &[f64]) -> String {
    if errors.is_empty() {
        return "| - | - | - | - | - | 0 |".into();
    }
    let n = errors.len() as f64;
    let mean = errors.iter().map(|e| e.abs()).sum::<f64>() / n;
    let worst = errors.iter().fold(0.0_f64, |m, e| if e.abs() > m.abs() { *e } else { m });
    let within = |lim: f64| 100.0 * errors.iter().filter(|e| e.abs() < lim).count() as f64 / n;
    std::format!(
        "| {mean:.2} | {worst:+.2} | {:.0} | {:.0} | {:.0} | {} |",
        within(2.5),
        within(5.0),
        within(10.0),
        errors.len()
    )
}

fn validate(config: &str, design_point: &str, angle_magnitudes: bool) -> (usize, usize, f64) {
    let data = load("kofskey_validation");
    let block = &data[config];
    let point = load(design_point);
    let design = problem_from_reference(&point);
    let design_x: Vec<f64> = match point["x"].as_array() {
        Some(a) => a.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect(),
        None => panic!("x"),
    };
    let points = match block["points"].as_array() {
        Some(a) => a,
        None => panic!("{config}: no points"),
    };
    let mut rows: Vec<Row> = Vec::new();
    let mut prev: Option<(i64, MeanlineProblem, Vec<f64>)> = None;
    for p in points {
        let speed = p["speed_percent"].as_i64().unwrap_or(0);
        let pr = p["pr_ts"].as_f64().unwrap_or(f64::NAN);
        let p_out = p["p_out"].as_f64().unwrap_or(f64::NAN);
        let omega = p["omega"].as_f64().unwrap_or(f64::NAN);
        let (sp, sx) = match &prev {
            Some((s, pp, xx)) if *s == speed => (pp.clone(), xx.clone()),
            _ => (design.clone(), design_x.clone()),
        };
        let port = match solve_point(&design, &design_x, &sp, &sx, p_out, omega) {
            Some((prob, x, v)) => {
                prev = Some((speed, prob, x));
                Some(v)
            }
            None => None,
        };
        rows.push(Row { speed, pr, exp: p["experiment"].clone(), tf: p["turboflow"].clone(), port, p_out, omega });
    }
    // Second pass, downwards: on a speed line with a failed point, continue
    // from its highest-pressure-ratio converged point in decreasing pressure
    // ratio. Near the choking switch the `critical_mach_number` residual is
    // discontinuous and the model has two branches: from below the subsonic
    // root ends at the switch; from above the choked one extends past it
    // (README, G5).
    let mut downward = 0;
    for speed in [70_i64, 90, 100, 105, 110] {
        let idx: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].speed == speed).collect();
        if idx.iter().all(|&i| rows[i].port.is_some()) {
            continue;
        }
        let top = match idx.iter().rev().find(|&&i| rows[i].port.is_some()) {
            Some(&i) => i,
            None => continue,
        };
        let p = &points[top];
        let p_out = p["p_out"].as_f64().unwrap_or(f64::NAN);
        let omega = p["omega"].as_f64().unwrap_or(f64::NAN);
        let (mut sp, mut sx) = match solve_point(&design, &design_x, &design, &design_x, p_out, omega) {
            Some((prob, x, _)) => (prob, x),
            None => continue,
        };
        for &i in idx.iter().rev().filter(|&&i| i < top) {
            let p = &points[i];
            let p_out = p["p_out"].as_f64().unwrap_or(f64::NAN);
            let omega = p["omega"].as_f64().unwrap_or(f64::NAN);
            if let Some((prob, x, v)) = solve_point(&design, &design_x, &sp, &sx, p_out, omega) {
                if rows[i].port.is_none() {
                    rows[i].port = Some(v);
                    downward += 1;
                }
                sp = prob;
                sx = x;
            }
        }
    }
    if downward > 0 {
        std::println!("downward pass converged {downward} point(s) the upward pass missed");
    }
    // Port against TurboFlow where both converged.
    let mut worst_vs_tf = 0.0_f64;
    let mut worst_at = String::new();
    let mut both = 0;
    let mut mismatches = Vec::new();
    let mut on_other_branch = 0;
    let mut worst_tf_root = 0.0_f64;
    for r in &rows {
        if let (Some(v), Some(true)) = (r.port, r.tf["success"].as_bool()) {
            both += 1;
            let a = (v[3] - r.tf["exit_flow_angle"].as_f64().unwrap_or(f64::NAN)).abs();
            let m = (v[0] / r.tf["mass_flow_rate"].as_f64().unwrap_or(f64::NAN) - 1.0).abs();
            if a > 1e-3 || m > 1e-5 {
                // Is TurboFlow's root also a root of the port's system? Then
                // the two sit on different branches of one model.
                let tf_root = tf_root_residual(&design, r);
                if tf_root <= 1e-5 {
                    on_other_branch += 1;
                    worst_tf_root = worst_tf_root.max(tf_root);
                    continue;
                }
                mismatches.push(std::format!(
                    "{}%/{:.4}: mass flow port {:.6} TurboFlow {:.6}, angle port {:.3} TurboFlow {:.3}",
                    r.speed,
                    r.pr,
                    v[0],
                    r.tf["mass_flow_rate"].as_f64().unwrap_or(f64::NAN),
                    v[3],
                    r.tf["exit_flow_angle"].as_f64().unwrap_or(f64::NAN)
                ));
            }
            for (i, k) in ["mass_flow_rate", "torque", "efficiency_ts", "exit_flow_angle"].iter().enumerate() {
                let t = r.tf[*k].as_f64().unwrap_or(f64::NAN);
                // Angles on a 1 degree floor (changed after the first run: a
                // relative measure on a near-zero exit angle, 0.0099 deg at
                // 110 %/4.635 on the two-stage machine, read 3.4e-5 for a
                // 3.3e-7 deg difference; README, G5).
                let floor = if *k == "exit_flow_angle" { 1.0 } else { 1e-3 };
                let rel = (v[i] - t).abs() / t.abs().max(floor);
                if !(rel <= worst_vs_tf) {
                    worst_vs_tf = rel;
                    worst_at = std::format!("{k} at {}%/{:.4}: port {:e}, TurboFlow {t:e}", r.speed, r.pr, v[i]);
                }
            }
        }
    }
    for m in &mismatches {
        std::println!("port and TurboFlow disagree, TurboFlow's x not a root of the port: {m}");
    }
    if on_other_branch > 0 {
        std::println!(
            "{on_other_branch} point(s) where the port and TurboFlow converged to different roots; \
             at each, TurboFlow's x is also a root of the port (max |residual| {worst_tf_root:.1e})"
        );
    }
    let converged = rows.iter().filter(|r| r.port.is_some()).count();
    let tf_converged = rows.iter().filter(|r| r.tf["success"].as_bool() == Some(true)).count();
    std::println!(
        "\n## {config}: {} points; port converged {converged}, TurboFlow {tf_converged}; \
         port vs TurboFlow worst {worst_vs_tf:.1e} over {both} ({worst_at})",
        rows.len()
    );
    std::println!("| quantity | speed % | who | mean abs | worst | <2.5 % | <5 % | <10 % | n |");
    let quantities: [(&str, &str, usize); 5] = [
        ("mass_flow", "mass_flow_rate", 0),
        ("torque", "torque", 1),
        ("efficiency_ts", "efficiency_ts", 2),
        ("alpha_out", "exit_flow_angle", 3),
        ("alpha_out cos %", "exit_flow_angle", 3),
    ];
    for (q, tfkey, idx) in quantities {
        let exp_key = q.split(' ').next().unwrap_or(q);
        for speed in [70_i64, 90, 100, 105, 110] {
            if !rows.iter().any(|r| r.speed == speed) {
                continue;
            }
            for who in ["port", "TurboFlow"] {
                let mut errs = Vec::new();
                for r in rows.iter().filter(|r| r.speed == speed) {
                    let e = match r.exp[exp_key].as_f64() {
                        Some(e) => e,
                        None => continue,
                    };
                    let sim = if who == "port" {
                        match r.port {
                            Some(v) => v[idx],
                            None => continue,
                        }
                    } else {
                        if r.tf["success"].as_bool() != Some(true) {
                            continue;
                        }
                        r.tf[tfkey].as_f64().unwrap_or(f64::NAN)
                    };
                    let err = match q {
                        "alpha_out" if angle_magnitudes => e.abs() - sim.abs(),
                        "efficiency_ts" | "alpha_out" => e - sim,
                        "alpha_out cos %" => {
                            let (ce, cs) = (e.to_radians().cos(), sim.to_radians().cos());
                            (ce - cs) / ce * 100.0
                        }
                        _ => (e - sim) / e * 100.0,
                    };
                    errs.push(err);
                }
                std::println!("| {q} | {speed} | {who} {}", stats(&errs));
            }
        }
    }
    let failed: Vec<String> =
        rows.iter().filter(|r| r.port.is_none()).map(|r| std::format!("{}%/{:.3}", r.speed, r.pr)).collect();
    if !failed.is_empty() {
        std::println!("port did not converge at: {}", failed.join(", "));
    }
    (rows.len(), converged, worst_vs_tf)
}

/// G5, one-stage Kofskey (1972). Long: one Newton solve per measured point.
#[test]
#[cfg_attr(not(feature = "long-tests"), ignore)]
fn g5_kofskey_1972_one_stage() {
    let (n, converged, vs_tf) = validate("kofskey1972_1stage", "point_k1_design", false);
    assert!(converged > 0 && n > 0);
    assert!(vs_tf <= 1e-5, "port against TurboFlow {vs_tf:e} (PLAN G5 prediction 1)");
}

/// G5, Kofskey et al. (1974), single stage (gh:#2052): mass flow and torque
/// converted from equivalent conditions by TurboFlow's factors (PLAN.md).
/// The digitised exit angles have the opposite sign convention to the model
/// (+37 deg measured where the model gives a negative angle), so the degree
/// error is taken on magnitudes; TurboFlow's own `cos` error is
/// sign-insensitive.
#[test]
#[ignore = "in progress (gh:#2052): reference being regenerated with TurboFlow's unknowns"]
fn g5_kofskey_1974() {
    let (n, converged, vs_tf) = validate("kofskey1974", "point_k74_design", true);
    assert!(converged > 0 && n > 0);
    assert!(vs_tf <= 1e-5, "port against TurboFlow {vs_tf:e} (PLAN G5 prediction 1)");
}

/// G5, two-stage Kofskey (1972).
#[test]
#[cfg_attr(not(feature = "long-tests"), ignore)]
fn g5_kofskey_1972_two_stage() {
    let (n, converged, vs_tf) = validate("kofskey1972_2stage", "point_k2_design", false);
    assert!(converged > 0 && n > 0);
    assert!(vs_tf <= 1e-5, "port against TurboFlow {vs_tf:e} (PLAN G5 prediction 1)");
}


