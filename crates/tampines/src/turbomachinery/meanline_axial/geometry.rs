// SPDX-License-Identifier: AGPL-3.0-only
// PORTED from TurboFlow `turboflow/axial_turbine/geometry_model.py` at
// cd4b28b (MIT, (c) 2024 Anderson, Agromayor, Haglind, Nord; full notice in
// `super`'s module header): `validate_turbine_geometry`,
// `calculate_throat_radius` and `calculate_full_geometry`.

//! Cascade geometry: the blade-row inputs and every quantity TurboFlow's
//! `calculate_full_geometry` derives from them (gh:#2045).
//!
//! Each cascade carries its own hub and tip radii at inlet and outlet, so
//! areas and mean radii follow the annulus row by row. That is what
//! gh:#166 found missing from the transient turbine, whose flow area was one
//! number for the whole machine.
//!
//! The throat sits at `throat_location_fraction` of the axial length
//! (`calculate_throat_radius`, after Ainley & Mathieson 1951, Eq. 3), and the
//! throat area is `2 pi r_mean,throat h_throat o / s`.

#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use petir::mathf::RealMath;
use uom::si::angle::degree;
use uom::si::f64::{Angle, Length, Ratio};
use uom::si::length::meter;
use uom::si::ratio::ratio;

use crate::TampinesError;

/// Whether a blade row is fixed or rotating. TurboFlow's `cascade_type`.
///
/// Upstream accepts only `"stator"` and `"rotor"` (`validate_turbine_geometry`)
/// and assumes they alternate starting with a stator: the flow model spins
/// cascade `i` at `omega * (i % 2)`. [`TurbineGeometry::new`] enforces that
/// alternation, which upstream assumes without checking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CascadeType {
    /// A fixed blade row (nozzle).
    Stator,
    /// A rotating blade row.
    Rotor,
}

/// One blade row as the user specifies it: TurboFlow's `geometry` keys for
/// one cascade, with units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CascadeGeometryInput {
    /// Stator or rotor.
    pub cascade_type: CascadeType,
    /// Hub radius at the cascade inlet.
    pub radius_hub_in: Length,
    /// Hub radius at the cascade outlet.
    pub radius_hub_out: Length,
    /// Tip (blade) radius at the inlet.
    pub radius_tip_in: Length,
    /// Tip (blade) radius at the outlet.
    pub radius_tip_out: Length,
    /// Blade pitch (spacing) at the mean radius.
    pub pitch: Length,
    /// Blade chord.
    pub chord: Length,
    /// Stagger angle. May be negative (rotor convention).
    pub stagger_angle: Angle,
    /// Throat opening: the shortest distance between adjacent blades.
    pub opening: Length,
    /// Leading-edge (metal) angle. May be negative.
    pub leading_edge_angle: Angle,
    /// Leading-edge wedge angle.
    pub leading_edge_wedge_angle: Angle,
    /// Leading-edge diameter.
    pub leading_edge_diameter: Length,
    /// Trailing-edge thickness.
    pub trailing_edge_thickness: Length,
    /// Maximum blade thickness.
    pub maximum_thickness: Length,
    /// Tip clearance (zero for a shrouded or stator row).
    pub tip_clearance: Length,
    /// Axial position of the throat as a fraction of the cascade's axial
    /// length, used to interpolate the throat radii.
    pub throat_location_fraction: Ratio,
}

/// One blade row after `calculate_full_geometry`. Lengths in metres, areas
/// in square metres, angles in degrees, as upstream.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CascadeGeometry {
    /// Stator or rotor.
    pub cascade_type: CascadeType,
    // --- the inputs, in upstream units ---
    /// `radius_hub_in` \[m\].
    pub radius_hub_in: f64,
    /// `radius_hub_out` \[m\].
    pub radius_hub_out: f64,
    /// `radius_tip_in` \[m\].
    pub radius_tip_in: f64,
    /// `radius_tip_out` \[m\].
    pub radius_tip_out: f64,
    /// `pitch` \[m\].
    pub pitch: f64,
    /// `chord` \[m\].
    pub chord: f64,
    /// `stagger_angle` \[deg\].
    pub stagger_angle: f64,
    /// `opening` \[m\].
    pub opening: f64,
    /// `leading_edge_angle` \[deg\].
    pub leading_edge_angle: f64,
    /// `leading_edge_wedge_angle` \[deg\].
    pub leading_edge_wedge_angle: f64,
    /// `leading_edge_diameter` \[m\].
    pub leading_edge_diameter: f64,
    /// `trailing_edge_thickness` \[m\].
    pub trailing_edge_thickness: f64,
    /// `maximum_thickness` \[m\].
    pub maximum_thickness: f64,
    /// `tip_clearance` \[m\].
    pub tip_clearance: f64,
    /// `throat_location_fraction` \[-\].
    pub throat_location_fraction: f64,
    // --- derived, `calculate_full_geometry` ---
    /// `axial_chord = chord cos(stagger)` \[m\].
    pub axial_chord: f64,
    /// Mean radius at the inlet, `(tip + hub) / 2` \[m\].
    pub radius_mean_in: f64,
    /// Mean radius at the outlet \[m\].
    pub radius_mean_out: f64,
    /// Mean radius at the throat \[m\].
    pub radius_mean_throat: f64,
    /// Hub radius at the throat \[m\].
    pub radius_hub_throat: f64,
    /// Tip radius at the throat \[m\].
    pub radius_tip_throat: f64,
    /// Shroud radius at the inlet, `tip + clearance` \[m\].
    pub radius_shroud_in: f64,
    /// Shroud radius at the outlet \[m\].
    pub radius_shroud_out: f64,
    /// Shroud radius at the throat \[m\].
    pub radius_shroud_throat: f64,
    /// Hub-to-tip ratio at the inlet.
    pub hub_tip_ratio_in: f64,
    /// Hub-to-tip ratio at the outlet.
    pub hub_tip_ratio_out: f64,
    /// Hub-to-tip ratio at the throat.
    pub hub_tip_ratio_throat: f64,
    /// Annulus area at the inlet, `pi (r_tip^2 - r_hub^2)` \[m^2\].
    pub a_in: f64,
    /// Annulus area at the outlet \[m^2\].
    pub a_out: f64,
    /// Throat area, `2 pi r_mean,throat h_throat o / s` \[m^2\].
    pub a_throat: f64,
    /// Mean blade height, `(h_in + h_out) / 2` \[m\].
    pub height: f64,
    /// Blade height at the inlet \[m\].
    pub height_in: f64,
    /// Blade height at the outlet \[m\].
    pub height_out: f64,
    /// Blade height at the throat \[m\].
    pub height_throat: f64,
    /// Flaring angle, `atan((h_out - h_in) / c_ax / 2)` \[deg\].
    pub flaring_angle: f64,
    /// `height / chord`.
    pub aspect_ratio: f64,
    /// `pitch / chord`.
    pub pitch_chord_ratio: f64,
    /// `1 / (pitch / chord)`.
    pub solidity: f64,
    /// `maximum_thickness / chord`.
    pub maximum_thickness_chord_ratio: f64,
    /// `trailing_edge_thickness / opening`.
    pub trailing_edge_thickness_opening_ratio: f64,
    /// `tip_clearance / height`.
    pub tip_clearance_height_ratio: f64,
    /// `leading_edge_diameter / chord`.
    pub leading_edge_diameter_chord_ratio: f64,
    /// Gauging angle, `acos(A_throat / A_out)`, signed `(-1)^i` by the
    /// cascade's position \[deg\].
    pub gauging_angle: f64,
}

/// The whole machine after `calculate_full_geometry`.
#[derive(Debug, Clone, PartialEq)]
pub struct TurbineGeometry {
    /// The blade rows, in flow order.
    pub cascades: Vec<CascadeGeometry>,
    /// `number_of_stages`: `n / 2` for an even number of cascades `n`,
    /// `(n - 1) / 2` for an odd one, and 0 for a single cascade.
    pub number_of_stages: usize,
}

/// `calculate_throat_radius`: `(1 - f) r_in + f r_out`.
pub fn throat_radius(radius_in: f64, radius_out: f64, throat_location_fraction: f64) -> f64 {
    (1.0 - throat_location_fraction) * radius_in + throat_location_fraction * radius_out
}

/// `math.cosd`: `cos(x pi / 180)`, in upstream's operation order.
pub(crate) fn cosd(x: f64) -> f64 {
    (x * core::f64::consts::PI / 180.0).r_cos()
}

/// `math.sind`: `sin(x pi / 180)`.
pub(crate) fn sind(x: f64) -> f64 {
    (x * core::f64::consts::PI / 180.0).r_sin()
}

/// `math.tand`: `tan(x pi / 180)`.
pub(crate) fn tand(x: f64) -> f64 {
    (x * core::f64::consts::PI / 180.0).r_tan()
}

/// `math.arccosd`: `acos(x) 180 / pi`.
pub(crate) fn arccosd(x: f64) -> f64 {
    x.r_acos() * 180.0 / core::f64::consts::PI
}

/// `math.arcsind`: `asin(x) 180 / pi`.
pub(crate) fn arcsind(x: f64) -> f64 {
    x.r_asin() * 180.0 / core::f64::consts::PI
}

/// `math.arctand`: `atan(x) 180 / pi`.
pub(crate) fn arctand(x: f64) -> f64 {
    x.r_atan() * 180.0 / core::f64::consts::PI
}

impl TurbineGeometry {
    /// Validate the rows (`validate_turbine_geometry`) and derive every
    /// quantity (`calculate_full_geometry`).
    ///
    /// # Errors
    ///
    /// [`TampinesError::InvalidInput`] for no cascades, a row order other
    /// than stator, rotor, stator, ... (upstream assumes it), a negative
    /// non-angle input (upstream's check), or a non-finite input.
    pub fn new(inputs: &[CascadeGeometryInput]) -> Result<Self, TampinesError> {
        if inputs.is_empty() {
            return Err(TampinesError::InvalidInput(String::from(
                "a turbine needs at least one cascade",
            )));
        }
        let mut cascades = Vec::with_capacity(inputs.len());
        for (i, input) in inputs.iter().enumerate() {
            let expected = if i % 2 == 0 { CascadeType::Stator } else { CascadeType::Rotor };
            if input.cascade_type != expected {
                return Err(TampinesError::InvalidInput(format!(
                    "cascade {i} is a {:?}; TurboFlow's flow model spins cascade i at omega * (i % 2), \
                     so the rows must alternate stator, rotor, ...",
                    input.cascade_type
                )));
            }
            match CascadeGeometry::from_input(input, i) {
                Ok(c) => cascades.push(c),
                Err(e) => return Err(e),
            }
        }
        let n = cascades.len();
        let number_of_stages = if n > 1 {
            if n % 2 == 0 { n / 2 } else { (n - 1) / 2 }
        } else {
            0
        };
        Ok(Self { cascades, number_of_stages })
    }

    /// The number of cascades.
    pub fn number_of_cascades(&self) -> usize {
        self.cascades.len()
    }
}

impl CascadeGeometry {
    /// Upstream's per-cascade arithmetic, for the cascade at `index` (its
    /// position sets the gauging angle's sign).
    fn from_input(g: &CascadeGeometryInput, index: usize) -> Result<Self, TampinesError> {
        let m = |l: Length| l.get::<meter>();
        let d = |a: Angle| a.get::<degree>();
        let radius_hub_in = m(g.radius_hub_in);
        let radius_hub_out = m(g.radius_hub_out);
        let radius_tip_in = m(g.radius_tip_in);
        let radius_tip_out = m(g.radius_tip_out);
        let pitch = m(g.pitch);
        let chord = m(g.chord);
        let stagger_angle = d(g.stagger_angle);
        let opening = m(g.opening);
        let leading_edge_angle = d(g.leading_edge_angle);
        let leading_edge_wedge_angle = d(g.leading_edge_wedge_angle);
        let leading_edge_diameter = m(g.leading_edge_diameter);
        let trailing_edge_thickness = m(g.trailing_edge_thickness);
        let maximum_thickness = m(g.maximum_thickness);
        let tip_clearance = m(g.tip_clearance);
        let throat_frac = g.throat_location_fraction.get::<ratio>();

        // `validate_turbine_geometry`: non-angle inputs must be non-negative.
        let non_angle = [
            ("radius_hub_in", radius_hub_in),
            ("radius_hub_out", radius_hub_out),
            ("radius_tip_in", radius_tip_in),
            ("radius_tip_out", radius_tip_out),
            ("pitch", pitch),
            ("chord", chord),
            ("opening", opening),
            ("leading_edge_wedge_angle", leading_edge_wedge_angle),
            ("leading_edge_diameter", leading_edge_diameter),
            ("trailing_edge_thickness", trailing_edge_thickness),
            ("maximum_thickness", maximum_thickness),
            ("tip_clearance", tip_clearance),
            ("throat_location_fraction", throat_frac),
        ];
        for (name, v) in non_angle {
            if !v.is_finite() || v < 0.0 {
                return Err(TampinesError::InvalidInput(format!(
                    "cascade {index}: '{name}' must be a non-negative number, got {v}"
                )));
            }
        }
        for (name, v) in [("stagger_angle", stagger_angle), ("leading_edge_angle", leading_edge_angle)] {
            if !v.is_finite() {
                return Err(TampinesError::InvalidInput(format!(
                    "cascade {index}: '{name}' must be finite, got {v}"
                )));
            }
        }

        // `calculate_full_geometry`, line for line.
        let radius_hub_throat = throat_radius(radius_hub_in, radius_hub_out, throat_frac);
        let radius_tip_throat = throat_radius(radius_tip_in, radius_tip_out, throat_frac);
        let radius_shroud_in = radius_tip_in + tip_clearance;
        let radius_shroud_out = radius_tip_out + tip_clearance;
        let radius_shroud_throat = throat_radius(radius_shroud_in, radius_shroud_out, throat_frac);
        let radius_mean_in = (radius_tip_in + radius_hub_in) / 2.0;
        let radius_mean_out = (radius_tip_out + radius_hub_out) / 2.0;
        let radius_mean_throat = throat_radius(radius_mean_in, radius_mean_out, throat_frac);
        let hub_tip_ratio_in = radius_hub_in / radius_tip_in;
        let hub_tip_ratio_out = radius_hub_out / radius_tip_out;
        let hub_tip_ratio_throat = radius_hub_throat / radius_tip_throat;
        let height_in = radius_tip_in - radius_hub_in;
        let height_out = radius_tip_out - radius_hub_out;
        let height_throat = radius_tip_throat - radius_hub_throat;
        let height = (height_in + height_out) / 2.0;
        let pi = core::f64::consts::PI;
        let a_in = pi * (radius_tip_in * radius_tip_in - radius_hub_in * radius_hub_in);
        let a_out = pi * (radius_tip_out * radius_tip_out - radius_hub_out * radius_hub_out);
        let a_throat = 2.0 * pi * radius_mean_throat * height_throat * opening / pitch;
        let sign = if index % 2 == 0 { 1.0 } else { -1.0 };
        let gauging_angle = arccosd(a_throat / a_out) * sign;
        let axial_chord = chord * cosd(stagger_angle);
        let flaring_angle = arctand((height_out - height_in) / axial_chord / 2.0);
        let aspect_ratio = height / chord;
        let pitch_chord_ratio = pitch / chord;
        let solidity = 1.0 / pitch_chord_ratio;
        let maximum_thickness_chord_ratio = maximum_thickness / chord;
        let trailing_edge_thickness_opening_ratio = trailing_edge_thickness / opening;
        let tip_clearance_height_ratio = tip_clearance / height;
        let leading_edge_diameter_chord_ratio = leading_edge_diameter / chord;

        Ok(Self {
            cascade_type: g.cascade_type,
            radius_hub_in,
            radius_hub_out,
            radius_tip_in,
            radius_tip_out,
            pitch,
            chord,
            stagger_angle,
            opening,
            leading_edge_angle,
            leading_edge_wedge_angle,
            leading_edge_diameter,
            trailing_edge_thickness,
            maximum_thickness,
            tip_clearance,
            throat_location_fraction: throat_frac,
            axial_chord,
            radius_mean_in,
            radius_mean_out,
            radius_mean_throat,
            radius_hub_throat,
            radius_tip_throat,
            radius_shroud_in,
            radius_shroud_out,
            radius_shroud_throat,
            hub_tip_ratio_in,
            hub_tip_ratio_out,
            hub_tip_ratio_throat,
            a_in,
            a_out,
            a_throat,
            height,
            height_in,
            height_out,
            height_throat,
            flaring_angle,
            aspect_ratio,
            pitch_chord_ratio,
            solidity,
            maximum_thickness_chord_ratio,
            trailing_edge_thickness_opening_ratio,
            tip_clearance_height_ratio,
            leading_edge_diameter_chord_ratio,
            gauging_angle,
        })
    }

    /// The derived quantity named as in upstream's `geometry` dict, for the
    /// differential tests. `None` for a name this type does not carry.
    pub fn get(&self, key: &str) -> Option<f64> {
        let v = match key {
            "radius_hub_in" => self.radius_hub_in,
            "radius_hub_out" => self.radius_hub_out,
            "radius_tip_in" => self.radius_tip_in,
            "radius_tip_out" => self.radius_tip_out,
            "pitch" => self.pitch,
            "chord" => self.chord,
            "stagger_angle" => self.stagger_angle,
            "opening" => self.opening,
            "leading_edge_angle" => self.leading_edge_angle,
            "leading_edge_wedge_angle" => self.leading_edge_wedge_angle,
            "leading_edge_diameter" => self.leading_edge_diameter,
            "trailing_edge_thickness" => self.trailing_edge_thickness,
            "maximum_thickness" => self.maximum_thickness,
            "tip_clearance" => self.tip_clearance,
            "throat_location_fraction" => self.throat_location_fraction,
            "axial_chord" => self.axial_chord,
            "radius_mean_in" => self.radius_mean_in,
            "radius_mean_out" => self.radius_mean_out,
            "radius_mean_throat" => self.radius_mean_throat,
            "radius_hub_throat" => self.radius_hub_throat,
            "radius_tip_throat" => self.radius_tip_throat,
            "radius_shroud_in" => self.radius_shroud_in,
            "radius_shroud_out" => self.radius_shroud_out,
            "radius_shroud_throat" => self.radius_shroud_throat,
            "hub_tip_ratio_in" => self.hub_tip_ratio_in,
            "hub_tip_ratio_out" => self.hub_tip_ratio_out,
            "hub_tip_ratio_throat" => self.hub_tip_ratio_throat,
            "A_in" => self.a_in,
            "A_out" => self.a_out,
            "A_throat" => self.a_throat,
            "height" => self.height,
            "height_in" => self.height_in,
            "height_out" => self.height_out,
            "height_throat" => self.height_throat,
            "flaring_angle" => self.flaring_angle,
            "aspect_ratio" => self.aspect_ratio,
            "pitch_chord_ratio" => self.pitch_chord_ratio,
            "solidity" => self.solidity,
            "maximum_thickness_chord_ratio" => self.maximum_thickness_chord_ratio,
            "trailing_edge_thickness_opening_ratio" => self.trailing_edge_thickness_opening_ratio,
            "tip_clearance_height_ratio" => self.tip_clearance_height_ratio,
            "leading_edge_diameter_chord_ratio" => self.leading_edge_diameter_chord_ratio,
            "gauging_angle" => self.gauging_angle,
            _ => return None,
        };
        Some(v)
    }
}

/// Build a [`CascadeGeometryInput`] from upstream's units (metres and
/// degrees), as the reference files and TurboFlow's YAML give them.
#[allow(clippy::too_many_arguments)]
pub fn input_from_upstream_units(
    cascade_type: CascadeType,
    radius_hub_in_m: f64,
    radius_hub_out_m: f64,
    radius_tip_in_m: f64,
    radius_tip_out_m: f64,
    pitch_m: f64,
    chord_m: f64,
    stagger_angle_deg: f64,
    opening_m: f64,
    leading_edge_angle_deg: f64,
    leading_edge_wedge_angle_deg: f64,
    leading_edge_diameter_m: f64,
    trailing_edge_thickness_m: f64,
    maximum_thickness_m: f64,
    tip_clearance_m: f64,
    throat_location_fraction: f64,
) -> CascadeGeometryInput {
    let l = Length::new::<meter>;
    let a = Angle::new::<degree>;
    CascadeGeometryInput {
        cascade_type,
        radius_hub_in: l(radius_hub_in_m),
        radius_hub_out: l(radius_hub_out_m),
        radius_tip_in: l(radius_tip_in_m),
        radius_tip_out: l(radius_tip_out_m),
        pitch: l(pitch_m),
        chord: l(chord_m),
        stagger_angle: a(stagger_angle_deg),
        opening: l(opening_m),
        leading_edge_angle: a(leading_edge_angle_deg),
        leading_edge_wedge_angle: a(leading_edge_wedge_angle_deg),
        leading_edge_diameter: l(leading_edge_diameter_m),
        trailing_edge_thickness: l(trailing_edge_thickness_m),
        maximum_thickness: l(maximum_thickness_m),
        tip_clearance: l(tip_clearance_m),
        throat_location_fraction: Ratio::new::<ratio>(throat_location_fraction),
    }
}

#[cfg(test)]
#[path = "geometry_tests.rs"]
mod tests;
