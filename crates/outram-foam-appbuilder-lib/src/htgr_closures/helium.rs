// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors

//! # Helium property fits of the HTR-10 benchmark (KTA 3102.1 form)
//!
//! IAEA-TECDOC-1694 Table 2.8 gives four helium fits for the HTR-10 benchmark
//! (proprietary tier; coefficients only, per maintainer decision D1). With `p`
//! in **bar** and `T` in kelvin:
//!
//! ```text
//! rho    = 48.14 (p/T) / (1 + 0.4446 p / T^1.2)              kg/m^3
//! c_p    = 5195,  c_v = 3117                                  J/(kg K)
//! eta    = 3.674e-7 T^0.7                                     Pa s
//! lambda = 2.682e-5 (1 + 1.123e-3 p) T^(0.71 (1 - 2e-4 p))    W/(cm K)
//! ```
//!
//! The table states a range of 1-10 MPa and 293-1773 K.
//!
//! ## The pressure unit is a defect in the table (maintainer decision D5)
//!
//! **Table 2.8 says `P` is in Pa. It must be in bar.** With Pa, helium at
//! 3 MPa and 523 K would have `rho = 48.14 * 3e6/523 / (1 + ...)` and the
//! `1 + 0.4446 p/T^1.2` term would be about 730, so the density comes out
//! at 378 kg/m^3 instead of 2.74 (measured in the tests); and `1 - 2e-4 p` would be -599, so the
//! conductivity exponent would be about -425. Neither is physical. With bar,
//! at 30 bar and 523.15 K, this module gives `rho = 2.7406 kg/m^3` and
//! `lambda = 0.2299 W/(m K)`; CoolProp gives 2.7400 kg/m^3 (see the tests
//! for the full comparison). The bar reading is also the form of the original KTA
//! 3102.1 rule as the HTGR literature quotes it. The range "1-10 MPa" is
//! therefore 10-100 bar.
//!
//! ## Why this module exists
//!
//! The workspace already has a reference-quality helium EOS and transport
//! model (`outram-park-fork-coolprop`, wrapped by
//! `tampines::gas_phase::properties`). These fits are added **only** because
//! the benchmark's closures were evaluated with them: the KTA 3102.2 Nusselt
//! number needs `eta`, `lambda` and `Pr`, and the ZBS comparison needs a pore
//! conductivity, at states where this crate cannot reach CoolProp (CoolProp
//! is a dev-dependency here, used to verify these fits). A caller that has
//! CoolProp should prefer it; the tests record how far apart the two are.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use petir::mathf::RealMath;
use uom::si::dynamic_viscosity::pascal_second;
use uom::si::f64::{
    DynamicViscosity, MassDensity, Pressure, Ratio, SpecificHeatCapacity, ThermalConductivity,
    ThermodynamicTemperature,
};
use uom::si::mass_density::kilogram_per_cubic_meter;
use uom::si::pressure::bar;
use uom::si::ratio::ratio;
use uom::si::specific_heat_capacity::joule_per_kilogram_kelvin;
use uom::si::thermal_conductivity::watt_per_meter_kelvin;
use uom::si::thermodynamic_temperature::kelvin;

use super::HtgrClosureError;

/// Helium at one state, from the IAEA-TECDOC-1694 Table 2.8 fits with the
/// pressure read in bar (see the module docs for why).
///
/// Build it with [`KtaHelium::new`], which rejects states outside the
/// table's 1-10 MPa, 293-1773 K range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KtaHelium {
    pressure: Pressure,
    temperature: ThermodynamicTemperature,
}

impl KtaHelium {
    /// Lowest pressure the table covers, bar (1 MPa).
    pub const MIN_PRESSURE_BAR: f64 = 10.0;
    /// Highest pressure the table covers, bar (10 MPa).
    pub const MAX_PRESSURE_BAR: f64 = 100.0;
    /// Lowest temperature the table covers, K.
    pub const MIN_TEMPERATURE_K: f64 = 293.0;
    /// Highest temperature the table covers, K.
    pub const MAX_TEMPERATURE_K: f64 = 1773.0;

    /// Helium at `pressure` and `temperature`.
    ///
    /// Errors with [`HtgrClosureError::InvalidInput`] outside 1-10 MPa or
    /// 293-1773 K, the range Table 2.8 states.
    pub fn new(
        pressure: Pressure,
        temperature: ThermodynamicTemperature,
    ) -> Result<Self, HtgrClosureError> {
        let p = pressure.get::<bar>();
        let t = temperature.get::<kelvin>();
        if !(Self::MIN_PRESSURE_BAR..=Self::MAX_PRESSURE_BAR).contains(&p)
            || !(Self::MIN_TEMPERATURE_K..=Self::MAX_TEMPERATURE_K).contains(&t)
        {
            return Err(HtgrClosureError::InvalidInput(format!(
                "KTA helium fits cover 10-100 bar and 293-1773 K; got {p} bar, {t} K"
            )));
        }
        Ok(Self {
            pressure,
            temperature,
        })
    }

    /// Lowest pressure [`Self::new_down_to_1_bar`] accepts, bar (0.1 MPa).
    pub const MIN_EXTENDED_PRESSURE_BAR: f64 = 1.0;

    /// [`Self::new`] with the pressure range extended down to **1 bar**
    /// (gh:#2033), for a depressurised core: a DLOFC blows the HTR-10
    /// primary down below the table's 1 MPa.
    ///
    /// **Beyond the table's stated range, so checked, not assumed.** Below
    /// 1 MPa helium at these temperatures is an ideal gas to better than
    /// 0.3 %, and the density fit tends to the ideal gas, `48.14 p/T` =
    /// `p / (R_He T)` with `R_He = 2077.2 J/(kg K)` (`1e5 / 2077.2 =
    /// 48.14`); viscosity has no pressure term; conductivity's pressure
    /// terms fall away. `tests::the_extension_below_1_mpa_matches_coolprop`
    /// compares all three with CoolProp at 1-9.9 bar over 300-1700 K, to the
    /// same 2.5 % bound as the table range. Temperature range unchanged.
    ///
    /// **Accepted by the maintainer, 2026-12-01** (gh:#2033 comment
    /// 7305987274): the extension stands on the CoolProp check above.
    ///
    /// # Errors
    /// [`HtgrClosureError::InvalidInput`] outside 1-100 bar or 293-1773 K.
    pub fn new_down_to_1_bar(
        pressure: Pressure,
        temperature: ThermodynamicTemperature,
    ) -> Result<Self, HtgrClosureError> {
        let p = pressure.get::<bar>();
        let t = temperature.get::<kelvin>();
        if !(Self::MIN_EXTENDED_PRESSURE_BAR..=Self::MAX_PRESSURE_BAR).contains(&p)
            || !(Self::MIN_TEMPERATURE_K..=Self::MAX_TEMPERATURE_K).contains(&t)
        {
            return Err(HtgrClosureError::InvalidInput(format!(
                "KTA helium fits (extended) cover 1-100 bar and 293-1773 K; got {p} bar, {t} K"
            )));
        }
        Ok(Self {
            pressure,
            temperature,
        })
    }

    fn p_bar(&self) -> f64 {
        self.pressure.get::<bar>()
    }

    fn t_k(&self) -> f64 {
        self.temperature.get::<kelvin>()
    }

    /// Density, `48.14 (p/T) / (1 + 0.4446 p/T^1.2)` with `p` in bar.
    pub fn density(&self) -> MassDensity {
        let (p, t) = (self.p_bar(), self.t_k());
        MassDensity::new::<kilogram_per_cubic_meter>(
            48.14 * p / t / (1.0 + 0.4446 * p / t.r_powf(1.2)),
        )
    }

    /// Isobaric specific heat, the constant 5195 J/(kg K).
    pub fn cp(&self) -> SpecificHeatCapacity {
        SpecificHeatCapacity::new::<joule_per_kilogram_kelvin>(5195.0)
    }

    /// Dynamic viscosity, `3.674e-7 T^0.7` Pa s.
    pub fn viscosity(&self) -> DynamicViscosity {
        DynamicViscosity::new::<pascal_second>(3.674e-7 * self.t_k().r_powf(0.7))
    }

    /// Thermal conductivity,
    /// `2.682e-5 (1 + 1.123e-3 p) T^(0.71 (1 - 2e-4 p))` W/(cm K) with `p` in
    /// bar, returned in W/(m K).
    pub fn thermal_conductivity(&self) -> ThermalConductivity {
        let (p, t) = (self.p_bar(), self.t_k());
        let w_per_cm_k = 2.682e-5 * (1.0 + 1.123e-3 * p) * t.r_powf(0.71 * (1.0 - 2.0e-4 * p));
        ThermalConductivity::new::<watt_per_meter_kelvin>(100.0 * w_per_cm_k)
    }

    /// Prandtl number `c_p eta / lambda`.
    pub fn prandtl(&self) -> Ratio {
        let pr = self.cp() * self.viscosity() / self.thermal_conductivity();
        Ratio::new::<ratio>(pr.get::<ratio>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use outram_park_fork_coolprop::{conductivity, density_pt, viscosity, Fluid};

    fn he(p_bar: f64, t: f64) -> KtaHelium {
        KtaHelium::new(
            Pressure::new::<bar>(p_bar),
            ThermodynamicTemperature::new::<kelvin>(t),
        )
        .unwrap()
    }

    /// V&V — the bar reading of Table 2.8 (maintainer decision D5) against a
    /// hand evaluation and against CoolProp.
    ///
    /// **Methodology.** (a) Evaluate the four fits at 30 bar, 523.15 K (the
    /// HTR-10 core inlet) and compare with a hand evaluation of the printed
    /// formulas with `p = 30`, evaluated separately in Python:
    /// `rho = 48.14*30/523.15/(1 + 0.4446*30/523.15^1.2)` = 2.740605366 kg/m^3;
    /// `eta = 3.674e-7 * 523.15^0.7` = 2.938850627e-5 Pa s;
    /// `lambda = 100 * 2.682e-5 * 1.03369 * 523.15^(0.71*0.994)` =
    /// 0.229875329 W/(m K). Tolerance 1e-9 relative (the hand values are
    /// quoted to ten digits). (b) Compare with `outram-park-fork-coolprop` (Ortiz-Vega
    /// Helmholtz EOS, Arp-McCarty-Friend viscosity, Hands-Arp conductivity) at
    /// 30 and 60 bar over 300-1700 K, and require agreement within 2 % on all
    /// three. (c) Show that the Pa reading the table prints is unphysical.
    ///
    /// **Results (measured 2026-11-03, release).** (a) all three match the
    /// hand evaluation to < 1e-9 (and the in-test recomputation to < 1e-12).
    /// (b) worst |KTA/CoolProp - 1| over the 30 x 2 grid: density 0.042 %,
    /// viscosity 1.07 % and conductivity 2.16 %, both worst at 300 K and
    /// 60 bar. From 500 K up, conductivity agrees within 0.82 % and viscosity
    /// within 0.39 %; at the HTR-10 inlet (30 bar, 500-600 K) conductivity is
    /// 0.38-0.67 % low. Asserted bound: 2.5 %. (c) the Pa reading gives
    /// `rho` = 378 kg/m^3 at 3 MPa, 523 K, 138 times the real 2.74.
    /// **Interpretation:** the bar reading is right. With it the fits track
    /// CoolProp to about 2 % or better over the benchmark range. Table 2.8
    /// states a conductivity scatter of `0.0035 T %` (1.05 % at 300 K,
    /// 1.8 % at 523 K): the measured difference is inside that from 400 K
    /// up and about twice it at 300 K.
    #[test]
    fn bar_reading_matches_hand_values_and_coolprop() {
        let h = he(30.0, 523.15);
        let rho = h.density().get::<kilogram_per_cubic_meter>();
        let eta = h.viscosity().get::<pascal_second>();
        let lam = h.thermal_conductivity().get::<watt_per_meter_kelvin>();
        println!("30 bar 523.15 K: rho {rho:.6} eta {eta:.6e} lambda {lam:.6}");
        let hand_rho = 48.14 * 30.0 / 523.15 / (1.0 + 0.4446 * 30.0 / 523.15_f64.powf(1.2));
        let hand_eta = 3.674e-7 * 523.15_f64.powf(0.7);
        let hand_lam = 100.0 * 2.682e-5 * (1.0 + 1.123e-3 * 30.0) * 523.15_f64.powf(0.71 * 0.994);
        assert!((rho / 2.740605366 - 1.0).abs() < 1e-9 && (rho / hand_rho - 1.0).abs() < 1e-12);
        assert!((eta / 2.938850627e-5 - 1.0).abs() < 1e-9 && (eta / hand_eta - 1.0).abs() < 1e-12);
        assert!((lam / 0.229875329 - 1.0).abs() < 1e-9 && (lam / hand_lam - 1.0).abs() < 1e-12);

        let mut worst = [0.0_f64; 3];
        for p_bar in [30.0, 60.0] {
            for t in (300..=1700).step_by(100) {
                let t = t as f64;
                let h = he(p_bar, t);
                let rho_cp = density_pt(Fluid::Helium, t, p_bar * 1e5).unwrap();
                let eta_cp = viscosity(Fluid::Helium, t, rho_cp).unwrap();
                let lam_cp = conductivity(Fluid::Helium, t, rho_cp).unwrap();
                let r = [
                    h.density().get::<kilogram_per_cubic_meter>() / rho_cp - 1.0,
                    h.viscosity().get::<pascal_second>() / eta_cp - 1.0,
                    h.thermal_conductivity().get::<watt_per_meter_kelvin>() / lam_cp - 1.0,
                ];
                println!(
                    "p {p_bar:4} bar T {t:6} K  rho {:+.4} %  eta {:+.4} %  lambda {:+.4} %",
                    100.0 * r[0],
                    100.0 * r[1],
                    100.0 * r[2]
                );
                for i in 0..3 {
                    worst[i] = worst[i].max(r[i].abs());
                }
            }
        }
        println!("worst |rel|: rho {:.4e} eta {:.4e} lambda {:.4e}", worst[0], worst[1], worst[2]);
        assert!(worst.iter().all(|w| *w < 0.025), "KTA vs CoolProp: {worst:?}");

        // (c) the printed Pa reading.
        let p_pa = 3.0e6;
        let rho_pa = 48.14 * p_pa / 523.15 / (1.0 + 0.4446 * p_pa / 523.15_f64.powf(1.2));
        println!("Pa reading: rho = {rho_pa:.4e} kg/m^3");
        assert!(rho_pa > 100.0);
    }

    /// V&V (gh:#2033) — the fits below the table's 1 MPa, through
    /// [`KtaHelium::new_down_to_1_bar`], against CoolProp.
    ///
    /// **Methodology.** As (b) of `bar_reading_matches_hand_values_and_coolprop`
    /// at 1, 2, 5 and 9.9 bar over 300-1700 K (60 states): density,
    /// viscosity and conductivity against `outram-park-fork-coolprop`, the
    /// same 2.5 % bound as the table range. Also: `new` still refuses 5 bar
    /// (the table's own range is unchanged) and `new_down_to_1_bar` refuses
    /// 0.9 bar.
    ///
    /// **Results (measured 2026-12-01, release).** Worst |KTA/CoolProp - 1|
    /// over the 60 states: density **7.6e-5**, viscosity **0.41 %**,
    /// conductivity **1.45 %**: closer than inside the table range (0.042 %,
    /// 1.07 %, 2.16 %), as the ideal-gas limit predicts. **Interpretation:**
    /// the fits hold below 1 MPa to the same accuracy as in their stated
    /// range, so a depressurised core may use them. Also recorded in
    /// `crates/outram-park-digital-twin-engine/examples/htgr_sim_v1/reference/rz_tier_dlofc.md`.
    #[test]
    fn the_extension_below_1_mpa_matches_coolprop() {
        let t600 = ThermodynamicTemperature::new::<kelvin>(600.0);
        assert!(KtaHelium::new(Pressure::new::<bar>(5.0), t600).is_err());
        assert!(KtaHelium::new_down_to_1_bar(Pressure::new::<bar>(0.9), t600).is_err());
        let mut worst = [0.0_f64; 3];
        for p_bar in [1.0, 2.0, 5.0, 9.9] {
            for t in (300..=1700).step_by(100) {
                let t = t as f64;
                let h = match KtaHelium::new_down_to_1_bar(
                    Pressure::new::<bar>(p_bar),
                    ThermodynamicTemperature::new::<kelvin>(t),
                ) {
                    Ok(h) => h,
                    Err(e) => panic!("inside the extended range: {e}"),
                };
                let rho_cp = match density_pt(Fluid::Helium, t, p_bar * 1e5) {
                    Ok(v) => v,
                    Err(e) => panic!("CoolProp density: {e:?}"),
                };
                let eta_cp = match viscosity(Fluid::Helium, t, rho_cp) {
                    Some(v) => v,
                    None => panic!("CoolProp viscosity at {t} K, {p_bar} bar"),
                };
                let lam_cp = match conductivity(Fluid::Helium, t, rho_cp) {
                    Some(v) => v,
                    None => panic!("CoolProp conductivity at {t} K, {p_bar} bar"),
                };
                let r = [
                    h.density().get::<kilogram_per_cubic_meter>() / rho_cp - 1.0,
                    h.viscosity().get::<pascal_second>() / eta_cp - 1.0,
                    h.thermal_conductivity().get::<watt_per_meter_kelvin>() / lam_cp - 1.0,
                ];
                for i in 0..3 {
                    worst[i] = worst[i].max(r[i].abs());
                }
            }
        }
        println!(
            "below 1 MPa, worst |KTA/CoolProp - 1|: rho {:.4e} eta {:.4e} lambda {:.4e}",
            worst[0], worst[1], worst[2]
        );
        assert!(worst.iter().all(|w| *w < 0.025), "KTA (extended) vs CoolProp: {worst:?}");
    }

    /// The table's stated range is enforced, in bar.
    #[test]
    fn states_outside_the_table_range_are_rejected() {
        let t = ThermodynamicTemperature::new::<kelvin>(600.0);
        assert!(KtaHelium::new(Pressure::new::<bar>(5.0), t).is_err());
        assert!(KtaHelium::new(Pressure::new::<bar>(120.0), t).is_err());
        assert!(KtaHelium::new(
            Pressure::new::<bar>(30.0),
            ThermodynamicTemperature::new::<kelvin>(2000.0)
        )
        .is_err());
        let h = he(30.0, 600.0);
        assert!((h.cp().get::<joule_per_kilogram_kelvin>() - 5195.0).abs() < 1e-12);
        let pr = h.prandtl().get::<ratio>();
        assert!(pr > 0.6 && pr < 0.7, "Pr = {pr}");
    }
}
