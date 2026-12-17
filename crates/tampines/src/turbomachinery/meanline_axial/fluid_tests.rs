// SPDX-License-Identifier: AGPL-3.0-only
//! G1 of `verification_and_validation/turboflow_meanline/PLAN.md` (gh:#2046):
//! the fluid layer against CoolProp 6.8.0, as TurboFlow recorded it.

use super::*;
use crate::turbomachinery::meanline_axial::reference_loader::{floats, load, rel};

/// The reference points, by file name.
pub(crate) const POINTS: [&str; 14] = [
    "point_k1_design",
    "point_k1_pr1.6",
    "point_k1_pr3.0",
    "point_k1_pr4.5",
    "point_k1_loss_kacker_okapuu",
    "point_k1_loss_moustapha",
    "point_k1_dev_ainley_mathieson",
    "point_k1_dev_zero_deviation",
    "point_k1_choke_critical_mass_flow_rate",
    "point_k1_choke_critical_mach_number",
    "point_k1_choke_critical_isentropic_throat",
    "point_k2_design",
    "point_k74_design",
    "point_k1_steam",
];

/// The properties compared, by upstream key.
const KEYS: [&str; 20] = [
    "T", "p", "rhomass", "umass", "hmass", "smass", "gibbsmass", "cvmass", "cpmass", "gamma",
    "compressibility_factor", "speed_sound", "isentropic_bulk_modulus",
    "isentropic_compressibility", "isothermal_bulk_modulus", "isothermal_compressibility",
    "isobaric_expansion_coefficient", "viscosity", "conductivity", "Q",
];

/// **G1, reported (not gated): the `(h, s)` flash and every property against
/// CoolProp 6.8.0, at every station TurboFlow visited.**
///
/// # Methodology
///
/// For each of the 14 reference points (air on the three Kofskey machines,
/// water on the one-stage geometry), at the root, each station of TurboFlow's
/// `plane` table gives `(h, s)` and the stagnation `(h0, s0)`. Flash each with
/// [`TurboFluid::props_hs`] and compare every property in `KEYS` with the
/// value TurboFlow recorded from CoolProp's `HmassSmass_INPUTS` state. The
/// plan fixed this layer as reported, not gated: it measures how far the
/// port's fluid is from CoolProp's, which G3 then has to stay inside.
/// Asserted only that the flash converges, that every property is finite where
/// CoolProp's is, and that the worst difference stays under 1e-6, a ceiling
/// three orders above the round-off expected, chosen before the run.
///
/// **One documented exception, water's thermal conductivity.** The fork
/// deliberately drops water's IAPWS `lambda_2` critical-enhancement term
/// (`outram-park-fork-coolprop/src/transport.rs`, "Critical enhancement").
/// PLAN.md recorded the resulting difference before the port, up to 2.1e-3
/// in the 2026-12-03 pre-check, and that is its bound here. TurboFlow's axial
/// turbine never reads the conductivity (a grep of `axial_turbine/*.py` at
/// `cd4b28b` finds no use); it only appears in the property tables, so G3
/// excludes water's conductivity columns for this reason. **Correction,
/// 2026-12-03:** the first version of this test applied the 1e-6 ceiling to
/// water's conductivity too, against the plan's own pre-check, and failed at
/// 8.5e-5.
///
/// # Results (2026-12-03)
///
/// 120 `(h, s)` flashes. Every property agrees with CoolProp within
/// **6.6e-15** relative: pressure, density and the bulk moduli are at
/// 6.3-6.6e-15 (a few ulp, from the polish's stopping point), and everything
/// else is at 1-3 ulp. The generalized quality of water agrees within
/// **6.5e-11**: the fork's saturation solve sets that. Water's conductivity
/// differs by **8.5e-5**, the omitted `lambda_2`.
#[test]
fn g1_fluid_layer_against_coolprop() {
    let mut worst: Vec<(f64, String)> = vec![(0.0, String::new()); KEYS.len()];
    let mut flashes = 0usize;
    for name in POINTS {
        let r = load(name);
        let fluid_name = r["operation_point"]["fluid_name"].as_str().unwrap_or("air");
        let fluid = match TurboFluid::from_name(fluid_name) {
            Ok(f) => f,
            Err(e) => panic!("{name}: {e}"),
        };
        let plane = &r["root"]["plane"];
        for suffix in ["", "0"] {
            let hs = floats(plane, &format!("h{suffix}"));
            let ss = floats(plane, &format!("s{suffix}"));
            for (j, (&h, &s)) in hs.iter().zip(&ss).enumerate() {
                let got = match fluid.props_hs(h, s) {
                    Ok(p) => p,
                    Err(e) => panic!("{name} station {j}{suffix}: {e}"),
                };
                flashes += 1;
                for (k, key) in KEYS.iter().enumerate() {
                    let col = format!("{key}{suffix}");
                    let want = floats(plane, &col)[j];
                    let g = got.get(key).unwrap_or(f64::NAN);
                    assert_eq!(want.is_nan(), g.is_nan(), "{name} {col}[{j}]: {g} vs {want}");
                    let e = rel(g, want, 1e-300);
                    if e > worst[k].0 {
                        worst[k] = (e, format!("{name} {col}[{j}] ({fluid_name})"));
                    }
                }
            }
        }
    }
    println!("G1 fluid layer: {flashes} (h, s) flashes against CoolProp 6.8.0");
    for (key, (e, at)) in KEYS.iter().zip(&worst) {
        println!("  {key:32} worst rel {e:.2e}  {at}");
    }
    for (key, (e, at)) in KEYS.iter().zip(&worst) {
        let bound = if *key == "conductivity" && at.contains("(water)") { 2.1e-3 } else { 1e-6 };
        assert!(*e < bound, "{key}: {e:e} at {at} (bound {bound:e})");
    }
}

/// The other input pairs agree with the `(h, s)` flash on the same state, and
/// air's quality is NaN while water's is computed.
#[test]
fn input_pairs_agree_on_one_state() {
    for (name, t, p) in [("air", 295.6, 1.38e5), ("water", 573.15, 1.0e6)] {
        let f = match TurboFluid::from_name(name) {
            Ok(f) => f,
            Err(e) => panic!("{e}"),
        };
        let a = match f.props_pt(p, t) {
            Ok(a) => a,
            Err(e) => panic!("{name} PT: {e}"),
        };
        let checks = [
            ("PS", f.props_ps(a.p, a.smass)),
            ("HP", f.props_hp(a.hmass, a.p)),
            ("DH", f.props_dh(a.rhomass, a.hmass)),
            ("HS", f.props_hs(a.hmass, a.smass)),
        ];
        for (pair, b) in checks {
            let b = match b {
                Ok(b) => b,
                Err(e) => panic!("{name} {pair}: {e}"),
            };
            assert!(rel(b.t, a.t, 1.0) < 1e-12, "{name} {pair}: T {} vs {}", b.t, a.t);
            assert!(rel(b.rhomass, a.rhomass, 1e-300) < 1e-11, "{name} {pair}: rho {} vs {}", b.rhomass, a.rhomass);
        }
        assert_eq!(a.q.is_nan(), name == "air", "{name}: quality");
    }
    assert!(TurboFluid::from_name("helium").is_err());
}
