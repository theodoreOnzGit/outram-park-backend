// SPDX-License-Identifier: AGPL-3.0-only
//! Specific heat capacity of graphite from the NIST Chemistry WebBook fit
//! (gh:#2089).
//!
//! Three tutorial and simulator files (tuas tutorial 6, and the FHR
//! simulators v2 and v3 in the digital-twin engine) each carried this
//! correlation as a nested `cp_graphite`; this is the one copy, with their
//! arithmetic unchanged, so each gives the bits it gave before.
//!
//! It is **not** [`super::nuclear_graphite`]'s cp: that one is Butland and
//! Maddison's fit for A3 matrix graphite. The two are different correlations
//! and are not interchangeable without re-measuring what depends on them.

use petir::mathf::RealMath;
use uom::si::f64::{SpecificHeatCapacity, ThermodynamicTemperature};
use uom::si::specific_heat_capacity::calorie_per_gram_kelvin;
use uom::si::thermodynamic_temperature::kelvin;

/// Specific heat capacity of graphite, `cp(T)`.
///
/// NIST Chemistry WebBook, carbon (graphite), CAS 7782-42-5
/// (<https://webbook.nist.gov/cgi/cbook.cgi?ID=C7782425&Mask=2>), "least
/// squares fit of 'best' data":
///
/// `Cp = 0.538657 + 9.11129e-6 T − 90.2725/T − 43449.3/T² + 1.59309e7/T³
/// − 1.43688e9/T⁴` cal/(g K), `T` in K, stated for 250 to 3000 K (the page
/// also says 200 to 3500 K). Outside that range it is extrapolation; no
/// clamp is applied, as none was in the copies.
#[must_use]
pub fn graphite_cp_nist_webbook(t: ThermodynamicTemperature) -> SpecificHeatCapacity {
    let t_kelvin: f64 = t.get::<kelvin>();
    let cp_cal_g_kelvin = 0.538657 + 9.11129e-6 * t_kelvin
        - 90.2725 * t_kelvin.r_powf(-1.0)
        - 43449.3 * t_kelvin.r_powf(-2.0)
        + 1.59309e7 * t_kelvin.r_powf(-3.0)
        - 1.43688e9 * t_kelvin.r_powf(-4.0);
    SpecificHeatCapacity::new::<calorie_per_gram_kelvin>(cp_cal_g_kelvin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uom::si::specific_heat_capacity::joule_per_kilogram_kelvin;

    /// At 300 K the fit gives about 0.17 cal/(g K), i.e. about 710 J/(kg K),
    /// the familiar room-temperature value for graphite (handbook ~709).
    #[test]
    fn room_temperature_cp_is_the_familiar_value() {
        let cp = graphite_cp_nist_webbook(ThermodynamicTemperature::new::<kelvin>(300.0))
            .get::<joule_per_kilogram_kelvin>();
        assert!((cp - 709.0).abs() < 15.0, "cp(300 K) = {cp}");
    }
}
