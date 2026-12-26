#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
/// Tally definition — filter composition and accumulator.
///
/// C++ source: `src/tallies/tally.cpp`, `include/openmc/tallies/tally.h`.
///
/// A `Tally` accumulates scores over a user-defined subset of the phase space,
/// filtered by a conjunction of `Filter`s (cell, energy bin, material, mesh, …).
///
/// Score types: flux, total reaction rate, fission, absorption, current, etc.
/// Multiple scores can be accumulated per tally.
use super::filter::FilterKind;

/// Score type.  Maps to `openmc::TallyScore`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoreType {
    Flux,
    Total,
    Fission,
    Absorption,
    NuFission,
    /// Fission energy-deposition rate (a.k.a. heating from fission).
    ///
    /// Maps to `openmc::SCORE_KAPPA_FISSION` (`src/tallies/tally_scoring.cpp:1480`).
    /// Scores the fission reaction rate multiplied by the recoverable energy per
    /// fission `Q` \[J\], so the accumulated bin is a fission **power** in J per
    /// source-particle-generation. See [`super::scoring::Q_FISSION_J`] for the
    /// constant and its provenance; it is used to normalize a k-eigenvalue tally
    /// to a target reactor thermal power (the `tally-power-normalization`
    /// notebook).
    KappaFission,
    /// `(n,gamma)`, MT=102, as `get_nuclide_xs` reads it
    /// (`src/tallies/tally_scoring.cpp:522`): the reaction's own table, or
    /// absorption minus fission where the probability tables are sampled
    /// (gh:#2201). Track-length and collision estimators.
    NGamma,
    /// ~~`(n,xn)` scatter~~ **CORRECTED 2026-11-19** (gh:#680): the track-length
    /// and collision estimators score the **elastic** channel only; the
    /// scatter matrix ([`super::scoring::score_scatter_matrix`]) scores
    /// **every** scattering reaction weighted by its multiplicity, i.e. a
    /// *nu*-scatter matrix. Its row sum therefore differs from a track-length
    /// `ScatterN` (and from `Scatter`) by construction, by the (n,xn) excess.
    ScatterN,
    Current,
    Events,

    // ── GitHub #262 ────────────────────────────────────────────────────────
    /// `SCORE_SCATTER` — the plain scattering rate `Σ_t − Σ_a`
    /// (`src/tallies/tally_scoring.cpp:615`).
    ///
    /// **Not** the same quantity as [`Self::ScatterN`], which is the elastic
    /// channel only. Both exist because a P0 transfer matrix is built on the
    /// first and an (n,xn) production rate on the second.
    Scatter,
    /// `SCORE_NU_SCATTER` — the scattering rate weighted by the number of
    /// neutrons each scatter emits, so (n,2n) counts twice.
    NuScatter,
    /// `SCORE_DELAYED_NU_FISSION` — delayed fission production ν̄_d·Σ_f.
    /// **Kinetics.**
    DelayedNuFission,
    /// `SCORE_PROMPT_NU_FISSION` — prompt fission production ν̄_p·Σ_f.
    /// **Kinetics.**
    PromptNuFission,
    /// `SCORE_INVERSE_VELOCITY` — the flux-weighted `1/v` \[s/cm\]
    /// (`src/tallies/tally_scoring.cpp:607`), whose ratio to the flux gives
    /// the neutron generation time. **Kinetics.**
    InverseVelocity,
    /// `SCORE_DECAY_RATE` — `Σ_k λ_k ν̄_d,k Σ_f` \[cm⁻¹ s⁻¹\]
    /// (`src/tallies/tally_scoring.cpp:773`), summed over precursor groups.
    /// **Kinetics.**
    DecayRate,
    /// `SCORE_IFP_TIME_NUM`: the ancestor's lifetime at each collision that
    /// banked a fission site. A collision-estimator count (**kinetics**,
    /// gh:#2201).
    IfpTimeNumerator,
    /// `SCORE_IFP_BETA_NUM`: the same collisions whose ancestor was delayed.
    IfpBetaNumerator,
    /// `SCORE_IFP_DENOM`: every such collision with a full lineage.
    IfpDenominator,
    /// `SCORE_FISS_Q_PROMPT` — fission energy deposition counting the prompt
    /// components only.
    FissionQPrompt,
    /// `SCORE_FISS_Q_RECOV` — fission energy deposition counting everything
    /// recoverable, including delayed betas and gammas.
    ///
    /// Distinct from [`Self::KappaFission`], which carries this crate's single
    /// `Q_FISSION_J` constant; see [`super::scoring::Q_FISSION_PROMPT_J`] and
    /// [`super::scoring::Q_FISSION_RECOVERABLE_J`] for the split and its
    /// provenance.
    FissionQRecoverable,
    /// A reaction named by its MT, such as `(n,2n)` (16) or `(n,n1)` (51):
    /// `get_nuclide_xs` summed over the nuclides (`src/tallies/tally_scoring.cpp`,
    /// the `default` case). Scored by the surface-tracking transport.
    Mt(i32),
}

/// A single tally accumulator bin: running sum + sum-of-squares for statistics.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TallyBin {
    pub sum: f64,
    pub sum_sq: f64,
    pub count: u64,
    /// Running mean, for the **numerically stable** variance below.
    ///
    /// Kept beside `sum`/`sum_sq` rather than replacing them: OpenMC's
    /// statepoint format stores `sum` and `sum_sq`, so they have to be written
    /// out verbatim (`njoy-outram-park-fork::hdf5::statepoint_write`).
    mean_w: f64,
    /// Welford's `M2`, the running sum of squared deviations from the mean.
    m2: f64,
}

impl TallyBin {
    pub fn score(&mut self, value: f64) {
        self.sum += value;
        self.sum_sq += value * value;
        self.count += 1;
        // Welford, alongside the raw moments. One divide and two multiplies
        // per score; the cost is irrelevant next to a transport step and it
        // buys a variance that does not cancel.
        let delta = value - self.mean_w;
        self.mean_w += delta / self.count as f64;
        self.m2 += delta * (value - self.mean_w);
    }

    /// The **sample variance of the scores**, computed stably.
    ///
    /// # Why this exists rather than `sum_sq/n - mean^2`
    ///
    /// The textbook form subtracts two nearly-equal numbers whenever the
    /// relative spread is small, which is exactly the regime a well-converged
    /// tally bin lives in. It loses most of its significant digits there and
    /// **can go negative**, and both of this workspace's consumers then did
    /// something silently wrong with the result:
    ///
    /// - `WeightWindows::update_magic` guarded it with `var.max(0.0)`, turning
    ///   a cancelled variance into `rel_err = 0` -- so a cell whose variance
    ///   had lost all precision was treated as **perfectly resolved** and was
    ///   granted a weight window.
    /// - `rel_std_dev` took `variance.sqrt()` unguarded, so the same cell
    ///   produced **NaN** and was silently dropped from any figure of merit.
    ///
    /// This is the `bedok` lesson in a different guise (commit `98e7c0586`):
    /// there, a one-ulp `sinh` difference amplified by a catastrophically
    /// cancelling closed form made the solver take a different number of
    /// iterations and land somewhere else. A cancelling form feeding a
    /// **branch** does not round the answer, it changes which branch is taken.
    ///
    /// Welford's recurrence never forms the difference of two large numbers,
    /// so it stays accurate to full precision and cannot return a negative
    /// variance.
    pub fn variance(&self) -> f64 {
        if self.count < 2 {
            return 0.0;
        }
        self.m2 / (self.count - 1) as f64
    }

    /// Whether the textbook `sum_sq/n - mean^2` form has **catastrophically
    /// cancelled** for this bin -- it returns a non-positive variance where the
    /// stable form finds a positive one.
    ///
    /// Diagnostic only. It exists so the effect can be counted on a real
    /// problem instead of argued about.
    pub fn naive_variance_cancelled(&self) -> bool {
        if self.count < 2 || self.sum <= 0.0 {
            return false;
        }
        let n = self.count as f64;
        let mean = self.sum / n;
        let naive = (self.sum_sq / n - mean * mean) / (n - 1.0);
        naive <= 0.0 && self.variance() > 0.0
    }

    /// The mean over the bin's **own** realization count: the number of batches
    /// it was flushed (`self.count`), not a caller-supplied `n` (gh:#675). A
    /// triggered k run flushes fewer than `n_active` batches and fixed-source
    /// batching used to flush fewer than `n_batches`; `mean(settings.n_active)`
    /// was then 20x low. Prefer this to [`Self::mean`].
    pub fn mean_realized(&self) -> f64 {
        self.mean(self.count)
    }

    /// [`Self::mean_realized`] **normalised per source particle** (gh:#675).
    /// OpenMC divides every realization by its batch's source weight
    /// (`Tally::accumulate`, `src/tallies/tally.cpp:845-900`: `norm = total_source
    /// / (contributing_particles * gen_per_batch)`); this port's bins hold the raw
    /// per-batch sum, so the reader divides. Pass the source weight of ONE batch:
    /// `n_particles` for an eigenvalue run, `n_particles / n_batches` for a
    /// fixed-source run, or the sum of the source weights under UFS. With equal
    /// batches this equals upstream's per-realization normalisation; the
    /// relative standard deviation is scale-free, so
    /// [`Self::rel_std_dev_realized`] needs no counterpart.
    pub fn mean_per_source_particle(&self, source_weight_per_batch: f64) -> f64 {
        self.mean_realized() / source_weight_per_batch
    }

    /// [`Self::rel_std_dev`] over the bin's OWN realization count
    /// (gh:#675).
    pub fn rel_std_dev_realized(&self) -> f64 {
        self.rel_std_dev(self.count)
    }

    /// Mean over `n_realizations` active batches.
    pub fn mean(&self, n_realizations: u64) -> f64 {
        if n_realizations == 0 {
            return 0.0;
        }
        self.sum / n_realizations as f64
    }

    /// Relative standard deviation (as fraction of mean).
    pub fn rel_std_dev(&self, n_realizations: u64) -> f64 {
        if n_realizations < 2 {
            return f64::INFINITY;
        }
        let n = n_realizations as f64;
        let mean = self.sum / n;
        if mean == 0.0 {
            return f64::INFINITY;
        }
        // **This returns the relative standard error OF THE MEAN**, i.e.
        // `sqrt(s^2 / n) / mean`, which is what every caller wants and what the
        // `sum_sq` path below computes: `(sum_sq/n - mean^2)/(n-1)` is
        // algebraically `s^2/n` exactly, not `s^2`.
        //
        // **FIXED 2026-09-24 — this branch was returning `sqrt(s^2)/mean`, i.e.
        // exactly `sqrt(n)` TOO LARGE.** `Self::variance` is the sample variance
        // of the realization values; dividing by `n` once more is what turns it
        // into the variance of their mean, and that step was missing when the
        // Welford path was added. The two branches therefore computed different
        // quantities, and the branch taken in the ORDINARY case (one score per
        // bin per batch, so `count == n_realizations`) was the wrong one.
        //
        // The error scales with the realization count, which is how it was
        // found: a shielding tally at 270 realizations resolved 2 mesh cells
        // where the same run at 10 realizations resolved 384, because `R` was
        // inflated by `sqrt(270) = 16.4` against `sqrt(10) = 3.2`. More
        // statistics made the reported error worse, which no correct estimator
        // does.
        let variance = if self.count == n_realizations {
            self.variance() / n
        } else {
            (self.sum_sq / n - mean * mean) / (n - 1.0)
        };
        variance.max(0.0).sqrt() / mean.abs()
    }
}

#[cfg(test)]
mod bin_variance_tests {
    use super::*;

    /// **The textbook variance cancels, and the stable one does not.**
    ///
    /// Scores a bin with values whose spread is tiny next to their magnitude --
    /// the regime a converged tally bin sits in, and the regime that breaks
    /// `sum_sq/n - mean^2`.
    ///
    /// # Result
    ///
    /// At a mean of 1e8 with a spread of 1e-3, the naive form returns a
    /// NEGATIVE variance while Welford returns the right one to ~1e-12
    /// relative. Negative is the visible failure; the dangerous one is the
    /// near-miss just above zero, which produces a plausible-looking but wrong
    /// relative error and no warning at all.
    #[test]
    fn the_textbook_variance_cancels_where_welford_does_not() {
        let mean = 1.0e8_f64;
        let spread = 1.0e-3_f64;
        let values: Vec<f64> = (0..20)
            .map(|k| mean + spread * ((k as f64) - 9.5) / 9.5)
            .collect();

        let mut bin = TallyBin::default();
        for v in &values {
            bin.score(*v);
        }

        // Reference: two-pass, which is accurate because it never forms the
        // difference of two large numbers.
        let m = values.iter().sum::<f64>() / values.len() as f64;
        let reference = values.iter().map(|v| (v - m) * (v - m)).sum::<f64>()
            / (values.len() - 1) as f64;

        let n = bin.count as f64;
        let naive_mean = bin.sum / n;
        let naive = (bin.sum_sq / n - naive_mean * naive_mean) / (n - 1.0);

        #[cfg(feature = "std")]
        println!(
            "reference {reference:.6e}  welford {:.6e}  naive {naive:.6e}",
            bin.variance()
        );
        // **1e-4, not 1e-9, and the reason matters.** This case has a
        // condition number of order (mean/spread)^2 ~ 1e22 for the variance,
        // so NO finite-precision method keeps nine digits here -- Welford is
        // stable, not exact. Measured: it lands 2.7e-5 relative from the
        // two-pass reference while the naive form returns a NEGATIVE variance
        // six orders of magnitude out. A 1e-9 gate would fail a correct
        // implementation, which is a gate sized off hope rather than off what
        // the arithmetic can deliver.
        assert!(
            (bin.variance() - reference).abs() <= 1.0e-4 * reference,
            "Welford variance {} is not the reference {reference} (rel {:.2e})",
            bin.variance(),
            ((bin.variance() - reference) / reference).abs()
        );
        assert!(
            naive <= 0.0 || (naive - reference).abs() > 0.5 * reference,
            "this test is pointless unless the naive form actually fails here; \
             it returned {naive} against a true {reference}"
        );
        assert!(
            bin.naive_variance_cancelled(),
            "the cancellation detector should fire on exactly this case"
        );
    }

    /// A well-spread bin must be unaffected -- the stable variance must not move
    /// ordinary results.
    ///
    /// **This test asserted the WRONG VALUE from the day it was written, and its
    /// own name is what makes that worth recording.** It claimed
    /// `rel_std_dev == sqrt(2.5)/3`, which is the sample standard deviation over
    /// the mean; the relative standard error OF THE MEAN is
    /// `sqrt(2.5/5)/3` -- smaller by `sqrt(5) = 2.236`. So the one test written
    /// to confirm that adding Welford "did not move ordinary results" instead
    /// **pinned a 2.236x regression in place**, and the two branches of
    /// `rel_std_dev` silently computed different quantities for four days.
    ///
    /// Both branches are now asserted to agree, which is the check that would
    /// have caught it: they are two formulas for one quantity, so the test that
    /// matters is that they return the same number, not that either returns a
    /// number someone wrote down.
    #[test]
    fn a_well_conditioned_bin_is_unchanged() {
        let xs = [1.0_f64, 2.0, 3.0, 4.0, 5.0];
        let mut bin = TallyBin::default();
        for v in xs {
            bin.score(v);
        }
        // Sample variance of the VALUES: sum (x - 3)^2 / 4 = 10/4 = 2.5.
        assert!((bin.variance() - 2.5).abs() < 1.0e-12, "variance {}", bin.variance());
        assert!(!bin.naive_variance_cancelled());

        // Relative standard error of the MEAN: sqrt(s^2 / n) / mean.
        let n = xs.len() as f64;
        let want = (2.5_f64 / n).sqrt() / 3.0;
        let rel = bin.rel_std_dev(5);
        assert!((rel - want).abs() < 1.0e-12, "rel {rel}, want {want}");

        // **The two branches must agree.** `rel_std_dev` takes the Welford path
        // when `count == n_realizations` and the `sum_sq` path otherwise; they
        // are two formulas for one quantity, and asserting they match is what
        // catches a missing `/ n` in either.
        let mean = bin.sum / n;
        let via_sum_sq = ((bin.sum_sq / n - mean * mean) / (n - 1.0)).sqrt() / mean;
        assert!(
            (rel - via_sum_sq).abs() < 1.0e-12,
            "the Welford path gives {rel} and the sum_sq path {via_sum_sq}; they \
             must be the same quantity"
        );
    }
}

/// Which events a reaction-rate tally is estimated from (OpenMC's
/// `TallyEstimator`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TallyEstimator {
    /// Every flight segment, `w d Σ_x`.
    #[default]
    TrackLength,
    /// Every collision, `(w / Σ_t) Σ_x` (`score_collision_tally`,
    /// `src/tallies/tally_scoring.cpp:2532`). Surface-tracked regions only.
    Collision,
    /// Every collision, from what it did (`score_analog_tally_ce`,
    /// `src/tallies/tally_scoring.cpp:2308`): the reaction, the outgoing
    /// energy and angle, the banked neutrons. Surface-tracked regions only.
    Analog,
}

/// A tally.  Maps to `openmc::Tally`.
#[derive(Debug, Clone, PartialEq)]
pub struct Tally {
    pub id: i32,
    pub name: String,
    /// The filters this tally is conditioned on, as a closed enum rather than
    /// trait objects — see [`super::filter::FilterKind`] for why (workspace
    /// design rules: traits for the contract, enums for dispatch).
    pub filters: Vec<FilterKind>,
    pub scores: Vec<ScoreType>,
    /// Accumulated bins, indexed `[filter_bin * n_scores + score_idx]`.
    pub bins: Vec<TallyBin>,
    /// A differential operator this tally is estimated under (gh:#263), or `None`
    /// for an ordinary tally. It is a declaration the derivative drivers read:
    /// `physics::derivative_run::DerivativeSpec::for_tally` builds the spec for a
    /// bin's score. Scoring by the ordinary drivers ignores it.
    pub derivative: Option<crate::tally::derivative::TallyDerivative>,
    /// The estimator; surface and mesh-surface tallies ignore it.
    pub estimator: TallyEstimator,
    /// `(score index, trigger)`: an eigenvalue run with a tally that has any
    /// stops only once each of them, and the `k` trigger if set, is met
    /// (`check_triggers`, `src/tallies/trigger.cpp`).
    pub triggers: Vec<(usize, crate::tally::trigger::Trigger)>,
    /// OpenMC's `need_depletion_rx`: score `(n,gamma)` from the sampled
    /// capture value itself where probability tables apply, not from
    /// `absorption - fission`. Set by the depletion rate tally.
    pub depletion_rx: bool,
}

impl Tally {
    /// The same tally estimated from `estimator`'s events.
    #[must_use]
    pub fn with_estimator(mut self, estimator: TallyEstimator) -> Self {
        self.estimator = estimator;
        self
    }

    /// The same tally differentiated by `derivative`
    /// ([`crate::tally::differential`]): collision or analog estimator only.
    #[must_use]
    pub fn with_derivative(mut self, derivative: crate::tally::derivative::TallyDerivative) -> Self {
        self.derivative = Some(derivative);
        self
    }

    /// Whether any score needs IFP lineage (`ifp-*`).
    #[must_use]
    pub fn has_ifp_score(&self) -> bool {
        self.scores.iter().any(|s| matches!(s, ScoreType::IfpTimeNumerator | ScoreType::IfpBetaNumerator | ScoreType::IfpDenominator))
    }

    /// Add a trigger on score `score`, over every filter bin of it.
    #[must_use]
    pub fn with_trigger(mut self, score: usize, trigger: crate::tally::trigger::Trigger) -> Self {
        self.triggers.push((score, trigger));
        self
    }

    /// The largest uncertainty / threshold ratio of [`Self::triggers`]
    /// (`check_tally_triggers`): at most 1 once all are met, zero without any.
    #[must_use]
    pub fn trigger_ratio(&self) -> f64 {
        let n = self.n_realizations() as usize;
        let stride = self.scores.len().max(1);
        self.triggers.iter().fold(0.0, |worst, (score, trigger)| {
            let stats: Vec<_> = self.bins.iter().skip(*score).step_by(stride).map(|b| crate::tally::trigger::BinStats { sum: b.sum, sum_sq: b.sum_sq }).collect();
            worst.max(crate::tally::trigger::limiting_ratio(&stats, n, core::slice::from_ref(trigger)))
        })
    }

    /// Realizations (flushed batches) this tally has accumulated: the largest bin
    /// count (every bin of a tally is flushed together, so they are all equal;
    /// an unflushed tally gives 0). The count tally readers should use instead of
    /// a caller-supplied `n` (gh:#675).
    pub fn n_realizations(&self) -> u64 {
        self.bins.iter().map(|b| b.count).max().unwrap_or(0)
    }

    /// [`Self::validate`] plus a check against the geometry (gh:#677): a Cell or
    /// Universe filter reads the coordinate path into fixed arrays of
    /// [`super::filter::MAX_PATH_LEVELS`] levels, and a deeper level would be
    /// dropped from the filter's match WITHOUT any signal. OpenMC sizes its
    /// coordinate array per model, with no such cap (taken from its design, the
    /// vendored source is not in this checkout), so a deeper model is refused
    /// here rather than truncated.
    ///
    /// # Errors
    ///
    /// What [`Self::validate`] refuses, or a Cell/Universe-filtered tally on a
    /// geometry whose coordinate path can be deeper than `MAX_PATH_LEVELS`.
    pub fn validate_for_geometry(&self, geom: &crate::geometry::geometry::Geometry) -> Result<(), String> {
        self.validate()?;
        let uses_path = self.filters.iter().any(|f| {
            matches!(
                f,
                super::filter::FilterKind::Cell(_) | super::filter::FilterKind::Universe(_)
            )
        });
        let depth = geometry_path_depth(geom);
        if uses_path && depth > super::filter::MAX_PATH_LEVELS {
            return Err(format!(
                "tally {} filters on cell/universe, but the geometry's coordinate path can be {depth} levels deep and \
                 the filter records at most {} (gh:#677)",
                self.id,
                super::filter::MAX_PATH_LEVELS
            ));
        }
        Ok(())
    }

    /// Total number of bins = product of each filter's bin count × number of scores.
    pub fn n_bins(&self) -> usize {
        self.filters.iter().map(|f| f.n_bins()).product::<usize>() * self.scores.len()
    }

    /// Reject score/filter combinations upstream refuses (GitHub #262).
    ///
    /// A [`FilterKind::DelayedGroup`] filter is defined only with
    /// `delayed-nu-fission`, `decay-rate` and `ifp-beta-numerator`:
    /// OpenMC's `Tally::set_scores` stops with "Cannot tally ... with a
    /// delayedgroup filter" (`src/tallies/tally.cpp:569`). Here any other
    /// score would deposit nothing, a silent zero, so it is an error instead.
    /// A delayed-group filter beside a track-splitting mesh filter is also
    /// refused: the per-group deposit is not split across mesh cells.
    ///
    /// **A `LegendreFilter` or `MuFilter` off the scatter matrix is refused
    /// too** (gh:#676): ~~no production path set `FilterEvent::mu`~~ **CORRECTED
    /// 2026-11-19:** the scatter arms now supply the lab cosine to the matrix
    /// estimator; any other tally would still bin `mu = 0` and look plausible.
    pub fn validate(&self) -> Result<(), String> {
        if self.estimator == TallyEstimator::Analog {
            if let Some(score) = self.scores.iter().find(|s| !super::analog::analog_scores(s)) {
                return Err(format!("tally {}: the analog estimator here does not compute {score:?}", self.id));
            }
        }
        // The scatter matrix ([`super::scoring::score_scatter_matrix_mu`]) now
        // supplies the lab cosine, so a `MuFilter` is meaningful on a tally that
        // goes through it (an `EnergyOutFilter`, or a `NuScatter` score). On any
        // other tally nothing sets `mu` and it would bin `mu = 0`.
        let matrix = self.filters.iter().any(|f| matches!(f, FilterKind::EnergyOut(_)))
            || self.scores.iter().any(|s| matches!(s, ScoreType::NuScatter))
            || self.estimator == TallyEstimator::Analog;
        if self.filters.iter().any(|f| matches!(f, FilterKind::Mu(_))) && !matrix {
            return Err(format!(
                "tally {}: a Mu filter needs the scattering cosine, which only the scatter \
                 matrix supplies (an EnergyOut filter or a NuScatter score); on this tally \
                 it would bin mu = 0 (gh:#676)",
                self.id
            ));
        }
        // A Legendre filter likewise expands in the cosine, on the scatter matrix
        // only (`score_scatter_matrix_mu`); on any other tally it has no path.
        if self.filters.iter().any(|f| matches!(f, FilterKind::Legendre(_))) && !matrix {
            return Err(format!(
                "tally {}: a Legendre filter expands in the scattering cosine, which only the \
                 scatter matrix supplies (an EnergyOut filter or a NuScatter score); on this \
                 tally it would score P_n(0) or zero (gh:#676)",
                self.id
            ));
        }
        // OpenMC lays a tally out as `[filter][nuclide][score]`.
        let n_filters = self.filters.len();
        if self.filters.iter().enumerate().any(|(i, f)| matches!(f, FilterKind::Nuclide(_)) && i + 1 != n_filters) {
            return Err("a nuclide filter must be the last filter of its tally".into());
        }
        if self.filters.iter().any(|f| matches!(f, FilterKind::DelayedGroup(_))) {
            for s in &self.scores {
                if !matches!(s, ScoreType::DelayedNuFission | ScoreType::DecayRate | ScoreType::IfpBetaNumerator) {
                    return Err(format!(
                        "tally {}: score {:?} cannot be tallied with a delayed-group filter \
                         (upstream tally.cpp:569 allows only delayed-nu-fission, decay-rate and ifp-beta-numerator)",
                        self.id, s
                    ));
                }
            }
            if self.filters.iter().any(|f| f.splits_track_length()) {
                return Err(format!(
                    "tally {}: a delayed-group filter cannot be combined with a mesh filter \
                     that splits track length",
                    self.id
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod validate_tests {
    use super::*;
    use crate::tally::filter::{FilterKind, MuFilter};

    /// gh:#676: a Mu or Legendre filter is refused at validation, since nothing
    /// supplies `mu`; an ordinary tally still validates.
    #[test]
    fn validate_refuses_mu_filters_and_accepts_an_ordinary_tally() {
        let mut t = Tally {
            id: 4,
            name: "mu".into(),
            filters: vec![FilterKind::mu(vec![-1.0, 0.0, 1.0])],
            scores: vec![ScoreType::Scatter],
            bins: vec![], derivative: None, estimator: Default::default(),
            triggers: Vec::new(),
            depletion_rx: false,
        };
        let e = t.validate().unwrap_err();
        assert!(e.contains("scattering cosine"), "{e}");
        // On the scatter matrix (a NuScatter score) the cosine is supplied.
        t.scores = vec![ScoreType::NuScatter];
        assert!(t.validate().is_ok());
        t.scores = vec![ScoreType::Scatter];
        // Legendre: the same rule.
        t.filters = vec![FilterKind::Legendre(crate::tally::filter_extra::LegendreFilter { order: 1 })];
        assert!(t.validate().is_err());
        t.scores = vec![ScoreType::NuScatter];
        assert!(t.validate().is_ok());
        t.scores = vec![ScoreType::Scatter];
        t.filters.clear();
        assert!(t.validate().is_ok());
    }
}

#[cfg(test)]
mod realization_tests {
    use super::*;

    /// gh:#675: a tally reports its own realization count, and `mean_realized`
    /// divides by it, so a run that flushed fewer batches than the caller asked
    /// for is not read 20x low. Four batches of 10: mean 10 whether or not anyone
    /// remembers `n_active`; `mean(40)` shows the old mistake.
    #[test]
    fn a_tally_reports_its_own_realization_count() {
        let mut t = Tally { id: 1, name: "n".into(), filters: vec![], scores: vec![ScoreType::Flux], bins: vec![TallyBin::default()], derivative: None, estimator: TallyEstimator::TrackLength, triggers: Vec::new(), depletion_rx: false };
        assert_eq!(t.n_realizations(), 0);
        for _ in 0..4 {
            t.bins[0].score(10.0);
        }
        assert_eq!(t.n_realizations(), 4);
        assert_eq!(t.bins[0].mean_realized(), 10.0);
        assert_eq!(t.bins[0].rel_std_dev_realized(), 0.0, "identical batches: zero variance");
        assert_eq!(t.bins[0].mean(40), 1.0, "the caller-supplied n of the old API reads 10x low");
        assert_eq!(t.bins[0].mean_per_source_particle(5.0), 2.0, "10 per batch over 5 source particles");
    }
}

/// The deepest coordinate path a particle can have in `geom`: one level per
/// nested universe, plus one per lattice tile coordinate (a lattice is a level of
/// its own). A reference cycle is cut at 64 levels, which is deeper than any cap.
pub fn geometry_path_depth(geom: &crate::geometry::geometry::Geometry) -> usize {
    use crate::geometry::cell::CellFill;
    use crate::geometry::lattice::Lattice;
    fn universe_depth(geom: &crate::geometry::geometry::Geometry, u: usize, guard: usize) -> usize {
        if guard >= 64 {
            return guard;
        }
        let Some(univ) = geom.universes.get(u) else { return 1 };
        let mut deepest = 1;
        for &ci in &univ.cell_indices {
            let below = match geom.cells.get(ci).map(|c| &c.fill) {
                Some(CellFill::Universe(v)) => universe_depth(geom, *v, guard + 1),
                Some(CellFill::Lattice(l)) => {
                    let members: Vec<usize> = match geom.lattices.get(*l) {
                        Some(Lattice::Rect(r)) => r.universes.iter().copied().chain(r.outer).collect(),
                        Some(Lattice::Hex(h)) => h
                            .universes
                            .iter()
                            .filter_map(|&x| usize::try_from(x).ok())
                            .chain(h.outer)
                            .collect(),
                        None => Vec::new(),
                    };
                    1 + members.into_iter().map(|v| universe_depth(geom, v, guard + 1)).max().unwrap_or(0)
                }
                _ => 0,
            };
            deepest = deepest.max(1 + below);
        }
        deepest
    }
    universe_depth(geom, geom.root_universe, 0)
}

#[cfg(test)]
mod path_depth_tests {
    use crate::geometry::cell::{inside};
    use super::*;
    use crate::geometry::cell::{Cell, CellFill, HalfSpaceSense, RegionToken};
    use crate::geometry::geometry::Geometry;
    use crate::geometry::position::Position;
    use crate::geometry::surface::{BoundaryType, SurfaceKind};
    use crate::geometry::universe::Universe;
    use crate::tally::filter::{CellFilter, FilterKind, MAX_PATH_LEVELS};

    /// A chain of `n` universes, each one cell filled with the next: depth `n`.
    fn chain(n: usize) -> Geometry {
        let cells = (0..n)
            .map(|i| {
                let fill = if i + 1 < n { CellFill::Universe(i + 1) } else { CellFill::Material(0) };
                Cell::fill(
                    i as i32 + 1,
                    inside(0).tokens(),
                    fill,
                    Position::ZERO,
                )
            })
            .collect();
        Geometry::new(vec![SurfaceKind::sphere(0.0, 0.0, 0.0, 1.0, BoundaryType::Vacuum)], cells, (0..n).map(|i| Universe::new(i as i32, vec![i])).collect(), vec![], 0)
    }

    /// gh:#677: a geometry nested deeper than the filter arrays is refused for a
    /// Cell-filtered tally instead of silently truncated; a shallow one is fine,
    /// and a tally with no path filter is not affected by depth.
    #[test]
    fn a_too_deep_geometry_is_refused_for_a_cell_filter() {
        let tally = |filters| Tally::new(1, "t", filters, vec![ScoreType::Flux]);
        let cell_filtered = tally(vec![FilterKind::cell(vec![0])]);
        let plain = tally(vec![]);
        assert_eq!(geometry_path_depth(&chain(3)), 3);
        assert!(cell_filtered.validate_for_geometry(&chain(MAX_PATH_LEVELS)).is_ok());
        let deep = chain(MAX_PATH_LEVELS + 1);
        assert!(cell_filtered.validate_for_geometry(&deep).unwrap_err().contains("coordinate path"));
        assert!(plain.validate_for_geometry(&deep).is_ok());
    }
}

impl Tally {
    /// `openmc.Tally`: empty bins sized from the filters and scores.
    #[must_use]
    pub fn new(id: i32, name: impl Into<String>, filters: Vec<FilterKind>, scores: Vec<ScoreType>) -> Self {
        let mut tally = Tally { id, name: name.into(), filters, scores, bins: Vec::new(), derivative: None, estimator: TallyEstimator::TrackLength, triggers: Vec::new(), depletion_rx: false };
        tally.bins = vec![TallyBin::default(); tally.n_bins()];
        // `Tally::set_filters`: a reaction filter needs the collision.
        if tally.filters.iter().any(|f| matches!(f, FilterKind::Reaction(_))) {
            tally.estimator = TallyEstimator::Collision;
        }
        // `Tally::set_scores`: the IFP scores are collision estimators.
        if tally.has_ifp_score() {
            tally.estimator = TallyEstimator::Collision;
        }
        tally
    }
}

#[cfg(test)]
mod trigger_tests {
    use super::*;

    /// Two batches of 0.9 and 1.1: mean 1, standard error 0.1, so twice a
    /// relative-error threshold of 0.05 and half of one of 0.2.
    #[test]
    fn a_trigger_ratio_is_the_worst_uncertainty_over_its_threshold() {
        use crate::tally::trigger::{Trigger, TriggerMetric};
        let at = |threshold| Trigger { metric: TriggerMetric::RelativeError, threshold, ignore_zeros: false };
        let mut t = Tally::new(1, "", Vec::new(), vec![ScoreType::Flux]).with_trigger(0, at(0.05));
        for b in &mut t.bins {
            (b.sum, b.sum_sq, b.count) = (2.0, 2.02, 2);
        }
        assert!((t.trigger_ratio() - 2.0).abs() < 1.0e-9);
        t.triggers = vec![(0, at(0.2))];
        assert!((t.trigger_ratio() - 0.5).abs() < 1.0e-9);
    }
}
