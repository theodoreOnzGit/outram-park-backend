//! S(α,β) thermal scattering tables — the bound-atom scattering treatment.
//!
//! C++ analogue: `src/thermal.cpp`, `include/openmc/thermal.h` (the ACE
//! `ThermalScattering` / `ThermalData` blocks).
//!
//! **Why this exists.** Below a few eV the free-gas treatment of scattering from
//! bound atoms is wrong: chemical binding raises the bound cross section
//! (≈ 81.8 b per H in H₂O at E→0 vs the 20.4 b free-atom limit) and lets the
//! neutron *up-scatter* off the thermal motion of the molecule, which is what
//! establishes the Maxwellian thermal spectrum in a moderator. A fast-metal
//! sphere (Godiva) never reaches these energies, but a *thermal* LWR pin-cell
//! lives or dies on it.
//!
//! **Data-free, like the rest of `outram-mc-libs`.** This struct holds no ENDF
//! parsing of its own: it is built from the njoy consumer surface
//! [`njoy_outram_park_fork::thermr::scattering`], which reads the ENDF/B `tsl-*`
//! thermal evaluation and answers the transport questions — σ(E) per channel and
//! the secondary energy/angle distributions.
//!
//! **Two ways in.** [`ThermalScattering::from_endf_file`] reads a published
//! `tsl-*.endf` tape; [`ThermalScattering::from_leapr`] regenerates the law from
//! the ~12 kB LEAPR card deck compiled into the njoy crate, so no data file has
//! to exist. Both funnel into the same [`ThermalScattering::from_tape`], so the
//! physics and the grids are identical — they differ only in provenance and
//! therefore in **validation standing**, which
//! [`SabRequest::validation`](njoy_outram_park_fork::leapr::generate::SabRequest::validation)
//! reports per material. Prefer the published tape where you have it.
//!
//! To keep the transport hot-loop cheap
//! (the inelastic kernel integrates the S(α,β) double-differential per call),
//! this type **pre-tabulates** the smooth quantities on a fixed energy grid at
//! construction, exactly as NJOY/ACE bakes the ITIE/ITXE blocks, and the run-time
//! path only interpolates and samples.
//!
//! **Scope — all three ENDF MF=7 thermal channels.**
//!
//! | Channel | ENDF | Scatterers | Held as |
//! |---|---|---|---|
//! | Incoherent inelastic | MT=4 | every `tsl` evaluation | [`ThermalScattering`] (always) |
//! | Coherent elastic (Bragg) | MT=2, LTHR=1/3 | graphite, Be, BeO, SiC, Al | [`ThermalElastic::Coherent`] |
//! | Incoherent elastic | MT=2, LTHR=2/3 | H in ZrH, polyethylene | [`ThermalElastic::Incoherent`] |
//!
//! A given evaluation has **at most one** elastic law, so the two are an enum
//! (workspace rule: enum dispatch, never trait objects). Light water has no
//! thermal elastic at all and takes [`ThermalElastic::None`], which reproduces
//! the pre-2026-08-11 inelastic-only behaviour exactly.
//!
//! **Why the elastic channel matters (HTR-10).** For crystalline graphite —
//! the HTR-10 moderator — coherent elastic *dominates*: measured through this
//! path against ENDF/B-VIII.0 `tsl-crystalline-graphite` (MAT 30) at 0.0253 eV
//! and 296 K, σ_coh_el = 4.5514 b against σ_inel = 0.4864 b, so the elastic
//! channel is 90.3 % of bound thermal scattering. Wiring only the inelastic
//! channel would give a graphite pebble ~10 % of its true thermal cross section
//! — worse than the free-gas treatment it replaces. See bead `op-nhoa`.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use njoy_outram_park_fork::NjoyError;

use crate::rng::lcg::prn;
use crate::mathf::RealMath;

/// Default upper energy \[eV\] of the S(α,β) treatment — the "thermal cutoff" —
/// for a law that carries no stated upper energy of its own (a LEAPR-generated
/// law, for instance).
///
/// Above it the neutron sees the ordinary free-gas / WMP elastic channel; below
/// it the bound S(α,β) treatment replaces elastic scattering off the principal
/// atom. ~~4 eV is the OpenMC/NJOY convention for light-water thermal tables~~.
/// **CORRECTED 2026-09-30 (GitHub #459):** OpenMC and NJOY use the evaluation's
/// MF=7/MT=4 `B(4)`: 10.00008 eV for ENDF/B-VIII.0 `tsl-HinH2O`. A table built
/// from a tape ([`ThermalScattering::from_tape`]) now uses that, and an ACE
/// table uses its last inelastic energy. ~~This constant remains only the
/// fallback.~~ **CORRECTED 2026-11-24 (gh:#637):** nothing references this
/// constant. The tape route's fallback is njoy's own
/// `thermr::scattering::CALCEM_EMAX_FALLBACK_EV` (also 4 eV), reached through
/// `IncoherentInelasticScattering::energy_max_ev()` when `B(4)` is absent
/// (`ThermalScattering::from_tape`, `calcem_energy_max_ev(..)
/// .unwrap_or_else(|| sab.energy_max_ev())`).
pub const DEFAULT_THERMAL_CUTOFF_EV: f64 = 4.0;

/// Number of incident-energy points on the pre-tabulated emission grid.
///
/// **Sized by measurement, not by taste — and it was wrong until 2026-09-12.**
///
/// # Why the size matters
///
/// [`ThermalScattering::sample`] picks between the two bracketing tables by ACE
/// statistical interpolation. That is unbiased in the *mean* (it reproduces a
/// linear interpolation of ⟨E′⟩ across the interval) but it adds a variance
///
/// ```text
///   var_spurious = r(1 - r)(m2 - m1)^2
/// ```
///
/// the true kernel has not got, where `m1`/`m2` are the two tables' means and
/// `r` the interpolation factor. It falls as the **square** of the grid
/// spacing, so the grid has to be fine enough that it sits under the kernel's
/// own spread everywhere — including above ~0.4 eV, where graphite's relative
/// width has fallen to ~0.12 and there is very little spread to hide in.
///
/// # The defect this replaces
///
/// At the previous value of **48** points over 1e-5 … 4 eV, adjacent incident
/// energies were **31.6 % apart**, and that term dominated the whole upper half
/// of the thermal range. Measured against NJOY2016 THERMR MF=6/MT=229 for
/// `tsl-crystalline-graphite` at 600 K, the sampled kernel was **−11.6 % too
/// narrow at 0.05 eV and +39.0 % too broad at 2 eV**, sign-flipping at
/// 0.39 eV. GitHub #190, bead `op-x77y`.
///
/// # Methodology of the sizing
///
/// `examples/thermal_emission_grid_convergence.rs` sweeps `(n_emit, n_outgoing)`
/// over 48 … 1536 × 16 … 128 through
/// [`ThermalScattering::from_tape_with_grids`], reduces 400 000 samples per
/// incident energy at thirteen (graphite) / eleven (water) probe energies to
/// `sqrt(var(E′))/⟨E′⟩`, `⟨E′⟩/E` and `ξ`, and compares each against a
/// trapezoid quadrature on THERMR's own MF=6 matrix — no sampling on the oracle
/// side.
///
/// **How precise a sampled width is.** Not `1/sqrt(2N)` = 0.11 % — that is the
/// Gaussian estimate, and the outgoing-energy distribution has heavy tails, so
/// the variance estimator carries the error of a fourth moment. Measured
/// stream-to-stream scatter on an individual row, between this sweep's 400 000
/// samples and the 200 000-sample gate in
/// `tests/thermal_laws_vs_njoy_thermr.rs`, is up to **0.8 points**. What makes
/// the sweep's *columns* comparable at far finer resolution than that is that
/// every tabulation in it is sampled from the **same stream** — common random
/// numbers — so the column-to-column differences below are precise even where
/// the absolute values carry a few tenths of a point.
///
/// # Results (2026-09-12, NJOY2016 2016.79, ENDF/B-VIII.0, graphite 600 K)
///
/// Worst relative width deviation across the thirteen probe energies, and the
/// rms over them, at [`N_OUTGOING`] = 64:
///
/// ```text
///   n_emit    worst      rms     build [s]   mem [kB]   Msample/s
///      48    +38.98 %   16.34 %      5.2         54       11.22   (at n_out = 16)
///      96    +12.32 %    6.76 %      6.3        108       10.99   (at n_out = 16)
///     192     −2.45 %    1.65 %      8.7        864       10.36
///     384     −2.50 %    1.78 %     13.3       1728       10.33
///     768     −2.56 %    1.81 %     22.7       3456       10.29
///    1536     −2.59 %    1.85 %     39.6       6912       10.10
/// ```
///
/// **384 is where the width error stops improving.** From 384 up the aggregate
/// is flat — 1.78 → 1.81 → 1.85 % rms, a drift of 0.07 points across two
/// doublings — because what is left is no longer the grid but the equiprobable
/// representation ([`N_OUTGOING`]). The
/// grid's own residual, measured as the distance from the converged 1536-point
/// answer, is **≤ 0.6 points at 384** against **≤ 1.5 points at 192** and
/// ≤ 0.14 at 768; 192 still carries a one-signed *broad* bias (+0.17 % at
/// 0.625 eV where the converged answer is −1.32 %), and 384 does not. Going on
/// to 768 buys 0.45 points of that residual for **1.7× the reconstruction
/// time** and no change in the worst-case or rms agreement, which is what makes
/// 384 the cut rather than a preference.
///
/// Run-time cost is now near zero because [`ThermalScattering::sample`]'s
/// bracket search is binary rather than linear: 10.33 Msample/s at 384 against
/// 11.22 at 48, i.e. **−8 %** of the thermal sampling rate. Before that change
/// the same step cost −33 %.
///
/// **Status since 2026-11-19 (gh:#550):** this is no longer the default build.
/// ~~The ENDF-route tables sit at this many log-spaced energies.~~ **CORRECTED
/// 2026-11-19:** `from_tape` puts one table at each `calcem` incident energy;
/// this constant sizes only the explicit ablation
/// `ThermalScattering::from_tape_log_spaced_grid`. The sizing above was
/// measured against THERMR at probe energies where the two builds agree
/// (graphite and H-in-H2O golden gates re-run both ways 2026-11-19: `<E'>/E`
/// rows equal to 5 digits, 2e-5 at worst); the builds differ BETWEEN `calcem`
/// nodes (`sab_reference_550.md`).
const N_EMIT_GRID: usize = 384;

/// The named environment ablation of the gh:#550 flip (2026-11-19):
/// `OUTRAM_SAB_LOG_SPACED_GRID=1` makes [`ThermalScattering::from_tape`] and
/// [`ThermalScattering::from_tape_with_options`] build the pre-flip
/// log-spaced emission tables instead of the `calcem` node grid, so that a
/// consumer far from the constructors (an example, `nee_soon`, a LEAPR route)
/// can be re-run as a paired old-build control without a second checkout.
/// Unset, empty or `0` is the default (physics on). Read on every call, not
/// cached. Always `false` without `std`.
fn log_spaced_grid_ablation_requested() -> bool {
    match crate::env::var("OUTRAM_SAB_LOG_SPACED_GRID") {
        Ok(v) => !v.is_empty() && v != "0",
        Err(_) => false,
    }
}
/// Equally-probable outgoing energies per emission table (NJOY-typical).
///
/// **Raised from 16 to 64 on 2026-09-12**, by the same sweep that sized
/// [`N_EMIT_GRID`] — see that constant for the methodology and the uncertainty.
///
/// # What this dimension controls
///
/// A finite equiprobable set can only place its bins *inside* the true
/// outgoing-energy distribution, so it truncates both tails. That error is
/// therefore **one-signed narrow** and, unlike the incident-grid error, it does
/// not respond to [`N_EMIT_GRID`] at all: at 16 bins the graphite width sat at
/// −11.6 % worst whether the incident grid held 48 points or 1536.
///
/// # Results (2026-09-12, same oracles)
///
/// Worst / rms relative width deviation at `N_EMIT_GRID` = 384:
///
/// ```text
///   n_out   graphite worst   rms     H2O worst   rms    H2O <E'>/E @1.5 meV
///      16      −11.60 %    6.44 %    −13.49 %  7.74 %      −5.51 %
///      32       −5.96 %    3.25 %     −7.99 %  4.66 %      −3.26 %
///      64       −2.50 %    1.78 %     −4.64 %  2.80 %      −2.10 %
///     128       −1.65 %    1.10 %     −2.53 %  1.66 %      −1.43 %
/// ```
///
/// The error falls as roughly `1/n_out` with **no plateau**, so this is a
/// cost cut rather than a convergence point — and the cost is unusually
/// lopsided. Reconstruction grows by 0.9 s (13.3 s against 12.4 s per scatterer)
/// and sampling throughput does not move at all (10.33 against 10.56 Msample/s),
/// because a bin is chosen by index; only memory scales, 432 kB → 1.7 MB per
/// scatterer. 64 takes four fifths of the error for that, and 128 would take
/// another fifth for twice the memory.
///
/// **The proper fix is a continuous outgoing-energy law** (NJOY's `iform = 1`),
/// not more equiprobable bins; this is a mitigation of a representation that is
/// inherently truncating, and the residual −2.5 % is that representation.
///
/// # Confirmed from a third direction: the kernel's own fixed point
///
/// `tests/thermal_kernel_stationary_distribution.rs` walks a neutron in energy
/// under the S(α,β) law alone, from a hot start and a cold one, and reads off
/// the **equilibrium temperature** the law settles on. That is a different
/// question from either moment: a kernel can have the right per-collision
/// spread and still equilibrate at the wrong temperature. Measured 2026-09-12
/// against both tabulations, same estimator, same streams:
///
/// ```text
///                        48x16               384x64            nominal
///   graphite T_eff    614.28 K (+2.38 %)  607.21 K (+1.20 %)   600 K
///   graphite shape     1.5652  (−6.09 %)   1.6286  (−2.29 %)   1.6667
///   H2O T_eff         291.14 K (−0.84 %)  294.48 K (+0.30 %)   293.6 K
///   H2O shape          1.5806  (−5.17 %)   1.6308  (−2.15 %)   1.6667
///   free-gas C-12     601.28 K            601.28 K             600 K
/// ```
///
/// The free-gas row is the control: it never touches these tables and is
/// identical to the digit, so the only thing that moved is the tabulation. The
/// resize halves graphite's fixed-point error and cuts water's by ~3, and takes
/// the equilibrium spectrum from 5–6 % off a Maxwellian shape to ~2 %. What is
/// left — graphite still +1.20 % hot — is the tail truncation this constant
/// bounds, seen from a third direction.
///
/// # This is also the cure for the H-in-H₂O kernel defect (GitHub #188)
///
/// #188 — `⟨E′⟩/E` −5.5 % at 1.5 meV rising to +1.5 % at 1.9 eV, `ξ` 3–5 % low —
/// is **not** the same defect as #190 and does not share its cause: it is
/// entirely insensitive to [`N_EMIT_GRID`] (−5.40 % at 48 points against
/// −5.51 % at 1536) and entirely responsive to this constant (−5.51 % at 16
/// bins → −2.10 % at 64 → −1.43 % at 128). Same *class* of error — the ACE
/// equiprobable pre-tabulation — but a different dimension of it. Bead
/// `op-77pu`.
///
/// # Measured 2026-09-13: this constant is most of GitHub #188's width half
///
/// The paragraph above says #188 is "entirely responsive to this constant". It
/// is. Measured on the **fixed point** — the detailed-balance oracle, the
/// sharpest of the three directions, because a kernel obeying detailed balance
/// relaxes onto the *exact* Maxwellian whatever its per-collision accuracy, so
/// any departure is a statement about the representation rather than about
/// precision:
///
/// ```text
///   n_out    graphite T_eff      shape      H2O T_eff          shape
///     16     614.28 K (+2.38%)   1.5652     -                  -
///     64     604.76 K (+0.79%)   1.6425     294.62 K (+0.35%)  1.6394
///    128     601.90 K (+0.32%)   1.6550     294.81 K (+0.41%)  1.6502
///    256     600.51 K (+0.08%)   1.6604     294.95 K (+0.46%)  1.6559
///   free-gas control (no tables at all)     601.28 K (+0.21%)  1.6650
/// ```
///
/// The deficit **halves on every doubling**, exactly as the tail-truncation
/// argument above predicts it must, and at 256 graphite's equilibrium
/// temperature is +0.08 % against +0.79 % at 64.
///
/// # The constant was deliberately left at 64
///
/// Raising it is a **mitigation of a representation NJOY does not use here**,
/// and it costs memory without end: the series has no plateau, so every halving
/// of the error doubles the table (432 kB per scatterer at 16, 1.7 MB at 64,
/// 6.9 MB at 256). The measurement above is kept because it *identifies the
/// cause* — #188's width half is the equiprobable pre-tabulation, not the
/// S(α,β) evaluation — and the cure is the one already named above: port NJOY's
/// **continuous outgoing-energy law** (`iform = 1`, THERMR's `calcem`), rather
/// than buying fractions of it with bins.
///
/// **One thing did not improve and is left recorded rather than smoothed:**
/// water's equilibrium *temperature* drifts the wrong way across the series
/// (+0.35 % → +0.41 % → +0.46 %) while its *shape* improves (−1.62 % → −0.65 %).
/// Graphite shows no such split. That is unexplained.
const N_OUTGOING: usize = 64;
/// Equally-probable cosines per outgoing-energy bin (NJOY-typical).
const N_COSINES: usize = 8;

/// Where the incident-energy points of the emission tables sit (GitHub #550).
#[derive(Debug, Clone, Copy)]
enum EmissionGridKind {
    /// `n` log-spaced energies (the density scaled to the cutoff); each table
    /// is the `calcem` record nearest its label.
    LogSpaced(usize),
    /// THERMR's own incident-energy grid, one table per `calcem` record.
    CalcemNodes,
}
/// Bottom of the pre-tabulation grid \[eV\] — the thermal tail of a Maxwellian.
const E_MIN_GRID_EV: f64 = 1.0e-5;
/// Upper end of the span on which `N_EMIT_GRID` was sized
/// \[eV\]. A table whose cutoff is higher gets proportionally more points in
/// log energy, so the density below 4 eV is unchanged (GitHub #459).
const GRID_REFERENCE_TOP_EV: f64 = 4.0;
/// Number of incident-energy points on the pre-tabulated *incoherent-elastic*
/// σ(E) / cosine grid. σ_inc_el(E) is smooth (no Bragg edges), so a log grid
/// resolves it; the coherent channel is stored exactly instead.
///
/// Sized by measurement, not by taste: over 1e-5 → 4 eV (5.6 decades) the
/// linear-interpolation error against the njoy surface for H-in-ZrH at 296 K is
/// 1.05e-3 at 200 points and 2.63e-4 at 400 — the expected 4× improvement for a
/// halved step. 400 points × 16 cosines is ~54 kB per scatterer, which is
/// negligible next to the emission tables, so take the accuracy.
const N_INC_ELASTIC_GRID: usize = 400;
/// Equally-probable cosines per incident energy for incoherent elastic
/// (NJOY/ACE convention for the ITCA block).
const N_INC_ELASTIC_COSINES: usize = 16;

#[derive(Debug, Clone)]
/// The bound-atom thermal **elastic** channel of one scatterer, if it has one.
///
/// ~~An ENDF `tsl` evaluation carries at most one MF=7/MT=2 elastic law, so this
/// is an enum rather than a set~~ **CORRECTED 2026-11-14 (GitHub #634):** an
/// ENDF `tsl` evaluation carries one or both MF=7/MT=2 elastic laws
/// (`LTHR = 1, 2, 3`); the enum names each case, `Mixed` for both (enum
/// dispatch is the workspace rule — no trait objects). Both elastic laws share the defining property that the
/// neutron **keeps its energy** (`E_out = E_in`, ENDF-102 Eq. 7-1) and only its
/// direction changes; they differ in how μ is distributed.
///
/// C++ analogue: the `ThermalData::elastic_` slot in OpenMC's `src/thermal.cpp`,
/// whose distribution is a `CoherentElasticAE` or an `IncoherentElasticAE`.
pub enum ThermalElastic {
    /// No thermal elastic scattering — σ_el(E) ≡ 0 at every energy.
    ///
    /// Correct for light water (`tsl-HinH2O`): a liquid has no lattice to
    /// diffract from and H's bound incoherent-elastic law is not tabulated.
    None,
    /// **Coherent elastic** (Bragg diffraction) — crystalline solids: graphite,
    /// beryllium, BeO, SiC, aluminium. The HTR-10 moderator case.
    Coherent(CoherentElasticTable),
    /// **Incoherent elastic** — hydrogenous solids where the bound proton
    /// scatters incoherently off a rigid lattice: H in ZrH, polyethylene.
    Incoherent(IncoherentElasticTable),
    /// **Mixed** coherent + incoherent elastic (ENDF LTHR = 3, ACE IDPNC = 5).
    /// σ is the sum; a scatter picks the coherent part with probability
    /// σ_coh/(σ_coh + σ_inc), as OpenMC's `MixedElasticAE::sample_dist`
    /// (`src/secondary_thermal.cpp`). GitHub #365 audit.
    Mixed(CoherentElasticTable, IncoherentElasticTable),
    /// **Incoherent elastic in its analytic form**, as an OpenMC `.h5` stores
    /// it: the bound cross section \[b\] and the Debye-Waller integral
    /// \[1/eV\] (`IncoherentElasticXS`, `IncoherentElasticAE`). H in CH2.
    IncoherentDebyeWaller { bound_xs: f64, debye_waller: f64 },
}

#[derive(Debug, Clone)]
/// Coherent-elastic (Bragg) scattering for one crystalline scatterer at one
/// temperature, stored **exactly** as the Bragg-edge step table.
///
/// σ_coh_el(E) is a `1/E` sawtooth that steps *discontinuously* upward at each
/// Bragg edge, so — unlike the smooth channels — resampling it onto a log grid
/// would smear every edge. Instead this holds the edge energies and the
/// cumulative structure factor from
/// [`CoherentElasticScattering::bragg_edge_table`](njoy_outram_park_fork::thermr::scattering::CoherentElasticScattering::bragg_edge_table),
/// which reproduces both σ(E) and the sampling law with no interpolation error
/// at all. ENDF/B-VIII.0 crystalline graphite tabulates 221 edges, so the table
/// is ~3.5 kB — *cheaper* than the log resample it replaces, as well as exact
/// (measured worst relative deviation from the njoy surface: 7.67e-16 over
/// 21 199 points spanning 1e-4 → 4 eV; see `tests/thermal_graphite_elastic.rs`).
///
/// Units: edge energies \[eV\], cross sections \[barn\] **per principal atom**
/// (per carbon for graphite — the caller multiplies by the principal-atom
/// number density in atoms/barn·cm).
pub struct CoherentElasticTable {
    /// Bragg-edge energies E_i \[eV\], ascending.
    edges_ev: Vec<f64>,
    /// Cumulative structure factor per principal atom, `S(E_i,T)/natom`
    /// \[eV·barn\]. σ(E) = `s_cum[i] / E` for E ∈ \[E_i, E_{i+1}), 0 below E_0.
    s_cum: Vec<f64>,
}

impl CoherentElasticTable {
    /// Coherent-elastic cross section \[barn per principal atom\] at incident
    /// energy `e` \[eV\]. Exactly zero below the Bragg cutoff (the first edge
    /// with nonzero structure factor); a `1/E` decay between edges above it.
    pub fn cross_section(&self, e: f64) -> f64 {
        if e <= 0.0 {
            return 0.0;
        }
        let n = self.edges_ev.partition_point(|&edge| edge <= e);
        if n == 0 {
            return 0.0;
        }
        self.s_cum[n - 1] / e
    }

    /// The Bragg cutoff \[eV\] — the lowest energy at which coherent-elastic
    /// scattering is possible (1.8223 meV for ENDF/B-VIII.0 graphite, the (002)
    /// plane). Returns `f64::INFINITY` for an empty table.
    pub fn bragg_cutoff_ev(&self) -> f64 {
        match self.s_cum.iter().position(|&s| s > 0.0) {
            Some(i) => self.edges_ev[i],
            None => f64::INFINITY,
        }
    }

    /// Sample a coherent-elastic scatter at incident energy `e` \[eV\]:
    /// `Some((e_out, mu))` with `e_out == e` (elastic) and `mu` the discrete
    /// cosine `1 − 2·E_k/E` of the Bragg edge whose cumulative structure-factor
    /// share brackets the random draw. `None` below the Bragg cutoff.
    ///
    /// Mirrors OpenMC `CoherentElasticAE::sample`
    /// (`src/secondary_thermal.cpp:34-54`): the edge is chosen by inverting the
    /// cumulative `factors` array, which is exactly `s_cum` here.
    pub fn sample(&self, e: f64, seed: &mut u64) -> Option<(f64, f64)> {
        if e <= 0.0 {
            return None;
        }
        let n = self.edges_ev.partition_point(|&edge| edge <= e);
        if n == 0 {
            return None;
        }
        let total = self.s_cum[n - 1];
        if total <= 0.0 {
            return None;
        }
        let target = prn(seed) * total;
        let k = self.s_cum[..n].partition_point(|&s| s < target).min(n - 1);
        let mu = (1.0 - 2.0 * self.edges_ev[k] / e).clamp(-1.0, 1.0);
        Some((e, mu))
    }
}

#[derive(Debug, Clone)]
/// Incoherent-elastic scattering for one hydrogenous solid at one temperature,
/// pre-tabulated on a log energy grid.
///
/// σ_inc_el(E) = (σ_b/2N)·(1 − e^{−4EW'})/(2EW') is smooth in E — no edges — so
/// unlike the coherent channel a 200-point log grid resolves it. Each grid point
/// also carries the equally-probable cosines of the forward-peaked angular law
/// p(μ) ∝ e^{−2EW'(1−μ)}, the ACE ITCA block's in-memory analogue.
///
/// Units: energies \[eV\], cross sections \[barn per principal atom\], cosines
/// dimensionless on \[−1, 1\].
pub struct IncoherentElasticTable {
    /// Ascending incident-energy grid \[eV\].
    e_grid: Vec<f64>,
    /// σ_inc_el per principal atom \[barn\] at each grid point.
    sigma: Vec<f64>,
    /// Equally-probable cosines, row-major (`grid_point * n_mu + j`).
    cosines: Vec<f64>,
    /// Number of equally-probable cosines per grid point.
    n_mu: usize,
}

impl IncoherentElasticTable {
    /// Incoherent-elastic cross section \[barn per principal atom\] at incident
    /// energy `e` \[eV\], linearly interpolated on the pre-tabulated grid and
    /// clamped to its endpoints.
    pub fn cross_section(&self, e: f64) -> f64 {
        if self.e_grid.is_empty() {
            return 0.0;
        }
        interp_linear(&self.e_grid, &self.sigma, e)
    }

    /// Sample an incoherent-elastic scatter at incident energy `e` \[eV\]:
    /// `Some((e_out, mu))` with `e_out == e` (elastic).
    ///
    /// A port of OpenMC `IncoherentElasticAEDiscrete::sample`
    /// (`src/secondary_thermal.cpp`): `get_energy_index` gives `i, f`; one
    /// equiprobable cosine index `k`; `mu` interpolated between tables `i` and
    /// `i+1`; then smeared uniformly over half the distance to its interpolated
    /// neighbours (reflected at ±1 for the end cosines). ~~drawn uniformly from
    /// the nearest grid point's equally-probable cosine bins ... Mirrors OpenMC~~
    /// **CORRECTED 2026-09-29 (GitHub #365 audit):** the previous body took the
    /// nearest table's cosine with no interpolation and no smearing, while its
    /// doc claimed to mirror OpenMC. `None` if the table carries no cosines.
    pub fn sample(&self, e: f64, seed: &mut u64) -> Option<(f64, f64)> {
        if self.n_mu == 0 || self.e_grid.is_empty() {
            return None;
        }
        let g = &self.e_grid;
        let (mut i, mut f) = (0usize, 0.0);
        if e >= g[0] {
            i = g.partition_point(|&v| v <= e).saturating_sub(1).min(g.len() - 1);
            if i + 1 < g.len() {
                f = (e - g[i]) / (g[i + 1] - g[i]);
            }
        }
        let i1 = (i + 1).min(g.len() - 1);
        let n = self.n_mu;
        let c = |row: usize, k: usize| self.cosines[row * n + k];
        let at = |k: usize| c(i, k) + f * (c(i1, k) - c(i, k));
        let k = ((prn(seed) * n as f64) as usize).min(n - 1);
        let mu = at(k);
        let mu_left = if k == 0 { -1.0 - (mu + 1.0) } else { at(k - 1) };
        let mu_right = if k == n - 1 { 1.0 + (1.0 - mu) } else { at(k + 1) };
        let mu = mu + (mu - mu_left).min(mu_right - mu) * (prn(seed) - 0.5);
        Some((e, mu))
    }
}

impl ThermalElastic {
    /// Thermal-elastic cross section \[barn per principal atom\] at incident
    /// energy `e` \[eV\]; `0.0` for [`ThermalElastic::None`].
    pub fn cross_section(&self, e: f64) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Coherent(t) => t.cross_section(e),
            Self::Incoherent(t) => t.cross_section(e),
            Self::Mixed(c, i) => c.cross_section(e) + i.cross_section(e),
            // `openmc/data/thermal.py` `IncoherentElastic.__call__` and
            // `IncoherentElasticXS::operator()`.
            Self::IncoherentDebyeWaller {
                bound_xs,
                debye_waller,
            } => {
                let x = e * debye_waller;
                if x <= 0.0 {
                    return 0.0;
                }
                bound_xs / 2.0 * ((1.0 - (-4.0 * x).r_exp()) / (2.0 * x))
            }
        }
    }

    /// Sample an elastic scatter — `Some((e_out = e, mu))` — or `None` if this
    /// scatterer has no elastic channel or none is open at `e`.
    pub fn sample(&self, e: f64, seed: &mut u64) -> Option<(f64, f64)> {
        match self {
            Self::None => None,
            Self::Coherent(t) => t.sample(e, seed),
            Self::Incoherent(t) => t.sample(e, seed),
            Self::Mixed(c, i) => {
                let (xc, xi) = (c.cross_section(e), i.cross_section(e));
                if prn(seed) * (xc + xi) < xc {
                    c.sample(e, seed)
                } else {
                    i.sample(e, seed)
                }
            }
            // `IncoherentElasticAE::sample` (`src/secondary_thermal.cpp`):
            // one draw, inverting ENDF-102 Eq. 7.4.
            Self::IncoherentDebyeWaller { debye_waller, .. } => {
                if e <= 0.0 || *debye_waller <= 0.0 {
                    return None;
                }
                let c = 2.0 * e * debye_waller;
                let mu = (1.0 + prn(seed) * ((2.0 * c).r_exp() - 1.0)).r_ln() / c - 1.0;
                Some((e, mu))
            }
        }
    }

    /// A short human-readable channel name for provenance/logging:
    /// `"none"`, `"coherent elastic"`, or `"incoherent elastic"`.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Coherent(_) => "coherent elastic",
            Self::Incoherent(_) => "incoherent elastic",
            Self::Mixed(..) => "mixed coherent + incoherent elastic",
            Self::IncoherentDebyeWaller { .. } => "incoherent elastic (analytic)",
        }
    }
}

/// One pre-tabulated equiprobable emission table for a single incident energy —
/// the in-memory analogue of an ACE ITXE sub-block (IFENG=0).
///
/// A scatter is sampled by choosing one of the `n_out` outgoing energies
/// uniformly (each probability `1/n_out`), then one of that bin's `n_mu` cosines
/// uniformly. Both outgoing energy and cosine are **laboratory-frame** (S(α,β)
/// secondary distributions are given in the lab frame, unlike the CM elastic
/// law), so the caller applies the cosine directly with `rotate_direction` — no
/// CM→lab transform.
#[derive(Debug, Clone)]
struct EmissionTable {
    /// Representative outgoing energies \[eV\], one per equiprobable bin.
    e_out: Vec<f64>,
    /// Equally-probable cosines μ ∈ \[−1, 1\] for each outgoing-energy bin,
    /// laid out row-major (`bin * n_mu + j`).
    cosines: Vec<f64>,
    /// Number of cosines per outgoing-energy bin.
    n_mu: usize,
}

/// One incident energy's **continuous** incoherent-inelastic law (ACE
/// IFENG = 2): outgoing energies with their pdf and cdf, and per point `n_mu`
/// sorted equiprobable cosines, row-major. Built from
/// `njoy_outram_park_fork::acer::thermal_read::AceThermalContinuous`.
#[derive(Debug, Clone)]
struct ContinuousEmission {
    e_out: Vec<f64>,
    pdf: Vec<f64>,
    cdf: Vec<f64>,
    cosines: Vec<f64>,
    n_mu: usize,
}

#[derive(Debug, Clone)]
/// Bound-atom thermal scattering for one scatterer at one temperature — the
/// transport-side data surface, carrying **both** the incoherent-inelastic
/// S(α,β) channel and the scatterer's elastic channel (if it has one).
///
/// Built once per material+temperature with [`from_endf_file`](Self::from_endf_file),
/// then queried in the transport loop by:
/// - [`inelastic_xs`](Self::inelastic_xs) — σ_inel(E) **per principal atom**
///   \[barn\] at incident energy `E` \[eV\] (multiply by the principal-atom number
///   density to get the macroscopic contribution);
/// - [`elastic_xs`](Self::elastic_xs) — σ_el(E) \[barn per principal atom\],
///   zero when the scatterer has no thermal elastic law;
/// - [`total_xs`](Self::total_xs) — their sum, which is what replaces the
///   free-gas elastic channel below the cutoff;
/// - [`sample`](Self::sample) — a laboratory-frame outgoing energy \[eV\] and
///   cosine for a thermal scatter, choosing elastic vs inelastic in proportion
///   to their cross sections.
///
/// Cross sections are **per principal atom** (per H for H-in-H₂O, per C for
/// graphite). The material composition (two H per H₂O) is the caller's
/// number-density bookkeeping.
pub struct ThermalScattering {
    /// Human-readable scatterer name, e.g. `"H in H2O"`, `"C in graphite"`.
    pub name: String,
    /// Upper energy of the S(α,β) treatment \[eV\] (the thermal cutoff).
    cutoff_ev: f64,
    /// The temperature \[K\] the inelastic tables actually represent — a
    /// tabulated grid point when the request matched one within the NJOY
    /// `T/1000 + 5` K tolerance, otherwise the (interpolated) request itself.
    /// Recorded for the V&V provenance.
    selected_temperature_k: f64,
    /// Ascending incident-energy grid \[eV\] for the σ_inel lookup.
    xs_e: Vec<f64>,
    /// σ_inel per principal atom \[barn\] at each `xs_e` point.
    xs_sigma: Vec<f64>,
    /// Ascending incident-energy grid \[eV\] for the emission tables.
    emit_e: Vec<f64>,
    /// One emission table per `emit_e` point (parallel arrays).
    emit_tables: Vec<EmissionTable>,
    /// The **continuous** (ACE IFENG = 2) inelastic emission laws, one per
    /// `emit_e` point, when the table carries that form; empty otherwise, and
    /// then `emit_tables` is used. GitHub #365 audit.
    continuous: Vec<ContinuousEmission>,
    /// `true` for an ACE IFENG = 1 (**skewed** bins) table: the binned tables
    /// are then sampled with OpenMC's discrete scheme and bin weights
    /// (`sample_discrete`). GitHub #365 audit.
    skewed: bool,
    /// `true` only under the explicit ablation
    /// [`Self::with_legacy_equiprobable_sampling`]: sample an equiprobable
    /// (IFENG = 0) table with the old #188 scheme (statistical selection of
    /// the incident table, `E'` drawn continuously within the bin). `false`,
    /// the default, is OpenMC's `IncoherentInelasticAEDiscrete`. GitHub #407.
    legacy_equiprobable: bool,
    /// The elastic channel — [`ThermalElastic::None`] for a scatterer with no
    /// thermal elastic law (light water).
    elastic: ThermalElastic,
}

impl ThermalScattering {
    #[cfg(feature = "std")]
    /// Build the pre-tabulated bound-atom thermal treatment — inelastic **and**
    /// elastic — from an ENDF `tsl-*` thermal evaluation file.
    ///
    /// # Parameters
    /// - `path` — the ENDF `tsl-*` file (e.g. ENDF/B-VIII.0 `tsl-HinH2O.endf`
    ///   or `tsl-crystalline-graphite.endf`): a `&Path` like
    ///   [`Nuclide::from_endf_file`](crate::material::nuclide::Nuclide::from_endf_file)'s,
    ///   or anything else that is `AsRef<Path>` (a `&str` still works).
    ///   ~~`&str` only~~ until 2026-10-17 (GitHub #934). Plain or gzipped.
    /// - `mat` — the ENDF material number of the thermal evaluation (`1` for
    ///   `tsl-HinH2O`; `30`/`31`/`32` for crystalline / 10 %-porous /
    ///   30 %-porous reactor graphite).
    /// - `temperature_k` — the requested temperature \[K\]. Must lie inside the
    ///   evaluation's tabulated range (296–2000 K for the VIII.0 graphites,
    ///   283.6–1000 K for `tsl-HinH2O`); a request matching a tabulated point
    ///   within NJOY's `T/1000 + 5` K tolerance uses it directly, one strictly
    ///   between two points is **interpolated** with the evaluation's `LI` law,
    ///   and one outside the range is a hard
    ///   [`NjoyError::TemperatureOutOfRange`] — never a silent snap. Read back
    ///   what was used with
    ///   [`selected_temperature_k`](Self::selected_temperature_k).
    /// - `name` — a label carried for diagnostics (e.g. `"C in graphite"`).
    ///
    /// The elastic channel is **detected from the evaluation**, not requested:
    /// an MT=2 `LTHR=1/3` section gives [`ThermalElastic::Coherent`], `LTHR=2/3`
    /// gives [`ThermalElastic::Incoherent`], and an evaluation with no MT=2 at
    /// all gives [`ThermalElastic::None`] — so light water behaves exactly as it
    /// did before the elastic channel existed.
    ///
    /// The σ(E) and secondary-distribution grids are baked here, so the
    /// transport loop stays cheap. This is the expensive step: THERMR's `calcem`
    /// table, whose own grid carries σ_inel exactly as NJOY writes ITIE/ITIX
    /// (GitHub #188, #407), plus `N_EMIT_GRID` emission tables. The
    /// coherent-elastic sawtooth is stored *exactly* as its Bragg-edge table
    /// rather than resampled — see [`CoherentElasticTable`]. The ENDF tape is
    /// read once and shared across all three channel constructors.
    ///
    /// # Errors
    /// Propagates [`NjoyError`] if the file cannot be read, `mat` has no
    /// MF=7/MT=4 incoherent-inelastic data, `temperature_k` is outside the
    /// tabulated range of *either* channel, or a record is malformed.
    pub fn from_endf_file<P: AsRef<std::path::Path>>(
        path: P,
        mat: i32,
        temperature_k: f64,
        name: &str,
    ) -> Result<Self, NjoyError> {
        use njoy_outram_park_fork::endf::tape::Tape;

        let tape = Tape::read_file(path.as_ref())?;
        Self::from_tape(&tape, mat, temperature_k, name)
    }

    #[cfg(feature = "std")]
    /// Build the tables from an S(α,β) law **regenerated by LEAPR**, with no
    /// external ENDF file involved.
    ///
    /// This is the same physics as [`from_endf_file`](Self::from_endf_file) —
    /// identical tape, identical channel constructors, identical grids — but the
    /// tape comes from njoy's
    /// [`leapr::generate`](njoy_outram_park_fork::leapr::generate), which
    /// recomputes it from the ~12 kB `.leapr` card deck compiled into the njoy
    /// crate. Nothing has to be downloaded or kept on disk, so a thermal-reactor
    /// test runs anywhere; the alternative needs a multi-MB `tsl-*.endf` that CI
    /// containers do not have.
    ///
    /// - `material` — which bound scatterer, e.g.
    ///   [`SabMaterial::HInH2O`](njoy_outram_park_fork::leapr::decks::SabMaterial::HInH2O)
    ///   for the hydrogen of light water. The ENDF MAT number is taken from the
    ///   material, so it cannot be mismatched to the deck the way the `mat`
    ///   argument of `from_endf_file` can.
    /// - `temperature_k` — regeneration accepts any positive temperature (the
    ///   law is computed *at* it, not interpolated between tabulated points),
    ///   but stay near the deck's own range; see the njoy `generate` module docs
    ///   for the `rho(E)` caveat.
    /// - `name` — a diagnostics label, as above.
    ///
    /// # Validation standing
    ///
    /// **A regenerated law is not the published evaluation.** As of 2026-08-14
    /// only crystalline graphite has been compared point-by-point against a
    /// reference tape; ~~light water has not.~~ **CORRECTED 2026-10-14:** light
    /// water's regenerated law reproduces the published tape's σ_inel to its
    /// printed precision (njoy's `tests/leapr_h2o_secondary_scatterer.rs`), and
    /// the tables baked from LEAPR's tape here are compared with the published
    /// tape's by `tests/thermal_h2o_leapr_vs_tsl.rs`. Ask the request for its standing
    /// with
    /// [`SabRequest::validation`](njoy_outram_park_fork::leapr::generate::SabRequest::validation)
    /// rather than assuming, and treat an unvalidated material as an untrusted
    /// draft. Where the published tape *is* available, prefer
    /// [`from_endf_file`](Self::from_endf_file).
    ///
    /// # Errors
    /// Propagates [`NjoyError`] if the deck cannot be located, uses a LEAPR
    /// feature this port does not implement ([`NjoyError::NotPorted`] — e.g. a
    /// short-collision-time secondary scatterer), or generation/parsing fails.
    pub fn from_leapr(
        material: njoy_outram_park_fork::leapr::decks::SabMaterial,
        temperature_k: f64,
        name: &str,
    ) -> Result<Self, NjoyError> {
        #[cfg(feature = "std")]
        use njoy_outram_park_fork::leapr::generate::{thermal_scattering_tape, SabRequest};
        use njoy_outram_park_fork::units::Temperature;
        use uom::si::thermodynamic_temperature::kelvin;

        let request = SabRequest::new(material, Temperature::new::<kelvin>(temperature_k));
        let tape = thermal_scattering_tape(&request)?;
        Self::from_tape(&tape, material.mat(), temperature_k, name)
    }

    #[cfg(feature = "std")]
    /// Build the tables from the **ENDF/B-VIII.0 LEAPR deck compiled into
    /// njoy**, running the deck's own block for `temperature_k`
    /// ([`run_deck_at_temperature`](njoy_outram_park_fork::leapr::run::run_deck_at_temperature)),
    /// then reading LEAPR's tape back from its text, as THERMR reads it, and
    /// baking it with [`from_tape`](Self::from_tape).
    ///
    /// This is the law the five-route study's ENDF route and the browser
    /// benchmark demos use (maintainer direction 2026-10-14: LEAPR always
    /// runs; the published `tsl-*.endf` tapes are oracles). Unlike
    /// [`from_leapr`](Self::from_leapr) it touches no file and no disk cache,
    /// so it runs on `wasm32-unknown-unknown`; and it runs the deck's own block
    /// at a temperature the deck specifies (H in H₂O re-specifies its spectrum
    /// at 293.6 K), with the physical constants its `EVAL` date picks.
    ///
    /// For H in H₂O at 293.6 K the stored S(α,β) is identical to the published
    /// `tsl-HinH2O.endf` in all 70 374 values
    /// (`tests/thermal_h2o_leapr_vs_tsl.rs`, 2026-10-14).
    ///
    /// For the HTR-10 laws (GitHub #1140, 2026-11-03), the same path gives
    /// MF=7/MT=4 bit-identical to the published tapes at every tabulated
    /// temperature of reactor graphite 10P/30P, C in SiC and Si in SiC, and
    /// graphite's MT=2 to within one unit in the 7th figure. **SiC's elastic
    /// channel differs:** these decks have `iel = 0` and no translational
    /// term, so LEAPR writes *incoherent* elastic (`leapr.f90:3043`), where the
    /// published tape is coherent (and [`from_leapr`](Self::from_leapr) builds
    /// coherent from the 3C-SiC catalogue). Record:
    /// `crates/njoy-outram-park-fork/verification_and_validation/leapr_htr10_tsl_vs_endf8.md`.
    ///
    /// # Errors
    ///
    /// The deck is not embedded, does not parse, has no block LEAPR can run at
    /// `temperature_k`, or its tape does not bake.
    pub fn from_embedded_leapr_deck(
        material: njoy_outram_park_fork::leapr::decks::SabMaterial,
        temperature_k: f64,
        name: &str,
    ) -> Result<Self, NjoyError> {
        use njoy_outram_park_fork::endf::tape::Tape;
        use njoy_outram_park_fork::leapr::deck::LeaprDeck;
        use njoy_outram_park_fork::leapr::decks::embedded_deck_text;
        use njoy_outram_park_fork::leapr::run::run_deck_at_temperature;

        let text = embedded_deck_text(material).ok_or_else(|| {
            NjoyError::InvalidInput(format!("no embedded LEAPR deck for {material:?}"))
        })?;
        let deck = LeaprDeck::parse(text)?;
        let run = run_deck_at_temperature(&deck, temperature_k)?;
        let tape = Tape::read(std::io::Cursor::new(run.write_text()?))?;
        Self::from_tape(&tape, deck.mat, temperature_k, name)
    }

    /// Bake the tables from an already-parsed ENDF tape — the shared body of
    /// [`from_endf_file`](Self::from_endf_file) and
    /// [`from_leapr`](Self::from_leapr).
    ///
    /// Kept public so a caller holding a tape for other reasons does not have to
    /// write it back out to a file first. Same arguments, grids, elastic-channel
    /// detection and errors as [`from_endf_file`](Self::from_endf_file).
    /// Build from a **thermal S(α,β) ACE table** — ACE gap 2.
    ///
    /// The third way in, beside [`Self::from_endf_file`] (a published
    /// `tsl-*.endf` tape) and [`Self::from_leapr`] (regenerate the law). Before
    /// this, a thermal lattice assembled from an ACE library had **no bound-atom
    /// scattering at all**: the crate wrote thermal ACE byte-for-byte against
    /// NJOY2016 but could not read one back.
    ///
    /// `name` is the scatterer label (e.g. `"C in graphite"`); an ACE table's
    /// ZAID does not carry it in a form worth guessing from.
    ///
    /// # Errors
    ///
    /// Whatever [`njoy_outram_park_fork::acer::thermal_read::decode_thermal`]
    /// refuses. ~~— notably `IFENG = 2` (continuous emission), which this
    /// representation holds no form for.~~ **CORRECTED 2026-09-29 (GitHub #365
    /// audit):** `IFENG = 2` is read and sampled with OpenMC's own scheme (see
    /// `sample_continuous`).
    /// `IFENG = 1` (skewed bins) is sampled with OpenMC's discrete scheme and
    /// its bin weights (`sample_discrete`, GitHub #365 audit).
    pub fn from_ace(
        table: &njoy_outram_park_fork::acer::read::RawAceTable,
        name: &str,
    ) -> Result<Self, NjoyError> {
        let t = njoy_outram_park_fork::acer::thermal_read::decode_thermal(table)?;
        Ok(Self::from_ace_thermal(t, name))
    }

    /// Build from an already-decoded ACE thermal table
    /// ([`AceThermal`](njoy_outram_park_fork::acer::thermal_read::AceThermal)):
    /// the second half of [`Self::from_ace`]. Public so a differential test can
    /// hand the sampler the same arrays an OpenMC `ThermalData` is built from
    /// (`tests/thermal_samplers_vs_openmc_code_to_code.rs`, gh:#1444).
    pub fn from_ace_thermal(
        t: njoy_outram_park_fork::acer::thermal_read::AceThermal,
        name: &str,
    ) -> Self {
        use njoy_outram_park_fork::acer::thermal_read::AceThermalElastic;
        // IFENG = 1 (skewed bins): ~~refused~~ since the second #365 audit
        // chunk, sampled by `sample_discrete` (OpenMC's discrete scheme with the
        // skewed bin weights). It was once accepted and sampled as if its bins
        // were equiprobable, which they are not.
        let cutoff_ev = t.inel_energy.last().copied().unwrap_or(0.0);
        let elastic = match t.elastic {
            AceThermalElastic::None => ThermalElastic::None,
            AceThermalElastic::Coherent { energy, cumulative } => {
                ThermalElastic::Coherent(CoherentElasticTable {
                    edges_ev: energy,
                    s_cum: cumulative,
                })
            }
            AceThermalElastic::Incoherent {
                energy,
                xs,
                cosines,
                n_mu,
            } => ThermalElastic::Incoherent(IncoherentElasticTable {
                e_grid: energy,
                sigma: xs,
                cosines,
                n_mu,
            }),
            AceThermalElastic::Mixed {
                coh_energy,
                coh_cumulative,
                inc_energy,
                inc_xs,
                inc_cosines,
                inc_n_mu,
            } => ThermalElastic::Mixed(
                CoherentElasticTable {
                    edges_ev: coh_energy,
                    s_cum: coh_cumulative,
                },
                IncoherentElasticTable {
                    e_grid: inc_energy,
                    sigma: inc_xs,
                    cosines: inc_cosines,
                    n_mu: inc_n_mu,
                },
            ),
        };
        Self {
            name: name.to_string(),
            cutoff_ev,
            // The table IS its temperature -- there is no request to match
            // against a tabulated grid the way `from_tape` has, so the selected
            // temperature is simply the table's own.
            // Boltzmann's constant in eV/K. The table IS its temperature.
            selected_temperature_k: t.kt_ev / 8.617_333_262e-5,
            xs_e: t.inel_energy.clone(),
            xs_sigma: t.inel_xs,
            emit_e: t.inel_energy,
            emit_tables: t
                .emission
                .into_iter()
                .map(|e| EmissionTable {
                    e_out: e.e_out,
                    cosines: e.cosines,
                    n_mu: e.n_mu,
                })
                .collect(),
            continuous: t
                .continuous
                .into_iter()
                .map(|c| ContinuousEmission {
                    e_out: c.e_out,
                    pdf: c.pdf,
                    cdf: c.cdf,
                    cosines: c.cosines,
                    n_mu: c.n_mu,
                })
                .collect(),
            skewed: t.ifeng == 1,
            legacy_equiprobable: false,
            elastic,
        }
    }

    /// Build a [`ThermalScattering`] table from a decoded OpenMC `data_thermal`
    /// HDF5 file (see `njoy_outram_park_fork::hdf5::thermal_read`).
    /// `std` only, as the HDF5 reader is.
    #[cfg(feature = "std")]
    pub fn from_hdf5_thermal(
        t: njoy_outram_park_fork::hdf5::thermal_read::ReadThermal,
    ) -> Self {
        use njoy_outram_park_fork::hdf5::thermal_read::ReadThermalElastic;
        let cutoff_ev = t.energy_max_ev;
        Self {
            name: t.name,
            cutoff_ev,
            selected_temperature_k: t.temperature_k,
            xs_e: t.inel_xs_e,
            xs_sigma: t.inel_xs,
            emit_e: t.inel_emit_e,
            emit_tables: Vec::new(),
            continuous: t
                .continuous
                .into_iter()
                .map(|c| ContinuousEmission {
                    e_out: c.e_out,
                    pdf: c.pdf,
                    cdf: c.cdf,
                    cosines: c.cosines,
                    n_mu: c.n_mu,
                })
                .collect(),
            skewed: false,
            legacy_equiprobable: false,
            elastic: match t.elastic {
                ReadThermalElastic::None => ThermalElastic::None,
                ReadThermalElastic::Coherent {
                    bragg_edges,
                    factors,
                } => ThermalElastic::Coherent(CoherentElasticTable {
                    edges_ev: bragg_edges,
                    s_cum: factors,
                }),
                ReadThermalElastic::Incoherent {
                    bound_xs,
                    debye_waller,
                } => ThermalElastic::IncoherentDebyeWaller {
                    bound_xs,
                    debye_waller,
                },
            },
        }
    }

    /// The ENDF-route default build. **Since 2026-11-19 (gh:#550, maintainer
    /// decision "flip and re-measure") the emission tables sit on THERMR's own
    /// incident-energy grid** ([`from_tape_on_calcem_grid`](Self::from_tape_on_calcem_grid)),
    /// as NJOY's ACE stores them. ~~Until then this called
    /// [`from_tape_with_grids`](Self::from_tape_with_grids) at `N_EMIT_GRID`
    /// log-spaced energies, each labelled with an energy whose `calcem` record
    /// was the nearest node, a staircase in incident energy (mean E' off the
    /// evaluation by up to 2.3 %).~~ **CORRECTED 2026-11-19.** The old build is
    /// the explicit ablation [`from_tape_with_grids`](Self::from_tape_with_grids).
    /// Record and re-measured numbers:
    /// `verification_and_validation/tutorial_rung4/sab_reference_550.md`.
    pub fn from_tape(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temperature_k: f64,
        name: &str,
    ) -> Result<Self, NjoyError> {
        if log_spaced_grid_ablation_requested() {
            return Self::from_tape_log_spaced_grid(tape, mat, temperature_k, name);
        }
        Self::from_tape_on_calcem_grid(tape, mat, temperature_k, name)
    }

    #[cfg(feature = "std")]
    /// [`from_endf_file`](Self::from_endf_file) with explicit
    /// [`EndfElasticOptions`] (gh:#634): today, the optional THERMR `natom`
    /// for the incoherent elastic part. `EndfElasticOptions::default()` is
    /// exactly `from_endf_file`.
    ///
    /// # Errors
    /// As [`from_endf_file`](Self::from_endf_file), plus
    /// [`NjoyError::InvalidInput`] for a `natom` that is not finite and positive.
    pub fn from_endf_file_with_options<P: AsRef<std::path::Path>>(
        path: P,
        mat: i32,
        temperature_k: f64,
        name: &str,
        options: EndfElasticOptions,
    ) -> Result<Self, NjoyError> {
        let tape = njoy_outram_park_fork::endf::tape::Tape::read_file(path.as_ref())?;
        Self::from_tape_with_options(&tape, mat, temperature_k, name, options)
    }

    /// **The explicit ABLATION of the gh:#550 flip:** the pre-2026-11-19 default
    /// build, emission tables at `N_EMIT_GRID` log-spaced energies, each filled
    /// with the nearest `calcem` record (a staircase in incident energy; mean
    /// E' off the evaluation by up to 2.3 %). Use it only to reproduce numbers
    /// recorded before the flip; [`from_tape`](Self::from_tape) is the physics.
    ///
    /// # Errors
    /// As [`from_tape`](Self::from_tape).
    pub fn from_tape_log_spaced_grid(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temperature_k: f64,
        name: &str,
    ) -> Result<Self, NjoyError> {
        Self::from_tape_with_grids(tape, mat, temperature_k, name, N_EMIT_GRID, N_OUTGOING)
    }

    /// [`from_tape`](Self::from_tape) with explicit [`EndfElasticOptions`]
    /// (gh:#634). `EndfElasticOptions::default()` is exactly `from_tape`.
    ///
    /// # Errors
    /// As [`from_tape`](Self::from_tape), plus [`NjoyError::InvalidInput`] for
    /// a `natom` that is not finite and positive.
    pub fn from_tape_with_options(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temperature_k: f64,
        name: &str,
        options: EndfElasticOptions,
    ) -> Result<Self, NjoyError> {
        // gh:#550: the default is THERMR's own incident-energy grid; the
        // log-spaced build is `from_tape_with_grids_and_options`.
        if log_spaced_grid_ablation_requested() {
            return Self::from_tape_with_grids_and_options(
                tape,
                mat,
                temperature_k,
                name,
                N_EMIT_GRID,
                N_OUTGOING,
                options,
            );
        }
        Self::from_tape_on_calcem_grid_and_options(tape, mat, temperature_k, name, N_OUTGOING, options)
    }

    /// [`from_tape`](Self::from_tape) with the **two emission-table dimensions
    /// chosen by the caller** instead of the crate defaults `N_EMIT_GRID` and
    /// `N_OUTGOING`.
    ///
    /// This exists so both can be *measured* rather than asserted, and they
    /// spoil different moments of the sampled kernel:
    ///
    /// - `n_emit` — the number of **incident** energies carrying a table.
    ///   `select_table` mixes the two bracketing tables by ACE statistical
    ///   interpolation, which adds a variance `r(1-r)(m2-m1)^2` the true kernel
    ///   has not got; it falls as the square of the grid spacing, so it is the
    ///   knob that makes the kernel too **broad** when it is too coarse.
    /// - `n_outgoing` — the number of **equiprobable outgoing-energy bins** per
    ///   table. A finite equiprobable set truncates the tails of the true
    ///   distribution, so it is one-signed and makes the kernel too **narrow**.
    ///
    /// `examples/thermal_emission_grid_convergence.rs` sweeps both against the
    /// NJOY THERMR oracle and is what sized the defaults. Reconstruction time
    /// and memory scale linearly in `n_emit` and in `n_outgoing`, so neither is
    /// a free knob.
    ///
    /// **This is the explicit LOG-SPACED ABLATION since 2026-11-19 (gh:#550):
    /// [`from_tape`](Self::from_tape) now builds on THERMR's own grid.**
    ///
    /// **Caveat found 2026-11-18 (GitHub #550):** each table here is
    /// `IncoherentInelasticScattering::emission` at a log-spaced energy, and
    /// `emission` answers with the `calcem` record **nearest** that energy, so
    /// a table labelled `E` holds the outgoing energies of a node 4 to 10 %
    /// away. Between THERMR's nodes the sampled `<E'>` is off the evaluation by
    /// up to 2.3 % (0.025 eV: +0.86 %, 0.1 eV: -1.1 %, 1 eV: +1.5 %, 3.5 eV:
    /// -2.3 %), and a finer `n_emit` does not help (it adds labels, not
    /// records). [`from_tape_on_calcem_grid`](Self::from_tape_on_calcem_grid)
    /// puts the tables on THERMR's own grid and is within 6.4e-4 of the
    /// evaluation at every energy measured. This function is kept for the
    /// convergence study that sized the defaults and as the ablation.
    /// ~~**[`from_tape`](Self::from_tape) still uses this log-spaced grid**~~
    /// **CORRECTED 2026-11-19:** flipped; `from_tape` uses the node grid.
    ///
    /// Transport callers should use [`from_tape`](Self::from_tape) and get the
    /// validated defaults. A zero in either dimension is rejected as
    /// [`NjoyError::NotPorted`] rather than silently producing a law that cannot
    /// sample.
    ///
    /// # Errors
    /// As [`from_tape`](Self::from_tape), plus a zero in either dimension.
    pub fn from_tape_with_grids(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temperature_k: f64,
        name: &str,
        n_emit: usize,
        n_outgoing: usize,
    ) -> Result<Self, NjoyError> {
        Self::from_tape_with_grids_and_options(
            tape,
            mat,
            temperature_k,
            name,
            n_emit,
            n_outgoing,
            EndfElasticOptions::default(),
        )
    }

    /// [`from_tape_with_grids`](Self::from_tape_with_grids) with explicit
    /// [`EndfElasticOptions`] (gh:#634); the default options are exactly
    /// `from_tape_with_grids`.
    ///
    /// # Errors
    /// As [`from_tape_with_grids`](Self::from_tape_with_grids), plus
    /// [`NjoyError::InvalidInput`] for a `natom` that is not finite and positive.
    pub fn from_tape_with_grids_and_options(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temperature_k: f64,
        name: &str,
        n_emit: usize,
        n_outgoing: usize,
        options: EndfElasticOptions,
    ) -> Result<Self, NjoyError> {
        Self::from_tape_with_emission_grid(
            tape,
            mat,
            temperature_k,
            name,
            EmissionGridKind::LogSpaced(n_emit),
            n_outgoing,
            options,
        )
    }

    /// **The emission tables on THERMR's own incident-energy grid**, as NJOY's
    /// ACE stores them and OpenMC reads them (GitHub #550).
    ///
    /// [`from_tape_with_grids`](Self::from_tape_with_grids) places its emission
    /// tables on a log-spaced grid of `n_emit` energies and asks
    /// `IncoherentInelasticScattering::emission` for each. That function returns
    /// the `calcem` record **nearest** the requested energy, so a table labelled
    /// `E` carries the outgoing energies of a node up to half a node spacing
    /// (4 to 10 % of `E`) away: the emission law becomes a staircase in
    /// incident energy, where OpenMC's sampler expects a table at each of its
    /// own grid points and interpolates the outgoing energy between them. Here
    /// each table is the `calcem` record at its own energy, labelled with it,
    /// so [`sample_inelastic`](Self::sample_inelastic) interpolates exactly as
    /// it does for an ACE table. `n_outgoing` is the number of equiprobable
    /// outgoing energies per table (the crate default is 64, NJOY's ACE
    /// `NIEB` for the OpenMC decks).
    ///
    /// Measurement: `verification_and_validation/tutorial_rung4/sab_reference_550.md`.
    ///
    /// # Errors
    /// As [`from_tape_with_grids_and_options`](Self::from_tape_with_grids_and_options).
    pub fn from_tape_on_calcem_grid_and_options(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temperature_k: f64,
        name: &str,
        n_outgoing: usize,
        options: EndfElasticOptions,
    ) -> Result<Self, NjoyError> {
        Self::from_tape_with_emission_grid(
            tape,
            mat,
            temperature_k,
            name,
            EmissionGridKind::CalcemNodes,
            n_outgoing,
            options,
        )
    }

    /// [`from_tape_on_calcem_grid_and_options`](Self::from_tape_on_calcem_grid_and_options)
    /// with default [`EndfElasticOptions`] and the crate's default outgoing
    /// bin count.
    ///
    /// # Errors
    /// As [`from_tape`](Self::from_tape).
    pub fn from_tape_on_calcem_grid(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temperature_k: f64,
        name: &str,
    ) -> Result<Self, NjoyError> {
        Self::from_tape_on_calcem_grid_and_options(
            tape,
            mat,
            temperature_k,
            name,
            N_OUTGOING,
            EndfElasticOptions::default(),
        )
    }

    /// The one body behind the log-spaced and the node-grid constructors.
    fn from_tape_with_emission_grid(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temperature_k: f64,
        name: &str,
        grid_kind: EmissionGridKind,
        n_outgoing: usize,
        options: EndfElasticOptions,
    ) -> Result<Self, NjoyError> {
        use njoy_outram_park_fork::thermr::scattering::IncoherentInelasticScattering;
        use njoy_outram_park_fork::units::{NeutronEnergy, Temperature};
        use uom::si::{energy::electronvolt, thermodynamic_temperature::kelvin};

        options.validate()?;
        let n_emit = match grid_kind {
            EmissionGridKind::LogSpaced(n) => n,
            EmissionGridKind::CalcemNodes => 1,
        };
        if n_emit == 0 || n_outgoing == 0 {
            return Err(NjoyError::NotPorted(
                "ThermalScattering: an emission table with a zero dimension cannot sample",
            ));
        }
        let t = Temperature::new::<kelvin>(temperature_k);
        // One parse of the tape, shared by all three channel constructors.
        let sab = IncoherentInelasticScattering::from_tape(tape, mat, t)?;
        let selected_temperature_k = sab.selected_temperature().get::<kelvin>();
        // The evaluation's own upper energy, MF=7/MT=4 B(4), as OpenMC's
        // library and transport use it (GitHub #459). ~~A hard-coded 4 eV~~
        // until 2026-09-30: for tsl-HinH2O that dropped the bound treatment
        // between 4 and 10.00008 eV.
        //
        // Precisely: the top of the `calcem` table THERMR builds with
        // `emax = B(4)`. That is the last ITIE energy NJOY writes (10.0 eV for
        // tsl-HinH2O) and so OpenMC's `energy_max`.
        let cutoff_ev = sab
            .calcem_energy_max_ev(N_COSINES)
            .unwrap_or_else(|| sab.energy_max_ev());

        // σ_inel(E) grid — log-spaced from the thermal tail to the cutoff.
        // Grid counts are DENSITIES, referenced to the 1e-5 to 4 eV span they
        // were sized on (see `N_EMIT_GRID`), so extending the grid to a higher
        // cutoff adds points instead of thinning the thermal range. Measured
        // 2026-09-30 (GitHub #459): stretching 384 points to 10 eV moved the
        // H-in-H2O fixed point from 292.96 K to 294.94 K
        // (`tests/thermal_kernel_stationary_distribution.rs`); preserving the
        // density gives 293.56 K.
        let dens = |n: usize| {
            ((n as f64) * (cutoff_ev / E_MIN_GRID_EV).r_ln()
                / (GRID_REFERENCE_TOP_EV / E_MIN_GRID_EV).r_ln())
            .round()
            .max(n as f64) as usize
        };
        // σ_inel(E): THERMR's own `calcem` xsi on its own incident grid, exactly
        // the ITIE/ITIX pairs NJOY writes and OpenMC interpolates lin-lin
        // (GitHub #188, #407). ~~A 200-point log grid filled from
        // `sab.inelastic_xs`, an independent analytic integral~~ until
        // 2026-09-30: that is jagged at ±1 % and was measured 6.6 % off NJOY's
        // ITIX at 1e-5 eV (`tests/thermal_endf_route_xs_vs_njoy.rs`).
        let (xs_e, xs_sigma): (Vec<f64>, Vec<f64>) = match sab.calcem_inelastic_table(N_COSINES)
        {
            Some((e, x)) => e
                .into_iter()
                .zip(x)
                .filter(|&(e, _)| e <= cutoff_ev * (1.0 + 1e-12))
                .unzip(),
            None => {
                return Err(NjoyError::NotPorted(
                    "ThermalScattering: THERMR's calcem table could not be built for this law",
                ))
            }
        };

        // Emission grid — a coarser log-spaced incident-energy grid, each point
        // carrying an equiprobable (E', μ) table.
        let emit_e = match grid_kind {
            EmissionGridKind::LogSpaced(_) => log_grid(E_MIN_GRID_EV, cutoff_ev, dens(n_emit)),
            // THERMR's own incident grid: the energies of the sigma table, each
            // of which is a `calcem` record (and so an exact request below).
            EmissionGridKind::CalcemNodes => xs_e.clone(),
        };
        let emit_tables: Vec<EmissionTable> = emit_e
            .iter()
            .map(|&e| {
                let bins =
                    sab.emission(NeutronEnergy::new::<electronvolt>(e), n_outgoing, N_COSINES);
                build_emission_table(&bins)
            })
            .collect();

        let elastic = build_elastic_channel(tape, mat, t, cutoff_ev, options.natom)?;

        Ok(Self {
            name: name.to_string(),
            cutoff_ev,
            selected_temperature_k,
            xs_e,
            xs_sigma,
            emit_e,
            emit_tables,
            continuous: Vec::new(),
            skewed: false,
            legacy_equiprobable: false,
            elastic,
        })
    }

    /// Upper energy \[eV\] of the S(α,β) treatment (the thermal cutoff). Above it
    /// the caller uses ordinary free-gas / WMP elastic scattering.
    pub fn cutoff_ev(&self) -> f64 {
        self.cutoff_ev
    }

    /// Whether `e` is past the S(α,β) treatment. OpenMC drops the table only
    /// when `E > energy_max` (`src/material.cpp:866`), so a neutron at exactly
    /// the cutoff is still scattered by it (GitHub #463 item 7).
    fn beyond_cutoff(&self, e: f64) -> bool {
        e > self.cutoff_ev
    }

    /// Every energy \[eV\] at which [`Self::total_xs`] changes form: the
    /// inelastic grid, the incoherent-elastic grid, every Bragg edge and the
    /// cutoff. Unsorted, possibly with duplicates.
    ///
    /// Between two neighbouring breakpoints the total is a sum of linear
    /// pieces (`interp_linear`) and at most one `s_k/E` Bragg term. That sum is
    /// convex, so its maximum over the interval is at an end. This is what
    /// lets [`crate::pebble_beds::delta_tracking::Majorant::bounding`] bound
    /// the thermal range from these nodes alone (GitHub #585). At a Bragg
    /// edge and at the cutoff the total **steps**, so a bound must also read
    /// the one-sided limits there.
    pub fn breakpoints(&self) -> Vec<f64> {
        let mut v = self.xs_e.clone();
        match &self.elastic {
            ThermalElastic::None => {}
            ThermalElastic::Coherent(c) => v.extend_from_slice(&c.edges_ev),
            ThermalElastic::Incoherent(i) => v.extend_from_slice(&i.e_grid),
            ThermalElastic::IncoherentDebyeWaller { .. } => {}
            ThermalElastic::Mixed(c, i) => {
                v.extend_from_slice(&c.edges_ev);
                v.extend_from_slice(&i.e_grid);
            }
        }
        v.push(self.cutoff_ev);
        v.retain(|e| e.is_finite() && *e > 0.0);
        v
    }

    /// **Ablation (GitHub #407):** sample an equiprobable (ACE IFENG = 0) table
    /// with the legacy #188 scheme instead of OpenMC's
    /// `IncoherentInelasticAEDiscrete`. That scheme chooses the incident table
    /// statistically and draws `E'` continuously within the bin. The default is
    /// OpenMC's scheme:
    /// - `E'` and `mu` are interpolated between the two bracketing tables;
    /// - `E'` is one of the discrete bin energies.
    ///
    /// Kept only so the change can be priced. It is an explicit, visible act
    /// (`--ablate legacy-thermal-sampling` in the ICSBEP driver). Skewed
    /// (IFENG = 1) and continuous (IFENG = 2) tables are unaffected.
    pub fn with_legacy_equiprobable_sampling(mut self) -> Self {
        self.legacy_equiprobable = true;
        self
    }

    /// Whether the legacy equiprobable ablation is in force (`false` by
    /// default; pinned by `tests/correct_physics_is_default.rs`).
    pub fn uses_legacy_equiprobable_sampling(&self) -> bool {
        self.legacy_equiprobable
    }

    /// The temperature \[K\] the S(α,β) tables actually represent — a tabulated
    /// grid point when the request matched one within NJOY's `T/1000 + 5` K
    /// tolerance, otherwise the requested temperature itself (the tables were
    /// interpolated to it). Recorded so a V&V reader knows the exact data point.
    pub fn selected_temperature_k(&self) -> f64 {
        self.selected_temperature_k
    }

    /// The scatterer's thermal **elastic** channel, detected from the
    /// evaluation: coherent (Bragg) for a crystalline solid, incoherent for a
    /// hydrogenous solid, or [`ThermalElastic::None`] for a liquid such as
    /// light water.
    pub fn elastic(&self) -> &ThermalElastic {
        &self.elastic
    }

    /// Thermal-elastic cross section σ_el(E) **per principal atom** \[barn\] at
    /// incident energy `e` \[eV\]. Zero above the thermal cutoff (~~at or above~~ **CORRECTED 2026-11-14**, gh:#463 item 7), and
    /// zero at every energy for a scatterer with no elastic law.
    ///
    /// For graphite this is the **dominant** thermal channel below ~0.1 eV.
    pub fn elastic_xs(&self, e: f64) -> f64 {
        if self.beyond_cutoff(e) {
            return 0.0;
        }
        self.elastic.cross_section(e)
    }

    /// Total bound-atom thermal cross section \[barn per principal atom\] at
    /// incident energy `e` \[eV\] — σ_inel(E) + σ_el(E).
    ///
    /// This is the quantity that **replaces** the free-gas elastic channel
    /// below the cutoff (see [`crate::material::nuclide::Nuclide::xs_at_energy`]);
    /// zero above the cutoff (~~at or above~~, **CORRECTED 2026-11-14**), where free-gas takes over again.
    pub fn total_xs(&self, e: f64) -> f64 {
        self.inelastic_xs(e) + self.elastic_xs(e)
    }

    /// Incoherent-inelastic cross section σ_inel(E) **per principal atom**
    /// \[barn\] at incident energy `e` \[eV\], by linear interpolation on the
    /// pre-tabulated grid. Zero above the cutoff (~~at or above~~ **CORRECTED 2026-11-14**) (the caller reverts to
    /// free-gas there); clamped to the grid endpoints below it.
    pub fn inelastic_xs(&self, e: f64) -> f64 {
        if self.beyond_cutoff(e) {
            return 0.0;
        }
        interp_linear(&self.xs_e, &self.xs_sigma, e)
    }

    /// Sample a thermal scatter at incident energy `e` \[eV\], returning
    /// `Some((e_out, mu_lab))` — a laboratory-frame outgoing energy \[eV\] and
    /// scattering cosine — or `None` above the cutoff (~~at or above~~ **CORRECTED 2026-11-14**).
    ///
    /// **Channel choice.** Elastic scattering is chosen with probability
    /// σ_el(E)/σ_thermal(E) and inelastic otherwise, mirroring OpenMC's
    /// `ThermalData::sample_dist` (`src/thermal.cpp:296-302`, which tests
    /// `prn(seed) < micro_xs.thermal_elastic / micro_xs.thermal`). An elastic
    /// scatter returns `e_out == e` and a Bragg (or incoherent-elastic) cosine;
    /// an inelastic scatter draws a new energy, which is where thermal
    /// **up-scatter** — and hence the Maxwellian spectrum — comes from.
    ///
    /// **Inelastic sampling** is [`Self::sample_inelastic`]. For the binned
    /// forms it is OpenMC's `IncoherentInelasticAEDiscrete`: the two
    /// bracketing tables are **interpolated** (`get_energy_index`), one
    /// discrete outgoing energy is drawn, and one cosine. ~~Pick the
    /// lower/upper table by statistical interpolation~~, the #188 scheme:
    /// CORRECTED 2026-09-29, never a maintainer decision; replaced by OpenMC's
    /// scheme per the maintainer (GitHub #407). It is now only the ablation
    /// [`Self::with_legacy_equiprobable_sampling`].
    ///
    /// Both channels return **laboratory-frame** quantities — S(α,β) secondary
    /// distributions are lab-frame, unlike the CM elastic law — so the caller
    /// applies `mu_lab` directly with `rotate_direction`, with no CM→lab
    /// transform.
    pub fn sample(&self, e: f64, seed: &mut u64) -> Option<(f64, f64)> {
        if self.beyond_cutoff(e) {
            return None;
        }
        // Elastic / inelastic split, in proportion to the two cross sections.
        // OpenMC's `ThermalData::sample_dist` (`src/thermal.cpp:298`) draws
        // `prn(seed)` unconditionally, even when `thermal_elastic == 0.0`
        // (e.g. `c_H_in_H2O.h5`, which has no elastic table).
        let sigma_el = self.elastic.cross_section(e);
        let sigma_tot = self.inelastic_xs(e) + sigma_el;
        let xi = prn(seed);
        if sigma_el > 0.0 && sigma_tot > 0.0 && xi < sigma_el / sigma_tot {
            if let Some((e_out, mu)) = self.elastic.sample(e, seed) {
                return Some((e_out, if mu.abs() > 1.0 { mu.signum() } else { mu }));
            }
            // An elastic table that declines to sample (below its cutoff)
            // falls through to the inelastic channel rather than losing the
            // collision.
        }
        self.sample_inelastic(e, seed)
            .map(|(e_out, mu)| (e_out, if mu.abs() > 1.0 { mu.signum() } else { mu }))
    }

    /// Sample the **incoherent-inelastic** channel alone at `e` \[eV\],
    /// returning `(E', mu_lab)`: the continuous (IFENG = 2), skewed
    /// (IFENG = 1) or equiprobable (IFENG = 0) law, whichever the table
    /// carries. [`Self::sample`] calls this after choosing inelastic over
    /// elastic. It is public so the verification tests exercise exactly the
    /// transport path. `None` above the cutoff or with no inelastic tables.
    pub fn sample_inelastic(&self, e: f64, seed: &mut u64) -> Option<(f64, f64)> {
        if self.beyond_cutoff(e) {
            return None;
        }
        if !self.continuous.is_empty() {
            return Some(self.sample_continuous(e, seed));
        }
        if !self.emit_tables.is_empty() && (self.skewed || !self.legacy_equiprobable) {
            return Some(self.sample_discrete(e, seed));
        }
        if self.emit_tables.is_empty() {
            return None;
        }
        let table = self.select_table(e, seed);
        if table.e_out.is_empty() {
            return None;
        }
        // One equiprobable outgoing-energy bin, then one equiprobable cosine.
        // The ENERGY is drawn continuously within the bin (see
        // [`continuous_equiprobable_energy`]); the COSINE still comes from the
        // bin's own row, so the (E', mu) correlation the table carries survives.
        let n_out = table.e_out.len();
        let xi = prn(seed);
        let i_out = ((xi * n_out as f64) as usize).min(n_out - 1);
        let e_out = continuous_equiprobable_energy(&table.e_out, xi);
        let base = i_out * table.n_mu;
        let mu = if table.n_mu == 0 {
            2.0 * prn(seed) - 1.0
        } else {
            let j = ((prn(seed) * table.n_mu as f64) as usize).min(table.n_mu - 1);
            table.cosines[base + j].clamp(-1.0, 1.0)
        };
        Some((e_out, mu))
    }

    /// Sample a **skewed** (ACE IFENG = 1) binned law at incident energy `e`
    /// \[eV\] — a port of OpenMC's `IncoherentInelasticAEDiscrete::sample_params`
    /// and `sample` (`src/secondary_thermal.cpp`), GitHub #365 audit:
    ///
    /// - bin `j` with NJOY's skewed weights — relative 0.1 and 0.4 for the first
    ///   two and last two bins, 1 for the rest (`r = prn·(n-3)` mapped exactly
    ///   as upstream);
    /// - `E' = (1-f) E(i,j) + f E(i+1,j)` and one equiprobable cosine index `k`,
    ///   `mu = (1-f) mu(i,j,k) + f mu(i+1,j,k)`, with `i, f` from
    ///   `get_energy_index` — interpolation between the bracketing tables, not
    ///   statistical selection.
    ///
    /// ~~Only skewed tables use this. The equiprobable form keeps the #188
    /// continuous-in-bin scheme (maintainer direction).~~ **CORRECTED
    /// 2026-09-29: never a maintainer decision; replaced by OpenMC's scheme
    /// per the maintainer** (GitHub #407). Equiprobable (IFENG = 0) tables use
    /// this too, with every bin equally likely (`j = floor(prn * n)`, OpenMC's
    /// `!skewed_` branch). The old continuous-in-bin scheme survives only as
    /// the ablation [`Self::with_legacy_equiprobable_sampling`].
    fn sample_discrete(&self, e: f64, seed: &mut u64) -> (f64, f64) {
        let grid = &self.emit_e;
        let (mut i, mut f) = (0usize, 0.0);
        if e >= grid[0] {
            i = grid.partition_point(|&v| v <= e).saturating_sub(1).min(grid.len() - 1);
            if i + 1 < grid.len() {
                f = (e - grid[i]) / (grid[i + 1] - grid[i]);
            }
        }
        let i1 = (i + 1).min(grid.len() - 1);
        let (a, b) = (&self.emit_tables[i], &self.emit_tables[i1]);
        let n = a.e_out.len();
        if !self.skewed {
            // All bins equally likely (OpenMC: `j = prn(seed) * n`).
            let j = ((prn(seed) * n as f64) as usize).min(n - 1);
            // Every table of one law has the same bin and cosine counts (ACE
            // NIEB, NIL; the ENDF-route bake uses one count); the `min`s only
            // keep a malformed table from indexing out of range.
            let jb = j.min(b.e_out.len() - 1);
            let e_out = (1.0 - f) * a.e_out[j] + f * b.e_out[jb];
            let m = a.n_mu.min(b.n_mu);
            if m == 0 {
                return (e_out, 2.0 * prn(seed) - 1.0);
            }
            let k = ((prn(seed) * m as f64) as usize).min(m - 1);
            let mu = (1.0 - f) * a.cosines[j * a.n_mu + k] + f * b.cosines[jb * b.n_mu + k];
            return (e_out, mu.clamp(-1.0, 1.0));
        }
        let r = prn(seed) * (n as f64 - 3.0);
        let j = if r > 1.0 {
            r as usize + 1
        } else if r > 0.6 {
            n - 2
        } else if r > 0.5 {
            n - 1
        } else if r > 0.1 {
            1
        } else {
            0
        };
        let j = j.min(n - 1);
        let e_out = (1.0 - f) * a.e_out[j] + f * b.e_out[j];
        let m = a.n_mu;
        let k = ((prn(seed) * m as f64) as usize).min(m - 1);
        let mu = (1.0 - f) * a.cosines[j * m + k] + f * b.cosines[j * m + k];
        (e_out, mu)
    }

    /// Sample the **continuous** (ACE IFENG = 2) incoherent-inelastic law at
    /// incident energy `e` \[eV\], returning `(E', mu_lab)` — a port of OpenMC's
    /// `IncoherentInelasticAE::sample_params` + `sample`
    /// (`src/secondary_thermal.cpp`), GitHub #365 audit:
    ///
    /// 1. `get_energy_index` (`src/math_functions.cpp`), then the **nearer**
    ///    incident table `l` (`f0 > 0.5`), not statistical interpolation.
    /// 2. Invert the lin-lin cdf of table `l` for `E'` with one uniform.
    /// 3. Shift `E'` to the actual incident energy: `E' *= 2E/E_l - 1` below
    ///    `E_l/2`, else `E' += E - E_l`.
    /// 4. One equiprobable cosine index `k`; `mu` interpolated between points
    ///    `j` and `j+1` by the cdf fraction, then smeared uniformly over half the
    ///    distance to its neighbours (reflected at ±1 for the end cosines).
    ///
    /// This is OpenMC's own scheme for this form. ~~The #188 continuous-in-bin
    /// scheme applies only to the binned forms and is untouched.~~ Since GitHub
    /// #407 the binned forms use OpenMC's scheme too (`sample_discrete`).
    fn sample_continuous(&self, e: f64, seed: &mut u64) -> (f64, f64) {
        let grid = &self.emit_e;
        let (mut i, mut f0) = (0usize, 0.0);
        if e >= grid[0] {
            i = grid.partition_point(|&v| v <= e).saturating_sub(1).min(grid.len() - 1);
            if i + 1 < grid.len() {
                f0 = (e - grid[i]) / (grid[i + 1] - grid[i]);
            }
        }
        let l = if f0 > 0.5 { i + 1 } else { i };
        let t = &self.continuous[l];
        let n = t.e_out.len();
        let r1 = prn(seed);
        // Same search as upstream, including its fall-through at the top.
        let mut c_j = t.cdf[0];
        let mut c_j1 = c_j;
        let mut j = 0usize;
        while j < n - 1 {
            c_j1 = t.cdf[j + 1];
            if r1 < c_j1 {
                break;
            }
            c_j = c_j1;
            j += 1;
        }
        let j = j.min(n - 2);
        let (e_j, p_j) = (t.e_out[j], t.pdf[j]);
        let (e_j1, p_j1) = (t.e_out[j + 1], t.pdf[j + 1]);
        let frac = (p_j1 - p_j) / (e_j1 - e_j);
        let mut e_out = if frac == 0.0 {
            if p_j > 0.0 { e_j + (r1 - c_j) / p_j } else { e_j }
        } else {
            e_j + ((p_j * p_j + 2.0 * frac * (r1 - c_j)).max(0.0).sqrt() - p_j) / frac
        };
        let e_l = grid[l];
        if e_out < 0.5 * e_l {
            e_out *= 2.0 * e / e_l - 1.0;
        } else {
            e_out += e - e_l;
        }
        let f = if c_j1 > c_j { (r1 - c_j) / (c_j1 - c_j) } else { 0.0 };

        let n_mu = t.n_mu;
        let k = ((prn(seed) * n_mu as f64) as usize).min(n_mu - 1);
        let m = |row: usize, kk: usize| t.cosines[row * n_mu + kk];
        let mu = m(j, k) + f * (m(j + 1, k) - m(j, k));
        let mu_left = if k == 0 {
            -1.0 - (mu + 1.0)
        } else {
            m(j, k - 1) + f * (m(j + 1, k - 1) - m(j, k - 1))
        };
        let mu_right = if k == n_mu - 1 {
            1.0 + (1.0 - mu)
        } else {
            m(j, k + 1) + f * (m(j + 1, k + 1) - m(j, k + 1))
        };
        let mu = mu + (mu - mu_left).min(mu_right - mu) * (prn(seed) - 0.5);
        (e_out, mu)
    }

    /// Pick the emission table to sample from for incident energy `e` \[eV\] by
    /// statistical interpolation between the two bracketing incident-energy grid
    /// points (ACE convention: choose the upper table with probability equal to
    /// the interpolation factor `r`).
    fn select_table(&self, e: f64, seed: &mut u64) -> &EmissionTable {
        let grid = &self.emit_e;
        let n = grid.len();
        if e <= grid[0] {
            return &self.emit_tables[0];
        }
        if e >= grid[n - 1] {
            return &self.emit_tables[n - 1];
        }
        // Binary search, not a linear scan. The bracket is identical — `i` is
        // still the last index whose grid value is `<= e` — but the cost is
        // O(log n_emit) instead of O(n_emit), which is what makes a finer
        // emission grid affordable in the transport loop at all: measured
        // 2026-09-12, the linear form cost 4.09 Msample/s at 384 points against
        // 6.06 at 48, i.e. a third of the thermal sampling rate, purely in the
        // scan. See `examples/thermal_emission_grid_convergence.rs`.
        let i = grid.partition_point(|&v| v <= e) - 1;
        let (e0, e1) = (grid[i], grid[i + 1]);
        let r = if e1 > e0 { (e - e0) / (e1 - e0) } else { 0.0 };
        if r > prn(seed) {
            &self.emit_tables[i + 1]
        } else {
            &self.emit_tables[i]
        }
    }
}

/// Draw a **continuous** outgoing energy from a table of `N` equiprobable
/// *representative* energies, given the same uniform `xi` that chose the bin.
///
/// # What the table actually is
///
/// NJOY's `equiprobable_emission` builds the table by inverting the cumulative
/// `∫σ(E→E′)dE′` at the bin **midpoints** `(k + ½)/N`, so
///
/// ```text
///   e_out[k] = Q((k + ½)/N),      Q = the quantile function of the true law
/// ```
///
/// — the quantile function sampled at `N` equally spaced points, not a histogram
/// of bin edges.
///
/// # Why reading one back at random is not enough
///
/// Picking `e_out[i]` for a uniform `i` samples `N` **discrete atoms**. Its mean
/// is right to the accuracy of the quantile grid, and every *first*-moment
/// oracle this crate has (⟨E′⟩/E against THERMR's MF=6 matrix, ξ, μ̄) is
/// therefore nearly blind to the approximation. What it throws away is all the
/// variance *inside* a bin, and a scattering kernel that is systematically too
/// narrow does not relax a neutron population onto the right Maxwellian:
/// `tests/thermal_kernel_stationary_distribution.rs` measures the resulting
/// fixed point at **−2.1 % (water) and −2.3 % (graphite)** in `⟨E²⟩/⟨E⟩²`
/// against a free-gas control that lands within 0.04 %.
///
/// Raising `N` does not fix it. The deficit falls like `1/N` (GitHub #190's
/// sweep: −5.5 % at 16 bins, −2.1 % at 64, −1.4 % at 128) and paying for the
/// next factor of two costs build time in every table at every incident energy.
/// The right move is to stop discretising, which is GitHub #188's recommendation
/// in its own words: *the proper fix is a continuous outgoing-energy law.*
///
/// # The reconstruction
///
/// Linear interpolation of `Q` between the nodes it is tabulated at. With
/// `x = ξ·N − ½` the position in node units,
///
/// - `x ∈ [i, i+1]` for an interior draw — interpolate `e_out[i] → e_out[i+1]`;
/// - `x ∈ [−½, 0)`, the lower half-bin — interpolate **from zero** to
///   `e_out[0]`, because `Q(0) = 0` is the true infimum of a down-scatter tail
///   (a neutron may emerge with arbitrarily little energy) and extrapolating the
///   first spacing instead can overshoot into negative energies;
/// - `x ∈ (N−1, N−½]`, the upper half-bin — extrapolate on the last spacing,
///   since the up-scatter tail has no such natural bound.
///
/// This is exact for a locally linear quantile function and unbiased in the mean
/// to the same order the table itself is, while restoring the within-bin
/// variance the discrete form loses.
///
/// # The lower half-bin was tried the other way first, and it is worse
///
/// `Q(0) = 0` is the true infimum for a free-gas-like down-scatter tail, so
/// anchoring the lowest half-bin at zero instead of extrapolating the first
/// spacing looks more principled. Measured on the fixed-point oracle, it is not:
///
/// ```text
///   lowest-half-bin rule      c_H_in_H2O T_eff   shape     c_Graphite T_eff   shape
///   discrete (before)          +0.30 %           -2.15 %    +1.20 %           -2.29 %
///   anchored at Q(0) = 0       -0.26 %           -0.88 %    -1.82 %           +1.42 %
///   extrapolate first spacing  +0.35 %           -1.64 %    +0.79 %           -1.45 %
/// ```
///
/// The anchored rule is better for water and **overshoots graphite in both
/// directions at once** — 1.8 % cold and 1.4 % too broad — because a bound
/// crystal's down-scatter is phonon-limited and does not reach zero the way a
/// gas-like tail does. Anchoring therefore injects emission at energies the law
/// does not populate. Extrapolating the adjacent slope asserts nothing about the
/// support, treats both ends the same way, and is the rule kept.
///
/// # What this fixed, and what it did not
///
/// It is a real improvement on both laws and on two independent oracles, and it
/// is **not** the whole of GitHub #188:
///
/// ```text
///   representation                        graphite width   H2O width   (vs THERMR)
///   48 x 16 equiprobable                     +39.0 %          -5.5 %
///   384 x 64 equiprobable                     -2.33 %         -4.91 %
///   384 x continuous (this)                   -1.96 %         -4.02 %
/// ```
///
/// `njoy_golden`'s own note had predicted the deficit "should be replaced
/// outright by a ~1 % bound when the representation is replaced by a continuous
/// outgoing-energy law". It was not: roughly **80 % of the width deficit
/// survives the change**, so it lives in the THERMR kernel underneath rather
/// than in how this crate samples it.
///
/// # Status since 2026-09-29: the legacy ablation only (GitHub #407)
///
/// Transport no longer calls this by default. Equiprobable tables are sampled
/// with OpenMC's `IncoherentInelasticAEDiscrete`, whose `E'` is discrete. The
/// earlier framing of this scheme as a maintainer decision was wrong:
/// **CORRECTED 2026-09-29: never a maintainer decision; replaced by OpenMC's
/// scheme per the maintainer.** It is reached only through
/// `with_legacy_equiprobable_sampling` (`--ablate legacy-thermal-sampling`).
/// The measurements above describe the scheme and stay true of it. They are
/// no longer a description of the default.
fn continuous_equiprobable_energy(e_out: &[f64], xi: f64) -> f64 {
    let n = e_out.len();
    if n == 1 {
        return e_out[0];
    }
    let x = xi * n as f64 - 0.5;
    if x <= 0.0 {
        let slope = e_out[1] - e_out[0];
        return (e_out[0] + x * slope).max(0.0);
    }
    let last = (n - 1) as f64;
    if x >= last {
        let slope = e_out[n - 1] - e_out[n - 2];
        return (e_out[n - 1] + (x - last) * slope).max(0.0);
    }
    let i = x as usize;
    let f = x - i as f64;
    (e_out[i] + f * (e_out[i + 1] - e_out[i])).max(0.0)
}

/// Detect and build the scatterer's thermal elastic channel from an
/// already-parsed ENDF tape.
///
/// ~~The two elastic laws are mutually exclusive in an ENDF `tsl` evaluation, so
/// this tries coherent first, then incoherent, and returns
/// [`ThermalElastic::None`] when neither is present.~~ **CORRECTED 2026-11-14
/// (GitHub #634):** they are not exclusive. ENDF-6 `LTHR = 3` carries both,
/// and upstream processes both (`thermr.f90:432-434`, `icoh > 20` calls `coh`
/// then `iel`; OpenMC's `thermal.py` `from_endf` builds `MixedElasticAE`).
/// This builds each part that is present and returns
/// [`ThermalElastic::Mixed`] when both are, [`ThermalElastic::Coherent`] or
/// [`ThermalElastic::Incoherent`] when one is, and [`ThermalElastic::None`]
/// when neither is. Until this change the coherent part was returned alone
/// and an `LTHR = 3` tape lost its incoherent elastic silently.
///
/// A [`NjoyError::NotPorted`] from a channel constructor means *"this evaluation
/// has no such section"* (that is the error the njoy surface documents for an
/// absent channel) and is therefore not an error here. Every other error —
/// notably [`NjoyError::TemperatureOutOfRange`] — **is** propagated: silently
/// dropping graphite's dominant channel because the requested temperature is out
/// of range would be far worse than refusing to build.
fn build_elastic_channel(
    tape: &njoy_outram_park_fork::endf::tape::Tape,
    mat: i32,
    t: njoy_outram_park_fork::units::Temperature,
    cutoff_ev: f64,
    natom: Option<f64>,
) -> Result<ThermalElastic, NjoyError> {
    use njoy_outram_park_fork::thermr::scattering::{
        CoherentElasticScattering, IncoherentElasticScattering,
    };
    use njoy_outram_park_fork::units::NeutronEnergy;
    use uom::si::{area::barn, energy::electronvolt};

    let coherent = match CoherentElasticScattering::from_tape(tape, mat, t) {
        Ok(ce) => {
            // Store the sawtooth exactly: (E_i, σ_i) ⇒ cumulative structure
            // factor S_i/natom = σ_i·E_i [eV·barn], from which σ(E) = S_i/E.
            let table = ce.bragg_edge_table();
            let mut edges_ev = Vec::with_capacity(table.len());
            let mut s_cum = Vec::with_capacity(table.len());
            for (e, sigma) in table {
                let e_ev = e.get::<electronvolt>();
                edges_ev.push(e_ev);
                s_cum.push(sigma.get::<barn>() * e_ev);
            }
            Some(CoherentElasticTable { edges_ev, s_cum })
        }
        Err(NjoyError::NotPorted(_)) => None,
        Err(e) => return Err(e),
    };

    let incoherent = match IncoherentElasticScattering::from_tape(tape, mat, t) {
        Ok(ie) => {
            let e_grid = log_grid(E_MIN_GRID_EV, cutoff_ev, N_INC_ELASTIC_GRID);
            let mut sigma = Vec::with_capacity(e_grid.len());
            let mut cosines = Vec::with_capacity(e_grid.len() * N_INC_ELASTIC_COSINES);
            // `ie.cross_section` divides by the tape's MT=4 B(6) (`2*B(6)` in
            // `σ_b/(2N)`). With a `natom` the divisor is `natom` instead, as
            // THERMR's `iel` (`c1 = sb/(2*natom)`, `thermr.f90`): rescale by
            // `B(6)/natom`. Without one the factor is not applied at all, so the
            // default is bit-identical to before. The coherent part is never
            // divided by this `natom` (NJOY's `coh` does not use it).
            let rescale = natom.map(|n| ie.principal_atom_count() / n);
            for &e_ev in &e_grid {
                let e = NeutronEnergy::new::<electronvolt>(e_ev);
                let s = ie.cross_section(e).get::<barn>();
                sigma.push(match rescale {
                    Some(f) => s * f,
                    None => s,
                });
                let mus = ie.equiprobable_cosines(e, N_INC_ELASTIC_COSINES);
                for j in 0..N_INC_ELASTIC_COSINES {
                    cosines.push(mus.get(j).copied().unwrap_or(0.0));
                }
            }
            Some(IncoherentElasticTable {
                e_grid,
                sigma,
                cosines,
                n_mu: N_INC_ELASTIC_COSINES,
            })
        }
        Err(NjoyError::NotPorted(_)) => None,
        Err(e) => return Err(e),
    };

    Ok(match (coherent, incoherent) {
        (Some(c), Some(i)) => ThermalElastic::Mixed(c, i),
        (Some(c), None) => ThermalElastic::Coherent(c),
        (None, Some(i)) => ThermalElastic::Incoherent(i),
        (None, None) => ThermalElastic::None,
    })
}


/// Flatten the njoy equiprobable emission bins into a cache-friendly
/// [`EmissionTable`]. An empty input (σ = 0 at this energy) yields an empty table.
fn build_emission_table(
    bins: &[njoy_outram_park_fork::thermr::scattering::ThermalEmissionBin],
) -> EmissionTable {
    use uom::si::energy::electronvolt;
    if bins.is_empty() {
        return EmissionTable {
            e_out: Vec::new(),
            cosines: Vec::new(),
            n_mu: 0,
        };
    }
    let n_mu = bins.iter().map(|b| b.cosines.len()).min().unwrap_or(0);
    let mut e_out = Vec::with_capacity(bins.len());
    let mut cosines = Vec::with_capacity(bins.len() * n_mu);
    for b in bins {
        e_out.push(b.outgoing_energy.get::<electronvolt>());
        for j in 0..n_mu {
            cosines.push(b.cosines[j]);
        }
    }
    EmissionTable {
        e_out,
        cosines,
        n_mu,
    }
}

/// A logarithmically spaced grid of `n` points on `[lo, hi]` \[eV\] (both
/// endpoints included). Used for both the σ and emission incident-energy grids.
fn log_grid(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    if n <= 1 {
        return vec![lo];
    }
    let (llo, lhi) = (lo.r_ln(), hi.r_ln());
    (0..n)
        .map(|k| (llo + (lhi - llo) * k as f64 / (n as f64 - 1.0)).r_exp())
        .collect()
}

/// Linear interpolation of `y(x)` on an ascending grid, clamped to the endpoints
/// outside the grid. `xs` and `ys` are parallel and non-empty.
fn interp_linear(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    let n = xs.len();
    if x <= xs[0] {
        return ys[0];
    }
    if x >= xs[n - 1] {
        return ys[n - 1];
    }
    // Binary search for the same bracket the linear scan found: `i` is the last
    // index with `xs[i] < x`. O(log n) rather than O(n), which matters because
    // this runs once per thermal cross-section lookup on a 200-point grid (and a
    // 400-point one for incoherent elastic).
    let i = xs.partition_point(|&v| v < x) - 1;
    let (x0, x1) = (xs[i], xs[i + 1]);
    let (y0, y1) = (ys[i], ys[i + 1]);
    if x1 > x0 {
        // OpenMC's order (`Tabulated1D::operator()`, `src/endf.cpp`): the
        // factor first. The other order differs by a bit (gh:#2150).
        let r = (x - x0) / (x1 - x0);
        y0 + r * (y1 - y0)
    } else {
        y0
    }
}

/// Options for the ENDF route's elastic channel (gh:#634, maintainer decision
/// 2026-11-17).
///
/// `EndfElasticOptions::default()` changes nothing: the incoherent elastic
/// part is divided by the tape's MF=7/MT=4 `B(6)`, as OpenMC's `from_endf`
/// does. [`with_natom`](Self::with_natom) divides it by the given `natom`
/// instead, as THERMR's card does (`iel`: `c1 = sb/(2*natom)`). The coherent
/// part is never divided by it, on either side.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EndfElasticOptions {
    natom: Option<f64>,
}

impl EndfElasticOptions {
    /// Divide the incoherent elastic part by `natom` (THERMR's card input)
    /// instead of the tape's `B(6)`.
    pub fn with_natom(mut self, natom: f64) -> Self {
        self.natom = Some(natom);
        self
    }

    /// The `natom` given, if any.
    pub fn natom(&self) -> Option<f64> {
        self.natom
    }

    /// Refuse a `natom` that is not finite and positive.
    fn validate(&self) -> Result<(), NjoyError> {
        match self.natom {
            Some(n) if !(n.is_finite() && n > 0.0) => Err(NjoyError::InvalidInput(format!(
                "ENDF-route natom must be finite and positive, got {n}"
            ))),
            _ => Ok(()),
        }
    }
}

/// [`ThermalScattering::to_f64s`] / [`ThermalScattering::from_f64s`] (gh:#786).
#[path = "thermal_f64s.rs"]
mod f64s;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_grid_spans_endpoints_ascending() {
        let g = log_grid(1.0e-5, 4.0, 50);
        assert_eq!(g.len(), 50);
        assert!((g[0] - 1.0e-5).abs() < 1.0e-12);
        assert!((g[49] - 4.0).abs() < 1.0e-9);
        for w in g.windows(2) {
            assert!(w[1] > w[0], "grid must be strictly ascending");
        }
    }

    /// The Bragg step table reproduces the `1/E` sawtooth exactly: σ is zero
    /// below the first edge, constant × `1/E` between edges, and steps up at
    /// each one. Built from a synthetic three-edge table so the arithmetic is
    /// checkable by hand — no ENDF file needed.
    #[test]
    fn coherent_table_is_a_one_over_e_sawtooth() {
        // Edges at 1, 2, 4 eV with cumulative S/natom = 0, 10, 30 eV·barn.
        // The leading zero-weight edge mimics graphite's 0.4556 meV point.
        let t = CoherentElasticTable {
            edges_ev: vec![1.0, 2.0, 4.0],
            s_cum: vec![0.0, 10.0, 30.0],
        };
        assert_eq!(t.cross_section(0.5), 0.0, "below the first edge");
        assert_eq!(t.cross_section(1.5), 0.0, "first edge carries zero weight");
        assert!((t.cross_section(2.0) - 5.0).abs() < 1.0e-12); // 10 / 2
        assert!((t.cross_section(3.0) - 10.0 / 3.0).abs() < 1.0e-12);
        assert!((t.cross_section(4.0) - 7.5).abs() < 1.0e-12); // 30 / 4
        assert!((t.cross_section(8.0) - 3.75).abs() < 1.0e-12); // 1/E decay
                                                                // Bragg cutoff skips the zero-weight leading point.
        assert!((t.bragg_cutoff_ev() - 2.0).abs() < 1.0e-12);
    }

    /// Sampling the same synthetic table: `E_out == E_in` always, μ is one of
    /// the discrete Bragg cosines `1 − 2E_k/E`, and the zero-weight edge is
    /// never selected. At E = 4 eV the two open edges (2 and 4 eV) carry
    /// weights 10 and 20, so μ = 0.0 should appear ~1/3 of the time and
    /// μ = −1.0 ~2/3.
    #[test]
    fn coherent_table_samples_only_open_edges() {
        let t = CoherentElasticTable {
            edges_ev: vec![1.0, 2.0, 4.0],
            s_cum: vec![0.0, 10.0, 30.0],
        };
        assert!(
            t.sample(0.5, &mut 1).is_none(),
            "no scatter below the cutoff"
        );
        let mut seed = 42u64;
        let (mut n0, mut n1) = (0usize, 0usize);
        for _ in 0..20_000 {
            let (e_out, mu) = t.sample(4.0, &mut seed).unwrap();
            assert_eq!(e_out, 4.0, "coherent elastic conserves energy");
            if (mu - 0.0).abs() < 1.0e-12 {
                n0 += 1;
            } else if (mu + 1.0).abs() < 1.0e-12 {
                n1 += 1;
            } else {
                panic!("unexpected cosine {mu}: the 1 eV edge has zero weight");
            }
        }
        let f0 = n0 as f64 / 20_000.0;
        // 1/3 ± 5σ with σ = sqrt(p(1-p)/N) ≈ 0.0033.
        assert!(
            (f0 - 1.0 / 3.0).abs() < 5.0 * 0.0033,
            "edge weighting off: f0 = {f0}"
        );
        assert_eq!(n0 + n1, 20_000);
    }

    #[test]
    fn no_elastic_channel_contributes_nothing() {
        let e = ThermalElastic::None;
        assert_eq!(e.cross_section(0.0253), 0.0);
        assert!(e.sample(0.0253, &mut 1).is_none());
        assert_eq!(e.kind_name(), "none");
    }

    #[test]
    fn interp_linear_clamps_and_interpolates() {
        let xs = vec![0.0, 1.0, 2.0];
        let ys = vec![10.0, 20.0, 40.0];
        assert_eq!(interp_linear(&xs, &ys, -1.0), 10.0); // clamp low
        assert_eq!(interp_linear(&xs, &ys, 3.0), 40.0); // clamp high
        assert!((interp_linear(&xs, &ys, 0.5) - 15.0).abs() < 1.0e-12);
        assert!((interp_linear(&xs, &ys, 1.5) - 30.0).abs() < 1.0e-12);
    }

    #[test]
    fn sample_draws_split_prn_even_without_elastic_table() {
        let t = ThermalScattering {
            name: "test_inel_only".to_string(),
            cutoff_ev: 10.0,
            selected_temperature_k: 294.0,
            xs_e: vec![1e-5, 10.0],
            xs_sigma: vec![20.0, 20.0],
            emit_e: vec![1e-5, 10.0],
            emit_tables: Vec::new(),
            continuous: vec![
                ContinuousEmission {
                    e_out: vec![0.0, 1.0],
                    pdf: vec![1.0, 1.0],
                    cdf: vec![0.0, 1.0],
                    cosines: vec![-0.5, 0.5, -0.5, 0.5],
                    n_mu: 2,
                },
                ContinuousEmission {
                    e_out: vec![0.0, 10.0],
                    pdf: vec![0.1, 0.1],
                    cdf: vec![0.0, 1.0],
                    cosines: vec![-0.5, 0.5, -0.5, 0.5],
                    n_mu: 2,
                },
            ],
            skewed: false,
            legacy_equiprobable: false,
            elastic: ThermalElastic::None,
        };
        let mut s_sample = 123_456_789_u64;
        let out_sample = t.sample(5.0, &mut s_sample).unwrap();

        let mut s_inel = 123_456_789_u64;
        let _ = prn(&mut s_inel); // OpenMC ThermalData::sample_dist (src/thermal.cpp:298)
        let out_inel = t.sample_inelastic(5.0, &mut s_inel).unwrap();

        assert_eq!(out_sample.0.to_bits(), out_inel.0.to_bits());
        assert_eq!(out_sample.1.to_bits(), out_inel.1.to_bits());
        assert_eq!(s_sample, s_inel);
    }

    /// The analytic incoherent-elastic law: `sigma_b/2 (1 - e^{-4EW})/(2EW)`
    /// and the mean cosine of `p(mu) ∝ e^{2EW mu}`, `coth(c) - 1/c` with
    /// `c = 2EW`. It also survives the flat-array round trip.
    #[test]
    fn analytic_incoherent_elastic_matches_its_closed_forms() {
        let (bound_xs, debye_waller) = (80.0, 25.0);
        let law = ThermalElastic::IncoherentDebyeWaller {
            bound_xs,
            debye_waller,
        };
        let e: f64 = 0.05;
        let c = 2.0 * e * debye_waller;
        let expected = bound_xs / 2.0 * (1.0 - (-2.0 * c).exp()) / c;
        assert!((law.cross_section(e) / expected - 1.0).abs() < 1.0e-12);

        let mut seed = 1_u64;
        let n = 200_000;
        let mut sum = 0.0;
        for _ in 0..n {
            let (e_out, mu) = law.sample(e, &mut seed).unwrap();
            assert_eq!(e_out, e);
            assert!((-1.0..=1.0).contains(&mu));
            sum += mu;
        }
        let mean = 1.0 / c.tanh() - 1.0 / c;
        assert!((sum / f64::from(n) - mean).abs() < 4.0 / f64::from(n).sqrt());
    }

    /// An `.h5` coherent-elastic table reaches the transport law unchanged.
    #[test]
    fn hdf5_coherent_elastic_becomes_the_bragg_table() {
        use njoy_outram_park_fork::hdf5::thermal_read::{ReadThermal, ReadThermalElastic};
        let t = ThermalScattering::from_hdf5_thermal(ReadThermal {
            name: "c_Be".into(),
            temperature_label: "294K".into(),
            temperature_k: 294.0,
            awr: 8.9,
            energy_max_ev: 4.0,
            inel_xs_e: vec![1.0e-5, 4.0],
            inel_xs: vec![1.0, 1.0],
            inel_emit_e: Vec::new(),
            continuous: Vec::new(),
            elastic: ReadThermalElastic::Coherent {
                bragg_edges: vec![0.005, 0.02],
                factors: vec![0.001, 0.004],
            },
        });
        let ThermalElastic::Coherent(c) = &t.elastic else {
            panic!("{}", t.elastic.kind_name());
        };
        assert_eq!(c.edges_ev, [0.005, 0.02]);
        assert_eq!(c.cross_section(0.01), 0.001 / 0.01);
        assert_eq!(c.cross_section(0.1), 0.004 / 0.1);
    }

}
