// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>
//   Upstream files:   src/package.h, src/package.cc
//   Upstream commit:  d4faab7ce0566ccb8febfcf50915cdeedee59db0
//   Upstream licence: BSD-3-Clause
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group. All rights reserved.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! Packages and transport units: upstream `Package` and `TransportUnit`
//! (gh:#2017).
//!
//! A [`Package`] discretises a quantity of material into package-sized
//! pieces ([`Package::get_fill_mass`]); a [`TransportUnit`] limits how many
//! packages may ship at once ([`TransportUnit::max_shippable_packages`]).
//! Both are registered on the [`Context`](crate::context::Context) by name and
//! used by CYCAMORE `Source` and the toolkit `MatlSellPolicy` when they bid and
//! trade. The defaults — [`Package::unpackaged`] (fill 0 to `f64::MAX`,
//! strategy `first`) and [`TransportUnit::unrestricted`] — reproduce an
//! unpackaged trade exactly.
//!
//! Quantities are kilograms for packages and dimensionless package counts for
//! transport units.
//!
//! # Differences from upstream
//!
//! - ~~**`uniform` and `normal` package strategies are accepted at creation but
//!   [`get_fill_mass`](Package::get_fill_mass) refuses them** with an error
//!   naming gh:#2016~~ **CORRECTED 2026-12-01 (gh:#2016):** they are ported.
//!   As upstream's `SetDistribution`, a `uniform` package draws fills from a
//!   `UniformDoubleDist(fill_min, fill_max)` and a `normal` one from a
//!   `NormalDoubleDist((fill_min + fill_max) / 2, (fill_max - fill_min) / 6,
//!   fill_min, fill_max)`, on the simulation's one stream, which
//!   [`get_fill_mass`](Package::get_fill_mass) therefore takes.
//! - **Conversions that are undefined behaviour in ISO C++ are reproduced as
//!   x86-64 executes them**, because that is what the reference build does:
//!   a `double` → `int` conversion of NaN or of a value outside `int`'s range
//!   gives `INT_MIN` ([`cvt_i32`]), and `int` overflow wraps. Both decide
//!   whether upstream throws (`ExceedsSplitLimits`) in edge cases such as a
//!   zero quantity, so they are part of the behaviour, not an accident of it.
//! - **An integer division by zero** — a `equal`/`hybrid` transport unit with
//!   `fill_min` 0 — kills upstream with `SIGFPE`; here it is an error.
//! - Upstream logs a warning above `SplitWarn()` packages; there is no logger.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use petir::real::Real;

use crate::error::{CyclusError, Result};
use crate::limits::EPS_RSRC;
use crate::random::{DoubleDist, RandomNumberGenerator};

/// Upstream `Package::unpackaged_name()`.
pub const UNPACKAGED: &str = "unpackaged";
/// Upstream `TransportUnit::unrestricted_name()`.
pub const UNRESTRICTED: &str = "unrestricted";

/// A `double` → `int` conversion as x86-64's `cvttsd2si` performs it: truncate
/// toward zero, and `INT_MIN` for NaN or for anything outside `int`'s range.
///
/// ISO C++ leaves the out-of-range case undefined; the reference build runs on
/// x86-64, where this is the result, and upstream's `ExceedsSplitLimits` then
/// sees `INT_MIN` and throws. Rust's `as` would saturate instead and change
/// which inputs throw.
#[must_use]
pub fn cvt_i32(x: f64) -> i32 {
    if x.is_nan() || x >= 2_147_483_648.0 || x < -2_147_483_648.0 {
        i32::MIN
    } else {
        // In range, so the cast is the truncation.
        #[allow(clippy::cast_possible_truncation)]
        let v = x as i32;
        v
    }
}

/// `std::min(a, b)` for doubles: `(b < a) ? b : a`.
fn std_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// `std::max(a, b)` for doubles: `(a < b) ? b : a`.
fn std_max(a: f64, b: f64) -> f64 {
    if a < b {
        b
    } else {
        a
    }
}

/// How a [`Package`] divides a quantity. Upstream's strategy string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageStrategy {
    /// Fill each package to the maximum; one partial package for the rest.
    First,
    /// Fill every package to the same mass where that is possible.
    Equal,
    /// Random fills from `UniformDoubleDist(fill_min, fill_max)`, `[min, max)`.
    Uniform,
    /// Random fills from `NormalDoubleDist((min + max) / 2, (max - min) / 6,
    /// min, max)`.
    Normal,
}

impl PackageStrategy {
    /// Parses upstream's strategy string. Upstream `IsValidStrategy`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for anything but `first`, `equal`, `uniform`,
    /// `normal` (upstream "Invalid strategy for package").
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "first" => Ok(Self::First),
            "equal" => Ok(Self::Equal),
            "uniform" => Ok(Self::Uniform),
            "normal" => Ok(Self::Normal),
            _ => Err(CyclusError::Value("invalid strategy for package")),
        }
    }

    /// Upstream's string for this strategy.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Equal => "equal",
            Self::Uniform => "uniform",
            Self::Normal => "normal",
        }
    }
}

/// Upstream `Package::SplitWarn()`: the package count above which upstream
/// logs a warning.
pub const SPLIT_WARN: i32 = 100_000;

/// Upstream `Package::SplitLimit()`: `INT_MAX / 10`, the most packages one
/// call may create.
pub const SPLIT_LIMIT: i32 = i32::MAX / 10;

/// Upstream `Package::ExceedsSplitLimits`.
///
/// # Errors
///
/// [`CyclusError::Value`] when `pkgs` exceeds [`SPLIT_LIMIT`] or is below
/// `0.9 · INT_MIN` (upstream's overflow test).
pub fn exceeds_split_limits(pkgs: i32) -> Result<()> {
    if pkgs > SPLIT_LIMIT || f64::from(pkgs) < 0.9 * f64::from(i32::MIN) {
        return Err(CyclusError::Value(
            "Resource::Package() cannot package into more than SplitLimit() items at once",
        ));
    }
    Ok(())
}

/// A package type: the fill limits, in kilograms, and the strategy. Upstream
/// `Package`.
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    name: String,
    fill_min: f64,
    fill_max: f64,
    strategy: PackageStrategy,
    /// Upstream `dist_`, set by `SetDistribution` for the random strategies.
    dist: Option<DoubleDist>,
}

/// Upstream `Package::SetDistribution`.
///
/// # Errors
///
/// [`CyclusError::Value`] from `NormalDoubleDist` when a `normal` package has
/// `fill_min == fill_max` (upstream throws from the constructor).
fn set_distribution(strategy: PackageStrategy, fill_min: f64, fill_max: f64) -> Result<Option<DoubleDist>> {
    match strategy {
        PackageStrategy::Uniform => Ok(Some(DoubleDist::uniform(fill_min, fill_max))),
        PackageStrategy::Normal => {
            match DoubleDist::normal((fill_min + fill_max) / 2.0, (fill_max - fill_min) / 6.0, fill_min, fill_max) {
                Ok(d) => Ok(Some(d)),
                Err(e) => Err(e),
            }
        }
        PackageStrategy::First | PackageStrategy::Equal => Ok(None),
    }
}

impl Package {
    /// Upstream `Package::Create(name, fill_min, fill_max, strategy)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if a limit is negative, if `fill_min >
    /// fill_max`, if the strategy is not one of upstream's four, or if `name`
    /// is [`UNPACKAGED`] (upstream: "can't create a new package with name
    /// 'unpackaged'", since the singleton always exists by then).
    pub fn create(name: &str, fill_min: f64, fill_max: f64, strategy: &str) -> Result<Self> {
        if fill_min < 0.0 || fill_max < 0.0 {
            return Err(CyclusError::Value("fill_min and fill_max must be non-negative"));
        }
        if fill_min > fill_max {
            return Err(CyclusError::Value(
                "fill_min must be less than or equal to fill_max",
            ));
        }
        if name == UNPACKAGED {
            return Err(CyclusError::Value(
                "can't create a new package with name 'unpackaged'",
            ));
        }
        let strategy = match PackageStrategy::parse(strategy) {
            Ok(s) => s,
            Err(e) => return Err(e),
        };
        let dist = match set_distribution(strategy, fill_min, fill_max) {
            Ok(d) => d,
            Err(e) => return Err(e),
        };
        Ok(Self {
            name: name.to_string(),
            fill_min,
            fill_max,
            strategy,
            dist,
        })
    }

    /// The default package: `"unpackaged"`, fill 0 to `f64::MAX`, `first`.
    /// Upstream `Package::unpackaged()`.
    #[must_use]
    pub fn unpackaged() -> Self {
        Self {
            name: UNPACKAGED.to_string(),
            fill_min: 0.0,
            fill_max: f64::MAX,
            strategy: PackageStrategy::First,
            dist: None,
        }
    }

    /// The package name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The minimum fill, kg.
    #[must_use]
    pub fn fill_min(&self) -> f64 {
        self.fill_min
    }

    /// The maximum fill, kg.
    #[must_use]
    pub fn fill_max(&self) -> f64 {
        self.fill_max
    }

    /// The fill strategy.
    #[must_use]
    pub fn strategy(&self) -> PackageStrategy {
        self.strategy
    }

    /// The package fills `qty` kilograms divides into, in kilograms. Upstream
    /// `Package::GetFillMass`.
    ///
    /// Empty when less than one minimum fill is available (`qty − fill_min <
    /// −eps_rsrc`). `first` fills to `min(qty, fill_max)`; `equal` fills
    /// `ceil(qty/fill_max)` packages equally when `floor(qty/fill_min)` is at
    /// least that many, and otherwise to the maximum. Any remainder of at least
    /// `max(eps_rsrc, fill_min)` becomes one more, partial, package. The
    /// operations are upstream's, in upstream's order.
    ///
    /// # Errors
    ///
    /// - [`CyclusError::Value`] from upstream's `ExceedsSplitLimits` — note
    ///   this includes a zero `qty` with `fill_min` 0, where `floor(0/0)` is
    ///   `INT_MIN` on the reference platform ([`cvt_i32`]).
    ///
    /// For `uniform` and `normal`, while at least `max(eps_rsrc, fill_max)`
    /// remains, a fill is drawn from the package's distribution on `rng` and
    /// pushed (upstream's loop); the remainder is handled as above.
    pub fn get_fill_mass(&self, qty: f64, rng: &mut RandomNumberGenerator) -> Result<Vec<f64>> {
        self.fill_mass(qty, Some(rng))
    }

    /// [`get_fill_mass`](Self::get_fill_mass) where upstream guarantees a
    /// deterministic strategy (`MatlSellPolicy::set_package` refuses the
    /// random ones before it calls `GetFillMass`), so no generator is needed.
    ///
    /// # Errors
    ///
    /// As [`get_fill_mass`](Self::get_fill_mass), and
    /// [`CyclusError::State`] for a random strategy.
    pub fn get_fill_mass_deterministic(&self, qty: f64) -> Result<Vec<f64>> {
        self.fill_mass(qty, None)
    }

    fn fill_mass(&self, qty: f64, rng: Option<&mut RandomNumberGenerator>) -> Result<Vec<f64>> {
        let mut qty = qty;
        let mut packages: Vec<f64> = Vec::new();
        if (qty - self.fill_min) < -EPS_RSRC {
            return Ok(packages);
        }

        match exceeds_split_limits(cvt_i32(qty / self.fill_max)) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }

        let fill_mass = match self.strategy {
            PackageStrategy::First => self.fill_max,
            PackageStrategy::Equal => {
                let num_min_fill = cvt_i32(<f64 as Real>::floor(qty / self.fill_min));
                let num_max_fill = cvt_i32(<f64 as Real>::ceil(qty / self.fill_max));
                if num_min_fill >= num_max_fill {
                    qty / f64::from(num_max_fill)
                } else {
                    self.fill_max
                }
            }
            PackageStrategy::Uniform | PackageStrategy::Normal => {
                // only use random if a full package amount is available. if
                // less than one full amount is available, below will fill a
                // partial package (no random).
                let Some(rng) = rng else {
                    return Err(CyclusError::State(
                        "a random package strategy needs the random-number generator",
                    ));
                };
                let Some(dist) = self.dist else {
                    return Err(CyclusError::State("a random package has no distribution"));
                };
                while qty >= std_max(EPS_RSRC, self.fill_max) {
                    let fill_mass = dist.sample(rng);
                    packages.push(fill_mass);
                    qty -= fill_mass;
                }
                return self.finish(qty, packages);
            }
        };

        let fill_mass = std_min(qty, fill_mass);
        let num_at_fill_mass = cvt_i32(<f64 as Real>::floor(qty / fill_mass));
        match exceeds_split_limits(num_at_fill_mass) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        // exceeds_split_limits passed, so the count is in [0, SPLIT_LIMIT]
        // unless it is a small negative, which `assign` would reject too.
        let n = match usize::try_from(num_at_fill_mass) {
            Ok(n) => n,
            Err(_) => return Err(CyclusError::Value("negative package count")),
        };
        packages.resize(n, fill_mass);
        qty -= f64::from(num_at_fill_mass) * fill_mass;
        self.finish(qty, packages)
    }

    /// The end of upstream `GetFillMass`, shared by every strategy: one more,
    /// partial, package for a remainder of at least `max(eps_rsrc,
    /// fill_min)`, then the split-limit check.
    fn finish(&self, qty: f64, mut packages: Vec<f64>) -> Result<Vec<f64>> {
        if qty >= std_max(EPS_RSRC, self.fill_min) {
            // leftover material is enough to fill one more partial package.
            packages.push(qty);
        }

        let len = match i32::try_from(packages.len()) {
            Ok(n) => n,
            Err(_) => i32::MAX,
        };
        match exceeds_split_limits(len) {
            Ok(()) => {}
            Err(e) => return Err(e),
        }
        Ok(packages)
    }
}

/// How a [`TransportUnit`] groups packages. Upstream's strategy string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportStrategy {
    /// Ship only full transport units.
    First,
    /// Fill every unit with the same number of packages where possible.
    Equal,
    /// Repeatedly fill units, the remainder at least the minimum.
    Hybrid,
}

impl TransportStrategy {
    /// Parses upstream's strategy string.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for anything but `first`, `equal`, `hybrid`
    /// (upstream "Invalid strategy for transport unit").
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "first" => Ok(Self::First),
            "equal" => Ok(Self::Equal),
            "hybrid" => Ok(Self::Hybrid),
            _ => Err(CyclusError::Value("invalid strategy for transport unit")),
        }
    }

    /// Upstream's string for this strategy.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Equal => "equal",
            Self::Hybrid => "hybrid",
        }
    }
}

/// A transport unit type: how many packages fit in one, and the strategy.
/// Upstream `TransportUnit`.
#[derive(Debug, Clone, PartialEq)]
pub struct TransportUnit {
    name: String,
    fill_min: i32,
    fill_max: i32,
    strategy: TransportStrategy,
}

impl TransportUnit {
    /// Upstream `TransportUnit::Create(name, fill_min, fill_max, strategy)`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] if a limit is negative, if `fill_min >
    /// fill_max`, if the strategy is unknown, or if `name` is
    /// [`UNRESTRICTED`]. (Upstream throws for the reserved name only once the
    /// singleton exists; otherwise a user unit of that name is shadowed by
    /// the singleton in every lookup. Refusing it always is a hardening.)
    pub fn create(name: &str, fill_min: i32, fill_max: i32, strategy: &str) -> Result<Self> {
        if fill_min < 0 || fill_max < 0 {
            return Err(CyclusError::Value("fill_min and fill_max must be non-negative"));
        }
        if fill_min > fill_max {
            return Err(CyclusError::Value(
                "fill_min must be less than or equal to fill_max",
            ));
        }
        if name == UNRESTRICTED {
            return Err(CyclusError::Value(
                "can't create a new transport unit with name 'unrestricted'",
            ));
        }
        let strategy = match TransportStrategy::parse(strategy) {
            Ok(s) => s,
            Err(e) => return Err(e),
        };
        Ok(Self {
            name: name.to_string(),
            fill_min,
            fill_max,
            strategy,
        })
    }

    /// The default transport unit: `"unrestricted"`, fill 0 to `INT_MAX`,
    /// `hybrid`. Upstream `TransportUnit::unrestricted()`.
    #[must_use]
    pub fn unrestricted() -> Self {
        Self {
            name: UNRESTRICTED.to_string(),
            fill_min: 0,
            fill_max: i32::MAX,
            strategy: TransportStrategy::Hybrid,
        }
    }

    /// The transport unit name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The minimum number of packages per unit.
    #[must_use]
    pub fn fill_min(&self) -> i32 {
        self.fill_min
    }

    /// The maximum number of packages per unit.
    #[must_use]
    pub fn fill_max(&self) -> i32 {
        self.fill_max
    }

    /// The fill strategy.
    #[must_use]
    pub fn strategy(&self) -> TransportStrategy {
        self.strategy
    }

    /// Packages per transport unit for `qty` packages. Upstream
    /// `TransportUnit::GetTransportUnitFill`.
    ///
    /// # Errors
    ///
    /// [`CyclusError::Value`] for `equal`/`hybrid` with `fill_min` 0 and
    /// `qty ≥ 0`: upstream divides by zero (`SIGFPE`).
    pub fn get_transport_unit_fill(&self, qty: i32) -> Result<i32> {
        if qty < self.fill_min {
            return Ok(0);
        }
        match self.strategy {
            TransportStrategy::First => Ok(self.fill_max),
            TransportStrategy::Equal | TransportStrategy::Hybrid => {
                let num_at_min_fill = match qty.checked_div(self.fill_min) {
                    Some(v) => v,
                    None => {
                        return Err(CyclusError::Value(
                            "transport unit fill_min 0 divides by zero (upstream SIGFPE)",
                        ));
                    }
                };
                // int overflow wraps on the reference platform.
                let num_at_max_fill = match qty
                    .wrapping_add(self.fill_max)
                    .wrapping_sub(1)
                    .checked_div(self.fill_max)
                {
                    Some(v) => v,
                    None => {
                        return Err(CyclusError::Value(
                            "transport unit fill_max 0 divides by zero (upstream SIGFPE)",
                        ));
                    }
                };
                if num_at_min_fill >= num_at_max_fill {
                    let dbl_fill_mass = f64::from(qty) / f64::from(num_at_max_fill);
                    return Ok(cvt_i32(<f64 as Real>::floor(dbl_fill_mass)));
                }
                Ok(self.fill_max)
            }
        }
    }

    /// How many of `pkgs` packages may ship. Upstream
    /// `TransportUnit::MaxShippablePackages`.
    ///
    /// The [`unrestricted`](TransportUnit::unrestricted) unit ships all of
    /// them; `first` and `equal` ship whole units only; `hybrid` fills units
    /// repeatedly until fewer than `fill_min` packages are left.
    ///
    /// # Errors
    ///
    /// As [`get_transport_unit_fill`](TransportUnit::get_transport_unit_fill).
    pub fn max_shippable_packages(&self, pkgs: i32) -> Result<i32> {
        let mut pkgs = pkgs;
        if pkgs == 0 || pkgs < self.fill_min {
            return Ok(0);
        }
        if self.name == UNRESTRICTED {
            return Ok(pkgs);
        }
        match self.strategy {
            TransportStrategy::First | TransportStrategy::Equal => {
                let tu_fill = match self.get_transport_unit_fill(pkgs) {
                    Ok(v) => v,
                    Err(e) => return Err(e),
                };
                if tu_fill == 0 {
                    return Ok(0);
                }
                let full = (pkgs / tu_fill).wrapping_mul(tu_fill);
                Ok(if full < pkgs { full } else { pkgs })
            }
            TransportStrategy::Hybrid => {
                let mut shippable: i32 = 0;
                while pkgs > 0 && pkgs >= self.fill_min {
                    let tu_fill = match self.get_transport_unit_fill(pkgs) {
                        Ok(v) => v,
                        Err(e) => return Err(e),
                    };
                    shippable = shippable.wrapping_add(tu_fill);
                    pkgs = pkgs.wrapping_sub(tu_fill);
                }
                Ok(shippable)
            }
        }
    }
}

/// `pkgs.len()` as upstream's `int` argument to `MaxShippablePackages`.
#[must_use]
pub fn count_as_i32(n: usize) -> i32 {
    match i32::try_from(n) {
        Ok(v) => v,
        Err(_) => i32::MAX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::{DoubleDist, RandomNumberGenerator};

    fn pkg(min: f64, max: f64, s: &str) -> Package {
        match Package::create("crate", min, max, s) {
            Ok(p) => p,
            Err(e) => panic!("{e:?}"),
        }
    }

    fn fills(p: &Package, q: f64) -> Vec<f64> {
        match p.get_fill_mass(q, &mut RandomNumberGenerator::new()) {
            Ok(v) => v,
            Err(e) => panic!("{e:?}"),
        }
    }

    fn tu(min: i32, max: i32, s: &str) -> TransportUnit {
        match TransportUnit::create("truck", min, max, s) {
            Ok(t) => t,
            Err(e) => panic!("{e:?}"),
        }
    }

    fn ship(t: &TransportUnit, n: i32) -> i32 {
        match t.max_shippable_packages(n) {
            Ok(v) => v,
            Err(e) => panic!("{e:?}"),
        }
    }

    /// Upstream `package_tests.cc` `GetFillMass` cases and the header's
    /// worked example.
    #[test]
    fn fill_masses_follow_upstream_examples() {
        assert_eq!(fills(&pkg(0.5, 3.0, "first"), 5.0), alloc::vec![3.0, 2.0]);
        assert_eq!(fills(&pkg(0.5, 3.0, "equal"), 5.0), alloc::vec![2.5, 2.5]);
        // header: qty 5, [3, 4] equal: fill to the max, 1 kg unpackaged
        assert_eq!(fills(&pkg(3.0, 4.0, "equal"), 5.0), alloc::vec![4.0]);
        assert!(fills(&pkg(3.0, 4.0, "first"), 2.0).is_empty());
        assert_eq!(fills(&Package::unpackaged(), 7.25), alloc::vec![7.25]);
        // zero with fill_min 0: floor(0/0) is INT_MIN, upstream throws
        assert!(Package::unpackaged().get_fill_mass(0.0, &mut RandomNumberGenerator::new()).is_err());
        // A random strategy needs the generator.
        assert!(pkg(1.0, 2.0, "uniform").get_fill_mass_deterministic(5.0).is_err());
        assert_eq!(pkg(0.5, 3.0, "first").get_fill_mass_deterministic(5.0), Ok(alloc::vec![3.0, 2.0]));
    }

    /// `uniform` and `normal` fills, drawn as upstream's loop draws them:
    /// one sample per full `fill_max` available, then the remainder.
    #[test]
    fn random_fills_follow_upstreams_loop() {
        let mut rng = RandomNumberGenerator::with_seed(5);
        let mut reference = RandomNumberGenerator::with_seed(5);
        let u = DoubleDist::uniform(1.0, 3.0);
        let mut want = alloc::vec::Vec::new();
        let mut left = 10.0;
        while left >= 3.0 {
            let f = u.sample(&mut reference);
            want.push(f);
            left -= f;
        }
        if left >= 1.0 {
            want.push(left);
        }
        assert_eq!(pkg(1.0, 3.0, "uniform").get_fill_mass(10.0, &mut rng), Ok(want));
        assert_eq!(rng, reference);
        // normal: mean 2, sd 1/3, truncated to [1, 3]; below fill_max no draw.
        let n = pkg(1.0, 3.0, "normal");
        let before = rng.clone();
        assert_eq!(n.get_fill_mass(2.5, &mut rng), Ok(alloc::vec![2.5]));
        assert_eq!(rng, before);
        assert!(n.get_fill_mass(9.0, &mut rng).is_ok_and(|v| v.len() >= 3));
        // A normal package with fill_min == fill_max: NormalDoubleDist throws.
        assert!(Package::create("p", 2.0, 2.0, "normal").is_err());
    }

    #[test]
    fn package_creation_is_validated() {
        assert!(Package::create("a", -1.0, 2.0, "first").is_err());
        assert!(Package::create("a", 3.0, 2.0, "first").is_err());
        assert!(Package::create("a", 1.0, 2.0, "spread").is_err());
        assert!(Package::create(UNPACKAGED, 1.0, 2.0, "first").is_err());
        let p = pkg(1.0, 2.0, "normal");
        assert_eq!(p.strategy().as_str(), "normal");
        assert_eq!((p.name(), p.fill_min(), p.fill_max()), ("crate", 1.0, 2.0));
        assert_eq!(PackageStrategy::parse("equal").map(PackageStrategy::as_str), Ok("equal"));
        assert!(exceeds_split_limits(SPLIT_LIMIT + 1).is_err());
        assert!(exceeds_split_limits(i32::MIN).is_err());
        assert_eq!(cvt_i32(f64::NAN), i32::MIN);
        assert_eq!(cvt_i32(3e9), i32::MIN);
        assert_eq!(cvt_i32(-2.7), -2);
    }

    /// Worked by hand from `package.cc`.
    #[test]
    fn shippable_packages_follow_upstream() {
        assert_eq!(ship(&TransportUnit::unrestricted(), 17), 17);
        assert_eq!(ship(&tu(2, 3, "first"), 10), 9);
        assert_eq!(ship(&tu(2, 4, "equal"), 7), 6);
        assert_eq!(ship(&tu(3, 4, "hybrid"), 5), 4);
        assert_eq!(ship(&tu(2, 3, "hybrid"), 7), 7);
        assert_eq!(ship(&tu(1, 2, "first"), 1), 0);
        assert_eq!(ship(&tu(3, 4, "first"), 2), 0);
        assert_eq!(ship(&tu(0, 4, "first"), 0), 0);
        assert!(tu(0, 4, "hybrid").max_shippable_packages(5).is_err());
        assert!(TransportUnit::create("t", 2, 1, "first").is_err());
        assert!(TransportUnit::create("t", -1, 1, "first").is_err());
        assert!(TransportUnit::create("t", 1, 2, "mixed").is_err());
        assert!(TransportUnit::create(UNRESTRICTED, 1, 2, "first").is_err());
        let t = tu(1, 2, "equal");
        assert_eq!((t.name(), t.fill_min(), t.fill_max(), t.strategy().as_str()), ("truck", 1, 2, "equal"));
        assert_eq!(TransportStrategy::parse("hybrid"), Ok(TransportStrategy::Hybrid));
        assert_eq!(count_as_i32(5), 5);
    }
}
