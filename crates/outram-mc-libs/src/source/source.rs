#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
/// External neutron source definition.
///
/// C++ source: `src/source.cpp` (778 LOC), `include/openmc/source.h`.
///
/// An `IndependentSource` is defined by three independent distributions:
///   - Spatial:  where the source particle starts
///   - Energy:   kinetic energy of the source neutron
///   - Angular:  initial direction
///
/// The source is sampled once per source particle at the start of each history.
use crate::geometry::position::{Direction, Position};
use super::angle::AngleDist;

/// A sampled source particle state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceSite {
    pub r: Position,
    pub u: Direction,
    pub e: f64,
    pub wgt: f64,
}

/// Independent (uncorrelated) external source.  Maps to `openmc::IndependentSource`.
#[derive(Debug, Clone)]
pub struct IndependentSource {
    /// Where the source particle starts.
    pub space: super::spatial::SpatialKind,
    /// Its kinetic energy \[eV\].
    pub energy: super::energy::EnergyKind,
    /// Its initial direction.
    pub angle: super::angle::AngleKind,
    /// Source strength, carried into the sampled site's weight.
    pub strength: f64,
    /// Birth time \[s\] (`source.time`), sampled last; `None` is time zero.
    /// Used by [`Self::sample_openmc`] only.
    pub time: Option<super::distribution::Distribution>,
}

impl Default for IndependentSource {
    /// `openmc.IndependentSource()`: a point at the origin, isotropic, a Watt
    /// spectrum (a = 0.988 MeV, b = 2.249/MeV), strength 1.
    fn default() -> Self {
        Self {
            space: super::spatial::SpatialKind::Point(super::spatial::PointSource {
                r: crate::geometry::position::Position::ZERO,
            }),
            energy: super::energy::EnergyKind::Watt(super::energy::WattSpectrum { a: 0.988e6, b: 2.249e-6 }),
            angle: super::angle::AngleKind::Isotropic(super::angle::IsotropicAngle),
            strength: 1.0,
            time: None,
        }
    }
}

impl IndependentSource {
    /// [`Self::default`]; then set what differs, as Python's keywords do:
    /// `IndependentSource::new().space(stats::Box(ll, ur)).energy(stats::Watt(a, b))`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `space=`.
    #[must_use]
    pub fn space(mut self, space: super::spatial::SpatialKind) -> Self {
        self.space = space;
        self
    }

    /// `angle=`.
    #[must_use]
    pub fn angle(mut self, angle: super::angle::AngleKind) -> Self {
        self.angle = angle;
        self
    }

    /// `energy=`: a `stats` distribution or an [`super::energy::EnergyKind`].
    #[must_use]
    pub fn energy(mut self, energy: impl Into<super::energy::EnergyKind>) -> Self {
        self.energy = energy.into();
        self
    }

    /// `strength=`.
    #[must_use]
    pub fn strength(mut self, strength: f64) -> Self {
        self.strength = strength;
        self
    }

    /// `time=`: the birth time distribution \[s\].
    #[must_use]
    pub fn time(mut self, time: super::distribution::Distribution) -> Self {
        self.time = Some(time);
        self
    }

    /// Sample one source particle.
    ///
    /// The site weight is `strength` times the importance weights of the
    /// spatial and energy draws. Those are exactly `1.0` for every
    /// non-`Distribution` variant, so existing sources sample bit-identically
    /// (`x * 1.0 == x`, and the draw order is unchanged).
    pub fn sample(&self, seed: &mut u64) -> SourceSite {
        // gh:#2201: OpenMC's draw order, space, then angle, then energy
        // (`IndependentSource::sample`, `src/source.cpp:396-480`, v0.16.0).
        // ~~Space, energy, angle~~ until 2026-12-24. No angular distribution
        // here depends on the energy.
        let (r, wr) = self.space.sample_weighted(seed);
        let u = self.angle.sample(seed, 0.0);
        let (e, we) = self.energy.sample_weighted(seed);
        SourceSite {
            r,
            u,
            e,
            wgt: self.strength * wr * we,
        }
    }

    /// [`Self::sample`] with OpenMC's spatial rejection: the **position
    /// alone** is redrawn until `inside` accepts it, then angle and energy are
    /// drawn (`IndependentSource::sample` with `constraints_applied`,
    /// `src/source.cpp:408-427`, v0.16.0; a site outside the geometry never
    /// satisfies `satisfies_spatial_constraints`, `:261-269`). gh:#2201.
    ///
    /// # Panics
    ///
    /// After 10000 rejected positions, where upstream `fatal_error`s
    /// (`MAX_SOURCE_REJECTIONS_PER_SAMPLE`): the source does not overlap the
    /// geometry, and any result would be meaningless.
    pub fn sample_inside(&self, seed: &mut u64, inside: impl Fn(crate::geometry::position::Position) -> bool) -> SourceSite {
        for _ in 0..10_000 {
            let (r, wr) = self.space.sample_weighted(seed);
            if inside(r) {
                let u = self.angle.sample(seed, 0.0);
                let (e, we) = self.energy.sample_weighted(seed);
                return SourceSite { r, u, e, wgt: self.strength * wr * we };
            }
        }
        panic!("exceeded 10000 source rejections: the source does not overlap the geometry");
    }

    /// OpenMC's `IndependentSource::sample` (`src/source.cpp`, v0.16.0): the
    /// position is redrawn until `inside` accepts it, then the direction, then
    /// the energy, redrawn until it is below `e_max` (`data::energy_max`).
    /// Returns the site and its birth time. `strength` chooses among sources
    /// and does not weight the site.
    ///
    /// # Panics
    ///
    /// After 1 000 000 rejections, where upstream `fatal_error`s: the source
    /// does not overlap the geometry, or lies above the data.
    pub fn sample_openmc(&self, seed: &mut u64, inside: impl Fn(crate::geometry::position::Position) -> bool, e_max: f64) -> (SourceSite, f64) {
        for _ in 0..1_000_000 {
            let (r, wr) = self.space.sample_weighted(seed);
            if !inside(r) {
                continue;
            }
            let u = self.angle.sample(seed, 0.0);
            for _ in 0..1_000_000 {
                let (e, we) = self.energy.sample_weighted(seed);
                if e < e_max {
                    let (time, wt) = self.time.as_ref().map_or((0.0, 1.0), |t| t.sample(seed));
                    return (SourceSite { r, u, e, wgt: wr * we * wt }, time);
                }
            }
            break;
        }
        panic!("exceeded the maximum number of source rejections");
    }

    /// `n` independent source sites for a **k-eigenvalue initial source**,
    /// drawn from `seed` (advanced in place), in the form
    /// `DistributedPowerIteration::from_initial_source`
    /// (`physics::transport_csg::distributed`) takes. The k-eigenvalue
    /// iteration carries no per-site weight, so importance weights are dropped:
    /// use only unbiased distributions here.
    pub fn sample_initial_source(
        &self,
        n: usize,
        seed: &mut u64,
    ) -> Vec<crate::physics::transport_csg::distributed::SourceSite> {
        (0..n)
            .map(|_| {
                let s = self.sample(seed);
                crate::physics::transport_csg::distributed::SourceSite {
                    r: [s.r.x, s.r.y, s.r.z],
                    u: [s.u.u, s.u.v, s.u.w],
                    e: s.e,
                    delayed_group: None,
                    time: 0.0,
                }
            })
            .collect()
    }
}
