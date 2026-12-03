// SPDX-License-Identifier: AGPL-3.0-only
//! Gate G2 of `verification_and_validation/turboflow_meanline/PLAN.md`
//! (gh:#2045): `calculate_full_geometry` against TurboFlow at `cd4b28b`.

use super::*;
use crate::turbomachinery::meanline_axial::reference_loader::{floats, geometry_inputs, load, rel};

/// **Every derived geometry quantity matches TurboFlow to 1e-12 relative.**
///
/// # Methodology
///
/// For the Kofskey 1972 one-stage and two-stage and the Kofskey 1974
/// configurations, build [`TurbineGeometry`] from the reference's input arrays
/// and compare every key of TurboFlow's `calculate_full_geometry` output
/// (`geometry_<config>.json`, written by `dev/turboflow_reference/generate.py`
/// with TurboFlow `cd4b28b`, numpy 1.26.4), cascade by cascade, plus
/// `number_of_stages`. Relative to `max(|ref|, 1e-300)`; a quantity that is
/// exactly zero upstream (a stator's tip clearance) must be exactly zero here.
/// Gate G2 (fixed before the port): 1e-12, because the only operations are
/// `pi`, products, quotients and degree trigonometry, where `numpy` (glibc
/// libm) and PETIR (musl `libm`) can differ by an ulp.
///
/// # Results (2026-12-03)
///
/// Printed below: the worst relative difference over all keys and cascades,
/// and the key it is on.
#[test]
fn full_geometry_matches_turboflow() {
    let mut worst = (0.0_f64, String::new());
    let mut compared = 0usize;
    for config in ["kofskey1972_1stage", "kofskey1972_2stage", "kofskey1974"] {
        let reference = load(&format!("geometry_{config}"));
        let geometry = match TurbineGeometry::new(&geometry_inputs(&reference["input"])) {
            Ok(g) => g,
            Err(e) => panic!("{config}: {e}"),
        };
        let full = &reference["full"];
        assert_eq!(
            geometry.number_of_stages as u64,
            full["number_of_stages"].as_u64().unwrap_or(u64::MAX),
            "{config}: number_of_stages"
        );
        assert_eq!(
            geometry.number_of_cascades() as u64,
            full["number_of_cascades"].as_u64().unwrap_or(u64::MAX),
            "{config}: number_of_cascades"
        );
        let keys: Vec<String> = match full.as_object() {
            Some(o) => o.keys().cloned().collect(),
            None => panic!("{config}: no full geometry"),
        };
        for key in keys {
            if matches!(key.as_str(), "cascade_type" | "number_of_stages" | "number_of_cascades") {
                continue;
            }
            let want = floats(full, &key);
            for (i, c) in geometry.cascades.iter().enumerate() {
                let got = match c.get(&key) {
                    Some(v) => v,
                    None => panic!("{config}: the port has no '{key}'"),
                };
                if want[i] == 0.0 {
                    assert_eq!(got, 0.0, "{config} cascade {i} {key}: upstream is exactly 0");
                    continue;
                }
                let r = rel(got, want[i], 1e-300);
                compared += 1;
                if r > worst.0 {
                    worst = (r, format!("{config} cascade {i} {key}: {got:e} vs {:e}", want[i]));
                }
                assert!(r <= 1e-12, "{config} cascade {i} {key}: {got:e} vs {:e} (rel {r:e})", want[i]);
            }
        }
    }
    println!("G2 geometry: {compared} values compared, worst rel {:.3e} ({})", worst.0, worst.1);
}

/// The validation rules TurboFlow's `validate_turbine_geometry` applies, plus
/// the row alternation its flow model assumes, are enforced.
#[test]
fn invalid_geometry_is_refused() {
    let reference = load("geometry_kofskey1972_1stage");
    let good = geometry_inputs(&reference["input"]);
    assert!(TurbineGeometry::new(&good).is_ok());
    assert!(TurbineGeometry::new(&[]).is_err(), "no cascades");
    let mut swapped = good.clone();
    swapped.swap(0, 1);
    assert!(TurbineGeometry::new(&swapped).is_err(), "rotor first");
    let mut negative = good.clone();
    negative[0].chord = -negative[0].chord;
    assert!(TurbineGeometry::new(&negative).is_err(), "negative chord");
    // A negative stagger angle is allowed (the rotor's is -31.05 deg).
    assert!(good[1].stagger_angle.value < 0.0);
    // One cascade: zero stages, as upstream.
    let one = TurbineGeometry::new(&good[..1]).map(|g| g.number_of_stages);
    assert_eq!(one.ok(), Some(0));
}

/// TurboFlow's degree trigonometry (`math.sind`, `cosd`, `tand`, `arcsind`,
/// `arccosd`, `arctand`) is `f(x pi / 180)` and `f(x) 180 / pi`. Checked at
/// angles with exact values, to 4 ulp.
#[test]
fn degree_trigonometry_follows_upstream() {
    let close = |a: f64, b: f64| (a - b).abs() <= 4.0 * f64::EPSILON * b.abs().max(1.0);
    assert!(close(sind(30.0), 0.5));
    assert!(close(cosd(60.0), 0.5));
    assert!(close(tand(45.0), 1.0));
    assert!(close(arcsind(0.5), 30.0));
    assert!(close(arccosd(0.5), 60.0));
    assert!(close(arctand(1.0), 45.0));
    assert!(close(arctand(-1.0), -45.0));
}

/// **The meridional channel, drawn from the assembled geometry** for a human
/// to check (crate AGENTS.md, the drawing rule; gh:#2045).
///
/// Writes `verification_and_validation/turboflow_meanline/meridional_<config>.svg`:
/// hub and tip (blade) lines of each cascade from its own inlet and outlet
/// radii, the shroud line (tip plus clearance), and the throat station at
/// `throat_location_fraction` of the axial chord, with the throat's hub,
/// mean and tip radii marked. Every number drawn is read from
/// [`TurbineGeometry`], not from the inputs. **Drawing choice, no physical
/// counterpart:** the cascades are laid end to end with an axial gap of half
/// the previous axial chord, because the geometry carries no axial spacing.
#[test]
fn draw_meridional_channels() {
    for config in ["kofskey1972_1stage", "kofskey1972_2stage", "kofskey1974"] {
        let reference = load(&format!("geometry_{config}"));
        let g = match TurbineGeometry::new(&geometry_inputs(&reference["input"])) {
            Ok(g) => g,
            Err(e) => panic!("{config}: {e}"),
        };
        let svg = meridional_svg(&g, config);
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("verification_and_validation/turboflow_meanline/meridional_{config}.svg"));
        if let Err(e) = std::fs::write(&path, svg) {
            panic!("cannot write {}: {e}", path.display());
        }
    }
}

/// The SVG of [`draw_meridional_channels`]. Axial position x and radius r in
/// millimetres, scaled to the page.
fn meridional_svg(g: &TurbineGeometry, title: &str) -> String {
    let mut x0 = 0.0;
    let mut spans = Vec::new();
    for c in &g.cascades {
        spans.push((x0, x0 + c.axial_chord));
        x0 += 1.5 * c.axial_chord;
    }
    let x_max = spans.last().map_or(1.0, |s| s.1);
    let r_min = g.cascades.iter().map(|c| c.radius_hub_in.min(c.radius_hub_out)).fold(f64::MAX, f64::min);
    let r_max = g.cascades.iter().map(|c| c.radius_shroud_in.max(c.radius_shroud_out)).fold(0.0, f64::max);
    let (w, h, pad) = (900.0, 420.0 + 30.0 * g.cascades.len() as f64, 70.0);
    let sx = |x: f64| pad + (w - 2.0 * pad) * x / x_max;
    let span_r = (r_max - r_min) * 1.25;
    let base = r_min - 0.1 * (r_max - r_min);
    let plot_bottom = h - 60.0 - 30.0 * g.cascades.len() as f64;
    let sy = |r: f64| plot_bottom - (plot_bottom - pad) * (r - base) / span_r;
    let mut s = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}' font-family='sans-serif' font-size='12'>\n\
         <rect width='100%' height='100%' fill='white'/>\n\
         <text x='{pad}' y='24' font-size='15'>Meridional channel, {title} (from TurbineGeometry; TurboFlow cd4b28b port, gh:#2045)</text>\n\
         <text x='{pad}' y='42' fill='#555'>Axial gaps between rows are a drawing choice (half the previous axial chord); radii and chords are the model's.</text>\n"
    );
    for (i, (c, (xa, xb))) in g.cascades.iter().zip(&spans).enumerate() {
        let colour = if c.cascade_type == CascadeType::Stator { "#1f77b4" } else { "#d62728" };
        let poly = format!(
            "{},{} {},{} {},{} {},{}",
            sx(*xa), sy(c.radius_hub_in), sx(*xb), sy(c.radius_hub_out),
            sx(*xb), sy(c.radius_tip_out), sx(*xa), sy(c.radius_tip_in)
        );
        s += &format!("<polygon points='{poly}' fill='{colour}' fill-opacity='0.18' stroke='{colour}' stroke-width='2'/>\n");
        if c.tip_clearance > 0.0 {
            s += &format!(
                "<line x1='{}' y1='{}' x2='{}' y2='{}' stroke='black' stroke-dasharray='5,4'/>\n",
                sx(*xa), sy(c.radius_shroud_in), sx(*xb), sy(c.radius_shroud_out)
            );
        }
        let xt = xa + c.throat_location_fraction * (xb - xa);
        s += &format!(
            "<line x1='{0}' y1='{1}' x2='{0}' y2='{2}' stroke='black' stroke-width='1.5'/>\n\
             <circle cx='{0}' cy='{3}' r='3'/>\n",
            sx(xt), sy(c.radius_hub_throat), sy(c.radius_tip_throat), sy(c.radius_mean_throat)
        );
        let kind = if c.cascade_type == CascadeType::Stator { "stator" } else { "rotor" };
        s += &format!(
            "<text x='{}' y='{}' fill='{colour}'>{} {i}: hub {:.2}-{:.2} mm, tip {:.2}-{:.2} mm</text>\n\
             <text x='{}' y='{}' fill='{colour}'>c_ax {:.2} mm, A_in {:.0} mm2, A_out {:.0} mm2, A_throat {:.0} mm2, clearance {:.2} mm</text>\n",
            pad, h - 40.0 - 30.0 * (g.cascades.len() - 1 - i) as f64,
            kind, 1e3 * c.radius_hub_in, 1e3 * c.radius_hub_out, 1e3 * c.radius_tip_in, 1e3 * c.radius_tip_out,
            pad, h - 26.0 - 30.0 * (g.cascades.len() - 1 - i) as f64,
            1e3 * c.axial_chord, 1e6 * c.a_in, 1e6 * c.a_out, 1e6 * c.a_throat, 1e3 * c.tip_clearance
        );
    }
    // Radial axis.
    s += &format!("<line x1='{0}' y1='{1}' x2='{0}' y2='{2}' stroke='black'/>\n", pad - 20.0, sy(base), sy(base + span_r));
    let mut r = (1e3 * base / 10.0).ceil() * 10.0 / 1e3;
    while r < base + span_r {
        s += &format!(
            "<line x1='{0}' y1='{1}' x2='{2}' y2='{1}' stroke='black'/><text x='4' y='{3}'>{4:.0} mm</text>\n",
            pad - 25.0, sy(r), pad - 20.0, sy(r) + 4.0, 1e3 * r
        );
        r += 0.01;
    }
    s += "<text x='4' y='60'>radius</text>\n</svg>\n";
    s
}
