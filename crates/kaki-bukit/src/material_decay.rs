// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>
//   Upstream files:   src/material.cc (Material::Decay, Material::comp,
//                     Material::Absorb, Material::Transmute),
//                     src/composition.cc (Composition::Decay, NewDecay)
//   Upstream commit:  d4faab7ce0566ccb8febfcf50915cdeedee59db0
//   Upstream licence: BSD-3-Clause, GPLv3-compatible.
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! Decay of **tracked** materials under the simulation's decay mode:
//! upstream `Material::Decay`, the lazy `Material::comp()`, and the decay
//! `Material::Absorb` performs, without a `Context`.
//!
//! # The smallest faithful design
//!
//! Upstream's decay logic reads four things from a material's `Context`: the
//! decay mode (`never`, `manual`, `lazy`), the current time, the time-step
//! length, and whether there is a context at all (an untracked material has
//! none). Here those are a [`DecayClock`], passed explicitly, and
//! `Option<&DecayClock>` stands for "has a context". The nuclear data is
//! [`MaterialDecayData`], caller-supplied, never vendored:
//!
//! - `threshold`: the decay constants `Material::Decay` tests against its
//!   `eps_decay` = 1e-4 threshold, which upstream reads from
//!   `pyne::decay_const` (`cyclus_nuc_data.h5`);
//! - `solve`: the chain the decay itself uses. Upstream's
//!   `Composition::NewDecay` does **not** use pyne's decay data: it uses the
//!   matrix compiled into `cram.c` (`pyne_cram_transmute_info`), which
//!   disagrees with `cyclus_nuc_data.h5` on several nuclides (kernel
//!   differential, finding 2). Build `solve` from that matrix to match
//!   upstream. Nuclides the `solve` chain does not list are **dropped**, as
//!   `NewDecay` drops nuclides `cram.c` does not know.
//!
//! # What follows upstream, and what does not
//!
//! Follows, literally: the mode tests; the `-1` meaning "now"; the refusal
//! to decay backwards or past "now" with a context, and to use "now"
//! without one; the threshold loop and its "more than 100 nuclides: just
//! decay" shortcut; the quantity kept fixed (`Transmute`); `prev_decay_time`
//! set to the target time and then, with a context, raised to "now" by
//! `Transmute`; `Absorb`'s untracked catch-up decay, its lazy-mode decay of
//! both operands, and its refusal to mix tracked and untracked materials;
//! and **the decay-line cache** ([`DecayLines`]). Upstream memoises every
//! decayed composition in a line shared by all compositions decayed from
//! the same original (`Composition::decay_line_`, keyed by total decay
//! time): a decay whose total time is already in the line returns that
//! stored composition object, so a two-step decay can be answered by an
//! earlier one-step result, and a zero-step decay of a decayed composition
//! returns the composition itself. The cache is observable (which object a
//! material holds, and its values), so it is ported, as a caller-owned
//! [`DecayLines`] passed to every call.
//!
//! Does not, by design:
//!
//! - **The solver.** Upstream runs `cram.c`'s generated CRAM order-14
//!   solver; this runs PETIR's CRAM48 (`DecaySolver::Cram48`). The two
//!   differ by CRAM14's approximation error, about 1e-14 relative to the
//!   largest nuclide.
//! # Verification
//!
//! `verification_and_validation/cyclus_kernel_differential/` row G8,
//! `tests/cyclus_kernel_differential_gaps_decay.rs`.

use petir::real::exp;

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::comp_math::CompMap;
use crate::composition::{AtomicMasses, Composition};
use crate::context::Context;
use crate::decay::{decay_composition_with_solver, DecayChain, DecaySolver};
use crate::error::{CyclusError, Result};
use crate::material::Material;
use crate::sim::{DecayMode, DEFAULT_TIME_STEP_DUR};

/// Upstream's `eps_decay` in `Material::Decay`: decay only if some nuclide's
/// number density would change by at least this fraction ("such that tritium
/// decays over 1 day").
pub const EPS_DECAY: f64 = 1e-4;

/// The part of a `Context` that decay reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecayClock {
    /// `sim_info().decay`.
    pub mode: DecayMode,
    /// `time()`, in time steps.
    pub time: i64,
    /// `sim_info().dt`, seconds per time step.
    pub dt: u64,
}

impl DecayClock {
    /// The clock of a simulation context.
    #[must_use]
    pub fn from_context(ctx: &Context) -> Self {
        Self {
            mode: ctx.sim_info().decay,
            time: ctx.time(),
            dt: ctx.sim_info().dt,
        }
    }
}

/// The caller-supplied data decay needs. See the [module docs](self).
#[derive(Debug, Clone)]
pub struct MaterialDecayData {
    /// Decay constants (per second) for the `eps_decay` test: upstream
    /// `pyne::decay_const`.
    pub threshold: DecayChain,
    /// The chain the decay solves: upstream's `cram.c` matrix.
    pub solve: DecayChain,
    /// Atomic masses for the atom/mass conversions.
    pub masses: AtomicMasses,
}

/// Upstream's decay-line cache (`Composition::decay_line_` and
/// `prev_decay_`), keyed by composition object
/// ([`Composition::object_id`]). Caller-owned, one per simulation; it grows
/// as upstream's does.
#[derive(Debug, Clone, Default)]
pub struct DecayLines {
    /// Object id -> (line index, the composition's own total decay steps).
    of: BTreeMap<u32, (usize, i64)>,
    /// Per line: total decay steps -> the composition decayed that far.
    lines: Vec<BTreeMap<i64, Composition>>,
}

impl DecayLines {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Upstream `Composition::Decay(delta, secs_per_timestep)`: the cached
    /// composition at this line's total `prev_decay_ + delta` if there is
    /// one, else a new decay (upstream `NewDecay`) stored in the line.
    fn decay(
        &mut self,
        comp: &Composition,
        delta: i64,
        secs_per_timestep: u64,
        data: &MaterialDecayData,
    ) -> Result<Composition> {
        let (line, prev) = match self.of.get(&comp.object_id()) {
            Some(v) => *v,
            None => {
                // A composition not made by a decay: a fresh line, prev 0.
                self.lines.push(BTreeMap::new());
                let v = (self.lines.len() - 1, 0);
                self.of.insert(comp.object_id(), v);
                v
            }
        };
        let tot = prev + delta;
        if let Some(c) = self.lines[line].get(&tot) {
            return Ok(c.clone());
        }
        let decayed = match solve(comp, delta, secs_per_timestep, data) {
            Ok(c) => c,
            Err(e) => return Err(e),
        };
        self.of.insert(decayed.object_id(), (line, tot));
        self.lines[line].insert(tot, decayed.clone());
        Ok(decayed)
    }
}

/// Decays `m` to `curr_time` (`-1`: the clock's time). Upstream
/// `Material::Decay(int curr_time)`. Returns `true` if the composition was
/// replaced.
///
/// `clock` is `Some` for a tracked material (one with a context);
/// `lines` is the simulation's decay-line cache.
///
/// # Errors
///
/// - [`CyclusError::Value`]: `curr_time < 0` without a clock.
/// - [`CyclusError::State`]: with a clock, a target before the material's
///   last decay or after the clock's time.
/// - Whatever the solve reports.
pub fn decay(
    m: &mut Material,
    curr_time: i64,
    clock: Option<&DecayClock>,
    data: &MaterialDecayData,
    lines: &mut DecayLines,
) -> Result<bool> {
    let mut curr = curr_time;
    match clock {
        Some(c) if c.mode == DecayMode::Never => return Ok(false),
        Some(c) => {
            if curr < 0 {
                curr = c.time;
            }
        }
        None => {
            if curr < 0 {
                return Err(CyclusError::Value(
                    "decay cannot use default time with NULL context",
                ));
            }
        }
    }
    let dt = curr - m.prev_decay_time();
    if let Some(c) = clock {
        if dt < 0 || curr > c.time {
            return Err(CyclusError::State(
                "Materials in a context cannot decay backwards or past the current simulation time!",
            ));
        }
    }

    let atoms = m.comp().atom().clone();
    let secs_per_timestep = match clock {
        Some(c) => c.dt,
        None => DEFAULT_TIME_STEP_DUR,
    };
    let mut go = atoms.len() > 100;
    if !go {
        for nuc in atoms.keys().rev() {
            let lambda_timesteps = data.threshold.decay_constant(*nuc) * secs_per_timestep as f64;
            let change = 1.0 - exp(-lambda_timesteps * dt as f64);
            if change >= EPS_DECAY {
                go = true;
                break;
            }
        }
        if !go {
            return Ok(false);
        }
    }

    // Upstream sets prev_decay_time before Transmute.
    m.set_prev_decay_time(curr);
    let decayed = match lines.decay(m.comp(), dt, secs_per_timestep, data) {
        Ok(c) => c,
        Err(e) => return Err(e),
    };
    match clock {
        // Transmute: with a context, prev_decay_time rises to the clock.
        Some(c) => m.transmute(decayed, c.time),
        None => m.transmute(decayed, i64::MIN),
    }
    Ok(true)
}

/// Upstream `Composition::NewDecay`: the atom vector restricted to the
/// nuclides `data.solve` lists, decayed for `delta` steps of
/// `secs_per_timestep` seconds.
fn solve(comp: &Composition, delta: i64, secs_per_timestep: u64, data: &MaterialDecayData) -> Result<Composition> {
    let mut n0 = CompMap::new();
    for (nuc, v) in comp.atom() {
        if data.solve.get(*nuc).is_some() {
            n0.insert(*nuc, *v);
        }
    }
    if comp.atom().is_empty() {
        return Composition::from_atom(CompMap::new(), &data.masses);
    }
    let start = match Composition::from_atom(n0, &data.masses) {
        Ok(c) => c,
        Err(e) => return Err(e),
    };
    // Upstream: static_cast<double>(secs_per_timestep) * delta.
    let t = secs_per_timestep as f64 * delta as f64;
    decay_composition_with_solver(&start, &data.solve, t, &data.masses, DecaySolver::Cram48)
}

/// The composition, decayed first in `lazy` mode. Upstream
/// `Material::comp()`, which calls `Decay(-1)` when the material has a
/// context whose mode is `lazy`.
///
/// # Errors
///
/// As [`decay`].
pub fn comp<'m>(
    m: &'m mut Material,
    clock: Option<&DecayClock>,
    data: &MaterialDecayData,
    lines: &mut DecayLines,
) -> Result<&'m Composition> {
    if let Some(c) = clock {
        if c.mode == DecayMode::Lazy {
            match decay(m, -1, clock, data, lines) {
                Ok(_) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(m.comp())
}

/// Absorbs `other` into `m`, decaying as upstream does, and leaves `other`
/// empty (quantity 0, composition and decay time unchanged), as upstream's
/// `mat->qty_ = 0` does. Upstream `Material::Absorb`.
///
/// `m_clock` and `other_clock` say whether each has a context (the same
/// context, when both do; `m_clock` is used).
///
/// - Untracked: refuses an `other` decayed further than `m`, then decays
///   `other` to `m`'s decay time.
/// - Tracked, `lazy` mode: decays both to the clock's time and sets `m`'s
///   decay time to it. **No** "more decayed" check (upstream has none on
///   this path).
/// - Tracked, other modes: no decay and no check.
///
/// Then reads both compositions (lazy decay again, a no-op at `dt = 0`) and
/// merges by mass, as [`Material::absorb`].
///
/// # Errors
///
/// [`CyclusError::Generic`] when one is tracked and the other not;
/// [`CyclusError::Value`] for the untracked decay-time check; as [`decay`].
pub fn absorb(
    m: &mut Material,
    other: &mut Material,
    m_clock: Option<&DecayClock>,
    other_clock: Option<&DecayClock>,
    data: &MaterialDecayData,
    lines: &mut DecayLines,
) -> Result<()> {
    if m_clock.is_some() != other_clock.is_some() {
        return Err(CyclusError::Generic("Cannot combine a tracked and untracked material!"));
    }
    match m_clock {
        None => {
            if other.prev_decay_time() > m.prev_decay_time() {
                return Err(CyclusError::Value(
                    "Cannot absorb a material that is more decayed than this one",
                ));
            }
            match decay(other, m.prev_decay_time(), None, data, lines) {
                Ok(_) => {}
                Err(e) => return Err(e),
            }
        }
        Some(c) if c.mode == DecayMode::Lazy => {
            let t = c.time;
            match decay(other, t, m_clock, data, lines) {
                Ok(_) => {}
                Err(e) => return Err(e),
            }
            match decay(m, t, m_clock, data, lines) {
                Ok(_) => {}
                Err(e) => return Err(e),
            }
            m.set_prev_decay_time(t);
        }
        Some(_) => {}
    }
    // `comp()` on both: lazy evaluation.
    match comp(m, m_clock, data, lines) {
        Ok(_) => {}
        Err(e) => return Err(e),
    }
    match comp(other, m_clock, data, lines) {
        Ok(_) => {}
        Err(e) => return Err(e),
    }
    // Upstream checks no decay time on the tracked path; `Material::absorb`
    // does, so hand it the incoming material at `m`'s decay time. `other`
    // keeps its own, emptied.
    let qty = other.quantity();
    let mut moved = match other.extract_qty(qty) {
        Ok(x) => x,
        Err(e) => return Err(e),
    };
    moved.set_prev_decay_time(m.prev_decay_time());
    m.absorb(moved, &data.masses)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decay::DecayData;
    use crate::nuclide::Nuc;
    use crate::sim::SimInfo;

    fn data() -> MaterialDecayData {
        let sr90 = Nuc(380900000);
        let y90 = Nuc(390900000);
        let chain = DecayChain::new()
            .with(sr90, DecayData::new(1e-6, alloc::vec![(y90, 1.0)]))
            .with(y90, DecayData::stable());
        MaterialDecayData { threshold: chain.clone(), solve: chain, masses: AtomicMasses::MassNumber }
    }

    fn mat() -> Material {
        let mut v = CompMap::new();
        v.insert(Nuc(380900000), 1.0);
        match Composition::from_mass(v, &AtomicMasses::MassNumber) {
            Ok(c) => match Material::new(2.0, c) {
                Ok(m) => m,
                Err(e) => panic!("{e:?}"),
            },
            Err(e) => panic!("{e:?}"),
        }
    }

    #[test]
    fn clock_reads_the_context() {
        let ctx = match Context::new(SimInfo::new(5).with_decay(DecayMode::Manual)) {
            Ok(c) => c,
            Err(e) => panic!("{e:?}"),
        };
        let c = DecayClock::from_context(&ctx);
        assert_eq!((c.mode, c.time, c.dt), (DecayMode::Manual, 0, DEFAULT_TIME_STEP_DUR));
    }

    #[test]
    fn modes_and_guards_follow_upstream() {
        let d = data();
        let mut lines = DecayLines::new();
        let mut m = mat();
        // Untracked: "now" is refused.
        assert!(decay(&mut m, -1, None, &d, &mut lines).is_err());
        // Never: nothing happens, whatever the target.
        let never = DecayClock { mode: DecayMode::Never, time: 3, dt: DEFAULT_TIME_STEP_DUR };
        assert!(matches!(decay(&mut m, 99, Some(&never), &d, &mut lines), Ok(false)));
        // Tracked: no decay past the clock.
        let lazy = DecayClock { mode: DecayMode::Lazy, ..never };
        assert!(decay(&mut m, 4, Some(&lazy), &d, &mut lines).is_err());
        // A lazy read decays to the clock and keeps the quantity.
        let before = m.comp().clone();
        let got = match comp(&mut m, Some(&lazy), &d, &mut lines) {
            Ok(c) => c.clone(),
            Err(e) => panic!("{e:?}"),
        };
        assert!(!got.same_object(&before));
        assert_eq!(m.prev_decay_time(), 3);
        assert_eq!(m.quantity(), 2.0);
        // A zero-step decay of a decayed composition returns it (cache).
        assert!(matches!(decay(&mut m, 3, Some(&DecayClock { mode: DecayMode::Manual, ..lazy }), &d, &mut lines), Ok(false)));
        // Mixing tracked and untracked is refused.
        let mut o = mat();
        assert!(absorb(&mut m, &mut o, Some(&lazy), None, &d, &mut lines).is_err());
        assert!(absorb(&mut m, &mut o, Some(&lazy), Some(&lazy), &d, &mut lines).is_ok());
        assert_eq!(o.quantity(), 0.0);
        assert_eq!(m.quantity(), 4.0);
    }
}
