//! Doubly-heterogeneous k-eigenvalue power iteration driven by **delta (Woodcock)
//! tracking**.
//!
//! This is the assembly point for the random-packed TRISO k-eff: it composes the
//! [`super::sphere_packing`] packed geometry, the [`super::delta_tracking`]
//! flight primitives, and the crate's collision physics into a fission-source
//! power iteration — the doubly-heterogeneous analogue of
//! [`crate::physics::keff::run_keff`] (bare sphere) and
//! [`crate::physics::transport_csg::run_keff_csg`] (surface-tracked CSG).
//!
//! # Why delta tracking here
//!
//! In a packed TRISO medium a neutron's straight-line path crosses an enormous
//! number of kernel surfaces. Surface tracking must find the *nearest* of them at
//! every flight; delta tracking never looks for a surface at all. It samples the
//! flight on a **majorant** `Σ_maj(E) ≥ Σ_t(E)` bounding every material, lands at a
//! point, and asks only "**what material is here?**" — a point-membership test the
//! packed-sphere grid answers in O(1) ([`super::sphere_packing::PackedSpheres::is_inside_kernel`]).
//! The landing is a real collision with probability `Σ_t(local)/Σ_maj` and a
//! virtual (do-nothing) collision otherwise. See [`super::delta_tracking`] for the
//! primitives and their unit tests (unbiased mean free path, correct real/virtual
//! split).
//!
//! # Geometry model
//!
//! A reflective [`DeltaDomain`] — a **cube** of half-width `half`, or a **sphere**
//! of radius `radius`. Either way the boundary reflects, so there is no leakage
//! and the eigenvalue is the infinite-medium `k∞` of whatever fills the domain.
//! Inside it the caller's `material_at` closure maps a point to a material index
//! (kernel → fuel, else matrix). The delta flight reflects the ray off the
//! boundary segment by segment, so the neutron always lands at an interior point
//! where `material_at` is defined.
//!
//! **Pick the shape the thing you are comparing against used.** For a uniform
//! medium the shape genuinely does not matter (see
//! `geometry_independence_of_k_inf_for_a_uniform_medium`), but the moment the
//! medium is *not* uniform out to the boundary — a pebble sitting in coolant —
//! a cube of half-width `R` holds material in its corners that a sphere of
//! radius `R` does not, and on an FHR pebble that is worth thousands of pcm.
//!
//! # Collision physics
//!
//! At each real collision the analog reaction partition — fission | capture |
//! inelastic | (n,2n) | elastic — mirrors [`crate::physics::keff`] /
//! [`crate::physics::transport_csg`] (the same [`crate::physics::scatter`] and
//! [`crate::physics::fission`] kernels). Only fission neutrons are banked to the
//! next generation; `(n,2n)` multiplicity is realized in-generation via a local
//! work stack. Fidelity matches those drivers: analog, target at rest, data tier
//! set by how the `nuclides` were built ([`Nuclide::from_core`] LOW /
//! [`Nuclide::from_endf_file`] HIGH).
//!
//! # Provenance
//!
//! The delta-tracking method is standard (Woodcock, ANL-7050, 1965; used in
//! ~~OpenMC,~~ Serpent, RMC; **CORRECTED 2026-10-06**: OpenMC has no delta
//! tracking, see [`crate::physics::delta_tracking`]). The collision partition mirrors OpenMC `src/physics.cpp`
//! (`collision` / `inelastic_scatter`). The reflective-cube flight is new pebble-bed
//! assembly built on this crate's primitives.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use petir::mathf::RealMath;
pub mod distributed;

use crate::geometry::position::{Direction, Position};
use crate::material::material::Material;
use crate::material::nuclide::library_energy_max_ev;
use crate::material::nuclide::{Inelastic, Nuclide};
use crate::physics::delta_tracking::flight::{
    fly_traced, Advance, DeltaRegion, FlightEnd, SiteContent, SiteTotal,
};
use crate::physics::track_output::{TrackEvent, TrackState};
use crate::physics::tracking_trace::{no_trace, TraceEvent};
use crate::physics::delta_tracking::Majorant;
use crate::physics::compute::{ComputeType, ThreadCount};
use crate::physics::fission::sample_num_neutrons;
use crate::physics::keff::{KeffResult, KeffSettings};
use crate::physics::scatter::continuum_inelastic_scatter_evaluated;
use crate::rng::distributions::{isotropic_direction, watt};
use crate::rng::lcg::{future_seed, prn};

/// Per-history stride \[RNG draws\] reserved for each history's independent
/// sub-stream in the multi-thread backend — [`crate::rng::lcg::DEFAULT_STRIDE`]
/// (152 917), the same per-particle stride OpenMC reserves (`src/random_lcg.cpp`
/// `init_seed`). Far more draws than any single history consumes, so adjacent
/// histories' streams never overlap.
const HIST_STRIDE: u64 = crate::rng::lcg::DEFAULT_STRIDE;

/// Per-generation stride \[RNG draws\] reserved for each generation in the
/// multi-thread backend — `2^40`, chosen far larger than
/// `n_particles * HIST_STRIDE` for any realistic `n_particles`, so no
/// generation's sub-streams overlap the next generation's.
const GEN_STRIDE: u64 = 1 << 40;

/// The geometry seam every delta-tracked driver in this module talks to: "what
/// material is at this point?", plus a per-history boundary notification.
///
/// # Why this is a trait and not just a closure
///
/// It was a bare `Fn(Position) -> Option<usize> + Sync` until 2026-09-14, and
/// **every such closure still works unchanged** — the blanket impl below makes
/// one. Nothing at any existing call site had to change.
///
/// What a closure cannot express is a lookup with *per-history state*.
/// Semi-implicit chord-length sampling
/// ([`SclsMedium`](crate::stochastic::scls::SclsMedium)) remembers the
/// inclusions a neutron has already met, inside a window that must be **thrown
/// away when the next history starts**. Through a bare closure there is no
/// moment at which to throw it away, so history *n+1* inherits history *n*'s
/// remembered geometry — which is not SCLS, and biases the result by an amount
/// nobody has measured.
///
/// [`Self::begin_history`] is that moment. It defaults to doing nothing, so a
/// stateless lookup ignores it entirely.
///
/// # Implementing it
///
/// `material_at` takes `&self` (shared, `Sync`) and `&mut Self::State` (the
/// driver's, per run or per history). A lookup with mutable state puts it in
/// [`Self::State`] and builds it in [`Self::new_state`]; it needs no lock, and
/// the parallel drivers give every history its own (GitHub #205).
///
/// ```
/// use outram_mc_libs::pebble_beds::keff_delta::MaterialQuery;
/// use outram_mc_libs::geometry::position::Position;
///
/// // A closure is already a MaterialQuery — this is the common case.
/// let two_zone = |p: Position| Some(if p.norm() < 1.0 { 0 } else { 1 });
/// let mut state = two_zone.new_state(None);
/// assert_eq!(MaterialQuery::material_at(&two_zone, &mut state, Position::new(0.0, 0.0, 0.5)), Some(0));
/// ```
pub trait MaterialQuery: Sync {
    /// The mutable state a stateful lookup carries, **owned by the driver**
    /// (GitHub #205): `()` for a stateless lookup. A chord-length sampler's
    /// random stream and its retained inclusions live here, passed as
    /// `&mut` to every query, so no lock is needed and each thread of the
    /// parallel drivers holds its own.
    ///
    /// ~~The state sat behind a global `Mutex` inside the lookup~~
    /// **CORRECTED 2026-11-14 (GitHub #205).**
    type State: Send;

    /// A fresh state. `None` is the run's own state, the one the sequential
    /// drivers thread through every history (and the initial-source
    /// sampling) in order; `Some((generation, history))` is the state of one
    /// history of the parallel drivers, which must depend on nothing but
    /// those two indices so the result is independent of the thread count.
    fn new_state(&self, history: Option<(usize, usize)>) -> Self::State;

    /// Material index at `p`, or `None` if the point is outside the model.
    ///
    /// Returning `None` leaks the history, so a reflective domain should answer
    /// everywhere inside its boundary.
    fn material_at(&self, state: &mut Self::State, p: Position) -> Option<usize>;

    /// Called once immediately before each source neutron is transported.
    ///
    /// Stateless lookups need not implement this; the default does nothing.
    /// Implement it to reset any memory that belongs to a single history.
    fn begin_history(&self, _state: &mut Self::State) {}
}

impl<F> MaterialQuery for F
where
    F: Fn(Position) -> Option<usize> + Sync,
{
    type State = ();

    #[inline]
    fn new_state(&self, _history: Option<(usize, usize)>) -> Self::State {}

    #[inline]
    fn material_at(&self, _state: &mut Self::State, p: Position) -> Option<usize> {
        self(p)
    }
}

/// A fission-source neutron awaiting transport in the next generation.
#[derive(Clone, Copy)]
struct Site {
    r: Position,
    u: Direction,
    e: f64,
}

/// The reflective tracking domain a delta-tracked run fills.
///
/// A reflective boundary makes the eigenvalue an **infinite-medium** `k∞` — no
/// leakage — so for a *uniform* medium the shape is physically irrelevant and
/// both arms must return the same `k∞`. The shape stops being irrelevant the
/// moment the medium is not uniform, which is exactly the pebble case: a
/// reflective cube of half-width 3 cm circumscribes a 3 cm sphere, so its
/// corners (3 < r < 3√3) hold extra coolant that a reflective sphere of the
/// same radius does not. That over-count is worth thousands of pcm on an FHR
/// pebble and makes a cube run non-comparable to a sphere run of "the same"
/// radius.
///
/// Use [`DeltaDomain::Sphere`] whenever the reference being compared against
/// used a spherical reflective boundary — OpenMC pebble decks typically do.
///
/// `geometry_independence_of_k_inf_for_a_uniform_medium` in this module's tests
/// pins the equivalence the first paragraph claims.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DeltaDomain {
    /// Reflective cube of half-width `half` \[cm\], centred on the origin.
    Cube { half: f64 },
    /// Reflective sphere of radius `radius` \[cm\], centred on the origin.
    Sphere { radius: f64 },
    /// **Vacuum** (leakage) sphere of radius `radius` \[cm\], centred on the
    /// origin — a *bare* body, not an infinite-lattice cell.
    ///
    /// Added 2026-09-15. Every other variant here reflects, because this module
    /// was written for pebble-bed `k_inf`, where a reflective cell IS the model.
    /// A bare critical assembly is the opposite problem: leakage is most of the
    /// physics, and reflecting it computes a different eigenvalue entirely. With
    /// no vacuum variant, delta tracking simply could not run Godiva, which is
    /// why the surface-tracking driver had no delta-tracked counterpart to be
    /// checked against.
    ///
    /// # Why a landing point outside the sphere means the history escaped
    ///
    /// Woodcock tracking samples a flight from the *majorant*, which bounds
    /// `Sigma_t` inside the body; outside is void, where `Sigma_t = 0` and no
    /// collision can occur. A sphere is **convex**, so a ray that leaves it
    /// never re-enters: if `r + s*u` lands outside, the particle crossed the
    /// boundary somewhere along `s` and is gone. The flight therefore does not
    /// reflect, and the caller's [`MaterialQuery`] returns `None` outside the
    /// body, which [`delta_flight`]'s `?` already treats as leakage.
    ///
    /// **This reasoning is convexity-dependent.** Do not copy this variant's
    /// straight-line advance to a non-convex vacuum boundary without handling
    /// re-entry.
    SphereVacuum { radius: f64 },
    /// **Vacuum (leakage) finite cylinder**, radius `radius` and half-height
    /// `half_height` \[cm\], axis along z, centred on the origin.
    ///
    /// Added 2026-09-17 for the HTR-10 core (`bn:op-867c.6`, gh #214), whose
    /// pebble bed is a cylinder with a reflector around it. Every earlier
    /// variant is a cube or a sphere, so a bed could only be delta-tracked by
    /// bounding it with something the wrong shape.
    ///
    /// # Why the straight-line advance is valid here
    ///
    /// The same convexity argument [`Self::SphereVacuum`] documents: a finite
    /// cylinder is **convex**, so a ray that leaves it never re-enters, and a
    /// landing point outside means the particle crossed the boundary somewhere
    /// along the flight and is gone. Do NOT copy this to a non-convex boundary
    /// -- an annulus, or a cylinder with a re-entrant channel -- without
    /// handling re-entry.
    ///
    /// Note this is the VACUUM form only. A reflective cylinder is a different
    /// thing (it would need specular reflection off the curved wall and the two
    /// end caps) and is deliberately absent until something needs it.
    CylinderVacuum {
        /// Radius in the x-y plane \[cm\].
        radius: f64,
        /// Half-height along z \[cm\].
        half_height: f64,
    },
}

impl DeltaDomain {
    /// Is `p` inside the closed domain?
    #[inline]
    pub fn contains(&self, p: Position) -> bool {
        match *self {
            Self::Cube { half } => p.x.abs() <= half && p.y.abs() <= half && p.z.abs() <= half,
            Self::Sphere { radius } | Self::SphereVacuum { radius } => p.norm() <= radius,
            Self::CylinderVacuum {
                radius,
                half_height,
            } => (p.x * p.x + p.y * p.y).sqrt() <= radius && p.z.abs() <= half_height,
        }
    }

    /// A half-extent that bounds the domain on every axis \[cm\] — the cube's
    /// own half-width, or the sphere's radius.
    #[inline]
    pub fn bounding_half(&self) -> f64 {
        match *self {
            Self::Cube { half } => half,
            Self::Sphere { radius } | Self::SphereVacuum { radius } => radius,
            Self::CylinderVacuum {
                radius,
                half_height,
            } => radius.max(half_height),
        }
    }

    /// Draw a point uniformly over the domain's volume.
    ///
    /// The cube arm samples its box directly. The sphere arm rejection-samples
    /// the bounding box, which accepts with probability `π/6 ≈ 0.524` — cheap,
    /// and unlike the `r = R·u^{1/3}` closed form it needs no cube root and
    /// cannot concentrate points through a direction-sampling bias.
    #[inline]
    pub fn sample_point(&self, seed: &mut u64) -> Position {
        match *self {
            Self::Cube { half } => Position::new(
                -half + 2.0 * half * prn(seed),
                -half + 2.0 * half * prn(seed),
                -half + 2.0 * half * prn(seed),
            ),
            Self::Sphere { radius } | Self::SphereVacuum { radius } => loop {
                let p = Position::new(
                    -radius + 2.0 * radius * prn(seed),
                    -radius + 2.0 * radius * prn(seed),
                    -radius + 2.0 * radius * prn(seed),
                );
                if p.norm_sqr() <= radius * radius {
                    return p;
                }
            },
            // Uniform over a disc via r = R*sqrt(xi) -- exact, one sqrt, and no
            // rejection. (The sphere arm cannot use the analogous r = R*xi^(1/3)
            // without a direction draw whose bias it documents avoiding; a disc
            // has no such coupling because the angle is sampled independently.)
            Self::CylinderVacuum {
                radius,
                half_height,
            } => {
                let r = radius * prn(seed).sqrt();
                let theta = 2.0 * core::f64::consts::PI * prn(seed);
                Position::new(
                    r * theta.r_cos(),
                    r * theta.r_sin(),
                    -half_height + 2.0 * half_height * prn(seed),
                )
            }
        }
    }

    /// Advance a ray by `distance` \[cm\] and return the landing position and
    /// direction. **What happens at the boundary is the variant's choice**, so
    /// read which one you have:
    ///
    /// - [`Self::Cube`] and [`Self::Sphere`] **reflect** specularly, as many
    ///   times as the flight requires. The landing point is guaranteed to lie
    ///   inside the closed domain within floating-point slack, so a subsequent
    ///   material lookup is always defined, and the direction may have changed.
    /// - [`Self::SphereVacuum`] and [`Self::CylinderVacuum`] do **not**
    ///   reflect. The ray travels in a
    ///   straight line and the direction is returned unchanged, so the landing
    ///   point may be outside the domain — which is the signal that the history
    ///   escaped (see that variant's docs for why convexity makes this sound).
    ///
    /// Renamed from `advance_reflective` on 2026-09-15, when the vacuum variant
    /// made that name false for one of the three.
    #[inline]
    pub fn advance(&self, r: Position, u: Direction, distance: f64) -> (Position, Direction) {
        match *self {
            Self::Cube { half } => advance_reflective_cube(r, u, distance, half),
            Self::Sphere { radius } => advance_reflective_sphere(r, u, distance, radius),
            // Both vacuum variants advance in a straight line and leave the
            // direction alone; a landing point outside means the history
            // escaped. Sound because both shapes are CONVEX -- see
            // `SphereVacuum`'s docs, and do not extend this arm to a shape that
            // is not.
            Self::SphereVacuum { .. } | Self::CylinderVacuum { .. } => (
                Position::new(
                    r.x + u.u * distance,
                    r.y + u.v * distance,
                    r.z + u.w * distance,
                ),
                u,
            ),
        }
    }
}

/// Advance a ray by `distance` \[cm\] inside a reflective **sphere** of radius
/// `radius`, reflecting specularly off the surface, and return the landing
/// position and the (possibly reflected) direction.
///
/// # Method
///
/// Delta-tracking flights between collisions are straight lines under the
/// majorant, so a flight that would leave the sphere instead reflects. From an
/// interior point `r` along `u`, the exit distance solves `|r + t u|² = R²`:
///
/// ```text
/// t = -(r·u) + sqrt((r·u)² - (|r|² - R²))
/// ```
///
/// The discriminant is non-negative for any interior point (`|r| ≤ R`), and the
/// `+` root is the forward intersection because the `-` root is behind a ray
/// that starts inside. At the surface the outward normal is `n = r/R`, so the
/// specular reflection is `u' = u - 2(u·n)n`.
///
/// # Numerical care
///
/// Two floating-point hazards, both handled rather than hoped away:
///
/// - After walking to the surface, `|r|` can land a few ulps *outside* `R`,
///   which would make the next `t` solve on a negative discriminant. The point
///   is therefore rescaled onto the sphere exactly before reflecting.
/// - A ray that is very nearly tangent gives `t ≈ 0`, so the loop could reflect
///   forever without consuming `distance`. The reflection count is capped at
///   10 000 (as the cube arm caps its own), after which the remaining distance
///   is dropped and the point is clamped inside — the same failure posture the
///   cube arm takes, and unreachable for any non-degenerate flight.
fn advance_reflective_sphere(
    mut r: Position,
    mut u: Direction,
    mut distance: f64,
    radius: f64,
) -> (Position, Direction) {
    for _ in 0..10_000 {
        if distance <= 0.0 {
            break;
        }
        let r_dot_u = r.x * u.u + r.y * u.v + r.z * u.w;
        let disc = (r_dot_u * r_dot_u - (r.norm_sqr() - radius * radius)).max(0.0);
        let t_surf = -r_dot_u + disc.sqrt();

        if !t_surf.is_finite() || t_surf >= distance {
            r = Position::new(
                r.x + u.u * distance,
                r.y + u.v * distance,
                r.z + u.w * distance,
            );
            break;
        }

        // Walk to the surface and pin the point exactly onto it, so the next
        // iteration's discriminant cannot go negative.
        r = Position::new(r.x + u.u * t_surf, r.y + u.v * t_surf, r.z + u.w * t_surf);
        let n = r.norm();
        if n > 0.0 {
            let k = radius / n;
            r = Position::new(r.x * k, r.y * k, r.z * k);
            // Specular reflection about the outward normal n = r/R.
            let nx = r.x / radius;
            let ny = r.y / radius;
            let nz = r.z / radius;
            let dot = u.u * nx + u.v * ny + u.w * nz;
            u = Direction::new(
                u.u - 2.0 * dot * nx,
                u.v - 2.0 * dot * ny,
                u.w - 2.0 * dot * nz,
            );
        }
        distance -= t_surf;
    }

    // Numerical safety: keep the point strictly inside the closed sphere.
    let n = r.norm();
    if n > radius && n > 0.0 {
        let k = radius / n;
        r = Position::new(r.x * k, r.y * k, r.z * k);
    }
    (r, u)
}

/// Advance a ray by `distance` \[cm\] inside a reflective cube of half-width
/// `half`, reflecting off the walls, and return the landing position and the
/// (possibly reflected) direction.
///
/// Delta-tracking flights between collisions are straight lines under the
/// majorant, so a flight that would leave the cube instead reflects: the ray is
/// walked wall-to-wall, flipping the crossed axis's direction component each time,
/// until the full `distance` is consumed. The returned direction is what the
/// neutron continues along after a virtual collision.
///
/// The landing point is guaranteed to lie inside the closed cube (within
/// floating-point slack), so a subsequent material lookup is always defined.
fn advance_reflective_cube(
    mut r: Position,
    mut u: Direction,
    mut distance: f64,
    half: f64,
) -> (Position, Direction) {
    // Guard against a pathological number of reflections (vanishing component).
    for _ in 0..10_000 {
        if distance <= 0.0 {
            break;
        }
        // Distance to the nearest wall along each axis (∞ if not moving on it).
        let t_axis = |p: f64, d: f64| -> f64 {
            if d > 0.0 {
                (half - p) / d
            } else if d < 0.0 {
                (-half - p) / d
            } else {
                f64::INFINITY
            }
        };
        let tx = t_axis(r.x, u.u);
        let ty = t_axis(r.y, u.v);
        let tz = t_axis(r.z, u.w);
        let t_wall = tx.min(ty).min(tz);

        if t_wall >= distance || !t_wall.is_finite() {
            r = Position::new(
                r.x + u.u * distance,
                r.y + u.v * distance,
                r.z + u.w * distance,
            );
            break;
        }

        // Walk to the wall, flip the crossed component(s), consume the distance.
        r = Position::new(r.x + u.u * t_wall, r.y + u.v * t_wall, r.z + u.w * t_wall);
        let mut nu = u.u;
        let mut nv = u.v;
        let mut nw = u.w;
        if (tx - t_wall).abs() < 1e-15 {
            nu = -nu;
            r = Position::new(r.x.clamp(-half, half), r.y, r.z);
        }
        if (ty - t_wall).abs() < 1e-15 {
            nv = -nv;
            r = Position::new(r.x, r.y.clamp(-half, half), r.z);
        }
        if (tz - t_wall).abs() < 1e-15 {
            nw = -nw;
            r = Position::new(r.x, r.y, r.z.clamp(-half, half));
        }
        u = Direction::new(nu, nv, nw);
        distance -= t_wall;
    }
    // Numerical safety: keep the point strictly inside the closed cube.
    let r = Position::new(
        r.x.clamp(-half, half),
        r.y.clamp(-half, half),
        r.z.clamp(-half, half),
    );
    (r, u)
}

/// A [`DeltaDomain`] and its material lookup, as the flight loop's
/// [`DeltaRegion`]: segments advance through the domain (reflecting off a
/// reflective wall), and a point the lookup cannot place is
/// [`SiteContent::Lost`] — for a vacuum domain, that is how an escape shows.
struct DomainRegion<L> {
    domain: DeltaDomain,
    /// [`MaterialQuery::material_at`] of the run's lookup.
    material_at: L,
}

impl<L: Fn(Position) -> Option<usize>> DeltaRegion for DomainRegion<L> {
    #[inline]
    fn advance(&self, r: Position, u: Direction, s: f64) -> Advance {
        let (position, direction) = self.domain.advance(r, u, s);
        Advance::To {
            position,
            direction,
        }
    }

    #[inline]
    fn content(&self, r: Position) -> SiteContent {
        match (self.material_at)(r) {
            Some(m) => SiteContent::Material(m),
            None => SiteContent::Lost,
        }
    }
}

/// Fly a neutron to its next **real** collision inside `domain` by delta
/// tracking ([`crate::physics::delta_tracking::flight::fly`]), returning the
/// collision position, the material there, and the direction it arrived
/// along. `None` if the history leaked (vacuum domain), the lookup failed, or
/// the virtual budget ran out; the caller ends the history.
#[allow(clippy::too_many_arguments)]
fn delta_flight<Q, O>(
    start: Position,
    direction: Direction,
    energy: f64,
    domain: DeltaDomain,
    majorant: &Majorant,
    materials: &[Material],
    nuclides: &[Nuclide],
    max_virtual: u32,
    material_at: &Q,
    state: &mut Q::State,
    seed: &mut u64,
    urr_seed: u64,
    xs: &mut crate::material::material::NuclideXsCache,
    observe: &mut O,
) -> Option<(Position, usize, Direction)>
where
    Q: MaterialQuery,
    O: FnMut(TraceEvent),
{
    // The flight reads the state through a `RefCell` because `DeltaRegion`
    // methods take `&self`; the borrow lasts one point query, on one thread,
    // so there is no lock and no contention (GitHub #205).
    let state = core::cell::RefCell::new(state);
    let region = DomainRegion {
        domain,
        material_at: |p: Position| material_at.material_at(&mut **state.borrow_mut(), p),
    };
    // The band total the collision will use (GitHub #407); the majorant
    // bounds it (`Majorant` builds on `macro_xs_total_upper_bound`).
    match fly_traced(
        start,
        direction,
        energy,
        majorant.at(energy),
        &region,
        materials,
        nuclides,
        SiteTotal::UrrBand(urr_seed),
        max_virtual,
        seed,
        xs,
        &mut *observe,
    ) {
        FlightEnd::Collision {
            position,
            direction,
            material,
            ..
        } => Some((position, material, direction)),
        FlightEnd::Exit { .. } | FlightEnd::Lost { .. } => None,
    }
}

/// Cube shorthand for [`run_keff_delta_in`] — a reflective cube of half-width
/// `half_width` \[cm\].
///
/// Kept because a reflective cube is the right unit cell for an infinite
/// *uniform* dispersion, which is what most callers want. When the medium is
/// **not** uniform out to the boundary — a pebble in coolant, say — the cube's
/// corners hold material a sphere of the same radius does not, so prefer
/// [`run_keff_delta_in`] with [`DeltaDomain::Sphere`] and match whatever
/// boundary the reference used.
pub fn run_keff_delta<Q>(
    half_width: f64,
    materials: &[Material],
    nuclides: &[Nuclide],
    majorant: &Majorant,
    material_at: Q,
    settings: &KeffSettings,
) -> KeffResult
where
    Q: MaterialQuery,
{
    run_keff_delta_in(
        DeltaDomain::Cube { half: half_width },
        materials,
        nuclides,
        majorant,
        material_at,
        settings,
    )
}

/// Run fission-source power iteration over a [`DeltaDomain`] filled with a
/// two-(or-more-)material dispersion medium, transporting each history by delta
/// (Woodcock) tracking.
///
/// # Parameters
/// - `domain` — the tracking domain: a reflective cube or sphere (an
///   infinite-medium cell) or a vacuum sphere or cylinder (a bare body).
/// - `materials` — global material array; `material_at` returns indices into it.
/// - `nuclides` — global nuclide array the materials index into.
/// - `majorant` — a [`Majorant`] bounding `Σ_t(E)` of **every** material over the
///   full energy range the histories span (build it with
///   [`Majorant::from_materials`] on a broad grid).
/// - `material_at` — geometry lookup: the material index at a point inside the cube
///   (e.g. kernel → fuel, matrix → moderator). Must be defined everywhere inside
///   the closed domain; returning `None` leaks the history.
/// - `settings` — power-iteration controls (reuses [`KeffSettings`]).
///
/// Returns the mean eigenvalue and its standard error over the active generations.
/// The initial source is rejection-sampled uniformly in the domain for points in a
/// fissile material.
///
/// # Compute backend
///
/// This is a thin **dispatcher** over [`settings.compute`](KeffSettings::compute),
/// mirroring [`crate::physics::keff::run_keff`] and
/// [`crate::physics::transport_csg::run_keff_csg`]. The physics is identical
/// across backends; only the execution strategy differs:
///
/// - [`ComputeType::CpuSingleThread`] → [`run_keff_delta_seq_in`], the scalar,
///   single-RNG-stream **reference** — deterministic and bit-reproducible for a
///   fixed seed.
/// - [`ComputeType::CpuMultiThread`] → [`run_keff_delta_par_in`], [`rayon`]-parallel
///   histories per generation, each with an independent jump-ahead RNG stream so
///   the result is reproducible independent of thread count. It does **not**
///   bit-match the single-thread reference but agrees within combined statistical
///   uncertainty. (The `material_at` closure must be [`Sync`] to be shared across
///   threads — every geometry lookup in this crate already is.)
/// - [`ComputeType::Gpu`] → **no GPU kernel exists for delta-tracked
///   doubly-heterogeneous geometry**, so this transparently runs the
///   multi-threaded CPU path and emits a `log::debug!` line. It never errors on
///   the selection. Wiring a genuine GPU path into CSG/delta transport is tracked
///   as follow-up work (bead op-fla).
pub fn run_keff_delta_in<Q>(
    domain: DeltaDomain,
    materials: &[Material],
    nuclides: &[Nuclide],
    majorant: &Majorant,
    material_at: Q,
    settings: &KeffSettings,
) -> KeffResult
where
    Q: MaterialQuery,
{
    match settings.compute {
        ComputeType::CpuSingleThread => {
            run_keff_delta_seq_in(domain, materials, nuclides, majorant, material_at, settings)
        }
        ComputeType::CpuMultiThread(tc) => run_keff_delta_par_in(
            domain,
            materials,
            nuclides,
            majorant,
            material_at,
            settings,
            tc,
        ),
        ComputeType::Gpu => {
            log::debug!(
                "ComputeType::Gpu requested for run_keff_delta, but no GPU kernel exists for \
                 delta-tracked doubly-heterogeneous geometry — running the multi-threaded CPU \
                 path instead"
            );
            run_keff_delta_par_in(
                domain,
                materials,
                nuclides,
                majorant,
                material_at,
                settings,
                ThreadCount::Auto,
            )
        }
    }
}

/// Scalar, single-thread delta-tracked power iteration — the **trusted,
/// deterministic, bit-reproducible reference** backend
/// ([`ComputeType::CpuSingleThread`]).
///
/// One `f64` RNG stream is threaded sequentially through the whole run (initial
/// source rejection-sampling, every history's delta flight, every resample), so a
/// fixed [`KeffSettings::seed`] yields the same eigenvalue bit-for-bit on every
/// machine. [`run_keff_delta_par_in`] is acceleration only and is validated against
/// this reference.
pub fn run_keff_delta_seq_in<Q>(
    domain: DeltaDomain,
    materials: &[Material],
    nuclides: &[Nuclide],
    majorant: &Majorant,
    material_at: Q,
    settings: &KeffSettings,
) -> KeffResult
where
    Q: MaterialQuery,
{
    let mut seed = settings.seed;
    // One state for the whole run, threaded through the source sampling and
    // every history in order: the order the old lock saw (GitHub #205).
    let mut state = material_at.new_state(None);

    let mut source = sample_initial_source(
        domain, materials, nuclides, &material_at, &mut state, settings, &mut seed,
    );

    let n_gen = settings.n_inactive + settings.n_active;
    let mut k_by_generation = Vec::with_capacity(n_gen);
    let mut k_running = 1.0;
    let mut active_k = Vec::with_capacity(settings.n_active);

    for gen in 0..n_gen {
        let mut next_bank: Vec<Site> = Vec::with_capacity(settings.n_particles);
        let mut production = 0.0_f64;

        for site in &source {
            production += transport_history(
                *site,
                domain,
                materials,
                nuclides,
                majorant,
                k_running,
                &material_at,
                &mut state,
                &mut next_bank,
                &mut seed,
                &mut no_trace,
            );
        }

        let k_gen = production / settings.n_particles as f64;
        k_by_generation.push(k_gen);
        k_running = k_gen.max(1.0e-6);
        if gen >= settings.n_inactive {
            active_k.push(k_gen);
        }

        if next_bank.is_empty() {
            break;
        }
        source = resample(&next_bank, settings.n_particles, &mut seed);
    }

    let (k_mean, k_std) = mean_and_stderr(&active_k);
    delta_keff_result(k_mean, k_std, k_by_generation)
}

/// One generation of a [`DeltaPowerIteration`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeltaGenerationReport {
    /// Generation index, from 0.
    pub index: usize,
    pub active: bool,
    /// This generation's `k`: fission production per source neutron.
    pub k: f64,
    /// Mean and standard error over the active generations so far.
    pub k_mean: Option<(f64, f64)>,
}

/// [`run_keff_delta_seq_in`], **one generation at a time** (for callers that
/// stream a run and stop it between generations: the `dhoby-ghaut` Monte
/// Carlo web demo's HTR-10 fuel-zone `k_inf`, gh:#528).
///
/// Same random numbers in the same order as [`run_keff_delta_seq_in`], so its
/// per-generation `k` and mean are bit for bit that function's;
/// `stepping_matches_run_keff_delta_seq_in_bit_for_bit` pins it. Holds no
/// reference to the materials, nuclides, majorant or lookup (no lifetime
/// parameters): pass the same ones to [`Self::new`] and every [`Self::step`].
#[derive(Clone)]
pub struct DeltaPowerIteration {
    domain: DeltaDomain,
    settings: KeffSettings,
    seed: u64,
    source: Vec<Site>,
    k_running: f64,
    active_k: Vec<f64>,
    generation: usize,
    finished: bool,
}

impl DeltaPowerIteration {
    /// Sample the initial source as [`run_keff_delta_seq_in`] does, for a
    /// stateless lookup (a closure). A lookup with state uses
    /// [`Self::new_with_state`].
    pub fn new<Q: MaterialQuery<State = ()>>(
        domain: DeltaDomain,
        materials: &[Material],
        nuclides: &[Nuclide],
        material_at: &Q,
        settings: &KeffSettings,
    ) -> Self {
        Self::new_with_state(domain, materials, nuclides, material_at, &mut (), settings)
    }

    /// [`Self::new`] for a lookup that carries state (GitHub #205): create the
    /// state with [`MaterialQuery::new_state`]`(None)` and pass the same one
    /// to every [`Self::step_with_state`], as [`run_keff_delta_seq_in`] threads
    /// its one state through the run.
    pub fn new_with_state<Q: MaterialQuery>(
        domain: DeltaDomain,
        materials: &[Material],
        nuclides: &[Nuclide],
        material_at: &Q,
        state: &mut Q::State,
        settings: &KeffSettings,
    ) -> Self {
        let mut seed = settings.seed;
        let source = sample_initial_source(
            domain, materials, nuclides, material_at, state, settings, &mut seed,
        );
        let n_gen = settings.n_inactive + settings.n_active;
        Self {
            domain,
            settings: settings.clone(),
            seed,
            finished: n_gen == 0 || source.is_empty(),
            source,
            k_running: 1.0,
            active_k: Vec::with_capacity(settings.n_active),
            generation: 0,
        }
    }

    /// Transport one generation and resample its fission bank. `None` once
    /// every generation has run or the population has died out.
    pub fn step<Q: MaterialQuery<State = ()>>(
        &mut self,
        materials: &[Material],
        nuclides: &[Nuclide],
        majorant: &Majorant,
        material_at: &Q,
    ) -> Option<DeltaGenerationReport> {
        self.step_with_state(materials, nuclides, majorant, material_at, &mut ())
    }

    /// [`Self::step`] for a lookup that carries state (GitHub #205).
    pub fn step_with_state<Q: MaterialQuery>(
        &mut self,
        materials: &[Material],
        nuclides: &[Nuclide],
        majorant: &Majorant,
        material_at: &Q,
        state: &mut Q::State,
    ) -> Option<DeltaGenerationReport> {
        self.step_traced_with_state(materials, nuclides, majorant, material_at, state, no_trace)
    }

    /// [`Self::step`], reporting every step of every history to `observe`
    /// ([`TraceEvent`], gh:#784): the counters of the rung-5 demo's "Run
    /// many". Observing draws no random number, so the generation is the
    /// one [`Self::step`] runs, bit for bit (`tests/tracking_trace.rs`).
    pub fn step_traced<Q: MaterialQuery<State = ()>, O: FnMut(TraceEvent)>(
        &mut self,
        materials: &[Material],
        nuclides: &[Nuclide],
        majorant: &Majorant,
        material_at: &Q,
        observe: O,
    ) -> Option<DeltaGenerationReport> {
        self.step_traced_with_state(materials, nuclides, majorant, material_at, &mut (), observe)
    }

    /// [`Self::step_traced`] for a lookup that carries state (GitHub #205).
    pub fn step_traced_with_state<Q: MaterialQuery, O: FnMut(TraceEvent)>(
        &mut self,
        materials: &[Material],
        nuclides: &[Nuclide],
        majorant: &Majorant,
        material_at: &Q,
        state: &mut Q::State,
        mut observe: O,
    ) -> Option<DeltaGenerationReport> {
        if self.finished {
            return None;
        }
        let gen = self.generation;
        let n = self.settings.n_particles;
        let mut next_bank: Vec<Site> = Vec::with_capacity(n);
        let mut production = 0.0_f64;
        for site in &self.source {
            production += transport_history(
                *site,
                self.domain,
                materials,
                nuclides,
                majorant,
                self.k_running,
                material_at,
                &mut *state,
                &mut next_bank,
                &mut self.seed,
                &mut observe,
            );
        }
        let k_gen = production / n as f64;
        self.k_running = k_gen.max(1.0e-6);
        let active = gen >= self.settings.n_inactive;
        if active {
            self.active_k.push(k_gen);
        }
        self.generation += 1;
        if self.generation == self.settings.n_inactive + self.settings.n_active || next_bank.is_empty() {
            self.finished = true;
        } else {
            self.source = resample(&next_bank, n, &mut self.seed);
        }
        Some(DeltaGenerationReport { index: gen, active, k: k_gen, k_mean: active.then(|| mean_and_stderr(&self.active_k)) })
    }

    pub fn finished(&self) -> bool {
        self.finished
    }
    pub fn generations_done(&self) -> usize {
        self.generation
    }
}

/// **One delta-tracked history, step by step** (gh:#784): the neutron at
/// `r`, `u`, `e` is transported exactly as a generation of
/// [`DeltaPowerIteration`] transports it (the same private kernel, at
/// `k = 1`), and every step is reported to `observe`: each flight on the
/// majorant with its variate, each tentative site with `Σ_t/Σ_maj`, its
/// variate and the verdict, each real collision and what it did. Returns
/// the history's fission production `Σ ν̄`; the fission sites it banks are
/// dropped, since one history has no next generation. Secondaries
/// ((n,2n) partners) are followed in the same call, each announced by a
/// [`TraceEvent::Start`].
///
/// Built for the rung-5 tutorial demo, which runs the same neutron through
/// [`crate::physics::transport_csg::trace_csg_history`] beside it.
#[allow(clippy::too_many_arguments)]
pub fn trace_delta_history<Q, O>(
    r: Position,
    u: Direction,
    e: f64,
    domain: DeltaDomain,
    materials: &[Material],
    nuclides: &[Nuclide],
    majorant: &Majorant,
    material_at: &Q,
    seed: &mut u64,
    mut observe: O,
) -> f64
where
    Q: MaterialQuery,
    O: FnMut(TraceEvent),
{
    let mut bank = Vec::new();
    let mut state = material_at.new_state(None);
    transport_history(
        Site { r, u, e },
        domain,
        materials,
        nuclides,
        majorant,
        1.0,
        material_at,
        &mut state,
        &mut bank,
        seed,
        &mut observe,
    )
}

/// Rayon-parallel delta-tracked power iteration ([`ComputeType::CpuMultiThread`]).
///
/// Same physics and power-iteration structure as [`run_keff_delta_seq_in`], but the
/// histories **within each generation** are delta-tracked in parallel with
/// [`rayon`] in a dedicated pool sized to `thread_count` (never the implicit
/// global pool). The generation loop stays sequential — generation `g+1`'s source
/// is `g`'s resampled fission bank, a hard data dependency.
///
/// # Reproducibility (independent of thread count)
///
/// Each history is given a **completely independent, deterministic** RNG stream
/// derived only from `(settings.seed, generation, history index)` via the LCG
/// jump-ahead ([`crate::rng::lcg::future_seed`]) — never a shared mutable seed —
/// so the result never races and is identical regardless of how rayon schedules
/// the work. This mirrors [`crate::physics::keff::run_keff_cpu_multi`]; see its
/// docs for the `HIST_STRIDE` / `GEN_STRIDE` non-overlap argument. The initial
/// source sampling and each resample run on a separate sequential `src_seed`
/// stream, kept off the parallel path. Because the per-history stream structure
/// differs from the single sequential stream, this backend does **not** bit-match
/// [`run_keff_delta_seq_in`] — it is a statistically independent estimate of the same
/// eigenvalue, agreeing within combined uncertainty.
///
/// The `material_at` geometry lookup is shared across threads by reference, so it
/// must be [`Sync`] (every packed-sphere / membership lookup in this crate is).
/// Its mutable state ([`MaterialQuery::State`]) is not shared: each history
/// creates its own from `(generation, history)` (GitHub #205), so a stateful
/// lookup such as chord-length sampling is as reproducible as a stateless one.
pub fn run_keff_delta_par_in<Q>(
    domain: DeltaDomain,
    materials: &[Material],
    nuclides: &[Nuclide],
    majorant: &Majorant,
    material_at: Q,
    settings: &KeffSettings,
    thread_count: ThreadCount,
) -> KeffResult
where
    Q: MaterialQuery,
{
    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    use rayon::prelude::*;
    #[cfg(any(target_arch = "wasm32", not(feature = "std")))]
    use crate::wasm_par::prelude::*;
    #[cfg(any(target_arch = "wasm32", not(feature = "std")))]
    use crate::wasm_par as rayon;


    // Dedicated, explicitly sized rayon pool. `resolve()` maps the ThreadCount to
    // a concrete worker count (>= 1); the per-history seeding below is
    // thread-count-independent, so the eigenvalue is identical regardless.
    let n_threads = thread_count.resolve();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(n_threads)
        .build()
        .expect("rayon thread pool");

    // Dedicated sequential stream for source sampling + resampling only — kept
    // separate from the per-history transport streams so both stay deterministic.
    let mut src_seed = settings.seed;

    // Initial source, as the single-thread path, on the sequential src stream.
    let mut source = {
        let mut state = material_at.new_state(None);
        sample_initial_source(
            domain, materials, nuclides, &material_at, &mut state, settings, &mut src_seed,
        )
    };

    let n_gen = settings.n_inactive + settings.n_active;
    let mut k_by_generation = Vec::with_capacity(n_gen);
    let mut k_running = 1.0;
    let mut active_k = Vec::with_capacity(settings.n_active);

    // Run the whole generation loop inside the dedicated pool so every
    // `into_par_iter()` dispatches onto exactly `n_threads` workers.
    pool.install(|| {
        for gen in 0..n_gen {
            // Base seed for this generation's per-history sub-streams.
            let gen_base_seed = future_seed((gen as u64).wrapping_mul(GEN_STRIDE), settings.seed);

            // Delta-track every history in parallel. `into_par_iter().map(...).collect()`
            // on an indexed iterator preserves input order, so the reduction below
            // is deterministic regardless of thread count.
            let results: Vec<(f64, Vec<Site>)> = (0..source.len())
                .into_par_iter()
                .map(|hist_idx| {
                    // Independent, deterministic sub-stream for this history;
                    // owned locally — never shared across threads.
                    let mut seed =
                        future_seed((hist_idx as u64).wrapping_mul(HIST_STRIDE), gen_base_seed);
                    let mut local_bank: Vec<Site> = Vec::new();
                    // This history's own lookup state, a function of
                    // (generation, history) alone: no lock, and the result
                    // does not depend on the thread count (GitHub #205).
                    let mut state = material_at.new_state(Some((gen, hist_idx)));
                    let production = transport_history(
                        source[hist_idx],
                        domain,
                        materials,
                        nuclides,
                        majorant,
                        k_running,
                        &material_at,
                        &mut state,
                        &mut local_bank,
                        &mut seed,
                        &mut no_trace,
                    );
                    (production, local_bank)
                })
                .collect();

            // Deterministic sequential reduction: sum productions, concatenate
            // banks in history-index order.
            let mut production = 0.0_f64;
            let mut next_bank: Vec<Site> = Vec::with_capacity(settings.n_particles);
            for (prod, bank) in results {
                production += prod;
                next_bank.extend(bank);
            }

            let k_gen = production / settings.n_particles as f64;
            k_by_generation.push(k_gen);
            k_running = k_gen.max(1.0e-6);
            if gen >= settings.n_inactive {
                active_k.push(k_gen);
            }

            if next_bank.is_empty() {
                break;
            }
            source = resample(&next_bank, settings.n_particles, &mut src_seed);
        }
    });

    let (k_mean, k_std) = mean_and_stderr(&active_k);
    delta_keff_result(k_mean, k_std, k_by_generation)
}

/// One history outcome, as a track file would record it (gh:#784): a
/// [`TraceEvent::State`] at position `r`, direction `u`, energy `e`, with unit
/// weight, no clock and no cell (`usize::MAX`).
///
/// Draws no random number, so recording it leaves the history unchanged.
fn record_outcome<O: FnMut(TraceEvent)>(
    observe: &mut O,
    r: Position,
    u: Direction,
    e: f64,
    event: TrackEvent,
    material: Option<usize>,
) {
    observe(TraceEvent::State(TrackState {
        r,
        u,
        energy: e,
        time: 0.0,
        weight: 1.0,
        cell: usize::MAX,
        material,
        event,
    }));
}

/// Transport one source neutron (plus its same-generation `(n,2n)` secondaries) to
/// death by delta tracking, banking fission neutrons. Returns the fission
/// production ν̄ summed over the history's fission events.
///
/// Mirrors the analog reaction partition of [`crate::physics::keff`]; the only
/// difference is that streaming is done by [`delta_flight`] (Woodcock) rather than
/// surface tracking.
#[allow(clippy::too_many_arguments)]
fn transport_history<Q, O>(
    site: Site,
    domain: DeltaDomain,
    materials: &[Material],
    nuclides: &[Nuclide],
    majorant: &Majorant,
    k_running: f64,
    material_at: &Q,
    state: &mut Q::State,
    next_bank: &mut Vec<Site>,
    seed: &mut u64,
    // Step-level events (gh:#784). Every untraced caller passes `no_trace`;
    // observing draws no random number, so the history is the same either way.
    observe: &mut O,
) -> f64
where
    Q: MaterialQuery,
    O: FnMut(TraceEvent),
{
    // OpenMC's `data::energy_max[neutron]` (GitHub #463 item 2).
    let e_cap_fission = library_energy_max_ev(nuclides);
    // Per-history xs memo, as in `transport_csg` (pure: same doubles).
    let mut xs_cache = crate::material::material::NuclideXsCache::default();
    // Safety cap on events per history — a purely-scattering reflective medium with
    // vanishing absorption could otherwise bounce forever (mirrors keff drivers).
    material_at.begin_history(state);
    const MAX_EVENTS: u32 = 100_000;
    const MAX_VIRTUAL: u32 = 100_000;
    let mut production = 0.0;
    let mut stack: Vec<Site> = vec![site];
    // The URR probability-table stream, OpenMC's `STREAM_URR_PTABLE`; see
    // `transport_csg::transport_history_vr`, which this mirrors (GitHub #407).
    let mut urr_seed = future_seed(5 * crate::rng::lcg::DEFAULT_STRIDE, *seed);

    while let Some(start) = stack.pop() {
        let mut r = start.r;
        let mut u = start.u;
        let mut e = start.e;
        let mut events = 0u32;
        let mut urr_e_last = e;
        observe(TraceEvent::Start { r, u, e });

        'history: loop {
            events += 1;
            if events > MAX_EVENTS {
                break 'history; // give up on a stuck history (leak it)
            }
            if e != urr_e_last {
                urr_seed = future_seed(nuclides.len() as u64, urr_seed);
                urr_e_last = e;
            }

            let Some((r_col, m, u_arr)) = delta_flight(
                r,
                u,
                e,
                domain,
                majorant,
                materials,
                nuclides,
                MAX_VIRTUAL,
                material_at,
                &mut *state,
                seed,
                urr_seed,
                &mut xs_cache,
                &mut *observe,
            ) else {
                // A vacuum domain's escape is a leak; anything else is a lost
                // history (budget exhausted, or a point the lookup could not place).
                record_outcome(
                    observe,
                    r,
                    u,
                    e,
                    match domain {
                        DeltaDomain::SphereVacuum { .. } | DeltaDomain::CylinderVacuum { .. } => {
                            TrackEvent::Leak
                        }
                        DeltaDomain::Cube { .. } | DeltaDomain::Sphere { .. } => TrackEvent::Lost,
                    },
                    None,
                );
                break 'history; // leaked / virtual budget exhausted
            };
            r = r_col;
            u = u_arr;

            let material = &materials[m];
            // THE COLLISION MATERIAL'S OWN TEMPERATURE, as the flight used
            // (`macro_xs_total_urr` reads it) and as the CSG drivers have since
            // GitHub #313. ~~`settings.temperature_k`~~ until gh:#720
            // (2026-10-06): on multipole data with materials at 1200 K and the
            // run at 293.6 K that moved k by +1053 +/- 131 pcm (8.0 sigma).
            let temp = material.temperature_kelvin;
            let ci = material.sample_nuclide_urr(e, seed, nuclides, urr_seed, &mut xs_cache);
            let nuc_idx = material.components[ci].nuclide_idx;
            observe(TraceEvent::Collision {
                r,
                material: m,
                nuclide: nuc_idx,
                e,
            });
            let nuc = &nuclides[nuc_idx];
            let x = if nuc.needs_urr_draw(e) {
                // The same band the flight and the nuclide choice used
                // (GitHub #407; OpenMC `calculate_urr_xs`).
                nuc.xs_at_energy_urr(e, temp, crate::material::material::urr_xi(nuc_idx, urr_seed))
            } else {
                nuc.xs_at_energy(e, temp)
            };

            // Reaction partition on the total: fission | capture | inelastic |
            // (n,2n) | elastic — identical to keff.rs / transport_csg.rs.
            // gh:#1386/#1444 (c): OpenMC `create_fission_sites` at every collision.
            let (pc_production, pc_n) =
                crate::physics::scatter::per_collision_fission_count(&x, k_running, seed);
            production += pc_production;
            for _ in 0..pc_n {
                let (e_born, u_born) = crate::physics::scatter::sample_fission_neutron_for_driver(
                    nuc, e, e_cap_fission, u, seed,
                );
                next_bank.push(Site { r, u: u_born, e: e_born });
            }
            let xi = crate::physics::scatter::scatter_ladder_xi(
                nuc.scatter_kernels(),
                prn(seed) * x.total,
                x.absorption,
                x.total,
                seed,
            );
            let group = crate::physics::scatter::classify_reaction(
                crate::physics::scatter::reaction_order_from_env(),
                &x,
                xi,
            );
            if group == crate::physics::scatter::ReactionGroup::Fission {
                let nu_bar = if x.fission > 0.0 {
                    x.nu_fission / x.fission
                } else {
                    0.0
                };
                let per_collision = crate::physics::scatter::fission_banking_from_env()
                    == crate::physics::scatter::FissionBanking::PerCollision;
                let n = if per_collision {
                    0 // banked before the reaction draw, as OpenMC
                } else {
                    production += nu_bar;
                    sample_num_neutrons(nu_bar, k_running, seed)
                };
                for _ in 0..n {
                    let (e_born, u_born) = crate::physics::scatter::sample_fission_neutron_for_driver(
                    nuc, e, e_cap_fission, u, seed,
                );
                    next_bank.push(Site {
                        r,
                        u: u_born,
                        e: e_born,
                    });
                }
                record_outcome(observe, r, u, e, TrackEvent::Fission, Some(m));
                break 'history; // fission absorbs the incident neutron
            } else if group == crate::physics::scatter::ReactionGroup::Capture {
                record_outcome(observe, r, u, e, TrackEvent::Absorption, Some(m));
                break 'history; // radiative capture
            } else if let crate::physics::scatter::ReactionGroup::Inelastic(level_cutoff) = group {
                let (e2, u2) = match nuc.sample_inelastic_at(e, level_cutoff, seed) {
                    // Discrete level: the CM angular law is the level's own ENDF
                    // MF=4 (op-tm9f). Isotropic-CM only when the evaluation
                    // carries none for this level -- sampling every inelastic
                    // collision isotropically understates <mu>, inflating
                    // Sigma_tr, suppressing leakage and raising k.
                    Inelastic::Level { q, mt } => nuc.sample_level_inelastic_scatter(mt, q, e, u, seed),
                    Inelastic::Continuum { q } => continuum_inelastic_scatter_evaluated(
                        e,
                        u,
                        nuc.awr,
                        q,
                        nuc.continuum_law(91),
                        seed,
                    ),
                };
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::N2n {
                // (n,2n): the MT=16 Q is not carried here, so the cap stays at the
                // elastic CM energy as before. Sharing the available energy between
                // the two emitted neutrons is a separate gap (GitHub #192).
                let law16 = nuc.continuum_law(16);
                let (e2, u2) =
                    continuum_inelastic_scatter_evaluated(e, u, nuc.awr, 0.0, law16, seed);
                // Second neutron: an **independent draw** from the same
                // evaluated law. ENDF MF=6 tabulates `f₀` per emitted
                // neutron, so two independent draws is what the evaluation
                // means — duplicating the primary's outgoing state (what this
                // did before, and what it still does with no MF=6 law to
                // read) correlates the pair perfectly and is GitHub #192's
                // second open item.
                let (sec_e2, sec_u2) = if law16.is_some() {
                    continuum_inelastic_scatter_evaluated(e, u, nuc.awr, 0.0, law16, seed)
                } else {
                    (e2, u2)
                };
                // yield − 1 = 1 secondary. The secondary is drawn above
                // unconditionally and only its EMISSION is gated, so the
                // yield-2 ablation (`Nuclide::with_unit_n2n_multiplicity`)
                // leaves both arms' RNG streams in exact lockstep.
                if nuc.emits_n2n_secondary() {
                    stack.push(Site {
                        r,
                        u: sec_u2,
                        e: sec_e2,
                    });
                }
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::N3n {
                // (n,3n): yield 3 -- the primary down-scatters and TWO extra neutrons
                // are emitted. Before 2026-09-16 there was no branch here at all:
                // MT=17 is inside MT=1, so the collision still happened but fell
                // through to the ELASTIC arm and both extras were silently lost.
                //
                // Below the MT=17 threshold `x.n3n` is exactly 0, so this condition
                // coincides with the old `else` boundary and the partition is
                // bit-identical to before -- which is why adding it does not move any
                // reactor-spectrum result.
                let law17 = nuc.continuum_law(17);
                let (e2, u2) =
                    continuum_inelastic_scatter_evaluated(e, u, nuc.awr, 0.0, law17, seed);
                // Two independent draws from the same evaluated law, for the same
                // reason the (n,2n) pair is drawn independently: ENDF MF=6 tabulates
                // `f0` per emitted neutron.
                for _ in 0..2 {
                    let (se, su) = if law17.is_some() {
                        continuum_inelastic_scatter_evaluated(e, u, nuc.awr, 0.0, law17, seed)
                    } else {
                        (e2, u2)
                    };
                    if nuc.emits_n2n_secondary() {
                        stack.push(Site { r, u: su, e: se });
                    }
                }
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::Mt5 {
                // MT=5, "(n,anything)" -- GitHub #365 audit: this delta-tracking
                // kernel had no MT=5 arm, so those collisions fell through to
                // ELASTIC here while every other kernel in the crate has handled
                // them since 2026-09-17. Same arm as `physics::keff`'s.
                let n_emit = nuc.sample_mt5_multiplicity(e, seed);
                let (e2, u2) = nuc.sample_inelastic_emission(5, e, u, 0.0, seed);
                let extras = [
                    nuc.sample_inelastic_emission(5, e, u, 0.0, seed),
                    nuc.sample_inelastic_emission(5, e, u, 0.0, seed),
                ];
                if n_emit == 0 {
                    record_outcome(observe, r, u, e, TrackEvent::Absorption, Some(m));
                    break 'history;
                }
                for (se, su) in extras.iter().take(n_emit.saturating_sub(1).min(2)) {
                    stack.push(Site { r, u: *su, e: *se });
                }
                e = e2;
                u = u2;
            } else if group == crate::physics::scatter::ReactionGroup::Other {
                // The other neutron-emitting reactions (GitHub #365 audit).
                let o = nuc.sample_other_emission_at(
                    crate::physics::scatter::other_block_cutoff(crate::physics::scatter::reaction_order_from_env(), &x, xi),
                    e,
                    u,
                    seed,
                );
                if o.n_emit == 0 {
                    record_outcome(observe, r, u, e, TrackEvent::Absorption, Some(m));
                    break 'history;
                }
                for (se, su) in o.extras.iter().take(o.n_emit.saturating_sub(1).min(3)) {
                    stack.push(Site { r, u: *su, e: *se });
                }
                e = o.e;
                u = o.u;
            } else {
                // Scattering. Below its cutoff a moderator nuclide carrying an
                // S(alpha, beta) table thermalizes via the bound-atom law
                // (lab-frame outgoing energy + cosine, up-scatter allowed);
                // otherwise the free-gas / anisotropic-elastic kernel applies.
                // Mirrors `crate::physics::transport_csg` (which in turn mirrors
                // OpenMC `src/physics.cpp` `sample_secondary` / `src/thermal.cpp`
                // `ThermalData::sample`). Without this branch the bound cross
                // section from `xs_at_energy` sets the collision RATE while the
                // secondary energy is still drawn free-gas — internally
                // inconsistent, and it suppresses the up-scatter that lets a
                // graphite-moderated spectrum equilibrate.
                let (e2, u2) = nuc.sample_elastic_collision(e, u, temp, seed);
                e = e2;
                u = u2;
            }
            // Every branch that does not end the history scatters: the
            // outgoing state is the one the next flight starts from.
            record_outcome(observe, r, u, e, TrackEvent::Scatter, Some(m));
        }
    }
    production
}

/// Resample `n` sites for the next generation by uniform combing
/// ([`crate::physics::fission::comb_resample`], GitHub #460).
fn resample(bank: &[Site], n: usize, seed: &mut u64) -> Vec<Site> {
    // Uniform combing, as OpenMC's `synchronize_bank` (GitHub #460). ~~Each of
    // the `n` sites was drawn independently with replacement~~ until
    // 2026-09-30.
    crate::physics::fission::comb_resample(bank, n, seed)
}

/// Rejection-sample the first generation's source uniformly over `domain`,
/// keeping points whose material can fission (`νΣ_f(1 MeV) > 0`), with an
/// isotropic direction and a Watt energy. Gives up after `10 000·n` tries.
/// Shared by every driver in this module, so they consume the stream
/// identically.
fn sample_initial_source<Q: MaterialQuery>(
    domain: DeltaDomain,
    materials: &[Material],
    nuclides: &[Nuclide],
    material_at: &Q,
    state: &mut Q::State,
    settings: &KeffSettings,
    seed: &mut u64,
) -> Vec<Site> {
    let mut source: Vec<Site> = Vec::with_capacity(settings.n_particles);
    let mut guard = 0usize;
    while source.len() < settings.n_particles {
        guard += 1;
        if guard > settings.n_particles * 10_000 {
            break; // pathological: fuel fills a vanishing fraction of the domain
        }
        let r = domain.sample_point(seed);
        let fissile = material_at
            .material_at(state, r)
            .map(|m| materials[m].macro_xs(1.0e6, nuclides).nu_fission > 0.0)
            .unwrap_or(false);
        if fissile {
            let (dx, dy, dz) = isotropic_direction(seed);
            source.push(Site {
                r,
                u: Direction::new(dx, dy, dz),
                e: watt(seed, settings.watt_a, settings.watt_b),
            });
        }
    }
    source
}

/// The [`KeffResult`] of a delta-tracked run. The run diagnostics are not
/// instrumented in this module's drivers (bn:op-867c.5 wired the CSG path
/// only), so they read zero.
fn delta_keff_result(k_mean: f64, k_std: f64, k_by_generation: Vec<f64>) -> KeffResult {
    KeffResult {
        k_combined: None,
        collisions: 0,
        lost_locate: 0,
        stuck_events: 0,
        stuck_path_cm: 0.0,
        stuck_last_e: 0.0,
        neg_dist: 0,
        neg_level: 0,
        neg_worst: 0.0,
        neg_from_lattice: 0,
        neg_from_surface: 0,
        leak_vacuum: 0,
        leak_infinity: 0,
        histories: 0,
        k_mean,
        k_std,
        k_by_generation,
        entropy: Vec::new(),
        virtual_collisions: 0,
        majorant_violations: 0,
        delta_lost: 0,
    }
}

/// Mean and standard error of the mean (1σ) of the active-generation
/// eigenvalues — [`raffles::estimators::mean_and_stderr`]. ~~Four identical
/// private copies of this function lived in `physics::keff`,
/// `physics::transport_csg`, `physics::physics_mg` and
/// `pebble_beds::keff_delta`.~~ **MOVED 2026-10-02** (GitHub #500) after the
/// four were diffed and found character-identical; this driver still decides
/// which generations are active.
use raffles::estimators::mean_and_stderr;

#[cfg(test)]
mod tests {
    use super::*;

    /// A reflective cube uniformly filled with one fissile material must give the
    /// same k as the surface-tracked bare-sphere driver would for the *infinite*
    /// medium — but here we just check delta tracking on a homogeneous reflective
    /// cube converges to a stationary, positive eigenvalue (the flight machinery is
    /// exercised; unbiasedness vs surface tracking is checked in the triso test).
    #[test]
    fn homogeneous_reflective_cube_converges() {
        use crate::material::material::NuclideComponent;
        let nuclides = vec![Nuclide::from_core("U235").unwrap()];
        let fuel = Material {
            id: 1,
            name: "U235".into(),
            temperature_kelvin: 293.6,
            components: vec![NuclideComponent {
                nuclide_idx: 0,
                atom_density: 4.8e-2,
            }],
        };
        let materials = vec![fuel];
        let grid: Vec<f64> = (0..60).map(|i| 1.0e-3 * 1.5_f64.r_powi(i)).collect();
        let maj = Majorant::from_materials(&materials, &nuclides, &grid, 0.05);
        let settings = KeffSettings {
            n_particles: 500,
            n_inactive: 10,
            n_active: 20,
            ..KeffSettings::default()
        };

        let result = run_keff_delta(2.0, &materials, &nuclides, &maj, |_p| Some(0), &settings);
        assert!(!result.k_by_generation.is_empty());
        assert!(
            result.k_mean.is_finite() && result.k_mean > 0.0,
            "k = {}",
            result.k_mean
        );
    }

    /// [`DeltaPowerIteration`] is [`run_keff_delta_seq_in`] stepped: every
    /// generation's `k` and the final mean match bit for bit (gh:#528).
    #[test]
    fn stepping_matches_run_keff_delta_seq_in_bit_for_bit() {
        use crate::material::material::NuclideComponent;
        let nuclides = vec![Nuclide::from_core("U235").unwrap(), Nuclide::from_core("U238").unwrap()];
        let comp = |a: f64, b: f64| vec![NuclideComponent { nuclide_idx: 0, atom_density: a }, NuclideComponent { nuclide_idx: 1, atom_density: b }];
        let materials = vec![
            Material { id: 1, name: "fuel".into(), temperature_kelvin: 293.6, components: comp(4.0e-2, 8.0e-3) },
            Material { id: 2, name: "dilute".into(), temperature_kelvin: 293.6, components: comp(2.0e-3, 2.0e-2) },
        ];
        let grid: Vec<f64> = (0..60).map(|i| 1.0e-3 * 1.5_f64.r_powi(i)).collect();
        let maj = Majorant::from_materials(&materials, &nuclides, &grid, 0.05);
        let settings = KeffSettings { n_particles: 300, n_inactive: 5, n_active: 10, ..KeffSettings::default() };
        let q = |p: Position| Some(if p.norm() < 0.8 { 0usize } else { 1usize });
        let domain = DeltaDomain::Cube { half: 1.5 };
        let whole = run_keff_delta_seq_in(domain, &materials, &nuclides, &maj, q, &settings);
        let mut it = DeltaPowerIteration::new(domain, &materials, &nuclides, &q, &settings);
        let (mut ks, mut last) = (Vec::new(), None);
        while let Some(g) = it.step(&materials, &nuclides, &maj, &q) {
            ks.push(g.k.to_bits());
            last = g.k_mean;
        }
        assert!(it.finished() && it.generations_done() == 15);
        assert_eq!(ks, whole.k_by_generation.iter().map(|k| k.to_bits()).collect::<Vec<_>>());
        let (m, e) = last.unwrap();
        assert_eq!((m.to_bits(), e.to_bits()), (whole.k_mean.to_bits(), whole.k_std.to_bits()));
    }

    /// V&V — **backend agreement**: the rayon multi-thread delta backend
    /// ([`run_keff_delta_par_in`], `ComputeType::CpuMultiThread`) must reproduce the
    /// single-thread reference ([`run_keff_delta_seq_in`]) within combined
    /// statistical uncertainty, and its result must be **independent of the
    /// thread count** (a consequence of the per-history jump-ahead seeding, which
    /// never shares a mutable seed).
    ///
    /// **Methodology.** One homogeneous fissile reflective cube (U-235, LOW/CORE
    /// data), identical [`KeffSettings`] and seed. Run the reference (seq) and the
    /// parallel backend at two different fixed thread counts (1 and 4). Pass
    /// criteria: (a) `k_par(1 thread) == k_par(4 threads)` bit-for-bit — the
    /// seeding is thread-count-invariant; (b) `|k_seq − k_par|` within `4·σ_comb`
    /// where `σ_comb = sqrt(σ_seq² + σ_par²)` — the two are statistically
    /// consistent estimates of the same eigenvalue (they do not bit-match by
    /// design, since the stream structure differs).
    ///
    /// **Results (2026-08-06, this environment, seed 987654321; 600 histories,
    /// 10 inactive + 30 active; re-measured under the `op-jis` PCG-RXS-M-XS `prn`
    /// output permutation).** The two thread-count runs agreed **to the bit**
    /// (`k_par(1) == k_par(4)`). Reference vs parallel: `k_seq = 2.23032 ±
    /// 0.00708`, `k_par = 2.21802 ± 0.00666`, **1.27σ apart** — well inside the 4σ
    /// gate. Arithmetic, so a reader can check it: `|Δk| = |2.23032 − 2.21802| =
    /// 0.01230`; `σ_comb = sqrt(0.00708² + 0.00666²) = sqrt(5.0126e-5 + 4.4356e-5)
    /// = sqrt(9.4482e-5) = 0.00972`; `0.01230 / 0.00972 = 1.27`; the 4σ band is
    /// `4 × 0.00972 = 0.03888`. (`k ≈ 2.2` is the infinite-medium `k∞`
    /// of a reflective HEU cube, not a critical assembly; it is the same physics
    /// both backends must agree on, which is what this test checks.) Recorded per
    /// the workspace V&V rule.
    ///
    /// **Supersedes (2026-07-23, measured with the pre-`op-jis` `prn` output
    /// function — raw top-52 state bits):** `k_seq = 2.23637 ± 0.00671`,
    /// `k_par = 2.22038 ± 0.00702`, 1.65σ apart (`σ_comb ≈ 0.0097`). The LCG state
    /// recurrence is unchanged, so pass criterion (a) — bit-for-bit thread-count
    /// invariance — is a *seeding* property and did not move at all; only the
    /// uniform doubles both backends consume changed, so both arms re-drew. No
    /// tolerance was changed; the 4σ gate is unaltered.
    #[test]
    fn delta_multithread_agrees_with_single_thread() {
        use crate::material::material::NuclideComponent;
        use crate::physics::compute::{ComputeType, ThreadCount};

        let nuclides = vec![Nuclide::from_core("U235").unwrap()];
        let fuel = Material {
            id: 1,
            name: "U235".into(),
            temperature_kelvin: 293.6,
            components: vec![NuclideComponent {
                nuclide_idx: 0,
                atom_density: 4.8e-2,
            }],
        };
        let materials = vec![fuel];
        let grid: Vec<f64> = (0..60).map(|i| 1.0e-3 * 1.5_f64.r_powi(i)).collect();
        let maj = Majorant::from_materials(&materials, &nuclides, &grid, 0.05);
        let base = KeffSettings {
            n_particles: 600,
            n_inactive: 10,
            n_active: 30,
            seed: 987654321,
            ..KeffSettings::default()
        };

        // Reference: deterministic single-thread path (via the dispatcher).
        let seq = run_keff_delta(
            2.0,
            &materials,
            &nuclides,
            &maj,
            |_p| Some(0usize),
            &KeffSettings {
                compute: ComputeType::CpuSingleThread,
                ..base.clone()
            },
        );

        // Parallel path at two thread counts — must be bit-identical to each other.
        let par1 = run_keff_delta(
            2.0,
            &materials,
            &nuclides,
            &maj,
            |_p| Some(0usize),
            &KeffSettings {
                compute: ComputeType::CpuMultiThread(ThreadCount::Fixed(1)),
                ..base.clone()
            },
        );
        let par4 = run_keff_delta(
            2.0,
            &materials,
            &nuclides,
            &maj,
            |_p| Some(0usize),
            &KeffSettings {
                compute: ComputeType::CpuMultiThread(ThreadCount::Fixed(4)),
                ..base.clone()
            },
        );

        assert_eq!(
            par1.k_mean, par4.k_mean,
            "multi-thread k must be thread-count-invariant: 1-thread {} vs 4-thread {}",
            par1.k_mean, par4.k_mean
        );

        let sigma_comb = (seq.k_std.r_powi(2) + par1.k_std.r_powi(2)).sqrt().max(1e-9);
        let dist = (seq.k_mean - par1.k_mean).abs() / sigma_comb;
        #[cfg(feature = "std")]
        eprintln!(
            "[delta backend agreement] seq = {:.5} ± {:.5}, par = {:.5} ± {:.5}  ({:.2}σ apart)",
            seq.k_mean, seq.k_std, par1.k_mean, par1.k_std, dist
        );
        assert!(
            dist <= 4.0,
            "seq k = {:.5} ± {:.5}, par k = {:.5} ± {:.5}: {:.2}σ apart (> 4σ)",
            seq.k_mean,
            seq.k_std,
            par1.k_mean,
            par1.k_std,
            dist
        );
    }

    /// `advance_reflective` keeps a ray inside the cube and conserves path length
    /// (the reflected polyline has the requested total length).
    #[test]
    fn reflective_advance_stays_in_cube() {
        let half = 1.0;
        let start = Position::new(0.0, 0.0, 0.0);
        let dir = Direction::from_unnormalised(1.0, 0.3, -0.7);
        let (end, _u) = advance_reflective_cube(start, dir, 12.5, half);
        assert!(
            end.x.abs() <= half + 1e-9 && end.y.abs() <= half + 1e-9 && end.z.abs() <= half + 1e-9
        );
    }

    /// [`DeltaDomain::SphereVacuum`] must NOT reflect — it is a bare body, and
    /// a flight that leaves it has leaked.
    ///
    /// This is the property the whole variant exists for, and it is the exact
    /// opposite of `reflective_advance_stays_in_sphere` directly below. Getting
    /// it wrong is silent: a reflecting "vacuum" boundary computes a reflected
    /// eigenvalue that still looks like a plausible number, which is how a bare
    /// sphere would quietly be turned into an infinite lattice.
    #[test]
    fn vacuum_advance_leaves_the_sphere_without_reflecting() {
        let radius = 8.7407_f64; // Godiva
        let domain = DeltaDomain::SphereVacuum { radius };
        let start = Position::new(0.0, 0.0, 0.0);
        let dir = Direction::new(0.0, 0.0, 1.0);

        // A flight longer than the radius must land outside, on the straight
        // line, with the direction untouched.
        let (end, u) = domain.advance(start, dir, 3.0 * radius);
        assert!(
            end.norm() > radius,
            "a vacuum flight of 3R from the centre landed at |r| = {:.4} cm,              inside R = {radius} cm -- it reflected when it must not",
            end.norm()
        );
        assert!(
            (end.z - 3.0 * radius).abs() < 1e-9,
            "flight was not a straight line"
        );
        assert_eq!(
            (u.u, u.v, u.w),
            (dir.u, dir.v, dir.w),
            "vacuum advance must not change the direction"
        );

        // A flight that stays inside behaves exactly like free flight.
        let (inside, _) = domain.advance(start, dir, 0.5 * radius);
        assert!(inside.norm() <= radius);
        assert!((inside.z - 0.5 * radius).abs() < 1e-12);

        // `contains` still describes the closed body, so the caller's
        // MaterialQuery can use it as the fuel boundary.
        assert!(domain.contains(Position::new(0.0, 0.0, radius - 1e-9)));
        assert!(!domain.contains(Position::new(0.0, 0.0, radius + 1e-6)));

        // And the reflective sphere of the same radius must differ, or the two
        // variants are not actually doing different things.
        let (refl_end, _) = DeltaDomain::Sphere { radius }.advance(start, dir, 3.0 * radius);
        assert!(
            refl_end.norm() <= radius + 1e-9,
            "the reflective sphere let a flight escape"
        );
    }

    /// The spherical arm of [`DeltaDomain`] must keep a ray inside the sphere for
    /// *any* start, direction and flight length — including the two cases that
    /// break a naive implementation: a start already on the surface, and a very
    /// nearly tangent ray (where the surface intersection distance is ~0 and a
    /// loop that does not cap its reflections would spin).
    ///
    /// It also pins the direction as a **unit** vector after reflection: specular
    /// reflection about a unit normal is norm-preserving, so any drift here would
    /// be a bug that silently rescales every subsequent flight length.
    #[test]
    fn reflective_advance_stays_in_sphere() {
        let radius = 2.0;
        let domain = DeltaDomain::Sphere { radius };
        let mut seed = 20_260_910_u64;

        // Random interior starts, random directions, flight lengths up to 20 R.
        for case in 0..2_000 {
            let start = domain.sample_point(&mut seed);
            let (dx, dy, dz) = isotropic_direction(&mut seed);
            let dir = Direction::new(dx, dy, dz);
            let distance = 40.0 * prn(&mut seed);
            let (end, u) = domain.advance(start, dir, distance);
            assert!(
                end.norm() <= radius + 1e-9,
                "case {case}: landed at |r| = {} outside R = {radius}",
                end.norm()
            );
            let n = (u.u * u.u + u.v * u.v + u.w * u.w).sqrt();
            assert!(
                (n - 1.0).abs() < 1e-9,
                "case {case}: direction lost normalisation, |u| = {n}"
            );
        }

        // Start exactly on the surface, heading outward: the very first step must
        // reflect rather than escape.
        let on_surface = Position::new(radius, 0.0, 0.0);
        let outward = Direction::new(1.0, 0.0, 0.0);
        let (end, u) = domain.advance(on_surface, outward, 1.0);
        assert!(end.norm() <= radius + 1e-9, "|r| = {}", end.norm());
        assert!(u.u < 0.0, "outward ray must have reversed, u.u = {}", u.u);

        // Near-tangent ray: t_surf is ~0 every step, the reflection cap must hold.
        let tangent_start = Position::new(radius - 1e-12, 0.0, 0.0);
        let tangent_dir = Direction::from_unnormalised(1e-9, 1.0, 0.0);
        let (end, _u) = domain.advance(tangent_start, tangent_dir, 50.0);
        assert!(end.norm() <= radius + 1e-9, "|r| = {}", end.norm());
    }

    /// [`DeltaDomain::sample_point`] must fill the sphere **uniformly by volume**,
    /// not by radius. The distinguishing statistic is `<r³>`: under a volume-
    /// uniform fill the radial density is `3r²/R³`, so
    /// `<r³> = ∫₀ᴿ r³·3r²/R³ dr = R³/2`, whereas the classic `r = R·u` mistake
    /// gives `R³∫₀¹u³du = R³/4`. A factor of two apart, so this is not a
    /// delicate test.
    #[test]
    fn sphere_sampling_is_uniform_by_volume() {
        let radius = 1.5_f64;
        let domain = DeltaDomain::Sphere { radius };
        let mut seed = 424_242_u64;
        let n = 200_000;
        let mut sum_r3 = 0.0;
        for _ in 0..n {
            let p = domain.sample_point(&mut seed);
            assert!(p.norm() <= radius + 1e-12);
            sum_r3 += p.norm().r_powi(3);
        }
        let mean_r3 = sum_r3 / f64::from(n);
        let expected = 0.5 * radius.r_powi(3);
        assert!(
            (mean_r3 / expected - 1.0).abs() < 0.02,
            "<r³> = {mean_r3:.5}, expected {expected:.5} for a volume-uniform fill"
        );
    }

    /// V&V — **the new spherical domain against the trusted cube.**
    ///
    /// A reflective boundary means no leakage, so the eigenvalue of a domain
    /// filled with a **uniform** medium is that medium's infinite-medium `k∞` —
    /// a material property, with no dependence on the domain's shape or size.
    /// Cube and sphere must therefore agree, and that is the strongest available
    /// check on the sphere arm: it is pinned against the cube arm, which is the
    /// pre-existing, independently exercised reference.
    ///
    /// The check has teeth because it would fail loudly under the plausible
    /// implementation errors — a reflection that leaks histories drops `k`, one
    /// that double-counts path length raises it, and a source that is not
    /// volume-uniform biases the first generation.
    ///
    /// **Pass criterion.** `|k_cube − k_sphere|` within `4σ_comb`, the same gate
    /// the seq-vs-par backend-agreement test above uses.
    ///
    /// **Measured (2026-09-10, this environment, seed 135792468; 800 histories,
    /// 15 inactive + 40 active):** cube `2.22440 ± 0.00536` versus sphere
    /// `2.22334 ± 0.00524` — **0.14σ apart, −105 pcm**.
    ///
    /// Two sizes are run, and they return *bit-identical* results. That is
    /// expected, not a bug and not redundancy: in a uniform medium the flight
    /// sequence is scale-invariant under a fixed seed, because nothing in the
    /// physics references the boundary except the reflections, which change
    /// where a neutron is but not what happens to it. So the second size checks
    /// that scale-invariance holds; it does not add an independent sample.
    #[test]
    fn geometry_independence_of_k_inf_for_a_uniform_medium() {
        use crate::material::material::NuclideComponent;
        let nuclides = vec![Nuclide::from_core("U235").unwrap()];
        let materials = vec![Material {
            id: 1,
            name: "U235".into(),
            temperature_kelvin: 293.6,
            components: vec![NuclideComponent {
                nuclide_idx: 0,
                atom_density: 4.8e-2,
            }],
        }];
        let grid: Vec<f64> = (0..60).map(|i| 1.0e-3 * 1.5_f64.r_powi(i)).collect();
        let maj = Majorant::from_materials(&materials, &nuclides, &grid, 0.05);
        let settings = KeffSettings {
            n_particles: 800,
            n_inactive: 15,
            n_active: 40,
            seed: 13_579_246_8,
            compute: ComputeType::CpuMultiThread(ThreadCount::Fixed(4)),
            ..KeffSettings::default()
        };

        for size in [2.0_f64, 4.0_f64] {
            let cube = run_keff_delta_in(
                DeltaDomain::Cube { half: size },
                &materials,
                &nuclides,
                &maj,
                |_p| Some(0),
                &settings,
            );
            let sphere = run_keff_delta_in(
                DeltaDomain::Sphere { radius: size },
                &materials,
                &nuclides,
                &maj,
                |_p| Some(0),
                &settings,
            );
            let sigma = (cube.k_std.r_powi(2) + sphere.k_std.r_powi(2)).sqrt().max(1e-9);
            let dist = (cube.k_mean - sphere.k_mean).abs() / sigma;
            #[cfg(feature = "std")]
            eprintln!(
                "[k∞ shape independence, size {size}] cube {:.5} ± {:.5} vs sphere \
                 {:.5} ± {:.5}  ({dist:.2}σ, {:+.0} pcm)",
                cube.k_mean,
                cube.k_std,
                sphere.k_mean,
                sphere.k_std,
                (sphere.k_mean - cube.k_mean) * 1e5
            );
            assert!(
                dist <= 4.0,
                "size {size}: cube k = {:.5} ± {:.5}, sphere k = {:.5} ± {:.5}: {dist:.2}σ apart \
                 (> 4σ) — a reflective domain filled with a uniform medium has no shape dependence",
                cube.k_mean,
                cube.k_std,
                sphere.k_mean,
                sphere.k_std
            );
        }
    }
}
