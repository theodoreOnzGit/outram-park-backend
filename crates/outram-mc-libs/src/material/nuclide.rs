#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
/// Per-nuclide microscopic cross sections — the seam into the nuclear-data crate.
///
/// C++ analogue: `src/nuclide.cpp`, `include/openmc/nuclide.h`.
///
/// **outram-mc-libs owns no nuclear data.** Following `docs/architecture.md`, every
/// microscopic cross section comes from `njoy-outram-park-fork`. A [`Nuclide`]
/// here is a thin adapter that holds the njoy data objects for one isotope and,
/// on each `xs_at_energy` call, dispatches across the two representations njoy
/// ships:
///
/// - **Windowed multipole (WMP)** below the nuclide's `e_max` — analytic Doppler
///   broadening over the thermal + resonance range.
/// - **Fast multigroup (MGXS)** above `e_max` — a coarse, Watt-collapsed group set
///   that carries the fast range where a bare-sphere fission spectrum lives.
///
/// This "CE particle, MG data above the ceiling" seam is described in
/// `docs/keff-doppler-roadmap.md`. The transport kernel only ever calls
/// [`Nuclide::xs_at_energy`]; it never touches WMP, ENDF, or HDF5.
use crate::material::speed::SpeedTier;
use crate::material::thermal::ThermalScattering;
use crate::rng::distributions::{maxwell, watt};
use crate::rng::lcg::prn;
use njoy_outram_park_fork::acer::angular::ElasticAngular;
use njoy_outram_park_fork::endf::Tab1;
use njoy_outram_park_fork::nuclear_data::secondary::{
    AnglePick, ChiEout, ChiTabular, ContinuumAngular, ContinuumBranch, ContinuumEmission,
    FissionSpectrum, NuBar, UncorrelatedEmission,
};
use njoy_outram_park_fork::nuclear_data::{Mgxs, MgxsLibrary};
use njoy_outram_park_fork::purr::{UrrProbabilityTables, UrrSample};
use crate::physics::scatter::DbrcTable;
use njoy_outram_park_fork::reconr::{ReconrResult, ReconrSection};
use njoy_outram_park_fork::wmp::{WindowedMultipole, WmpLibrary};
use njoy_outram_park_fork::MtReaction;
use njoy_outram_park_fork::NjoyError;
use crate::mathf::RealMath;

/// Microscopic cross sections at a given energy (barn = 1e-24 cm²).
///
/// The transport-side currency. `absorption = capture + fission`; `nu_fission`
/// is ν̄·σ_f (the fission-source production channel). `inelastic` is the total
/// inelastic scattering σ (MT=51…91, discrete levels + continuum) and is a
/// *sub-partition* of the scattering channel, not a separate removal — it is
/// already included in `total`. It is non-zero only for the HIGH (`Pointwise`)
/// tier, which carries the resolved inelastic level structure; the LOW tier
/// reports 0 and lumps inelastic into elastic.
///
/// `n2n` is the (n,2n) cross section (ENDF MT=16), likewise a *sub-partition* of
/// scattering already included in `total`. It is carved out so the transport
/// kernel can give it its true neutron **multiplicity** (yield 2) instead of
/// sweeping it into single-neutron elastic — see [`crate::physics::keff`]. HIGH
/// tier only (from the reconstructed MF=3 background); the LOW tier reports 0.
#[derive(Debug, Clone, Copy, Default)]
pub struct MicroXS {
    /// Total σ_t \[barn\].
    pub total: f64,
    /// Elastic scattering σ_s \[barn\].
    pub elastic: f64,
    /// Fission σ_f \[barn\].
    pub fission: f64,
    /// Absorption σ_a = capture + fission \[barn\].
    pub absorption: f64,
    /// Total inelastic scattering σ (MT=51…91) \[barn\]; HIGH tier only, else 0.
    pub inelastic: f64,
    /// (n,2n) scattering σ (MT=16) \[barn\]; HIGH tier only, else 0. Emits 2
    /// neutrons — the multiplicity the transport kernel restores.
    pub n2n: f64,
    /// (n,3n) scattering σ (MT=17) \[barn\]; HIGH tier only, else 0. Emits **3**
    /// neutrons.
    ///
    /// Carried separately from [`Self::n2n`] because the multiplicity differs.
    /// Before 2026-09-16 this channel had no branch at all: MT=17 is inside
    /// MT=1, so the collision still happened, but it fell through to the
    /// *elastic* arm and the two extra neutrons were silently lost. U-238's
    /// threshold is ~11.3 MeV, so a fission spectrum barely reaches it — but a
    /// 14 MeV source is squarely above it.
    pub n3n: f64,
    /// **MT=5, "(n,anything)"** σ \[barn\]; HIGH tier only, else 0.
    ///
    /// ENDF/B-VIII.0 uses MT=5 to lump the high-energy channels an evaluator did
    /// not resolve individually, and its neutron multiplicity is a *tabulated*
    /// `y(E)` in the MF=6 subsection rather than a fixed integer.
    ///
    /// Added 2026-09-17. Before that MT=5 had **no branch**: it is inside MT=1,
    /// so the collision happened, but it fell through to whichever arm was last.
    /// `tests/channel_branching_consistency.rs` found it by measuring that the
    /// partition `elastic + inelastic + (n,2n) + (n,3n) + absorption` fell short
    /// of `sigma_total` by **7.0e-4 relative at 10 MeV and 2.7e-3 at 14 MeV**,
    /// of which MT=5 was 99.7 % and 94.8 %. It is **zero below ~5 MeV**, so no
    /// fission-spectrum result here changes — it matters to a 14 MeV source.
    ///
    /// Exactly the same class as [`Self::n3n`]'s own history.
    pub mt5: f64,
    /// The **other neutron-emitting reactions** \[barn\] — the sum over
    /// `Nuclide`'s other channels (MT=22, 28, 32, 37, 41, ...). Inside MT=1 like
    /// (n,2n): branching on it re-partitions the collision. Zero on the LOW
    /// tier and when ablated. GitHub #365 audit.
    pub other: f64,
    /// Fission production ν̄·σ_f \[barn\].
    pub nu_fission: f64,
}

// reviewed at 2215 hrs 06 dec 2026, 
// this is a convenient way to store microscopic cross sections in barns 
// all the other neutron kind of XS meant for transport. 
// Makes it super convenient 
//
// Energy is not given, however, it should be that at certain energy 
// there are multiple cross sections and reaction probabilities,
//
// This is a convenient data struct to store them all
// i only wonder where is the actual RECONR algorithms working

/// A sampled inelastic scattering channel — the outcome of
/// [`Nuclide::sample_inelastic`], telling the transport kernel which kinematics
/// to apply.
///
/// Kept as an enum (not a trait object) per the workspace design rules: the set
/// of inelastic secondary-energy laws is closed and known at compile time.
#[derive(Debug, Clone, Copy)]
pub enum Inelastic {
    /// A discrete inelastic level (MT=51…90): two-body kinematics with the level's
    /// Q-value `q` \[eV\] (negative — the neutron gives up the excitation energy).
    Level {
        /// Reaction Q-value \[eV\] (< 0), i.e. −(level excitation energy).
        q: f64,
        /// The ENDF MT of the level that was sampled (51…90), so the collision
        /// site can look up this level's own MF=4 angular distribution via
        /// [`Nuclide::sample_inelastic_mu_cm`]. Levels differ in anisotropy, so
        /// one lumped distribution would not do.
        mt: i32,
    },
    /// The continuum inelastic channel (MT=91): a broad secondary-energy
    /// distribution modelled by a Weisskopf evaporation spectrum, bounded by the
    /// channel's own Q-value.
    Continuum {
        /// Reaction Q-value \[eV\] (≤ 0) — MT=91's `QI`, minus the energy of the
        /// lowest continuum state. Caps the outgoing energy at what two-body
        /// energy balance allows; `0.0` when the channel carries no Q (the LOW
        /// tier, or the MT=4 lumped fallback).
        q: f64,
    },
}

/// One inelastic scattering channel in the HIGH-tier level structure — the
/// per-MT record used to sample [`Inelastic`] outcomes by cross section.
///
/// Built once at construction from the reconstructed MF=3 sections (MT=51…91), so
/// the hot path only evaluates σ(E) and picks a channel.
#[derive(Debug, Clone, Copy)]
struct InelasticLevel {
    /// The reaction (MT=51…90 discrete, MT=91/4 continuum) to evaluate σ for.
    mt: MtReaction,
    /// Reaction Q-value QI \[eV\] from MF=3 (< 0 for a discrete level; unused for
    /// the continuum, whose energy is sampled from the evaporation model).
    q: f64,
    /// `true` for the continuum channel (MT=91, or a lone lumped MT=4 fallback).
    continuum: bool,
    /// Position of this reaction's section in the nuclide's `recon.sections`,
    /// for the indexed lookup of [`SpeedTier::Fast`]. Kept on the level itself
    /// so a builder that drops levels (`without_inelastic`) drops their indices
    /// with them and nothing can go stale.
    section: usize,
    /// Exact OpenMC `LevelInelastic` `(threshold, mass_ratio)` from HDF5 when
    /// available; avoids the ~1e-8 rounding offset from recomputing via `awr`/`Q`.
    level_params: Option<(f64, f64)>,
}

/// Positions of the reactions the transport lookup reads, in
/// `recon.sections`, resolved once when a `Pointwise` nuclide is built. Used by
/// [`SpeedTier::Fast`] and [`SpeedTier::VeryFast`] in place of the per-call
/// search [`ReconrResult::eval_mt`] does; `None` means the evaluation has no
/// such section, and reads as `0.0` exactly as `eval_mt` would.
///
/// Safe to precompute: `XsSource` is private and nothing mutates `recon` after
/// construction, so the positions cannot go stale.
#[derive(Debug, Clone, Default)]
struct SectionIndex {
    mt1: Option<usize>,
    mt2: Option<usize>,
    mt5: Option<usize>,
    mt16: Option<usize>,
    mt17: Option<usize>,
    mt18: Option<usize>,
    mt27: Option<usize>,
    mt101: Option<usize>,
    /// One slot per entry of [`DISAPPEARANCE_MTS`], in the same order, so the
    /// indexed absorption sum adds the same terms (absent ones as `0.0`) in
    /// the same order as the searched one, and rounds identically.
    disappearance: [Option<usize>; 21],
}

impl SectionIndex {
    fn new(recon: &ReconrResult) -> Self {
        let at = |mt: MtReaction| recon.section_index(mt);
        SectionIndex {
            mt1: at(MtReaction::Mt1Total),
            mt2: at(MtReaction::Mt2Elastic),
            mt5: at(MtReaction::Mt5NAny),
            mt16: at(MtReaction::Mt16N2n),
            mt17: at(MtReaction::Mt17N3n),
            mt18: at(MtReaction::Mt18Fission),
            mt27: at(MtReaction::Mt27Absorption),
            mt101: at(MtReaction::Mt101AbsorptionTotal),
            disappearance: disappearance().map(at),
        }
    }
}

use crate::material::log_grid::{eval_section_located, UnionGrid};

/// [`eval_section_x`] at a position found once by [`UnionGrid::locate`]
/// (`j`): the same double, without the per-reaction search where the section
/// allows it (gh:#1295, [`crate::material::log_grid`]). `SpeedTier::Fast`
/// only; `Standard` keeps the search as the oracle.
fn eval_loc(recon: &ReconrResult, grid: &UnionGrid, idx: Option<usize>, e: f64, j: Option<usize>) -> f64 {
    match idx {
        Some(i) => eval_section_located(recon, grid, i, e, j, eval_section_x),
        None => 0.0,
    }
}

/// `recon.eval_section(idx, e)` with OpenMC's extrapolation outside the
/// nuclide's energy grid (GitHub #463 item 6).
///
/// Inside the grid, and for a threshold section below its first point, this is
/// [`ReconrResult::eval_section`] to the bit. Outside, OpenMC clamps the grid
/// index to the first or last interval and leaves the interpolation factor
/// `f = (E - E_i) / (E_{i+1} - E_i)` below 0 or above 1 (`nuclide.cpp:718-744`),
/// so the cross section continues the end interval's line. Upstream does not
/// clamp the result at zero, and neither does this.
fn eval_section_x(recon: &ReconrResult, idx: usize, e: f64) -> f64 {
    let v = recon.eval_section(idx, e);
    let p = &recon.sections[idx].pairs;
    let n = p.len();
    if n < 2 {
        return v;
    }
    let (i0, i1) = if e < p[0].0 {
        // A threshold section is zero below its first point (eval_section).
        if p[0].0 > njoy_outram_park_fork::reconr::THRESHOLD_FLOOR_EV {
            return v;
        }
        (0, 1)
    } else if e > p[n - 1].0 {
        (n - 2, n - 1)
    } else {
        return v;
    };
    let (x0, y0) = p[i0];
    let (x1, y1) = p[i1];
    if (x1 - x0).abs() < 1e-30 {
        return v;
    }
    let f = (e - x0) / (x1 - x0);
    (1.0 - f) * y0 + f * y1
}

/// [`eval_section_x`] for a reaction named by MT: [`ReconrResult::eval_mt`]'s
/// search, `0.0` when the evaluation does not carry it.
fn eval_mt_x(recon: &ReconrResult, mt: MtReaction, e: f64) -> f64 {
    match recon.section_index(mt) {
        Some(i) => eval_section_x(recon, i, e),
        None => 0.0,
    }
}

/// `eval_section_x`, or `0.0` for a reaction the evaluation does not carry:
/// [`eval_mt_x`] without its search.
fn eval_at(recon: &ReconrResult, idx: Option<usize>, e: f64) -> f64 {
    match idx {
        Some(i) => eval_section_x(recon, i, e),
        None => 0.0,
    }
}

#[derive(Debug, Clone)]
/// The cross-section representation backing a [`Nuclide`] — the LOW/HIGH-fidelity
/// fork.
///
/// Both variants answer the same question ([`Nuclide::xs_at_energy`]) so the
/// transport kernel is agnostic to which one it holds; they differ only in where
/// the numbers come from and how much fidelity they carry. Kept as an enum (not a
/// trait object) per the workspace design rules — the set of data sources is
/// closed and known at compile time.
enum XsSource {
    /// **LOW tier** — the embedded, offline data. Windowed multipole (analytic
    /// Doppler) below `e_max`, coarse Watt-collapsed fast multigroup above it.
    /// No downloads, no HDF5. Infinite-dilution fast data (no self-shielding).
    Core {
        /// Upper energy of the WMP representation \[eV\]; the CE↔MG seam.
        e_max: f64,
        /// Windowed-multipole cross sections (valid on `[e_min, e_max]`).
        wmp: WindowedMultipole,
        /// Fast-range group constants above `e_max` (`None` ⇒ WMP covers all).
        fast: Option<Mgxs>,
    },
    /// **HIGH tier** — resonance-reconstructed, Doppler-broadened *pointwise*
    /// σ(E) spanning the whole energy range, obtained by downloading the raw ENDF
    /// tape and running RECONR + BROADR on device (see [`Nuclide::from_endf`]).
    /// Continuous-energy throughout, so resonance self-shielding is captured
    /// implicitly by sampling σ at the neutron's actual energy — the reference
    /// the LOW tier is judged against. Already broadened to the target
    /// temperature at construction time, hence temperature-independent at lookup.
    // Constructed only via `from_endf` (the `net-fetch` feature); the lookup arm
    // still matches it in every build, so this is dead only without the feature.
    #[cfg_attr(not(feature = "net-fetch"), allow(dead_code))]
    Pointwise {
        /// Full-range reconstructed + broadened MF=3 sections (`eval_mt`).
        recon: ReconrResult,
        /// Where the reactions the lookup reads sit in `recon.sections`, for the
        /// indexed ([`SpeedTier::Fast`]) path. Built from `recon` at
        /// construction.
        index: SectionIndex,
        /// `recon`'s union energy grid with OpenMC's logarithmic index
        /// (gh:#1295): the [`SpeedTier::Fast`] lookup finds the energy once per
        /// nuclide and reads every suffix section at that position. Built from
        /// `recon` at construction; `Standard` does not use it.
        grid: UnionGrid,
        /// The lookup's channels tabulated on `grid` (gh:#2154), OpenMC's
        /// `xs_`; built on first use.
        cols: crate::material::log_grid::XsColumns,
        /// The inelastic scattering channels (MT=51…91) extracted from `recon`,
        /// precomputed once so [`Nuclide::sample_inelastic`] and the inelastic σ
        /// sum stay cheap. Empty ⇒ no resolved inelastic (falls back to elastic).
        inel: Vec<InelasticLevel>,
        /// Elastic angular distribution (ENDF MF=4/MT=2), CM-frame tabulated
        /// cosine/pdf/cdf per incident energy. Empty / all-isotropic ⇒ the elastic
        /// scatter falls back to isotropic-CM. Drives [`Nuclide::sample_elastic_mu_cm`].
        elastic_angular: ElasticAngular,
        /// Discrete-level inelastic angular distributions (ENDF MF=4/MT=51…90),
        /// one entry per level that has one, ascending in MT. Same CM-frame
        /// tabulated form as `elastic_angular` — MF=4 has a single record
        /// structure whatever the reaction — and `LCT = 2` on every actinide
        /// evaluation read here, so the cosines feed `two_body_scatter_with_mu`
        /// directly. A level absent from this list scatters isotropically in CM.
        /// Drives [`Nuclide::sample_inelastic_mu_cm`].
        ///
        /// MT=91 and (n,2n) are deliberately **not** here: their angular law is
        /// in MF=6 beside the secondary-energy law, not in MF=4.
        inelastic_angular: Vec<(u32, ElasticAngular)>,
    },
}

/// One `(material, nuclide)` S(α,β) association carried on a nuclide copy.
#[derive(Debug, Clone, Copy)]
struct SabBinding {
    /// The nuclide copied, as an index into the run's nuclide list.
    index: usize,
    /// OpenMC's `sab_frac`.
    fraction: f64,
}

#[derive(Debug, Clone)]
/// One isotope's cross-section data, pulled from `njoy-outram-park-fork`.
///
/// Two constructors give the two fidelity tiers, both feeding the *same*
/// [`Nuclide::xs_at_energy`] seam so the transport kernel never knows the
/// difference:
///
/// - [`Nuclide::from_core`] — **LOW**: embedded WMP + fast MGXS, offline.
/// - [`Nuclide::from_endf`] — **HIGH**: download raw ENDF, RECONR + BROADR to
///   pointwise σ(E) (behind the `net-fetch` feature).
pub struct Nuclide {
    /// Isotope name, e.g. `"U235"`.
    pub name: String,
    /// Atomic weight ratio (target mass / neutron mass) — sets scatter kinematics.
    pub awr: f64,
    /// Average neutron yield ν̄(E).
    nu: NuBar,
    /// Fission-neutron birth spectrum χ. HIGH tier: the energy-dependent ENDF
    /// MF=5/MT=18 χ(E→E') when the tape carries an LF=1 law; otherwise (and for the
    /// LOW tier) the fixed thermal-Watt stand-in. Drives [`Nuclide::sample_fission_energy`].
    chi: FissionSpectrum,
    /// The cross-section representation (LOW `Core` vs HIGH `Pointwise`).
    xs: XsSource,
    /// Optional bound-atom S(α,β) thermal scattering, attached with
    /// [`Nuclide::with_thermal_scattering`]. `Some` only for a moderator nuclide
    /// (e.g. H in H₂O); when present it **replaces** the free-gas elastic channel
    /// below its thermal cutoff — see [`Nuclide::xs_at_energy`] and
    /// [`Nuclide::sample_thermal`]. `None` ⇒ pure free-gas / CE, as before.
    thermal: Option<ThermalScattering>,

    /// Set on the copy [`assign_material_sab`](crate::material::material_sab::assign_material_sab)
    /// makes for one material's S(α,β) association: which nuclide it stands
    /// for and how much of it is bound.
    sab_binding: Option<SabBinding>,
    /// Evaluated continuum emission laws (ENDF MF=6 LAW=1) for the reactions
    /// whose outgoing energy is a distribution rather than a fixed `Q`.
    ///
    /// HIGH tier only, and only when the evaluation carries MF=6 for that MT.
    /// Absent ⇒ the transport layer keeps its Weisskopf evaporation stand-in,
    /// which is what every case used before 2026-09-13.
    continuum: ContinuumLaws,
    /// **Ablation flag, not a model option.** When `true`, every transport
    /// driver holds this nuclide's nucleus at rest in an elastic collision
    /// regardless of the material temperature — see
    /// [`Nuclide::with_target_at_rest`] and [`Nuclide::free_gas_kt`]. `false`
    /// (the default, and what every constructor produces) is the physics.
    target_at_rest: bool,
    /// kT \[eV\] of the temperature this nuclide's pointwise data were
    /// broadened to: an ACE table's own `kT`, or `k_B * T` for a nuclide built
    /// from ENDF at `T`. `None` on the LOW (`Core`, multipole) tier, whose
    /// Doppler broadening happens at lookup. [`Nuclide::free_gas_kt`] uses it,
    /// as OpenMC takes the elastic kinematics kT from the data temperature
    /// (`nuc->kTs_[i_temp]`, `src/physics.cpp:697`), GitHub #313.
    data_kt_ev: Option<f64>,
    /// **Ablation flag, not a model option.** When `Some(e_ref)`, ν̄ is read at
    /// `e_ref` \[eV\] whatever the incident energy, removing ν̄'s energy
    /// dependence while keeping its magnitude — see
    /// [`Nuclide::with_frozen_nubar`]. `None` (the default) is the physics.
    nu_frozen_at: Option<f64>,
    /// **Ablation flag, not a model option.** When `Some(e_ref)`, the fission
    /// spectrum χ is sampled as if the inducing neutron had energy `e_ref`
    /// \[eV\], removing χ's incident-energy dependence — see
    /// [`Nuclide::with_frozen_fission_spectrum`]. `None` (the default) is the
    /// physics.
    chi_frozen_at: Option<f64>,
    /// **Ablation flag, not a model option.** When `true`, an (n,2n) collision
    /// on this nuclide emits only the primary — the yield-2 multiplicity is
    /// cut to 1 — see [`Nuclide::with_unit_n2n_multiplicity`]. `false` (the
    /// default) is the physics.
    n2n_yield_one: bool,
    /// `true` after [`Nuclide::without_delayed_spectra`]: fission neutrons are all
    /// born with the prompt χ. `false` (spectra applied) by default.
    delayed_spectra_ablated: bool,
    /// The **other neutron-emitting reactions** — every non-redundant channel
    /// that emits a neutron and is not elastic, a discrete level/continuum
    /// (MT=51..91), (n,2n), (n,3n), MT=5 or fission: (n,n alpha) MT=22,
    /// (n,np) MT=28, (n,nd) MT=32, (n,4n) MT=37, (n,2np) MT=41 and the rest.
    /// GitHub #365 audit: they used to sit inside MT=1 with no arm of their
    /// own, so a collision on them was sampled as ELASTIC and its extra
    /// neutrons were lost. Each carries its own law, Q and multiplicity, as
    /// OpenMC's `inelastic_scatter` (`src/physics.cpp`) treats them.
    other_channels: Vec<OtherChannel>,
    /// `true` after [`Nuclide::without_other_neutron_channels`] (the ablation
    /// arm): those reactions fall back into the elastic remainder, as before.
    other_channels_ablated: bool,
    /// Unresolved-resonance probability tables ([`Nuclide::with_urr_probability_tables`]).
    /// ~~`None` — the default~~ **CORRECTED 2026-11-19** (gh:#693): the ENDF route applies them by default
    /// (`with_urr_probability_tables` then `with_dbrc` in the constructor) and the
    /// ACE route does too (gh:#307, `tests/correct_physics_is_default.rs`); `None`
    /// is the explicit ablation, where the unresolved range is treated as
    /// infinitely dilute, as this crate did unconditionally before 2026-09-16.
    urr: Option<UrrProbabilityTables>,
    /// 0 K elastic cross section for the **DBRC** resonance-elastic correction
    /// ([`Nuclide::with_dbrc`]). ~~`None` — the default~~ **CORRECTED 2026-11-19** (gh:#693): applied by
    /// default on the ENDF route (`DBRC_DEFAULT_E_MAX_EV`); `None` is the
    /// explicit ablation, the constant-cross-section approximation this crate
    /// used unconditionally before 2026-09-16.
    dbrc: Option<DbrcTable>,
    /// The 0 K elastic `(E [eV], σ [b])` grid retained at construction, capped
    /// at [`DBRC_GRID_MAX_EV`], from which [`Nuclide::with_dbrc`] builds its
    /// table. Empty on the LOW tier and for any nuclide whose evaluation has no
    /// MT=2 below the cap.
    elastic_0k: Vec<(f64, f64)>,
    /// **Ablation flag, not a model option.** When `true`, [`Nuclide::nu_bar`]
    /// returns the **prompt** yield `ν̄ − ν̄_d` rather than the total, so an
    /// eigenvalue run produces `k_p` instead of `k`. See
    /// [`Nuclide::with_prompt_only_nubar`]. `false` (the default, and what
    /// every constructor produces) is the physics.
    prompt_only: bool,
    /// Explicit prompt-fission `angle` table (from HDF5 `MT=18`/`MT=19`), if any.
    /// OpenMC's `UncorrelatedAngleEnergy::sample` calls `angle_.sample()` when
    /// present, consuming an extra energy-bin `prn()` even when isotropic.
    prompt_fission_angle: Option<ElasticAngular>,
    /// MT=18's prompt law when it is **correlated** in angle and energy (ACE
    /// LAW=44/61): Th-232, Pa-231 and Pa-233 in ENDF/B-VIII.0. The outgoing
    /// energy and cosine come from this one law, energy first, as OpenMC's
    /// `CorrelatedAngleEnergy::sample` does (gh:#2197). ~~The spectrum was
    /// kept and the cosine drawn isotropically first.~~
    prompt_fission_correlated: Option<ContinuumBranch>,
    /// Delayed-neutron data from ENDF **MF=1/455** and **MF=5/455** — the
    /// precursor decay constants λ_k, the delayed yield ν̄_d(E) and each
    /// group's share p_k(E). GitHub #262.
    ///
    /// `None` for a nuclide whose evaluation carries no MT=455 (every
    /// non-fissionable nuclide, and a few fissionable ones), and on the LOW
    /// tier. **Applied by default where the evaluation supplies it** — it is
    /// physics the data carries, so the workspace rule puts it on rather than
    /// behind a builder.
    delayed: Option<DelayedData>,
    /// What the fission-energy and prompt-production tallies read, where the
    /// data file gives it (OpenMC HDF5).
    fission_release: Option<alloc::sync::Arc<FissionRelease>>,
    /// The reactions the data file marks as derived numbers (MT=203 to 207,
    /// 301, 444, ...) as `(MT, (E, value) pairs)`: no part of transport, read
    /// by the tallies (gh:#2201).
    derived_xs: alloc::sync::Arc<Vec<(i32, Vec<(f64, f64)>)>>,
    /// Which lookup path transport uses for this nuclide ([`SpeedTier`]).
    /// The default tier (`Fast`, exact) unless built or set otherwise, with
    /// [`Nuclide::from_endf_file_with_speed`] or [`Nuclide::with_speed`].
    speed: SpeedTier,
    /// Windowed-multipole data evaluated at the **lookup temperature** inside
    /// its `[e_min, e_max]`, on a pointwise nuclide (GitHub #948, upstream
    /// `src/nuclide.cpp:620-680`). `None` (every constructor) keeps the
    /// tables at their build temperature. Attached only through the checked
    /// [`Nuclide::with_multipole`], which refuses data of another evaluation.
    /// Always `None` on the LOW (`Core`) tier, whose WMP is its `XsSource`.
    multipole: Option<alloc::sync::Arc<WindowedMultipole>>,
    /// The same nuclide's data at other temperatures
    /// ([`Nuclide::with_temperature_data`]); empty unless given.
    other_temperatures: Vec<alloc::sync::Arc<Nuclide>>,
}

#[cfg(feature = "std")]
mod hdf5_laws;
#[cfg(feature = "std")]
mod hdf5_read;
#[cfg(all(test, feature = "std"))]
mod hdf5_real_tests;
mod multipole;
pub use multipole::{MultipoleAttachError, MultipoleConsistency, MULTIPOLE_EVALUATION_TOLERANCE};

/// PURR's table settings of the pre-gh:#931 chain, `(nbin, nladr, nsamp)`:
/// 20 probability bins from 16 ladders of 2000 samples
/// ([`Nuclide::urr_tables`], [`Nuclide::process_evaluation_pre_931`]). A web
/// ~~demo's cache key names them; the browser demos stay on them until gh:#932.~~
/// demo's cache key named them until gh:#932 (2026-10-18), which moved the
/// browser demos onto `process` (20 / 64 / 10 000 after HEATR); nothing in a
/// demo uses these settings now.
///
/// ~~PURR's table settings for every nuclide~~ **CORRECTED 2026-10-17
/// (gh:#931):** route 4 ([`Nuclide::process_evaluation`], and so
/// [`Nuclide::from_tape`] and [`Nuclide::from_endf_file`]) now takes
/// `process`'s defaults, 20 / 64 / 10 000 with HEATR first.
pub const URR_TABLE_SETTINGS: (usize, usize, usize) = (20, 16, 2000);

/// Upper energy \[eV\] of the 0 K elastic grid retained for DBRC.
///
/// DBRC is a **resolved-resonance** correction, so it is pointless above the
/// resolved region and expensive to carry there. 25 keV clears U-238's resolved
/// range (which ends at 20 keV) with headroom, while keeping the retained table
/// small. A caller can still choose a lower working limit per nuclide via
/// [`Nuclide::with_dbrc`]; this is only the cap on what is *kept*.
pub const DBRC_GRID_MAX_EV: f64 = 2.5e4;

/// Default upper energy for DBRC when correct physics is applied at
/// construction, \[eV\].
///
/// **1 keV, matching OpenMC's `resonance_scattering` default upper bound.**
/// Resonance elastic scattering (the Doppler Broadening Rejection Correction)
/// matters where the target nuclide's own resonance structure varies across
/// the thermal-motion window of the incident neutron -- in practice the low
/// epithermal range of the heavy actinides. Above ~1 keV the correction is
/// negligible and the free-gas treatment is adequate.
///
/// Capped by [`DBRC_GRID_MAX_EV`], which is where the retained 0 K elastic
/// grid ends.
pub const DBRC_DEFAULT_E_MAX_EV: f64 = 1.0e3;

/// Refuse a nuclide `name` that names another nuclide than `za` (`1000 Z + A`,
/// from an evaluation's MF=1/MT=451). GitHub #672 / #934: labelling a U-238
/// tape `"U235"` must fail rather than transport U-238 under U-235's name.
///
/// A name that reads as element symbol + mass number
/// ([`njoy_outram_park_fork::acquire::parse_nuclide`]: `"U235"`, `"H1"`,
/// `"C0"`) must match `za`'s Z and A; `A = 0` is an elemental evaluation. A
/// name that does not read as one (`"Cnat"`, `"U235_hot"`, `"Am242m"`) is a
/// free label: `Ok`, unchecked.
///
/// # Errors
/// [`NjoyError::InvalidInput`] naming both nuclides.
pub fn check_name_against_za(name: &str, za: f64) -> Result<(), NjoyError> {
    let Ok((z, a, sym)) = njoy_outram_park_fork::acquire::parse_nuclide(name) else {
        return Ok(());
    };
    let za_i = za.round() as i64;
    let (tz, ta) = (za_i / 1000, za_i % 1000);
    if i64::from(z) == tz && i64::from(a) == ta {
        Ok(())
    } else {
        let tape_sym = njoy_outram_park_fork::acquire::symbol_for_z(tz as u32).unwrap_or("?");
        Err(NjoyError::InvalidInput(format!(
            "the name {name:?} is {sym}-{a}, but the tape is {tape_sym}-{ta} (ZA {za_i}); \
             pass the tape's own nuclide, or a label that is not a nuclide name"
        )))
    }
}

/// [`check_name_against_za`] with the ZA of `mat`'s MF=1/MT=451 HEAD record.
///
/// # Errors
/// As [`check_name_against_za`]; [`NjoyError::SectionNotFound`] without the
/// MF=1/MT=451 section.
fn check_name_against_tape(
    tape: &njoy_outram_park_fork::endf::tape::Tape,
    mat: i32,
    name: &str,
) -> Result<(), NjoyError> {
    let za = tape
        .section(mat, 1, 451)
        .and_then(|s| s.rows.first())
        .map(|r| r[0])
        .ok_or(NjoyError::SectionNotFound { mat, mf: 1, mt: 451 })?;
    check_name_against_za(name, za)
}

/// The 0 K elastic `(E, sigma)` pairs an ACE table can supply, or empty.
///
/// **An ACE table's ESZ elastic column is at the table's own temperature.** So
/// this returns the pairs only when the table *is* at 0 K; for a table
/// broadened to 293.6 K it returns empty, because the 0 K data is not in the
/// file at all and inventing it by un-broadening would be a fabrication.
///
/// The threshold is on `kT`: 1e-9 eV is far below any physical temperature
/// (293.6 K is 2.53e-2 eV) and far above the rounding a 0 K table's header
/// carries, so it separates the two cases without a magic temperature.
fn elastic_0k_from_ace(
    ace: &njoy_outram_park_fork::acer::ce_decode::CeNeutronAce,
) -> Vec<(f64, f64)> {
    if ace.kt_ev > 1.0e-9 {
        return Vec::new();
    }
    ace.energy
        .iter()
        .copied()
        .zip(ace.elastic.iter().copied())
        .filter(|&(e, _)| e <= DBRC_GRID_MAX_EV)
        .collect()
}

#[cfg(feature = "std")]
/// Where a 0 K companion table for the broadened ACE file at `path` would be.
///
/// The paths, in search order, that [`Nuclide::from_ace_file`] tries. ACE
/// libraries do not agree on a layout, so this knows the three spellings this
/// workspace and the common distributions use, and is public so a caller with a
/// fourth can search it themselves rather than patching this list:
///
/// 1. **A sibling temperature directory.** `.../293.6K/U235.ace.gz` ->
///    `.../0K/U235.ace.gz`, which is how `reference-data/ace` is laid out. The
///    parent directory is treated as a temperature only if it ends in `K` and
///    parses as a number, so a directory called `LANL` is left alone.
/// 2. **A `0K` subdirectory beside the file**, `.../293.6K/0K/U235.ace.gz`, for a
///    library that nests rather than parallels.
/// 3. **The same directory with the temperature in the file name**, both
///    `U235.0K.ace` and `U235_0K.ace` spellings, keeping every extension
///    (`.ace`, `.ace.gz`) the original had.
///
/// Empty when `path` has no file name. A 0 K table's own directory is `0K`, so
/// candidate 1 resolves to the file itself — harmless, because
/// [`Nuclide::from_ace_file`] only searches when the table it read was broadened.
pub fn zero_kelvin_companion_candidates(path: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Some(file) = path.file_name() else {
        return Vec::new();
    };
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    let dir = path.parent().unwrap_or(std::path::Path::new("."));

    // 1. a sibling `0K` directory, when this file sits in a temperature one.
    if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
        let looks_like_temperature = name
            .strip_suffix('K')
            .is_some_and(|t| !t.is_empty() && t.parse::<f64>().is_ok());
        if looks_like_temperature {
            if let Some(up) = dir.parent() {
                out.push(up.join("0K").join(file));
            }
        }
    }
    // 2. a `0K` subdirectory beside the file.
    out.push(dir.join("0K").join(file));
    // 3. the temperature in the file name, both spellings. `file_stem` on
    //    `U235.ace.gz` gives `U235.ace`, so the suffix goes before the whole
    //    extension chain rather than inside it.
    if let Some(fname) = file.to_str() {
        let (stem, ext) = match fname.find('.') {
            Some(i) => (&fname[..i], &fname[i..]),
            None => (fname, ""),
        };
        out.push(dir.join(format!("{stem}.0K{ext}")));
        out.push(dir.join(format!("{stem}_0K{ext}")));
    }
    out.dedup();
    out.retain(|c| c != path);
    out
}

/// The evaluated MF=6 LAW=1 emission laws a [`Nuclide`] carries, by reaction.
///
/// Two reactions need one: **MT=91** (continuum inelastic) and **MT=16**
/// ((n,2n)). Both were modelled by a Weisskopf evaporation stand-in until the
/// evaluated law was wired in; `None` here means that stand-in is still in use
/// for that channel on that nuclide.
#[derive(Debug, Clone, Default)]
struct ContinuumLaws {
    /// MT=91, continuum inelastic.
    mt91: Option<ContinuumEmission>,
    /// MT=16, (n,2n).
    mt16: Option<ContinuumEmission>,
    /// MT=17, (n,3n).
    mt17: Option<ContinuumEmission>,
    /// MT=5, "(n,anything)". Its neutron multiplicity is the MF=6 subsection's
    /// own tabulated `y(E)`, not a fixed integer — see
    /// [`Nuclide::mt5_yield`].
    mt5: Option<ContinuumEmission>,
    /// The **pre-ENDF-6** law for the same three reactions: MF=5 energy + MF=4
    /// cosine, uncorrelated. Populated only where the evaluation has no MF=6 for
    /// that MT, so a nuclide never carries both for one reaction.
    ///
    /// Added 2026-09-16. A coverage survey over `reference-data/endf/` found 11
    /// sections (Li-7 MT=16, C-12 MT=91, Sr-88 and the JENDL-3.3 U-238 and
    /// Pu-239 MT=16/17/91) where the evaluation supplies a full emission law
    /// this way and transport was substituting a Weisskopf evaporation shape
    /// anyway. None of them appears in this workspace's criticality cases, so no
    /// reported `k` changes — it was a silent substitution over data that was
    /// present, which is the thing worth not doing.
    uncorrelated: [(i32, Option<UncorrelatedEmission>); 3],
}

impl Nuclide {
    /// **LOW fidelity.** Resolve a nuclide from the embedded CORE nuclear-data
    /// libraries.
    ///
    /// Pulls the WMP evaluator from [`WmpLibrary::core`] and the fast MGXS set
    /// from [`MgxsLibrary::core`] (absent for nuclides whose WMP already reaches
    /// 20 MeV). ν̄ is a compact per-nuclide constant table ([`nubar_for`]) — a
    /// stopgap until ACER 4b lands (see `docs/keff-doppler-roadmap.md`).
    ///
    /// # Errors
    /// [`NjoyError`] if `name` is not in the CORE WMP container.
    pub fn from_core(name: &str) -> Result<Self, NjoyError> {
        let wmp = WmpLibrary::core().get(name)?;
        let awr = wmp.awr;
        let e_max = wmp.e_max;
        let fast = MgxsLibrary::core().get(name).cloned();
        let nu = nubar_for(name, wmp.fissionable);
        // LOW tier carries no embedded MF=5; birth from the thermal-Watt stand-in.
        // TODO: bake a per-nuclide MF=5 χ (or a compact energy-dependent form) into
        // the CORE data so the LOW tier gets the same fission-birth fidelity as HIGH
        // (worth ~+500 pcm on Godiva; see docs/development-history.md 2026-07 MF=5).
        let chi = FissionSpectrum::default();
        Ok(Self {
            name: name.to_string(),
            awr,
            nu,
            chi,
            xs: XsSource::Core { e_max, wmp, fast },
            thermal: None,
            sab_binding: None,
            // LOW tier reads no tape, so there is no MF=6 to carry.
            continuum: ContinuumLaws::default(),
            target_at_rest: false,
            data_kt_ev: None,
            nu_frozen_at: None,
            chi_frozen_at: None,
            n2n_yield_one: false,
            delayed_spectra_ablated: false,
            other_channels: Vec::new(),
            other_channels_ablated: false,
            urr: None,
            dbrc: None,
            // LOW tier has no pointwise reconstruction, so no 0 K grid for DBRC.
            elastic_0k: Vec::new(),
            delayed: None,
            fission_release: None,
            derived_xs: Default::default(),
            prompt_only: false,
            prompt_fission_angle: None,
            prompt_fission_correlated: None,
            speed: SpeedTier::default(),
            multipole: None,
            other_temperatures: Vec::new(),
        })
    }

    /// **Ablation (GitHub #407):** sample this nuclide's equiprobable
    /// (IFENG = 0) S(α,β) table with the legacy #188 scheme, not OpenMC's. See
    /// [`ThermalScattering::with_legacy_equiprobable_sampling`]. It does nothing
    /// without a thermal table.
    pub fn with_legacy_thermal_sampling(mut self) -> Self {
        self.thermal = self.thermal.map(|t| t.with_legacy_equiprobable_sampling());
        self
    }

    /// Whether this nuclide entry carries a bound-atom S(α,β) law
    /// ([`Self::with_thermal_scattering`]). Used by
    /// [`crate::material::material_sab::assign_material_sab`] (GitHub #462).
    pub fn has_thermal_scattering(&self) -> bool {
        self.thermal.is_some()
    }

    /// Whether [`Self::with_legacy_thermal_sampling`] is in force. `false` by
    /// default, and pinned by `tests/correct_physics_is_default.rs`.
    pub fn uses_legacy_thermal_sampling(&self) -> bool {
        self.thermal.as_ref().is_some_and(|t| t.uses_legacy_equiprobable_sampling())
    }

    /// Attach a bound-atom S(α,β) [`ThermalScattering`] treatment to this nuclide
    /// (builder style, consumes and returns `self`).
    ///
    /// Use it on the moderator nuclide of a *thermal* problem — the H-1 in light
    /// water gets the H-in-H₂O `tsl` table; the C-12/C-13 of an HTR-10 pebble
    /// gets `tsl-crystalline-graphite`. Below the table's thermal cutoff
    /// (~~~4 eV~~ the tape's own `E_max` since GitHub #459, 2026-09-30:
    /// 10 eV for ENDF/B-VIII.0 H-in-H₂O) the neutron then scatters off the bound-atom law instead of the free-gas
    /// elastic kernel: the bound cross section (inelastic **plus** the
    /// scatterer's elastic channel, if it has one) is used in
    /// [`Nuclide::xs_at_energy`] and the secondary energy/angle are drawn by
    /// [`Nuclide::sample_thermal`], giving the up-scatter that thermalizes the
    /// spectrum. Above the cutoff nothing changes.
    ///
    /// It is the caller's responsibility that `thermal` matches this nuclide
    /// (an H-in-H₂O table on H-1, at the material temperature).
    ///
    /// **The law belongs to this nuclide entry, not to a material** (OpenMC
    /// attaches it per material, `material.cpp:852-867`; GitHub #462). Every
    /// material that references this entry's index scatters with the bound
    /// law. A model with the same isotope both bound and free (water and a
    /// hydride, graphite and a carbonate) needs two entries, one with and one
    /// without the law, each referenced by its own materials.
    /// **Since 2026-11-14** that is what
    /// [`crate::material::material_sab::assign_material_sab`] does from
    /// OpenMC's per-material association (including `sab_frac`), and this
    /// method is **deprecated** in its favour (GitHub #462). Each remaining
    /// call site carries a `#![allow(deprecated)]` naming #462, pinned by
    /// `tests/no_unmarked_nuclide_level_sab_462.rs`. The `Model` API is
    /// unaffected: it keys nuclides by (isotope, law, temperature), which is
    /// per-material by construction.
    ///
    /// **Migrating can change the random stream, not the physics.** The CSG
    /// drivers advance the URR stream by `nuclides.len()` (OpenMC does the
    /// same), and `assign_material_sab` appends a bound copy, so a model with
    /// URR nuclides draws other URR numbers. Measured on `hst009_keff`: a
    /// legacy model with one unreferenced nuclide appended gives the same
    /// `k` as the migrated one, bit for bit.
    #[deprecated(
        since = "2026-11-14",
        note = "binds the law to the nuclide entry, so every material referencing it scatters \
                with the bound law (GitHub #462); associate it per material with \
                outram_mc_libs::material::material_sab::assign_material_sab, as OpenMC does"
    )]
    pub fn with_thermal_scattering(mut self, thermal: ThermalScattering) -> Self {
        self.thermal = Some(thermal);
        self
    }

    /// **Ablation control for V&V: discard the evaluated elastic angular
    /// distribution, making elastic scattering isotropic in the centre of mass.**
    ///
    /// This is deliberately *not* a fidelity knob and not an optimisation. It
    /// exists so a study can **price** the physics: run a case twice, once with
    /// the evaluated ENDF MF=4 cosine and once without, and difference the two.
    /// The gap is what the anisotropy is worth, measured rather than argued.
    ///
    /// # Why it is expressed here and not in the transport kernel
    ///
    /// [`Self::sample_elastic_mu_cm`] already returns `None` when a nuclide has
    /// no anisotropic data, and every transport driver already falls back to
    /// `2*xi - 1` (isotropic CM) on that `None`. Emptying the table therefore
    /// ablates the physics **through the production code path**, with no branch
    /// added to the kernel and no risk that the ablation arm and the real arm
    /// diverge in some other way. The two arms differ in exactly one input.
    ///
    /// # What it is for
    ///
    /// `outram-mc-libs` sits above OpenMC on Godiva, and
    /// `verification_and_validation/openmc_godiva_cross_code/` attributes most
    /// of that to **inelastic** angular distributions, which this crate does not
    /// yet sample (they are isotropic-CM today). That diagnosis predicts a sign
    /// and a rough magnitude for anisotropy generally; ablating the *elastic*
    /// anisotropy — which this crate does sample, and which is ~85 % of
    /// scattering — tests the prediction on the part that is already
    /// implemented. See `examples/godiva_anisotropy_ablation.rs`.
    ///
    /// # LOW tier
    ///
    /// A `Core`-tier nuclide carries no MF=4 table to discard; its anisotropy
    /// comes from a group mean cosine. This is a no-op there, and the example
    /// that uses it runs the HIGH tier.
    pub fn with_isotropic_elastic_scattering(mut self) -> Self {
        if let XsSource::Pointwise {
            elastic_angular, ..
        } = &mut self.xs
        {
            *elastic_angular = ElasticAngular::default();
        }
        self
    }

    /// Return this nuclide with its **discrete inelastic** (MT=51…90) angular
    /// distributions discarded, so every inelastic collision scatters
    /// isotropically in the centre of mass.
    ///
    /// The ablation control for bead `op-tm9f`: it restores exactly the
    /// behaviour this crate had before the level MF=4 data was wired in, so the
    /// two arms of a paired-seed ensemble differ in *only* that one physics
    /// choice and the difference between them is what the anisotropy is worth.
    /// Cross sections are untouched — only the angular law changes — which is
    /// the property the ablation's control test asserts.
    ///
    /// A no-op on the LOW (`Core`) tier, which carries no per-level data.
    ///
    /// Independent of
    /// [`with_isotropic_elastic_scattering`](Self::with_isotropic_elastic_scattering);
    /// the two ablate different channels and may be combined.
    pub fn with_isotropic_inelastic_scattering(mut self) -> Self {
        if let XsSource::Pointwise {
            inelastic_angular, ..
        } = &mut self.xs
        {
            inelastic_angular.clear();
        }
        self
    }

    /// Return this nuclide with its **continuum** (MT=91) and **(n,2n)**
    /// (MT=16) angular laws switched off, so continuum emission is isotropic in
    /// the frame the evaluation names.
    ///
    /// The ablation control for bead `op-og56`: it restores exactly the
    /// behaviour this crate had before the ENDF MF=6 LAW=1 `f₁ … f_NA`
    /// coefficients were read, so the two arms of a paired-seed ensemble differ
    /// in *only* that one physics choice.
    ///
    /// **Only the angle changes.** The outgoing-energy law `f₀(E→E')`, the
    /// branch yields and every cross section are untouched, which is what makes
    /// a measured `Δk` attributable. The ablated law reports itself as
    /// [`ContinuumAngular::Ablated`](njoy_outram_park_fork::nuclear_data::secondary::ContinuumAngular::Ablated),
    /// distinct from an evaluation that is genuinely isotropic — so an ablation
    /// that silently failed to take effect is visible in the data and not only
    /// in a suspiciously small `Δk`.
    ///
    /// # What this is expected to be worth, stated before measuring
    ///
    /// Small on a fission-spectrum system. U-238's MT=91 law is *exactly*
    /// isotropic at threshold and only turns on above a few MeV — pdf-weighted
    /// `⟨μ_cm⟩` is `0.000` below 1.2 MeV, `+0.073` at 8.5 MeV and `+0.272` at
    /// 14 MeV (measured 2026-09-16; see
    /// `tests/continuum_angular_ablation_control.rs`). A fission spectrum puts
    /// only a percent or two of its flux up there, so unlike the discrete levels
    /// of `op-tm9f` — anisotropic from ~1 MeV and worth −198 pcm on Godiva —
    /// this should move `k` **down, by well under 50 pcm**. A much larger
    /// measurement means the hypothesis is wrong and the wiring should be
    /// suspected before the physics.
    ///
    /// A no-op on the LOW (`Core`) tier, which carries no MF=6 law at all, and
    /// on any nuclide whose evaluation is already isotropic (F-19's MT=91).
    ///
    /// Ablates **both** MF=6 representations — `LANG = 1` (Legendre) and
    /// `LANG = 2` (Kalbach-Mann) — since it replaces the law wholesale rather
    /// than clearing a particular parameterisation.
    ///
    /// Independent of
    /// [`with_isotropic_elastic_scattering`](Self::with_isotropic_elastic_scattering)
    /// and
    /// [`with_isotropic_inelastic_scattering`](Self::with_isotropic_inelastic_scattering);
    /// the three ablate different channels and may be combined.
    pub fn with_isotropic_continuum_scattering(mut self) -> Self {
        if let Some(law) = self.continuum.mt91.take() {
            self.continuum.mt91 = Some(law.with_isotropic_angle());
        }
        if let Some(law) = self.continuum.mt16.take() {
            self.continuum.mt16 = Some(law.with_isotropic_angle());
        }
        if let Some(law) = self.continuum.mt17.take() {
            self.continuum.mt17 = Some(law.with_isotropic_angle());
        }
        self
    }

    /// Whether this nuclide carries a samplable **continuum** angular law on
    /// MT=91 or MT=16.
    ///
    /// The assertion an ablation control needs on the unablated arm: a control
    /// that switches off a law which was already flat reports "no difference"
    /// and reads as "this physics does not matter".
    pub fn has_continuum_anisotropy(&self) -> bool {
        self.continuum
            .mt91
            .as_ref()
            .is_some_and(|l| l.is_anisotropic())
            || self
                .continuum
                .mt16
                .as_ref()
                .is_some_and(|l| l.is_anisotropic())
    }

    /// **Ablation control for V&V: hold this nuclide's nucleus at rest in an
    /// elastic collision, removing free-gas target motion.**
    ///
    /// Deliberately the **wrong physics**, and a measurement tool rather than a
    /// model option. A target held at rest can only take energy away, so a
    /// neutron population scattering off it has no Maxwellian fixed point and
    /// cools without bound — the defect bead `op-50vu` recorded, reproduced on
    /// purpose so its worth can be priced.
    ///
    /// # What changes, and what does not
    ///
    /// **Kinematics only.** Cross sections are looked up by temperature
    /// independently of this flag — on the HIGH (`Pointwise`) tier they were
    /// Doppler-broadened at construction and do not depend on the transport
    /// temperature at all — so the *collision rate* is untouched and the two
    /// arms of a paired run differ in exactly one input. What goes away is the
    /// target's own velocity in [`free_gas_elastic_scatter`], which is what
    /// supplies up-scatter below `400·kT`.
    ///
    /// Above `FREE_GAS_THRESHOLD·kT` (`400 kT`, ~2.07 eV at 600 K) the
    /// production path already holds a heavy target at rest, so this is a no-op
    /// for a purely fast problem. It bites in the thermal and epithermal range.
    ///
    /// # Why this exists as a `Nuclide` hook and not only as a temperature
    ///
    /// Zeroing the transport temperature, which is how this was reached before
    /// (`OUTRAM_RINGRPT_TARGET_AT_REST` in `examples/fhr_ring_rpt_endf.rs`),
    /// works but is a **process-wide, whole-material** switch: both arms cannot
    /// exist at once, so it cannot take part in a paired-seed study alongside
    /// the other ablations, and it cannot be aimed at one nuclide. This can.
    ///
    /// # It does NOT preserve the RNG stream — unlike the angular ablations
    ///
    /// [`with_isotropic_elastic_scattering`](Self::with_isotropic_elastic_scattering)
    /// and its siblings replace one sampled quantity with another drawn from the
    /// same number of variates, so the two arms stay in lockstep history by
    /// history. This one does not: the free-gas kernel draws a target velocity
    /// (a rejection loop plus a rotation) that the target-at-rest kernel never
    /// draws, so the streams diverge at the first thermal collision. A measured
    /// `Δk` is therefore attributable **statistically, over an ensemble of
    /// seeds**, not history by history. Size the ensemble accordingly; a single
    /// paired run measures nothing here.
    ///
    /// # What it is worth, on the one case where it has been measured
    ///
    /// **−2242 pcm** on the FHR pebble (gh:#193's pricing table, via the
    /// environment variable this replaces) — the largest single effect in that
    /// table, and the positive control that says the pricing harness can see a
    /// large effect at all. A table of null results is only worth reading if the
    /// instrument that produced it can produce a non-null one.
    ///
    /// Expect it to be **near zero on a bare fast metal sphere** such as Godiva,
    /// whose flux is almost entirely above `400·kT`. Recorded before measuring:
    /// a Godiva-sized effect here would mean the flag is reaching a path it
    /// should not, and the wiring should be suspected before the physics.
    ///
    /// Applies to both fidelity tiers, since the flag is consulted by the
    /// transport driver rather than by the cross-section representation.
    pub fn with_target_at_rest(mut self) -> Self {
        self.target_at_rest = true;
        self
    }

    /// A discrete-level inelastic collision (MT 51..90): `(E', u')`.
    ///
    /// OpenMC kernels (default): the level's CM cosine from its MF=4 law (else
    /// `uniform_distribution(-1, 1)`), drawn first, as `UncorrelatedAngleEnergy`
    /// does, then `LevelInelastic` energy, the CM-to-lab block of
    /// `inelastic_scatter` and `rotate_angle`. Legacy: `two_body_scatter_with_mu`.
    pub fn sample_level_inelastic_scatter(
        &self,
        mt: i32,
        q: f64,
        e: f64,
        u: crate::geometry::position::Direction,
        seed: &mut u64,
    ) -> (f64, crate::geometry::position::Direction) {
        use crate::physics::scatter::{
            level_inelastic_scatter_openmc, uniform_pm1,
        };
        let mu_cm = self.sample_inelastic_mu_cm(mt, e, seed);
        let mu = mu_cm.unwrap_or_else(|| uniform_pm1(seed));
        let params = match &self.xs {
            XsSource::Pointwise { inel, .. } => inel
                .iter()
                .find(|l| l.mt.number() == mt)
                .and_then(|l| l.level_params),
            _ => None,
        };
        if let Some((threshold, mass_ratio)) = params {
            let e_cm = mass_ratio * (e - threshold);
            let (e_lab, mu_lab) = crate::physics::scatter::inelastic_cm_to_lab_openmc(
                e, e_cm, mu, self.awr,
            );
            (
                e_lab,
                crate::physics::scatter::rotate_angle_openmc(u, mu_lab, None, seed),
            )
        } else {
            level_inelastic_scatter_openmc(e, u, self.awr, q, mu, seed)
        }
    }

    /// Mark this copy as OpenMC's `(index_sab, sab_frac)` for nuclide
    /// `index` of the run's nuclide list.
    pub(crate) fn bound_as(mut self, index: usize, fraction: f64) -> Self {
        self.sab_binding = Some(SabBinding { index, fraction });
        self
    }

    /// A copy whose thermal law applies to `fraction` of its atoms, the rest
    /// scattering as free atoms: `openmc`'s
    /// `add_s_alpha_beta(table, fraction)`, for a nuclide list built by
    /// position. `original` is the position of the same nuclide with the law
    /// on every atom. The law must already be attached.
    #[must_use]
    pub fn with_thermal_fraction(self, original: usize, fraction: f64) -> Self {
        self.bound_as(original, fraction)
    }

    /// Whether this is a per-material S(α,β) copy of another nuclide.
    pub(crate) fn is_bound_copy(&self) -> bool {
        self.sab_binding.is_some()
    }

    /// The position OpenMC draws this nuclide's unresolved-resonance variate
    /// at: a bound copy is the same nuclide as the one it copies.
    pub(crate) fn urr_index(&self, position: usize) -> usize {
        self.sab_binding.map_or(position, |b| b.index)
    }

    fn sab_fraction(&self) -> f64 {
        self.sab_binding.map_or(1.0, |b| b.fraction)
    }

    /// [`Nuclide::sample_elastic_collision`] after the reaction ladder chose
    /// elastic with variate `xi` on cross sections `x`. With `fraction < 1`
    /// OpenMC takes the free-atom share first and the bound share after it
    /// (`scatter`, `src/physics.cpp`: `micro.elastic - micro.thermal > cutoff`).
    #[allow(clippy::too_many_arguments)]
    pub fn sample_elastic_or_bound(
        &self,
        e: f64,
        u: crate::geometry::position::Direction,
        mat_temp_k: f64,
        x: &MicroXS,
        xi: f64,
        seed: &mut u64,
    ) -> (f64, crate::geometry::position::Direction) {
        let fraction = self.sab_fraction();
        if fraction < 1.0 {
            if let Some(th) = &self.thermal {
                let thermal = fraction * th.total_xs(e);
                if thermal > 0.0 && x.elastic - thermal > xi - x.absorption {
                    let (e_out, u_out, _) = self.sample_free_elastic_collision(e, u, mat_temp_k, seed);
                    return (e_out, u_out);
                }
            }
        }
        self.sample_elastic_collision(e, u, mat_temp_k, seed)
    }

    /// An elastic collision at material temperature `mat_temp_k`: `(E', u')`.
    /// Below the S(alpha,beta) cutoff of a nuclide carrying a table the bound-atom
    /// law is used (then `rotate_angle`); otherwise the free-gas elastic kernel.
    ///
    /// OpenMC kernels (default): `elastic_scatter` with `sample_target_velocity`
    /// (CXS / RVS / DBRC), the target velocity drawn BEFORE the CM cosine, the
    /// target at rest when the URR probability table is in use
    /// (`use_ptable`, `needs_urr_draw`) or under `with_target_at_rest`. Legacy:
    /// the CM cosine first, then `free_gas_elastic_scatter_dbrc`.
    pub fn sample_elastic_collision(
        &self,
        e: f64,
        u: crate::geometry::position::Direction,
        mat_temp_k: f64,
        seed: &mut u64,
    ) -> (f64, crate::geometry::position::Direction) {
        if let Some((e_out, mu_lab)) = self.sample_thermal(e, seed) {
            return (e_out, crate::physics::scatter::rotate_angle_openmc(u, mu_lab, None, seed));
        }
        let (e_out, u_out, _) = self.sample_free_elastic_collision(e, u, mat_temp_k, seed);
        (e_out, u_out)
    }

    /// [`Nuclide::sample_elastic_or_bound`] with the lab cosine as upstream
    /// keeps it (`p.mu()`, `src/physics.cpp`): the sampled one for a bound
    /// collision, `u . v_n / |v_n|` for a free-gas one. Neither is the dot
    /// product of the two directions to the bit.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sample_elastic_or_bound_mu(
        &self,
        e: f64,
        u: crate::geometry::position::Direction,
        mat_temp_k: f64,
        x: &MicroXS,
        xi: f64,
        seed: &mut u64,
    ) -> (f64, crate::geometry::position::Direction, f64) {
        let fraction = self.sab_fraction();
        if fraction < 1.0 {
            if let Some(th) = &self.thermal {
                let thermal = fraction * th.total_xs(e);
                if thermal > 0.0 && x.elastic - thermal > xi - x.absorption {
                    return self.sample_free_elastic_collision(e, u, mat_temp_k, seed);
                }
            }
        }
        if let Some((e_out, mu_lab)) = self.sample_thermal(e, seed) {
            return (e_out, crate::physics::scatter::rotate_angle_openmc(u, mu_lab, None, seed), mu_lab);
        }
        self.sample_free_elastic_collision(e, u, mat_temp_k, seed)
    }

    /// The free-gas elastic kernel, whether or not a table is bound:
    /// `(E', u', mu_lab)`.
    fn sample_free_elastic_collision(
        &self,
        e: f64,
        u: crate::geometry::position::Direction,
        mat_temp_k: f64,
        seed: &mut u64,
    ) -> (f64, crate::geometry::position::Direction, f64) {
        use crate::physics::scatter::{elastic_scatter_openmc, uniform_pm1};
        let kt = self.free_gas_kt(mat_temp_k);
        let use_ptable = self.target_at_rest || self.needs_urr_draw(e);
        let (e_out, u_out, mu_lab) = elastic_scatter_openmc(
            e,
            u,
            self.awr,
            kt,
            self.dbrc_table(),
            use_ptable,
            |s| self.sample_elastic_mu_cm(e, s).unwrap_or_else(|| uniform_pm1(s)),
            seed,
        );
        (e_out, u_out, mu_lab)
    }

    /// Whether [`with_target_at_rest`](Self::with_target_at_rest) has been
    /// applied to this nuclide — i.e. whether its elastic kinematics are
    /// deliberately ablated.
    ///
    /// The assertion an ablation control needs: a hook that silently failed to
    /// take effect reports "no difference" and reads as "this physics does not
    /// matter", which is the worst failure mode an ablation study has.
    pub fn is_target_at_rest(&self) -> bool {
        self.target_at_rest
    }

    /// The `k_B·T` \[eV\] this nuclide's **elastic kinematics** (free gas and
    /// DBRC) use in a collision whose cross sections are looked up at
    /// `lookup_temp_k` \[K\].
    ///
    /// As OpenMC (~~`src/physics.cpp:697`~~ `src/physics.cpp:734` at
    /// `d7d3284a1`, re-read 2026-10-18,
    /// `kT = nuc->multipole_ ? p.sqrtkT()^2 : nuc->kTs_[i_temp]`):
    ///
    /// - a **pointwise** nuclide (ACE or ENDF route) uses the temperature its
    ///   data were broadened to ([`Nuclide::data_kt_ev`]), whatever
    ///   `lookup_temp_k` is, so the target motion is always consistent with
    ///   the Doppler broadening already in the table;
    /// - a **multipole** nuclide uses `sqrtkT * sqrtkT` of `lookup_temp_k`, the temperature
    ///   its cross sections are evaluated at: the LOW (`Core`) tier, and since
    ///   GitHub #948 a pointwise nuclide with WMP attached
    ///   ([`Nuclide::with_multipole`]), **at every energy**, as upstream's
    ///   test is on the nuclide, not on the energy.
    ///
    /// ~~Normally `K_BOLTZMANN_EV_PER_K * temp_k`, with transport passing the
    /// run-wide `KeffSettings::temperature_k`~~ **CORRECTED 2026-09-30
    /// (GitHub #313).** The CSG kernel took the kinematics kT from the run
    /// temperature and the cross sections from the material, two temperatures
    /// at one collision.
    ///
    /// Returns `0.0` when [`with_target_at_rest`](Self::with_target_at_rest)
    /// has been applied, which makes [`free_gas_elastic_scatter`] fall through
    /// to its target-at-rest branch — the ablation is expressed **through the
    /// production code path**, with no branch added to the transport kernel.
    ///
    /// Every transport driver calls this rather than multiplying the
    /// temperature itself, so the ablation cannot be reachable from one driver
    /// and not another. It is not the S(α,β) table temperature.
    pub fn free_gas_kt(&self, lookup_temp_k: f64) -> f64 {
        if self.target_at_rest {
            0.0
        } else if self.multipole.is_some() {
            // Upstream `src/physics.cpp:734`: a nuclide with multipole data
            // takes the local kT at every energy (GitHub #948), as
            // `sqrtkT * sqrtkT`, which is not always `k_B T` to the last bit.
            let sqrt_kt = (crate::physics::scatter::K_BOLTZMANN_EV_PER_K * lookup_temp_k).sqrt();
            sqrt_kt * sqrt_kt
        } else if let Some(data) = self.other_temperature(0.0, lookup_temp_k) {
            data.free_gas_kt(lookup_temp_k)
        } else if let Some(kt) = self.data_kt_ev {
            kt
        } else {
            crate::physics::scatter::K_BOLTZMANN_EV_PER_K * lookup_temp_k
        }
    }

    /// kT \[eV\] of the temperature this nuclide's pointwise data were
    /// broadened to (an ACE table's `kT`; `k_B * T` for an ENDF build at `T`).
    /// `None` for a multipole (`Core`) nuclide, broadened at lookup.
    pub fn data_kt_ev(&self) -> Option<f64> {
        self.data_kt_ev
    }

    /// Average neutrons per fission ν̄ at incident energy `e` \[eV\].
    ///
    /// The ENDF **MF=1/MT=452** total (prompt + delayed), on the table's own
    /// interpolation regions (lin-lin in every held evaluation) and clamped at
    /// the table ends. This is the quantity multiplying the
    /// fission cross section in [`MicroXS::nu_fission`], and therefore the
    /// numerator of every `k` this crate reports.
    ///
    /// Returns `0.0` for a non-fissile nuclide, which carries no MF=1/452
    /// section.
    ///
    /// Honours [`with_frozen_nubar`](Self::with_frozen_nubar): on an ablated
    /// nuclide the table is read at the frozen reference energy instead of `e`.
    /// Every site that needs ν̄ goes through here, so the ablation cannot reach
    /// one cross-section branch and miss another.
    pub fn nu_bar(&self, e: f64) -> f64 {
        let total = self.nu.at_openmc(self.nu_frozen_at.unwrap_or(e));
        if self.prompt_only {
            // Prompt-only ablation (GitHub #262): the delayed yield is removed
            // from production. This is what makes the second eigenvalue solve
            // of the k-ratio route, `k_p`, a different calculation rather than
            // the same one with a relabelled answer.
            (total - self.nu_delayed(self.nu_frozen_at.unwrap_or(e))).max(0.0)
        } else {
            total
        }
    }

    /// `nu_fission` \[b\] at `e` as OpenMC computes it: the product
    /// `nu(E_i) sigma_f(E_i)` is what the library tabulates on the energy grid,
    /// and the lookup interpolates that product linearly in energy
    /// (`nuclide.cpp:438-445` builds it, `:760-761` interpolates it). Inside the
    /// unresolved range upstream multiplies at the exact energy instead
    /// (`:994`), which is [`Self::xs_at_energy_urr`]'s own line and is left as it
    /// was. GitHub #463 item 5.
    ///
    /// The grid here is the fission section's own: for an ACE table that is
    /// ESZ's grid from the threshold, for the ENDF route RECONR's union grid.
    /// Falls back to the exact product (`fission * nu(E)`) where there is no
    /// interval to interpolate in: no fission section, or `e` outside the grid.
    fn nu_fission_openmc(
        &self,
        recon: &ReconrResult,
        loc: Option<(&UnionGrid, Option<usize>)>,
        section: Option<usize>,
        e: f64,
        fission: f64,
    ) -> f64 {
        let exact = fission * self.nu_bar(e);
        if !(fission > 0.0) {
            return exact;
        }
        let Some(i) = section else {
            return exact;
        };
        let p = &recon.sections[i].pairs;
        let n = p.len();
        if n < 2 {
            return exact;
        }
        // `SpeedTier::Fast` (gh:#1295): the same index from the union-grid
        // position when the section is a suffix of the grid; else searched.
        let hi = match loc.and_then(|(g, j)| Some((j?, g.offset(i)?))) {
            Some((j, o)) if j > o => j - o,
            _ => p.partition_point(|&(x, _)| x <= e),
        };
        // Outside the grid OpenMC continues the end interval's line, as it
        // does for every cross section (`nuclide.cpp:719-741`; gh:#2201,
        // u233-sol-therm-001 case-5, a neutron at 5.2e-6 eV). Below a
        // threshold section `fission` is zero and has already returned.
        let hi = hi.clamp(1, n - 1);
        let ((e0, s0), (e1, s1)) = (p[hi - 1], p[hi]);
        if (e1 - e0).abs() < 1e-30 {
            return exact;
        }
        let f = (e - e0) / (e1 - e0);
        (1.0 - f) * (self.nu_bar(e0) * s0) + f * (self.nu_bar(e1) * s1)
    }

    /// The incident energy \[eV\] the fission spectrum χ should be evaluated at,
    /// given that the inducing neutron actually had energy `e_in`.
    ///
    /// Normally `e_in`. Returns the frozen reference energy when
    /// [`with_frozen_fission_spectrum`](Self::with_frozen_fission_spectrum) has
    /// been applied — the same "substitute the input, keep the algorithm" shape
    /// as [`free_gas_kt`](Self::free_gas_kt), so the ablation runs through the
    /// production sampling path rather than a parallel one.
    fn chi_incident_energy(&self, e_in: f64) -> f64 {
        self.chi_frozen_at.unwrap_or(e_in)
    }

    /// **Ablation control for V&V: freeze ν̄ at incident energy `e_ref_ev`,
    /// removing ν̄'s energy dependence while keeping its magnitude.**
    ///
    /// Deliberately the **wrong physics**; a measurement tool, not a model
    /// option.
    ///
    /// # Why *freeze*, and not *remove*
    ///
    /// ν̄ cannot be switched off — a zero ν̄ is not an ablation, it is a
    /// subcritical block of metal, and the difference between the two arms
    /// would be the entire eigenvalue rather than one mechanism's worth. What
    /// is worth pricing is the **slope**: U-235's ν̄ climbs from about 2.44 at
    /// thermal to 2.65 at 2 MeV, so how hard a fast system leans on that rise
    /// is a real question, and it is the one mechanism in this crate's fast
    /// kernel that had no way to be asked it before 2026-09-16.
    ///
    /// Pick `e_ref_ev` deliberately and say so in the study. Freezing at
    /// thermal answers "what if ν̄ never rose"; freezing at the spectrum-average
    /// incident energy answers the narrower "what does the *shape* cost, at
    /// fixed mean yield" and is the better-conditioned of the two, because it
    /// holds the magnitude roughly where the unablated case sits instead of
    /// moving both magnitude and shape at once.
    ///
    /// # What changes, and what does not
    ///
    /// Only the ν̄ lookup. Every cross section is untouched, so the collision
    /// and fission *rates* are identical and only the neutron yield per fission
    /// moves. It does not touch χ — use
    /// [`with_frozen_fission_spectrum`](Self::with_frozen_fission_spectrum) for
    /// that — and the two may be combined.
    ///
    /// **It preserves the RNG stream.** ν̄ is read, not sampled, so the two arms
    /// consume identical variates and stay in lockstep history by history,
    /// unlike [`with_target_at_rest`](Self::with_target_at_rest). A paired-seed
    /// difference is attributable per history.
    ///
    /// # A real limitation, stated because it is silent
    ///
    /// On the **LOW (`Core`) tier above the WMP `e_max`**, `nu_fission` comes
    /// from the fast MGXS group data with ν̄ already **baked into the group
    /// constant**. There is no separate ν̄ factor to freeze up there, so this
    /// hook is a partial no-op on that tier and band. It is complete on the
    /// HIGH (`Pointwise`) tier, which every case that would ask this question
    /// runs on.
    pub fn with_frozen_nubar(mut self, e_ref_ev: f64) -> Self {
        self.nu_frozen_at = Some(e_ref_ev);
        self
    }

    /// The incident energy \[eV\] ν̄ is frozen at, or `None` when ν̄ is
    /// energy-dependent as the evaluation gives it.
    ///
    /// The assertion an ablation control needs: a hook that silently failed to
    /// take effect reports "no difference", which reads as "this physics does
    /// not matter".
    pub fn frozen_nubar_energy(&self) -> Option<f64> {
        self.nu_frozen_at
    }

    /// **Ablation control for V&V: sample the fission spectrum χ as if every
    /// fission had been induced at incident energy `e_ref_ev`**, removing
    /// χ's incident-energy dependence.
    ///
    /// Deliberately the **wrong physics**; a measurement tool, not a model
    /// option.
    ///
    /// # What this prices
    ///
    /// The ENDF **MF=5** laws this crate samples — LF=1 (`ContinuousTabular`),
    /// and the LF=7/9/11 forms whose `θ(E)`/`a(E)`/`b(E)` are TAB1 functions of
    /// the incident energy — all make the birth spectrum depend on the energy
    /// of the neutron that caused the fission. Freezing that argument collapses
    /// χ(E→E') to a single χ(E') and measures what the dependence is worth. It
    /// is the natural companion to the ν̄ hook: together they cover the two
    /// halves of the fission source, `ν̄ × χ`.
    ///
    /// A no-op on a nuclide whose χ has no incident-energy dependence to begin
    /// with — [`FissionSpectrum::Watt`] with fixed parameters (the LOW-tier
    /// default) and `Tabulated` are static by construction. That is exactly why
    /// a control test must assert the *unablated* spectrum actually varies with
    /// incident energy before trusting a null result from this.
    ///
    /// # What changes, and what does not
    ///
    /// Only the incident energy handed to the χ sampler. Cross sections, ν̄ and
    /// the scattering laws are untouched, and the sampling algorithm is the
    /// production one — this substitutes an input, it does not take a different
    /// path.
    ///
    /// **It does not generally preserve the RNG stream.** The MF=5 laws are
    /// rejection- and table-sampled, so the number of variates a birth draw
    /// consumes can depend on the incident energy; the two arms may diverge
    /// after the first fission. Treat a paired-seed `Δk` as attributable over
    /// an ensemble of seeds, not history by history.
    ///
    /// Independent of [`with_frozen_nubar`](Self::with_frozen_nubar); the two
    /// ablate the two factors of the fission source and may be combined.
    pub fn with_frozen_fission_spectrum(mut self, e_ref_ev: f64) -> Self {
        self.chi_frozen_at = Some(e_ref_ev);
        self
    }

    /// The incident energy \[eV\] the fission spectrum χ is frozen at, or `None`
    /// when χ is sampled at the true incident energy as the evaluation gives
    /// it.
    pub fn frozen_fission_spectrum_energy(&self) -> Option<f64> {
        self.chi_frozen_at
    }

    /// **Ablation control for V&V: cut every multiplying channel's yield to
    /// 1**, so an MT=16 `(n,2n)` or MT=17 `(n,3n)` collision emits only the
    /// primary neutron.
    ///
    /// **Scope widened 2026-09-16** when `(n,3n)` was given a branch: the flag
    /// now gates MT=17's two extras as well as MT=16's one. It is one knob over
    /// both multiplying channels, not two, because pricing them separately has
    /// never been asked for and a second flag would need its own control.
    ///
    /// Deliberately the **wrong physics**; a measurement tool, not a model
    /// option.
    ///
    /// # What this prices, and why it needed its own hook
    ///
    /// (n,2n) is a **neutron multiplier**: above its threshold one neutron in
    /// gives two out, which on a fast system is a genuine reactivity source
    /// rather than a rearrangement. Until 2026-09-16 it could be ablated only
    /// lumped together with the discrete levels and the continuum, via
    /// [`without_inelastic`](Self::without_inelastic) — so its own worth could
    /// not be separated from theirs.
    ///
    /// Note what was *already* covered and what was not. The MT=16 **emission
    /// law** has two hooks
    /// ([`without_evaluated_continuum`](Self::without_evaluated_continuum) for
    /// its energy, [`with_isotropic_continuum_scattering`](Self::with_isotropic_continuum_scattering)
    /// for its angle); the **yield of 2** had none. This is that gap.
    ///
    /// # What changes, and what does not
    ///
    /// Only whether the second neutron is *emitted*. The MT=16 cross section is
    /// untouched, so the collision rate is identical; the primary still
    /// down-scatters through the same law; and the second neutron **is still
    /// drawn** — it is drawn and then discarded.
    ///
    /// **Drawing and discarding is deliberate, and it is what makes this hook
    /// better-conditioned than the free-gas one.** Skipping the draw would save
    /// a few variates and desynchronise the two arms' RNG streams at the first
    /// (n,2n) collision. Drawing it keeps them in **exact lockstep history by
    /// history**, so a paired-seed `Δk` is attributable per history rather than
    /// only over an ensemble — the same property
    /// [`with_isotropic_elastic_scattering`](Self::with_isotropic_elastic_scattering)
    /// has, and for the same reason.
    ///
    /// # What it is expected to be worth, stated before measuring
    ///
    /// **Down, and small on a fission-spectrum system — of order tens of pcm on
    /// Godiva.** (n,2n) is a threshold reaction: U-238's MT=16 opens near
    /// 6 MeV and U-235's near 5.3 MeV, and a fission spectrum puts only a
    /// percent or so of its flux above that. Removing a neutron source can only
    /// lower `k`, so a *positive* reading, or one of `op-tm9f` size (≈200 pcm),
    /// means the wiring should be suspected before the physics.
    ///
    /// A no-op on the LOW (`Core`) tier, which lumps (n,2n) into the group
    /// total and never reports an `n2n` channel to branch on.
    ///
    /// Independent of every other hook here and may be combined with them.
    pub fn with_unit_n2n_multiplicity(mut self) -> Self {
        self.n2n_yield_one = true;
        self
    }

    /// Whether an (n,2n) collision on this nuclide emits its second neutron —
    /// `true` for the evaluated yield of 2, `false` when
    /// [`with_unit_n2n_multiplicity`](Self::with_unit_n2n_multiplicity) has
    /// ablated it.
    ///
    /// Every transport driver consults this at the point of *emission*, after
    /// the secondary has already been sampled, so the two arms consume
    /// identical RNG streams. A driver that instead skipped the draw would be
    /// measuring the desynchronisation as well as the physics.
    pub fn emits_n2n_secondary(&self) -> bool {
        !self.n2n_yield_one
    }

    /// Attach **unresolved-resonance probability tables** to this nuclide,
    /// generated by PURR from `tape` at `temperature_k` \[K\].
    ///
    /// # What this adds, physically
    ///
    /// In the unresolved resonance region the individual resonances are not
    /// resolved experimentally, so an evaluation gives only *average*
    /// parameters. A code that uses the smooth average cross section there
    /// misses **self-shielding**: the real cross section fluctuates, and
    /// neutrons preferentially stream through the dips. Probability tables
    /// restore that statistically — on entering the URR the transport kernel
    /// draws one uniform and picks a band of the cross-section distribution.
    ///
    /// Without this, the URR is treated as infinitely dilute, which is what
    /// this crate did unconditionally before 2026-09-16 and what
    /// `docs/neutronics-physics-coverage.md` recorded as known-absent physics.
    ///
    /// # Cost — this is not free (~~which is why it is opt-in~~ **CORRECTED 2026-11-19** (gh:#693): the ENDF route applies it by default; correctness outranks runtime)
    ///
    /// PURR is a Monte Carlo calculation over resonance ladders. At the
    /// verified NJOY production settings (`nbin = 20`, `nladr = 64`,
    /// `nsamp = 10000`) U-238's 83 energy points take **~45 s on one core**.
    /// Lower `nladr` for a cheaper, noisier table and say so when you do.
    ///
    /// # Returns
    ///
    /// `Ok(self)` unchanged when the evaluation has **no unresolved range** —
    /// most nuclides — so this can be called unconditionally over a material's
    /// nuclide list.
    ///
    /// # Errors
    ///
    /// [`NjoyError`] if MF=2/MT=151 is present but unparsable, or if PURR
    /// rejects the evaluation's parameters.
    ///
    /// # Verification
    ///
    /// The generator is verified against NJOY2016 on this exact path —
    /// `njoy-outram-park-fork/tests/purr_u238_ptables_vs_njoy.rs` reproduces
    /// NJOY's converged Bondarenko moments to **4.2e-7 (elastic)** and
    /// **3.0e-7 (capture)**, the reference file's own 7-significant-figure
    /// write precision. ~~The per-bin tables are statistically equivalent rather
    /// than bit-identical, because PURR's RNG stream is not reproduced
    /// draw-for-draw; that file states the consequence in full.~~
    /// **CORRECTED 2026-11-24 (gh:#647)** — superseded since 2026-09-26:
    /// `rann` and its seed are ported, so the bands are NJOY's own samples.
    /// `UrrProbabilityTables::from_endf` (the call below) at 20/64/10 000 gives
    /// NJOY2016's bands in every word on U-234, U-235 and U-238
    /// (`njoy-outram-park-fork/tests/unr_block_write_vs_njoy2016.rs`,
    /// `purr_generates_njoys_bands_word_for_word`), and the U-238 deck's
    /// MT=152/153 are NJOY2016's word for word
    /// (`purr_u238_ptables_vs_njoy.rs`, corrected there 2026-11-14).
    pub fn with_urr_probability_tables(
        mut self,
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temperature_k: f64,
        nbin: usize,
        nladr: usize,
        nsamp: usize,
    ) -> Result<Self, NjoyError> {
        self.urr = UrrProbabilityTables::from_endf(tape, mat, temperature_k, nbin, nladr, nsamp)?;
        Ok(self)
    }

    /// Whether this nuclide carries unresolved-resonance probability tables.
    ///
    /// The assertion an ablation control needs on the unablated arm: a control
    /// that switches off tables which were never built reports "no difference",
    /// and that reads as "URR self-shielding does not matter".
    pub fn has_urr_probability_tables(&self) -> bool {
        self.urr.is_some()
    }

    /// The unresolved range these tables cover, as `(e_low, e_high)` \[eV\], or
    /// `None` when the nuclide has no tables.
    pub fn urr_range_ev(&self) -> Option<(f64, f64)> {
        self.urr.as_ref().map(|t| (t.e_low, t.e_high))
    }

    /// **Ablation control for V&V: discard the unresolved-resonance
    /// probability tables**, returning the nuclide to the infinitely-dilute
    /// treatment of the URR.
    ///
    /// Deliberately the **wrong physics** where tables exist; a measurement
    /// tool, not a model option. It is the arm that prices URR self-shielding.
    ///
    /// Only the tables go. Every cross section, angular law and emission law is
    /// untouched, so the two arms of a paired study differ in exactly one
    /// mechanism.
    ///
    /// # What it is expected to be worth, stated before measuring
    ///
    /// **Small on Godiva, larger on a thermal or epithermal lattice.** A bare
    /// fast metal sphere puts little flux in U-238's 20-149 keV unresolved
    /// range. The same mechanism was priced from the *other* side — by ablating
    /// probability tables in OpenMC on the same case — at **+43 ± 38 pcm**,
    /// consistent with zero. A result far outside that on Godiva means the
    /// wiring, not the physics.
    pub fn without_urr_probability_tables(mut self) -> Self {
        self.urr = None;
        self
    }

    /// Sample the unresolved-resonance band at energy `e` \[eV\] with the
    /// uniform `xi` in `[0, 1)`.
    ///
    /// Returns `None` when this nuclide has no tables **or** `e` is outside the
    /// unresolved range. A transport kernel should test that before drawing, so
    /// that a run without tables consumes no random numbers and stays
    /// bit-identical to one built before this existed — see
    /// [`Self::needs_urr_draw`].
    pub fn sample_urr(&self, e: f64, xi: f64) -> Option<UrrSample> {
        self.urr.as_ref()?.sample(e, xi)
    }

    /// Whether a collision on this nuclide at energy `e` \[eV\] requires a URR
    /// band draw.
    ///
    /// **The gate that keeps the RNG stream stable.** A kernel that drew
    /// unconditionally would shift every stream in the crate whether or not any
    /// nuclide has tables, changing every existing result for no physical
    /// reason. Consulting this first means a run with no tables is bit-identical
    /// to one from before probability tables existed.
    pub fn needs_urr_draw(&self, e: f64) -> bool {
        // Inside a multipole range the tables are not read (upstream
        // `src/nuclide.cpp:826`, `&& !use_mp`), GitHub #948.
        self.urr.as_ref().is_some_and(|t| t.covers(e)) && self.multipole_at(e).is_none()
    }

    /// **Data at further temperatures.** A lookup outside the multipole range
    /// then reads the set whose temperature is nearest the lookup's, as
    /// OpenMC's `temperature_method = "nearest"` does with the temperatures it
    /// loaded for the model's cells (`src/nuclide.cpp`). `others` are the same
    /// nuclide built from its tables at other temperatures.
    #[must_use]
    pub fn with_temperature_data(mut self, others: Vec<Nuclide>) -> Self {
        self.other_temperatures = others.into_iter().map(alloc::sync::Arc::new).collect();
        self
    }

    /// The other-temperature set a lookup at (`e` \[eV\], `temp_k` \[K\])
    /// reads, or `None` for this one's own data.
    fn other_temperature(&self, e: f64, temp_k: f64) -> Option<&Nuclide> {
        if self.other_temperatures.is_empty() || self.multipole_at(e).is_some() {
            return None;
        }
        let kt = crate::physics::scatter::K_BOLTZMANN_EV_PER_K * temp_k;
        let distance = |n: &Nuclide| n.data_kt_ev.map_or(f64::INFINITY, |d| (d - kt).abs());
        let mut best: Option<&Nuclide> = None;
        for other in &self.other_temperatures {
            if distance(other) < distance(best.unwrap_or(self)) {
                best = Some(other);
            }
        }
        best
    }

    /// The total cross section \[b\] this nuclide presents to a neutron at
    /// `e` \[eV\] whose URR band variate is `xi`: the **band** total
    /// ([`Self::xs_at_energy_urr`]) inside the unresolved range, the smooth
    /// selection total outside it.
    ///
    /// OpenMC computes a nuclide's micro cross sections once per energy
    /// (`Nuclide::calculate_xs`, `src/nuclide.cpp`) and, in the unresolved
    /// range, from one band (`calculate_urr_xs`). That one band then serves
    /// the flight distance (the macroscopic total), the choice of nuclide and
    /// the reaction. GitHub #407: this crate used the infinitely-dilute total
    /// for flight and selection, and drew a band only at the collision.
    pub fn band_total(&self, e: f64, temp_k: f64, xi: f64) -> f64 {
        if let Some(data) = self.other_temperature(e, temp_k) {
            return data.band_total(e, temp_k, xi);
        }
        if self.needs_urr_draw(e) {
            self.xs_at_energy_urr(e, temp_k, xi).total
        } else {
            self.selection_total(e, temp_k)
        }
    }

    /// An **upper bound** \[b\] on every total this nuclide can present at
    /// `e` \[eV\], whatever its band: the largest band total (exact, every
    /// selectable band pair is visited through
    /// `UrrProbabilityTables::band_representatives`) or the smooth total,
    /// whichever is larger. What a delta-tracking majorant must bound now that
    /// flight uses band totals (GitHub #407).
    pub fn total_upper_bound(&self, e: f64, temp_k: f64) -> f64 {
        if let Some(data) = self.other_temperature(e, temp_k) {
            return data.total_upper_bound(e, temp_k);
        }
        let smooth = self.total_at_energy(e, temp_k);
        match &self.urr {
            Some(t) if t.covers(e) && self.multipole_at(e).is_none() => t
                .band_representatives(e)
                .into_iter()
                .map(|xi| self.xs_at_energy_urr(e, temp_k, xi).total)
                .fold(smooth, f64::max),
            _ => smooth,
        }
    }

    /// Enable the **DBRC** resonance-elastic correction below `e_max_ev` \[eV\].
    ///
    /// # What it fixes
    ///
    /// Free-gas elastic scattering samples the target velocity under the
    /// **constant cross-section** approximation — it assumes `σ_s` does not vary
    /// across the relative energies a thermal target reaches. Near a resolved
    /// resonance that is badly wrong: U-238's 6.67 eV resonance moves `σ_s` by
    /// orders of magnitude across exactly that window. DBRC adds the missing
    /// `σ_s^{0K}(E_rel)` weighting by rejection. See
    /// [`DbrcTable`](crate::physics::scatter::DbrcTable).
    ///
    /// # Choosing `e_max_ev`
    ///
    /// DBRC is a resolved-resonance correction and costs a rejection loop per
    /// collision below the limit, so the limit should sit above the resonances
    /// that matter and no higher. **1 keV is OpenMC's default** and covers
    /// U-238's large low-lying resonances; values above
    /// [`DBRC_GRID_MAX_EV`] are clamped, since nothing above that was retained.
    ///
    /// # Returns
    ///
    /// `self` unchanged when the nuclide has no retained 0 K elastic grid — the
    /// LOW (`Core`) tier, or an evaluation with no MT=2 below the cap — so this
    /// can be called unconditionally over a material's nuclide list.
    ///
    /// # ~~Not yet measured here~~
    ///
    /// ~~The published literature puts DBRC at order 100-200 pcm in an LWR pin
    /// cell. **This crate has not measured it**~~. **CORRECTED 2026-09-29
    /// (GitHub #407):** it has been bounded on a thermal case.
    /// `verification_and_validation/ace_route_physics/urr_dbrc_worth_2026_09_25.md`
    /// bounds URR + DBRC on the homogenised LCT-008 below 154 pcm at 2 sigma.
    /// The #407 upstream survey ran OpenMC with DBRC cut at 10.12 eV and got
    /// −14 ± 12 pcm on the lattice. Before 2026-09-29, DBRC here **never acted
    /// above 400 kT** (10.1 eV at 293.6 K), because the at-rest test ran first;
    /// its window was half OpenMC's; and it did not resample candidates above
    /// the window. All three now follow OpenMC's `sample_target_velocity`: a
    /// resonant nuclide is at rest only above `e_max_ev`. The A/B worth of that
    /// fix is recorded on #407.
    pub fn with_dbrc(mut self, e_max_ev: f64) -> Self {
        let cap = e_max_ev.min(DBRC_GRID_MAX_EV);
        self.dbrc = DbrcTable::from_pairs(&self.elastic_0k, cap);
        self
    }

    /// Select the resonance-scattering sampler: [`ResonanceScatteringMethod::Rvs`]
    /// (the default, upstream's) or [`ResonanceScatteringMethod::Dbrc`]
    /// (gh:#1311). Does nothing on a nuclide without 0 K data.
    pub fn with_resonance_scattering_method(mut self, method: crate::physics::scatter::ResonanceScatteringMethod) -> Self {
        self.dbrc = self.dbrc.map(|t| t.with_method(method));
        self
    }

    /// Set the lower energy bound \[eV\] of the resonance-scattering
    /// treatment, OpenMC's `<resonance_scattering><energy_min>`; the default is
    /// upstream's 0.01 eV (GitHub #463 item 4). Does nothing on a nuclide
    /// without 0 K data.
    pub fn with_resonance_scattering_energy_min(mut self, e_min_ev: f64) -> Self {
        self.dbrc = self.dbrc.map(|t| t.with_energy_min(e_min_ev));
        self
    }

    /// **Ablation control for V&V: remove the DBRC correction**, returning the
    /// nuclide to the constant-cross-section free-gas kernel.
    ///
    /// The arm that prices resonance-elastic scattering. Only the correction
    /// goes — every cross section, angular law and emission law is untouched.
    pub fn without_dbrc(mut self) -> Self {
        self.dbrc = None;
        self
    }

    /// Whether the DBRC correction is enabled on this nuclide.
    ///
    /// The assertion an ablation control needs on the unablated arm.
    pub fn has_dbrc(&self) -> bool {
        self.dbrc.is_some()
    }

    /// Supply 0 K elastic data from a **companion 0 K ACE table**, then attach
    /// DBRC — GitHub #307 item 3.
    ///
    /// A table broadened to its own temperature carries no 0 K elastic, so
    /// [`Self::from_ace`] leaves DBRC off for one. The data does exist, in the
    /// 0 K table for the same nuclide (`reference-data/ace` ships one for
    /// U-235), and this is how to pair them **by hand** —
    /// [`Self::from_ace_file`] does it for you when the companion is where a
    /// library puts it, and is the entry point to prefer:
    ///
    /// ```text
    /// let n = Nuclide::from_ace(&hot, "U235")?          // 293.6 K, no DBRC
    ///     .with_elastic_0k_from_ace(&cold)?;            // + 0 K elastic, DBRC on
    /// ```
    ///
    /// # Errors
    ///
    /// The companion table is **not** at 0 K, or is a different nuclide. Both
    /// are refused rather than accepted: 0 K elastic from the wrong nuclide
    /// samples the wrong target velocity, and from a broadened table samples a
    /// distribution that has already been broadened once — errors that shift
    /// `k` without announcing themselves.
    pub fn with_elastic_0k_from_ace(
        mut self,
        table: &njoy_outram_park_fork::acer::read::RawAceTable,
    ) -> Result<Self, NjoyError> {
        use njoy_outram_park_fork::acer::ce_decode::decode_ce;
        let ace = decode_ce(table)?;
        if ace.kt_ev > 1.0e-9 {
            return Err(NjoyError::EndfParse(format!(
                "the companion table is at kT = {:.6e} eV, not 0 K. DBRC needs the \
                 UNBROADENED elastic cross section; taking it from a broadened \
                 table samples a distribution that has already been broadened \
                 once, which shifts k without announcing itself.",
                ace.kt_ev
            )));
        }
        // The ZAID carries 1000*Z + A, which is the cheap identity check. A
        // mismatch here means 0 K elastic from the wrong nuclide, i.e. the wrong
        // target mass in the velocity sample.
        let want = (self.awr * 1.0086649) .round();
        let got = f64::from(ace.za % 1000);
        if (want - got).abs() > 2.0 {
            return Err(NjoyError::EndfParse(format!(
                "the companion table is ZA = {} (A ~ {got}), but this nuclide's AWR \
                 {:.4} implies A ~ {want}. 0 K elastic from the wrong nuclide \
                 samples the wrong target velocity.",
                ace.za, self.awr
            )));
        }
        self.elastic_0k = ace
            .energy
            .iter()
            .copied()
            .zip(ace.elastic.iter().copied())
            .filter(|&(e, _)| e <= DBRC_GRID_MAX_EV)
            .collect();
        Ok(self.with_dbrc(DBRC_DEFAULT_E_MAX_EV))
    }

    #[cfg(feature = "std")]
    /// Build from an ACE **file**, pairing the 0 K companion automatically when
    /// one is where a library puts it — GitHub #307 item 4.
    ///
    /// [`Self::from_ace`] takes a parsed table and, for a *broadened* one, has to
    /// leave DBRC off: an ACE table's ESZ elastic column is at the table's own
    /// temperature, and DBRC needs the unbroadened cross section. The data
    /// exists — in the 0 K table for the same nuclide — but pairing them was the
    /// caller's job, through [`Self::with_elastic_0k_from_ace`]. In practice a
    /// caller who does not know DBRC exists does not call it, which is the
    /// off-by-default failure the workspace's "correct physics is the default"
    /// rule is about, one level up: the default is correct only if the ordinary
    /// entry point reaches it.
    ///
    /// So this is the ordinary entry point. It reads `path` (Type 1, Type 2 or
    /// gzipped — [`njoy_outram_park_fork::acer::read::read`] sniffs), builds the
    /// nuclide, and if DBRC came out off for want of 0 K elastic it tries each
    /// path [`zero_kelvin_companion_candidates`] names, in order, taking the
    /// first that exists.
    ///
    /// A 0 K table needs no companion and gets none: its own ESZ column *is* the
    /// unbroadened elastic, so [`Self::from_ace`] already attached DBRC.
    ///
    /// # Errors
    ///
    /// The table cannot be read or decoded, or **a candidate companion exists and
    /// is not usable** — the wrong nuclide, or not at 0 K. That is an error and
    /// not a silent skip: a file sitting in a library's `0K/` directory under this
    /// nuclide's name, which turns out to be something else, is a setup mistake
    /// worth hearing about. A companion that is simply *absent* is not an error —
    /// the nuclide comes back with DBRC off and
    /// [`Self::dbrc_unavailable_reason`] says so.
    pub fn from_ace_file<P: AsRef<std::path::Path>>(
        path: P,
        name: &str,
    ) -> Result<Self, NjoyError> {
        let path = path.as_ref();
        let table = njoy_outram_park_fork::acer::read::read(path)?;
        let built = Self::from_ace(&table, name)?;
        if built.has_dbrc() || !built.elastic_0k.is_empty() {
            return Ok(built);
        }
        for cand in zero_kelvin_companion_candidates(path) {
            if !cand.is_file() {
                continue;
            }
            let companion = njoy_outram_park_fork::acer::read::read(&cand)?;
            return built.with_elastic_0k_from_ace(&companion).map_err(|e| {
                NjoyError::EndfParse(format!(
                    "{} looks like the 0 K companion of {} but cannot be used: {e}",
                    cand.display(),
                    path.display()
                ))
            });
        }
        Ok(built)
    }

    #[cfg(feature = "std")]
    /// What [`Self::from_ace_file`] looked for, and what it found — the
    /// diagnostic half of the pairing.
    ///
    /// One line per candidate, marked `FOUND` or `absent`, in search order. Worth
    /// printing when DBRC came out off and the reason is "no 0 K elastic": the
    /// question is then always *where should it have been*, and a list of paths
    /// answers it where a sentence cannot.
    pub fn zero_kelvin_companion_report<P: AsRef<std::path::Path>>(path: P) -> String {
        let path = path.as_ref();
        let cands = zero_kelvin_companion_candidates(path);
        if cands.is_empty() {
            return format!(
                "no 0 K companion candidates for {}: its path matches none of the \
                 layouts `zero_kelvin_companion_candidates` knows",
                path.display()
            );
        }
        let mut out = format!("0 K companion search for {}:\n", path.display());
        for c in cands {
            let mark = if c.is_file() { "FOUND " } else { "absent" };
            out.push_str(&format!("  [{mark}] {}\n", c.display()));
        }
        out
    }

    /// Why DBRC is **off**, when it is — GitHub #307 item 3.
    ///
    /// `None` means DBRC is on. `Some(reason)` says which of the two causes
    /// applies, because "no DBRC" previously looked the same whether the data
    /// was absent or the reader simply did not look — and that ambiguity is
    /// what #307 was filed about. A caller building from ACE can print this
    /// instead of guessing.
    pub fn dbrc_unavailable_reason(&self) -> Option<String> {
        if self.dbrc.is_some() {
            return None;
        }
        Some(if self.elastic_0k.is_empty() {
            "no 0 K elastic cross section is available. An ACE table's ESZ \
             elastic column is at the table's own temperature, so a broadened \
             table cannot supply it. Build through `Nuclide::from_ace_file`, \
             which finds the 0 K companion beside the table and pairs it \
             automatically (`Nuclide::zero_kelvin_companion_report` lists where \
             it looked), or pair one by hand with `with_elastic_0k_from_ace`. \
             Built from ENDF, `from_tape` supplies it from the unbroadened \
             RECONR output."
                .to_string()
        } else {
            format!(
                "0 K elastic IS available ({} points) but no DBRC table was \
                 built from it -- either `without_dbrc()` was called, or every \
                 point lies above the {:.3e} eV cap.",
                self.elastic_0k.len(),
                DBRC_GRID_MAX_EV
            )
        })
    }

    /// This nuclide's DBRC table, for the transport kernels to hand to
    /// [`free_gas_elastic_scatter_dbrc`](crate::physics::scatter::free_gas_elastic_scatter_dbrc).
    ///
    /// `None` — the default — makes that call bit-identical to the
    /// uncorrected kernel, draw count included.
    pub fn dbrc_table(&self) -> Option<&DbrcTable> {
        self.dbrc.as_ref()
    }

    /// This nuclide's microscopic cross sections at `e` \[eV\] and `temp_k`
    /// \[K\], **with unresolved-resonance self-shielding applied** from the
    /// sampled band `xi`.
    ///
    /// Identical to [`Self::xs_at_energy`] when the nuclide has no tables or
    /// `e` is outside the unresolved range — including bit-identically, since
    /// nothing is multiplied in that case.
    ///
    /// Under `LSSF = 1` (the common actinide case, and ENDF/B-VIII.0 U-238)
    /// MF=3 already carries the infinitely-dilute unresolved cross sections, so
    /// the band supplies a multiplicative **self-shielding factor**. Under
    /// `LSSF = 0` the band carries the cross sections themselves and replaces
    /// them. Getting those two the wrong way round is silent and catastrophic,
    /// which is why [`UrrSample`] names which it is rather than handing over
    /// four bare numbers.
    ///
    /// `absorption` is kept consistent with the shielded capture and fission.
    ///
    /// # The total is the sum of the partials — OpenMC's rule
    ///
    /// ~~`total` is taken from the band's own total rather than re-summed, so
    /// the partials and the total stay in the relationship the table
    /// describes.~~ **CORRECTED 2026-09-29 (GitHub #365 audit).** OpenMC's
    /// `Nuclide::calculate_urr_xs` (`src/nuclide.cpp`) sets
    /// `total = elastic + inelastic + capture + fission`, "calculated as a sum
    /// of partials instead of the table-provided value", with `inelastic` the
    /// smooth cross section of the reaction the UNR block's `ILF` names (none
    /// when `ILF = -1`), and other absorption left out. That matters here more
    /// than it looks: the collision kernel picks elastic as the **remainder**
    /// `total - (absorption + inelastic + ...)`, so a band total that does not
    /// equal its own partials silently turned the difference into elastic
    /// scattering. With the total rebuilt, the remainder is exactly the shielded
    /// elastic, as in OpenMC. Negative partials are clamped to zero, as upstream.
    pub fn xs_at_energy_urr(&self, e: f64, temp_k: f64, xi: f64) -> MicroXS {
        self.xs_and_capture_urr(e, temp_k, xi).0
    }

    /// [`Self::xs_at_energy_urr`] and, where a band was sampled, its capture
    /// value. OpenMC stores that as `micro.reaction[0]` in a depletion run;
    /// `absorption - fission` can differ from it in the last bit (gh:#2234).
    pub(crate) fn xs_and_capture_urr(&self, e: f64, temp_k: f64, xi: f64) -> (MicroXS, Option<f64>) {
        if let Some(data) = self.other_temperature(e, temp_k) {
            return data.xs_and_capture_urr(e, temp_k, xi);
        }
        let base = self.xs_at_energy(e, temp_k);
        if self.multipole_at(e).is_some() {
            return (base, None); // no URR inside a multipole range (GitHub #948)
        }
        let Some(sample) = self.sample_urr(e, xi) else {
            return (base, None);
        };
        let mut x = base;
        let (elastic, fission, capture) = match sample {
            UrrSample::SelfShieldingFactors([_ft, fe, ff, fc]) => (
                base.elastic * fe,
                base.fission * ff,
                (base.absorption - base.fission).max(0.0) * fc,
            ),
            UrrSample::CrossSections([_st, se, sf, sc]) => (se, sf, sc),
        };
        let (elastic, fission, capture) = (elastic.max(0.0), fission.max(0.0), capture.max(0.0));
        // ILF: -1 no competition; an MT in 51..=91 one competing level; 4 the
        // lump (here, the sum of the levels, which is what MT=4 is).
        let ilf = self.urr.as_ref().map_or(-1, |t| t.inelastic_competition);
        let inelastic = match ilf {
            -1 => 0.0,
            51..=91 => self.urr_competition_xs(ilf, e).unwrap_or(0.0),
            _ => self.urr_competition_xs(4, e).unwrap_or(base.inelastic),
        };
        x.elastic = elastic;
        x.fission = fission;
        x.absorption = capture + fission;
        x.inelastic = inelastic;
        x.total = elastic + inelastic + capture + fission;
        x.nu_fission = fission * self.nu_bar(e);
        (x, Some(capture))
    }

    /// **HIGH fidelity.** Build a nuclide from a raw ENDF tape downloaded from a
    /// pinned upstream, reconstructed and Doppler-broadened on device.
    ///
    /// The full HIGH-tier path ([`docs/data-acquisition.md`]):
    /// 1. **Download** the ENDF neutron tape for `name` from `library`'s hardcoded
    ///    URL (IAEA NDS), cached after the first call. The nuclide's ENDF MAT is
    ///    looked up from the built-in CORE table.
    /// 2. **RECONR** — reconstruct 0 K pointwise σ(E) from the resonance
    ///    parameters to fractional `tolerance` (NJOY default `1.0e-3`).
    /// 3. **BROADR** — Doppler-broaden every reaction to `temp_k` (free-gas
    ///    SIGMA1 kernel), so the stored data already sits at the material
    ///    temperature.
    /// 4. **ν̄(E)** — parse the real energy-dependent ν̄ from MF=1/MT=452 on the
    ///    same tape (not the constant stopgap), matching the fast spectrum where
    ///    ν̄ rises with energy.
    ///
    /// Continuous-energy throughout: unlike the LOW tier there is no `e_max` seam
    /// and no infinite-dilution group averaging, so resonance self-shielding falls
    /// out of sampling σ at each neutron's actual energy.
    ///
    /// Needs the network and the **`net-fetch`** feature.
    ///
    /// # Errors
    /// [`NjoyError`] if `name` is not in the built-in MAT table, the download or
    /// unzip fails, or the evaluation uses a resonance format RECONR does not yet
    /// reconstruct. Reich-Moore (LRF=3) — the format ENDF/B-VIII.0 uses for
    /// U-235 and U-238 — reconstructs and reproduces the Godiva benchmark (see
    /// `examples/endf_to_keff.rs`). The general R-matrix-limited format (LRF=7,
    /// used by some Pu evaluations) goes through the `samm` port, which is wired
    /// but not yet verified against a real evaluation
    /// (`njoy-outram-park-fork/src/reconr/mod.rs`).
    #[cfg(feature = "net-fetch")]
    pub fn from_endf(
        library: njoy_outram_park_fork::acquire::EndfLibrary,
        name: &str,
        temp_k: f64,
        tolerance: f64,
    ) -> Result<Self, NjoyError> {
        use njoy_outram_park_fork::acquire::{parse_nuclide, well_known_mat, EndfCache};
        use njoy_outram_park_fork::broadr::doppler_broaden;
        use njoy_outram_park_fork::reconr::{reconr, ReconrConfig};

        let (z, a, sym) = parse_nuclide(name)?;
        let mat = well_known_mat(z, a).ok_or_else(|| {
            NjoyError::Download(format!(
                "MAT for {name} not in the built-in CORE table; only the shipped \
                 nuclides can be fetched by name"
            ))
        })?;

        // 1. Download (cached) + parse the raw ENDF tape.
        let cache = EndfCache::new()?;
        let tape = cache.download_tape(library, mat, z, a, sym)?;

        Self::from_tape(&tape, mat, name, temp_k, tolerance)
    }

    #[cfg(feature = "std")]
    /// Build a nuclide from an ENDF file **on disk** — the ordinary case.
    ///
    /// Supply the evaluation yourself, point at it, get a transport-ready
    /// nuclide. No network, no feature gate, no MAT table lookup: the material
    /// number is read from the tape.
    ///
    /// ```no_run
    /// use outram_mc_libs::material::nuclide::Nuclide;
    /// use std::path::Path;
    /// use uom::si::{f64::ThermodynamicTemperature, thermodynamic_temperature::kelvin};
    ///
    /// let u235 = Nuclide::from_endf_file(
    ///     Path::new("reference-data/endf/n-092_U_235-ENDF8.0.endf"),
    ///     "U235",
    ///     ThermodynamicTemperature::new::<kelvin>(293.6),
    ///     1e-3, // RECONR tolerance (fractional)
    /// )?;
    /// # Ok::<(), outram_mc_libs::NjoyError>(())
    /// ```
    ///
    /// `temperature` is a `uom` temperature and `tolerance` RECONR's
    /// fractional tolerance, so the two can no longer be swapped by accident
    /// (GitHub #672 / #934; until 2026-10-17 both were bare `f64`).
    ///
    /// **The name is checked against the tape** (GitHub #934): a name that
    /// reads as a nuclide (`"U235"`, `"H1"`, `"C0"` for an elemental tape)
    /// must have the Z and A of the tape's MF=1/MT=451 ZA, so a U-238 tape
    /// labelled `"U235"` is refused ([`check_name_against_za`]). A name that
    /// does not read as one (`"Cnat"`, `"fuel-U"`) is a free label and is not
    /// checked.
    ///
    /// # Errors
    ///
    /// [`NjoyError`] if the file cannot be read or parsed, if it holds no
    /// material, if `name` names another nuclide, or for any reason
    /// [`Self::from_tape`] reports.
    pub fn from_endf_file(
        path: &std::path::Path,
        name: &str,
        temperature: uom::si::f64::ThermodynamicTemperature,
        tolerance: f64,
    ) -> Result<Self, NjoyError> {
        use uom::si::thermodynamic_temperature::kelvin;
        let tape = njoy_outram_park_fork::endf::tape::Tape::read_file(path)?;
        // The tape knows its own MAT; making the caller supply one they would
        // have to look up is the kind of avoidable step that turns a two-line
        // task into a search through the source.
        let mat = tape.materials().first().copied().ok_or_else(|| {
            NjoyError::Download(format!("{} contains no ENDF material", path.display()))
        })?;
        check_name_against_tape(&tape, mat, name)?;
        Self::from_tape(&tape, mat, name, temperature.get::<kelvin>(), tolerance)
    }

    /// Build a nuclide from a **continuous-energy ACE table**.
    ///
    /// The third construction path, beside [`Self::from_core`] (the embedded
    /// WMP blob) and [`Self::from_tape`] (an ENDF evaluation through RECONR and
    /// BROADR). It exists so this workspace can transport on the *same library*
    /// another code uses — the NJOY2016 tables in `reference-data/ace` — which
    /// turns a cross-code comparison from "two codes, two data pipelines" into
    /// "two codes, one library", removing the largest confound in the existing
    /// studies (GitHub #270).
    ///
    /// Takes the **raw** table rather than the decoded cross sections, because
    /// the secondary-distribution blocks (AND, DLW, NU) are read from the same
    /// `XSS` and a caller should not have to thread two objects through.
    ///
    /// | field | ACE block |
    /// |---|---|
    /// | cross sections | ESZ (elastic) + MTR/LQR/LSIG/SIG |
    /// | `nu` | NU — **total**, verified exactly equal to ENDF MF=1/452 |
    /// | `chi` | DLW LAW=4 on the fission MT |
    /// | elastic angular | AND, centre-of-mass |
    /// | inelastic angular | AND for the discrete levels (MT=51..90) and for analytic-law continua (7/9/11 on MT=16/17/91), frame from the sign of TYR. ~~AND per reaction~~ **CORRECTED 2026-09-29**: a single-law LAW=4 continuum does not read AND (see `to_chi_and_angular`) — recorded as a gap on GitHub #365 |
    /// | continuum laws | DLW LAW=44 (Kalbach) / LAW=61 (tabulated cosine) / LAW=66 (`n`-body phase space) |
    /// | uncorrelated laws | DLW LAW=7/9/11 (Maxwell / evaporation / Watt) with AND's cosine — and an `LNW` chain of them as a mixture |
    /// | `LNW` chain of correlated / phase-space laws | one `ContinuumBranch` per link (44/61/66, and a LAW=4 link with an isotropic cosine), selected by the link's applicability `p_k(E)` — GitHub #365, F-19's MT=16; see `ace_lnw_mixture` for the narrower refusals that remain |
    /// | `urr` | UNR probability tables, **on by default** |
    /// | `delayed` | DNU + BDD |
    /// | `elastic_0k`, `dbrc` | ESZ elastic of a 0 K table, or its 0 K companion |
    ///
    /// # What is NOT in this path — stated, not defaulted
    ///
    /// Each of these is `None`/empty **because the block is not decoded**, not
    /// because the evaluation says there is none. A missing term must not
    /// masquerade as a measured zero:
    ///
    /// - ~~**Delayed neutrons** (`DNU`/`BDD`/`DNEDL`/`DNED`): `delayed` is
    ///   `None`, so a kinetics consumer sees "this table does not say" rather
    ///   than a zero delayed fraction.~~ **CORRECTED 2026-09-29** — `DNU` and
    ///   `BDD` are decoded (`acer::delayed::decode_delayed`) and attached as
    ///   `delayed` below, and since the #365 audit so are the delayed spectra
    ///   (`DNEDL`/`DNED`), which [`Self::sample_fission_energy`] applies.
    /// - ~~**Unresolved-resonance probability tables** (`UNR`): `urr` is
    ///   `None`. On a nuclide whose evaluation HAS an unresolved range this is
    ///   a real physics omission that will shift `k` — the ACE analogue of the
    ///   defaulted-off URR this crate's `CLAUDE.md` records as a defect.~~
    ///   **CORRECTED 2026-09-25 (GitHub #307) — the UNR block is now decoded**
    ///   by [`njoy_outram_park_fork::purr::UrrProbabilityTables::from_ace`] and
    ///   attaches **by default**, matching the ENDF route. `urr` is `None` here
    ///   only when `JXS(23) == 0`, i.e. the evaluation genuinely has no
    ///   unresolved range — the ordinary case for a light nuclide. The old text
    ///   was right about the consequence, which is why it was fixed rather than
    ///   re-worded.
    /// - **DBRC** needs the 0 K elastic cross section. ~~which a table broadened
    ///   to 293.6 K does not carry, so `elastic_0k` is empty.~~
    ///   **CORRECTED 2026-09-25 (GitHub #307 item 3)** — a **0 K table** does
    ///   carry it, in its own ESZ elastic column, and DBRC now attaches **by
    ///   default** from one. It is still absent for a table broadened to
    ///   293.6 K, because the 0 K data is genuinely not in such a file; pair it
    ///   with its 0 K companion — [`Self::from_ace_file`] finds it, or
    ///   [`Self::with_elastic_0k_from_ace`] takes one — and ask
    ///   [`Self::dbrc_unavailable_reason`] rather than inferring why DBRC is
    ///   off. The old text was right about the broadened case and wrong to
    ///   state it unconditionally.
    /// - **S(α,β)** lives in a separate thermal `.t` table, not this one. Since
    ///   2026-09-25 one can be read —
    ///   [`ThermalScattering::from_ace`](crate::material::thermal::ThermalScattering::from_ace)
    ///   — and attached with [`Self::with_thermal_scattering`].
    /// - **Photon production** (`MTRP`/`LSIGP`/`SIGP`/`LANDP`/`ANDP`/`LDLWP`/
    ///   `DLWP`) is **out of scope for this type, by design** — the one entry in
    ///   this list that is a scope decision rather than an omission, so it is
    ///   marked as such instead of reading like unfinished work. This crate
    ///   transports **neutrons only** (see
    ///   [`crate::tally::filter`]), so a `Nuclide` has nowhere to put a photon
    ///   yield, a photon spectrum or a photon cosine law, and carrying them
    ///   would be data no kernel reads.
    ///
    ///   The blocks are **not unread**, which is the part worth knowing:
    ///   [`njoy_outram_park_fork::acer::photon_read::decode_photon_production`]
    ///   decodes all seven of them, verified against OpenMC's own reader on
    ///   U-235's 583 subsections. Whoever adds photon transport starts from a
    ///   decoder, not from a format. The ACE DLW `LAW=2` variant exists for the
    ///   same reason: the photon block's energy laws are read by the same code
    ///   as the neutron block's.
    ///
    /// # Errors
    ///
    /// A table that is not continuous-energy neutron data, or whose DLW carries
    /// a law outside the set upstream reads (`{2, 3, 33, 4, 7, 9, 11, 44, 61,
    /// 66}` since GitHub #307 item 3; `5` and `67` are refused for the reasons
    /// `acer::ce_laws` records). Refusing is deliberate: a law silently skipped
    /// is a reaction whose secondaries are wrong.
    pub fn from_ace(
        table: &njoy_outram_park_fork::acer::read::RawAceTable,
        name: &str,
    ) -> Result<Self, NjoyError> {
        use njoy_outram_park_fork::acer::ce_decode::decode_ce;
        use njoy_outram_park_fork::acer::ce_laws::{
            ace_phase_space_chi, decode_angular, decode_energy_law, decode_nu,
            n_neutron_reactions, to_chi_and_angular, AceEnergyLaw,
        };

        let ace = decode_ce(table)?;

        // ── Cross sections, by OpenMC's rules (shared with `from_hdf5`) ──
        let (recon, mut inel) = ace_cross_sections(&ace);
        // The level law's own two words (LAW=3), which OpenMC evaluates as
        // `mass_ratio * (E - threshold)`, not from `awr` and Q (gh:#2150).
        for level in inel.iter_mut().filter(|l| !l.continuum) {
            let mt = level.mt.number();
            if let Some(i) = ace.reactions.iter().position(|r| r.mt == mt) {
                match decode_energy_law(table, i) {
                    Ok(AceEnergyLaw::TwoBodyLevel { ldat1, ldat2 }) => {
                        level.level_params = Some((ldat1, ldat2));
                    }
                    Ok(_) => {}
                    Err(e) => return Err(e),
                }
            }
        }

        // ── Angular: LAND index 0 is elastic, 1..=NR the neutron-producing
        // reactions in MTR order. Elastic is centre-of-mass by ACE convention;
        // for the rest the frame is the SIGN of TYR.
        let top_mev = ace.energy.last().copied().unwrap_or(2.0e7) / 1.0e6;
        let elastic_angular = openmc_ace_angle(table, 0, 2, top_mev)?.unwrap_or_default();
        let n_rx = n_neutron_reactions(table);
        let mut inelastic_angular: Vec<(u32, ElasticAngular)> = Vec::new();
        let mut chi = FissionSpectrum::default();
        let mut prompt_fission_correlated = None;
        let mut mt91 = None;
        let mut mt16 = None;
        let mut mt17 = None;
        let mut mt5 = None;
        // The MF=4 + MF=5 form of the same three reactions. An ACE table can
        // carry it too: NJOY writes an analytic DLW law (7/9/11) wherever the
        // evaluation had MF=5 LF=7/9/11 and put the cosine in MF=4 — C-12 and
        // Na-23 both do (GitHub #307 item 3).
        let mut uncorr91: Option<UncorrelatedEmission> = None;
        let mut uncorr16: Option<UncorrelatedEmission> = None;
        let mut uncorr17: Option<UncorrelatedEmission> = None;
        // Each partial fission's own law, `(mt, law)`, for the chi mixture.
        let mut partial_chi: Vec<(i32, FissionSpectrum)> = Vec::new();
        // Other neutron-emitting reactions, `(mt, q, yield, law)`.
        let mut other_raw: Vec<(i32, f64, OtherYield, OtherLaw)> = Vec::new();

        for i in 0..n_rx {
            let Some(rx) = ace.reactions.get(i) else {
                break;
            };
            let lct = if rx.ty < 0 { 2 } else { 1 };
            if (51..=90).contains(&rx.mt) {
                // Isotropic tables are kept: OpenMC samples them, and the
                // draws they spend are part of the stream (gh:#2150).
                if let Some(ang) = openmc_ace_angle(table, i + 1, lct, top_mev)? {
                    inelastic_angular.push((rx.mt as u32, ang));
                }
            }
            let decoded = decode_energy_law(table, i)?;
            let is_fission = rx.mt == 18 || [19, 20, 21, 38].contains(&rx.mt);
            // The other neutron-emitting reactions (GitHub #365 audit): their
            // law, Q and multiplicity, resolved to a section after `recon`.
            if rx.ty != 0
                && is_other_neutron_mt(rx.mt, &|m| ace.reactions.iter().any(|r| r.mt == m))
            {
                let ctx = AceLawContext {
                    awr: ace.awr,
                    q: rx.q_value,
                    e_lo: ace.energy.get(rx.threshold_index).copied().unwrap_or(1.0e-5).max(1.0e-5),
                    e_hi: ace.energy.last().copied().unwrap_or(2.0e7),
                };
                let law = ace_other_law(&decoded, table, i, rx.ty, &ctx)?;
                let n = rx.ty.unsigned_abs();
                let yield_ = if n > 100 {
                    match njoy_outram_park_fork::acer::ce_laws::decode_reaction_yield(table, rx.ty)?
                    {
                        Some(t) => OtherYield::Tabulated {
                            pairs: t.pairs,
                            interp: t.interp,
                        },
                        None => OtherYield::Fixed(1),
                    }
                } else {
                    OtherYield::Fixed(n)
                };
                other_raw.push((rx.mt, rx.q_value, yield_, law));
            }
            let mut place = |emission: ContinuumEmission| match rx.mt {
                91 => mt91 = Some(emission),
                16 => mt16 = Some(emission),
                17 => mt17 = Some(emission),
                5 => mt5 = Some(emission),
                _ => {}
            };
            match decoded {
                // LAW=3 is analytic two-body scattering (the outgoing energy
                // follows from Q and the mass ratio, the cosine from the AND
                // block, and `build_inelastic_levels` above already has both);
                // LAW=2 is a discrete photon line, which this crate does not
                // transport. Neither carries a neutron spectrum to place.
                AceEnergyLaw::TwoBodyLevel { .. } | AceEnergyLaw::DiscretePhoton { .. } => {}
                // **LAW=4 on MT=91/16/17 is uncorrelated** -- GitHub #365 audit.
                // Its cosine is the AND block's (`openmc/data/reaction.py:1131-
                // 1135` applies AND to every uncorrelated law), and this arm used
                // to store it as a correlated law with `EvaluatedIsotropic`,
                // dropping an anisotropic AND without a word. It now falls
                // through to the `ref other` arm below, which places it as the
                // MF=4 + MF=5 pair (`UncorrelatedEmission`) with AND's cosine --
                // the representation the ENDF route builds from the same
                // evaluation. No held table has a LAW=4 continuum (their 91/16/17
                // are 44/61), so none of them changes.
                AceEnergyLaw::Tabulated {
                    law,
                    ref rows,
                    ref incident_interp,
                } if law != 4 || is_fission || ![91, 16, 17].contains(&rx.mt) => {
                    if law == 4 && rx.mt == 5 {
                        // MT=5 has no uncorrelated slot: refuse an anisotropic AND
                        // rather than drop it.
                        let lct = if rx.ty < 0 { 2 } else { 1 };
                        if decode_angular(table, i + 1, lct)?.is_some_and(|a| !a.is_all_isotropic()) {
                            return Err(NjoyError::NotPorted(
                                "ACE MT=5 LAW=4 with an anisotropic AND cosine: MT=5 has \
                                 no uncorrelated emission slot to carry it",
                            ));
                        }
                    }
                    let (chi_tab, angular) = to_chi_and_angular(rows, law, incident_interp);
                    if rx.mt == 18 && matches!(law, 44 | 61) {
                        prompt_fission_correlated =
                            Some(correlated_fission(&chi_tab, &angular));
                    }
                    if is_fission {
                        // ~~The first fission law encountered defines chi. With
                        // partial fission the partials share a spectrum in every
                        // evaluation read here; taking the first is upstream's
                        // behaviour too.~~ **CORRECTED 2026-09-29 (GitHub
                        // #366).** Upstream does not take the first: OpenMC
                        // samples each partial fission with its own DLW law, in
                        // proportion to its cross section, and the partials do
                        // NOT share a spectrum (U-234's MT=19/20/21/38 are four
                        // different Kalbach/tabulated laws). See
                        // `take_fission_law` and the mixture built after the loop.
                        take_fission_law(
                            &mut chi,
                            &mut partial_chi,
                            rx.mt,
                            FissionSpectrum::ContinuousTabular(chi_tab),
                        );
                    } else {
                        place(ContinuumEmission {
                            branches: vec![ContinuumBranch {
                                spectrum: chi_tab,
                                yield_pairs: Vec::new(),
                                yield_interp: Vec::new(),
                                // A chain of length one: the law always applies.
                                applicability: None,
                                angular,
                            }],
                            cm_frame: rx.ty < 0,
                        });
                    }
                }
                // LAW=66: `n`-body phase space. The shape is rebuilt from NPSX
                // and scaled by `E'_max(E)`, which needs this reaction's own Q
                // and the target mass — hence the conversion here rather than in
                // the decoder. Emission is isotropic in the centre of mass by
                // construction, which `EvaluatedIsotropic` states as a property
                // of the law rather than as a missing angular table.
                AceEnergyLaw::PhaseSpace { npsx, apsx } => {
                    let e_lo = ace
                        .energy
                        .get(rx.threshold_index)
                        .copied()
                        .unwrap_or(1.0e-5)
                        .max(1.0e-5);
                    let e_hi = ace.energy.last().copied().unwrap_or(2.0e7);
                    if let Some(spectrum) =
                        ace_phase_space_chi(npsx, apsx, ace.awr, rx.q_value, e_lo, e_hi)
                    {
                        place(ContinuumEmission {
                            branches: vec![ContinuumBranch {
                                spectrum,
                                yield_pairs: Vec::new(),
                                yield_interp: Vec::new(),
                                applicability: None,
                                angular: ContinuumAngular::NBodyPhaseSpace { n_bodies: npsx, mass_ratio: apsx, awr: ace.awr, q_value: rx.q_value },
                            }],
                            cm_frame: rx.ty < 0,
                        });
                    }
                }
                // LAW=7/9/11, and an LNW chain of them: the same MF=5 laws the
                // ENDF route reads, so they go into the same uncorrelated slot
                // and sample through the same exact samplers. The cosine is the
                // AND block's, drawn independently — which is what the
                // representation says and what ACER wrote.
                ref other => {
                    let Some(spectrum) = other.as_fission_spectrum() else {
                        // ~~A chain mixing in a correlated law (44/61) or a phase
                        // space; flattening it here would drop the correlation.
                        // No held table does this -- U-234/235/238's chains are
                        // length 1 and Na-23's MT=91 is two evaporations -- so
                        // this refuses rather than approximating.~~
                        // **CORRECTED 2026-09-29 (GitHub #365).** F-19
                        // (ENDF/B-VIII.0) does: its MT=16 is an `LNW` chain of
                        // two law-61 distributions, and the refusal refused the
                        // whole nuclide on both ACE libraries. A chain that is
                        // not all MF=5-style laws is now carried as what it is --
                        // a mixture of correlated / phase-space laws, one
                        // `ContinuumBranch` per link, each selected by its
                        // applicability `p_k(E)` -- by `ace_lnw_mixture` below.
                        let AceEnergyLaw::Mixture(parts) = other else {
                            // Every single law is matched by an arm above, so
                            // only a chain reaches here.
                            return Err(NjoyError::NotPorted(
                                "ACE DLW law with no transport representation",
                            ));
                        };
                        let ctx = AceLawContext {
                            awr: ace.awr,
                            q: rx.q_value,
                            e_lo: ace
                                .energy
                                .get(rx.threshold_index)
                                .copied()
                                .unwrap_or(1.0e-5)
                                .max(1.0e-5),
                            e_hi: ace.energy.last().copied().unwrap_or(2.0e7),
                        };
                        if is_fission {
                            take_fission_law(
                                &mut chi,
                                &mut partial_chi,
                                rx.mt,
                                ace_lnw_fission_mixture(parts)?,
                            );
                        } else {
                            place(ContinuumEmission {
                                branches: ace_lnw_mixture(parts, table, i, &ctx)?,
                                // ACE carries ONE frame per reaction, the sign of
                                // TY, and applies it to every law of the chain --
                                // OpenMC's `scatter_in_cm` is per reaction too.
                                cm_frame: rx.ty < 0,
                            });
                        }
                        continue;
                    };
                    if is_fission {
                        take_fission_law(&mut chi, &mut partial_chi, rx.mt, spectrum);
                    } else if [91, 16, 17].contains(&rx.mt) {
                        // The frame: ACE makes TY negative for a centre-of-mass
                        // distribution. ~~`UncorrelatedEmission` refuses CM on the
                        // ENDF route (no held section is CM and the transform
                        // would be untested), and the ACE route matches it --
                        // measured 2026-09-25, C-12 MT=28/91 and Na-23 MT=16/91
                        // are all TY > 0.~~ **CORRECTED 2026-09-29 (GitHub #365
                        // audit).** A TY < 0 law used to be dropped here with no
                        // else branch, silently handing the reaction to the
                        // Weisskopf stand-in. It is now kept with `lct = 2`, and
                        // `Nuclide::sample_inelastic_emission` applies the CM->lab
                        // transform OpenMC applies for `scatter_in_cm`
                        // (`src/physics.cpp`, `inelastic_scatter`), verified in
                        // `tests/uncorrelated_cm_emission.rs`. The held tables are
                        // still all TY > 0; this removes a silent failure, it does
                        // not change any of them.
                        {
                            let lct = if rx.ty < 0 { 2 } else { 1 };
                            // Multiplicity from the MT, as the ENDF route does
                            // (`acefc.f90:5857-5866` is where ACER sets TY the
                            // same way); TY agrees on every held table.
                            let yield_n = match rx.mt {
                                16 => 2,
                                17 => 3,
                                _ => 1,
                            };
                            let angular = openmc_ace_angle(table, i + 1, lct, top_mev)?.unwrap_or_default();
                            let emission = UncorrelatedEmission {
                                energy: spectrum,
                                angular,
                                lct,
                                yield_n,
                            };
                            match rx.mt {
                                91 => uncorr91 = Some(emission),
                                16 => uncorr16 = Some(emission),
                                17 => uncorr17 = Some(emission),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }

        // **Energy-dependent multiplicity (|TY| > 100)** -- GitHub #365 audit.
        // Every held table with MT=5 writes TY = -101: the (n,anything) average
        // multiplicity y(E) lives in a TAB1 in DLW, and before this was read
        // `mt5_yield` returned 1 on the ACE route while the ENDF route used the
        // MF=6 yield. It is carried in the branches' `yield_pairs`, which is the
        // ENDF route's representation: a single-law branch then reports y(E),
        // and an applicability mixture reports sum_k p_k y(E) = y(E).
        if let Some(law) = mt5.as_mut() {
            if let Some(rx) = ace.reactions.iter().find(|r| r.mt == 5) {
                if let Some(tab) =
                    njoy_outram_park_fork::acer::ce_laws::decode_reaction_yield(table, rx.ty)?
                {
                    // The regions travel with the pairs and `yield_at` honours
                    // them (~~a non-lin-lin region was refused~~ until
                    // 2026-09-29, GitHub #365 audit).
                    for b in &mut law.branches {
                        b.yield_pairs = tab.pairs.clone();
                        b.yield_interp = tab.interp.clone();
                    }
                }
            }
        }

        // Partial fission present: chi is the cross-section-weighted mixture of
        // the partials' own laws -- the distribution OpenMC samples by picking
        // a partial in proportion to sigma_k(E) and then drawing from its law
        // (`ReactionProduct` per partial, `openmc/data/reaction.py:1073-1079`
        // gives each partial the table's one NU block).
        if !partial_chi.is_empty() {
            chi = partial_fission_chi(&ace, partial_chi);
        }

        let other_channels: Vec<OtherChannel> = other_raw
            .into_iter()
            .filter_map(|(mt, q, yield_, law)| {
                recon.section_index(MtReaction::from_any(mt)).map(|section| OtherChannel {
                    mt,
                    section,
                    q,
                    yield_,
                    law,
                })
            })
            .collect();

        let nu = decode_nu(table)?.unwrap_or_else(|| nubar_for(name, false));

        // The prompt fission neutron's AND block (MT=18 or 19): OpenMC draws
        // for it (`UncorrelatedAngleEnergy::sample`), so the stream does too.
        // A locator of 0 means isotropic, which OpenMC still carries as a
        // uniform angle table at both ends of the grid (gh:#2150).
        let mut prompt_fission_angle = None;
        if let Some((i, r)) = ace.reactions.iter().enumerate().find(|(_, r)| r.mt == 18 || r.mt == 19) {
            let lct = if r.ty < 0 { 2 } else { 1 };
            let uniform = |e_mev: f64| njoy_outram_park_fork::acer::angular::EnergyAngular {
                e_mev,
                cosines: Vec::new(),
                pdf: Vec::new(),
                cdf: Vec::new(),
                histogram: false,
            };
            let top = ace.energy.last().copied().unwrap_or(2.0e7) / 1.0e6;
            prompt_fission_angle = match decode_angular(table, i + 1, lct) {
                Ok(Some(angle)) => Some(angle),
                Ok(None) => Some(ElasticAngular { energies: vec![uniform(0.0), uniform(top)], lct }),
                Err(e) => return Err(e),
            };
        }

        Ok(Self {
            name: name.to_string(),
            awr: ace.awr,
            nu,
            chi,
            xs: XsSource::Pointwise {
                index: SectionIndex::new(&recon),
                grid: UnionGrid::new(&recon),
                cols: Default::default(),
                recon,
                inel,
                elastic_angular,
                inelastic_angular,
            },
            thermal: None,
            sab_binding: None,
            continuum: ContinuumLaws {
                // ~~ACE has no such split -- every law here is correlated or
                // two-body -- so all three are `None`~~ **CORRECTED
                // 2026-09-25.** ACE keeps the split: an analytic DLW law
                // (7/9/11) is MF=5's law with MF=4's cosine, exactly the
                // uncorrelated pair, and NJOY writes it whenever the evaluation
                // has one. Measured on tables generated from tapes already in
                // `reference-data/endf/`: C-12 MT=91 and Na-23 MT=16/91 are ACE
                // law 9. The old claim was drawn from U-234/235/238, which
                // happen to carry only laws 3/4/44/61.
                uncorrelated: [(91, uncorr91), (16, uncorr16), (17, uncorr17)],
                mt91,
                mt16,
                mt17,
                mt5,
            },
            target_at_rest: false,
            data_kt_ev: Some(ace.kt_ev),
            nu_frozen_at: None,
            chi_frozen_at: None,
            n2n_yield_one: false,
            delayed_spectra_ablated: false,
            other_channels,
            other_channels_ablated: false,
            // **URR IS decoded now (GitHub #307).** It used to be `None` with a
            // comment saying the path did not read the block, which meant the
            // ACE route carried no unresolved-resonance self-shielding while
            // the ENDF route applied it by default -- two routes through one
            // workspace with different physics, which is what the root
            // `CLAUDE.md`'s "correct physics is the DEFAULT SETTING" rule
            // exists to stop. `None` here now means only what it should: the
            // evaluation has no unresolved range (JXS(23) == 0), which is the
            // ordinary case for a light nuclide.
            urr: njoy_outram_park_fork::purr::UrrProbabilityTables::from_ace(
                table,
                ace.kt_ev / 8.617_333_262e-5,
            )?,
            // **DBRC attaches when -- and only when -- the table can supply
            // 0 K elastic (GitHub #307 item 3).**
            //
            // DBRC samples the target velocity from the 0 K elastic cross
            // section, so it needs `elastic_0k`. An ACE table's ESZ elastic
            // column is at the table's OWN temperature, so:
            //
            // - a **0 K table** (`kt_ev` ~ 0) carries exactly what is needed,
            //   and it is taken here;
            // - a table broadened to 293.6 K carries 0 K elastic **nowhere**,
            //   and no amount of reading will find it. That is a property of
            //   the file, not of this reader. Pair it with its 0 K companion
            //   through [`Self::from_ace_file`] (which searches for it) or
            //   [`Self::with_elastic_0k_from_ace`], or ask
            //   [`Self::dbrc_unavailable_reason`] why DBRC is off rather than
            //   guessing.
            //
            // `dbrc` is set by the `with_dbrc` call after construction below,
            // so that the ACE route applies it by default exactly as the ENDF
            // route does.
            dbrc: None,
            elastic_0k: elastic_0k_from_ace(&ace),
            prompt_only: false,
            prompt_fission_angle,
            prompt_fission_correlated,
            // **Delayed neutrons ARE decoded now (GitHub #307 item 1).** The
            // DNU/BDD blocks were not read, so this was `None` and the ACE route
            // could not do kinetics at all while the ENDF route could -- the
            // same asymmetry as the URR omission. `None` here now means only
            // that the table carries no delayed data (`JXS(24) == 0`), which is
            // every non-fissionable nuclide.
            delayed: DelayedData::from_ace(table)?,
            fission_release: None,
            derived_xs: Default::default(),
            speed: SpeedTier::default(),
            multipole: None,
            other_temperatures: Vec::new(),
        }
        // **Default ON, matching the ENDF route.** `with_dbrc` is a no-op when
        // `elastic_0k` is empty (a broadened table), so this is correct for
        // both cases and does not need a branch: the physics is applied
        // whenever the data permits it, and the caller ablates explicitly with
        // `without_dbrc`.
        .with_dbrc(DBRC_DEFAULT_E_MAX_EV))
    }

    /// Build a nuclide from an ENDF tape **already in hand** — no network, no
    /// feature gate.
    ///
    /// This is the local half of [`Self::from_endf`]: RECONR to pointwise
    /// σ(E), Doppler-broaden to `temp_k`, then pull ν̄, χ, the inelastic level
    /// structure and the elastic angular distribution off the same tape.
    /// `from_endf` is this function with a download bolted to the front.
    ///
    /// `mat` is the ENDF material number, `tolerance` the RECONR
    /// reconstruction tolerance (1e-3 is a reasonable default), and `temp_k`
    /// the temperature to broaden to \[K\].
    ///
    /// Most callers want [`Self::from_endf_file`] instead, which reads the
    /// file and finds `mat` for you. Reach for this one when you already hold
    /// a [`Tape`](njoy_outram_park_fork::endf::tape::Tape) — several nuclides
    /// off one tape, or a tape that did not come from a file.
    ///
    /// The nuclide uses the default [`SpeedTier`] (`Fast`, exact). To choose
    /// another, use [`Self::from_tape_with_speed`] or [`Self::with_speed`].
    ///
    /// # Errors
    ///
    /// [`NjoyError`] if the tape lacks the sections RECONR needs, or the
    /// evaluation uses a resonance format RECONR does not reconstruct.
    pub fn from_tape(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        name: &str,
        temp_k: f64,
        tolerance: f64,
    ) -> Result<Self, NjoyError> {
        // BROADR at NJOY's own `errthn = 0.001` whatever the RECONR tolerance,
        // as this constructor always has.
        Self::from_tape_with_broadr_tolerance(tape, mat, name, temp_k, tolerance, 1.0e-3)
    }

    /// Build a nuclide from an ENDF tape at a [`SpeedTier`]: the tier's
    /// RECONR/BROADR tolerance ([`SpeedTier::data_tolerance`]) for the
    /// nuclear data, and its lookup path for transport.
    ///
    /// Otherwise identical to [`Self::from_tape`] at tolerance `1e-3`, which
    /// it equals for [`SpeedTier::Fast`] (the default). `temp_k` is the
    /// material temperature \[K\].
    ///
    /// # Errors
    ///
    /// As [`Self::from_tape`].
    pub fn from_tape_with_speed(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        name: &str,
        temp_k: f64,
        speed: SpeedTier,
    ) -> Result<Self, NjoyError> {
        let tol = speed.data_tolerance();
        Ok(Self::from_tape_with_broadr_tolerance(tape, mat, name, temp_k, tol, tol)?.with_speed(speed))
    }

    #[cfg(feature = "std")]
    /// Build a nuclide from an ENDF **file** at a [`SpeedTier`]. The file's
    /// first material is used, as in [`Self::from_endf_file`].
    ///
    /// - [`SpeedTier::Fast`] (the default): the same nuclide as
    ///   `from_endf_file(path, name, temp_k, 1.0e-3)`, with the optimized
    ///   transport lookup that gives the same numbers as `Standard`.
    /// - [`SpeedTier::Standard`]: the same data with the unoptimized
    ///   reference lookup, for checking `Fast` against.
    /// - [`SpeedTier::VeryFast`]: RECONR and BROADR at tolerance `0.01`
    ///   instead of `0.001` (an approximation), and the fast lookup.
    ///
    /// `temp_k` is the material temperature \[K\] the data is broadened to.
    ///
    /// ```no_run
    /// use outram_mc_libs::material::nuclide::Nuclide;
    /// use outram_mc_libs::material::speed::SpeedTier;
    ///
    /// let u235 = Nuclide::from_endf_file_with_speed(
    ///     std::path::Path::new("reference-data/endf/n-092_U_235-ENDF8.0.endf"),
    ///     "U235",
    ///     293.6,          // K
    ///     SpeedTier::Fast, // same k as Standard, faster transport
    /// )?;
    /// # Ok::<(), outram_mc_libs::NjoyError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`Self::from_endf_file`].
    pub fn from_endf_file_with_speed(
        path: &std::path::Path,
        name: &str,
        temp_k: f64,
        speed: SpeedTier,
    ) -> Result<Self, NjoyError> {
        let tape = njoy_outram_park_fork::endf::tape::Tape::read_file(path)?;
        let mat = tape.materials().first().copied().ok_or_else(|| {
            NjoyError::Download(format!("{} contains no ENDF material", path.display()))
        })?;
        // The same name check as `from_endf_file` (GitHub #934).
        check_name_against_tape(&tape, mat, name)?;
        Self::from_tape_with_speed(&tape, mat, name, temp_k, speed)
    }

    /// Set which transport lookup path this nuclide uses ([`SpeedTier`]).
    ///
    /// This changes **only the lookup**: the cross-section data already built
    /// is kept as it is. So `with_speed(SpeedTier::Fast)` on any nuclide gives
    /// the same numbers faster, while `with_speed(SpeedTier::VeryFast)` on a
    /// nuclide built at NJOY's tolerance does **not** make its data coarser;
    /// for that, build it with [`Self::from_endf_file_with_speed`].
    ///
    /// A no-op on the LOW (`Core`) tier, whose lookup has no per-reaction
    /// search to skip.
    pub fn with_speed(mut self, speed: SpeedTier) -> Self {
        self.speed = speed;
        self
    }

    /// The [`SpeedTier`] this nuclide's transport lookup uses.
    pub fn speed(&self) -> SpeedTier {
        self.speed
    }

    /// [`Self::from_tape`] with BROADR's thinning tolerance `broadr_errthn`
    /// chosen separately from RECONR's `tolerance` (both dimensionless).
    fn from_tape_with_broadr_tolerance(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        name: &str,
        temp_k: f64,
        tolerance: f64,
        broadr_errthn: f64,
    ) -> Result<Self, NjoyError> {
        let processed = Self::process_evaluation(tape, mat, temp_k, tolerance, broadr_errthn)?;
        Self::from_processed(tape, mat, name, temp_k, processed)
    }

    /// **The expensive half of [`Self::from_tape`]**: RECONR at 0 K, BROADR
    /// to `temp_k`, HEATR, PURR's URR probability tables and the 0 K elastic
    /// DBRC needs. Most of a nuclide's construction time is here (U-235 and
    /// U-238: tens of seconds); [`Self::from_processed`] does the rest from
    /// the tape in a fraction of that.
    ///
    /// **A thin call into njoy's `process` (gh:#931):** exactly
    /// [`Self::process_evaluation_with`] at
    /// `CrossSectionSettings::default()` with RECONR's tolerance `tolerance`
    /// and BROADR's `broadr_errthn`, i.e. `process::reconstruct` then
    /// `process::cross_sections_at` at NJOY's deck defaults: PURR with 20
    /// bands, 64 ladders and 10 000 samples, HEATR before PURR, the PENDF
    /// text rounding, and the whole-range 0 K elastic (maintainer decision
    /// 2026-10-17, #929/#931). No processing logic is written here.
    /// `tests/route4_is_process.rs` pins it bit for bit against
    /// `process::cross_sections`. Before gh:#931 this was a hand-built chain
    /// at 20 / 16 / 2000 without HEATR; that chain is kept as the named
    /// ablation [`Self::process_evaluation_pre_931`].
    ///
    /// Split out (gh:#786) so the work can be shared: one process or Web
    /// Worker runs this, ships the result as `f64`s
    /// ([`ProcessedEvaluation::to_f64s`](crate::material::processed::ProcessedEvaluation::to_f64s)),
    /// and every other builds the same nuclide with [`Self::from_processed`].
    /// [`Self::from_tape`] is exactly these two calls in a row, so the two
    /// routes cannot drift; `tests/processed_evaluation_round_trip.rs` pins
    /// that the shipped route is bit for bit the direct one.
    ///
    /// `tolerance` is RECONR's, `broadr_errthn` BROADR's thinning tolerance
    /// (both dimensionless); `temp_k` in K.
    ///
    /// **Cost.** PURR at 64 ladders x 10 000 samples is 20 times the Monte
    /// Carlo work of the pre-#931 16 x 2000; the load times are measured in
    /// the gh:#931 V&V record (`verification_and_validation/route4_process_931/`).
    ///
    /// # Errors
    ///
    /// As [`Self::process_evaluation_with`].
    pub fn process_evaluation(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temp_k: f64,
        tolerance: f64,
        broadr_errthn: f64,
    ) -> Result<crate::material::processed::ProcessedEvaluation, NjoyError> {
        use uom::si::thermodynamic_temperature::kelvin;
        let settings = njoy_outram_park_fork::process::CrossSectionSettings::default()
            .with_reconr_tolerance(tolerance)
            .with_broadr_tolerance(broadr_errthn);
        let t = uom::si::f64::ThermodynamicTemperature::new::<kelvin>(temp_k);
        Self::process_evaluation_with(tape, mat, t, &settings)
    }

    /// [`Self::process_evaluation`] with any `process` settings: one
    /// `process::reconstruct` (RECONR at 0 K) and one
    /// `process::cross_sections_at` at `temperature`, the result carried
    /// over field for field
    /// ([`ProcessedEvaluation::from_cross_sections`](crate::material::processed::ProcessedEvaluation::from_cross_sections)).
    /// The ablations are `process`'s own `without_*` builders (e.g.
    /// `CrossSectionSettings::default().without_heatr()`), so this layer
    /// cannot switch physics off quietly.
    ///
    /// # Errors
    ///
    /// [`NjoyError::InvalidInput`] when the tape does not hold exactly one
    /// material, or that material is not `mat` (`process` reads the MAT from
    /// the tape); otherwise those of `process::reconstruct` and
    /// `process::cross_sections_at` (RECONR, PURR or HEATR refusing the
    /// evaluation, a negative temperature, a non-positive tolerance).
    pub fn process_evaluation_with(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temperature: uom::si::f64::ThermodynamicTemperature,
        settings: &njoy_outram_park_fork::process::CrossSectionSettings,
    ) -> Result<crate::material::processed::ProcessedEvaluation, NjoyError> {
        use njoy_outram_park_fork::process;
        let on_tape = process::single_material(tape)?;
        if on_tape != mat {
            return Err(NjoyError::InvalidInput(format!(
                "asked to process MAT {mat}, but the tape holds MAT {on_tape}"
            )));
        }
        let recon = process::reconstruct(tape, settings)?;
        let xs = process::cross_sections_at(&recon, temperature, settings)?;
        Ok(crate::material::processed::ProcessedEvaluation::from_cross_sections(xs))
    }

    /// **Ablation: route 4's data as made before gh:#931**, kept so the move
    /// onto `process` can be measured against it (root `CLAUDE.md`: an
    /// ablation is an explicit, named act). The hand-built chain
    /// [`Self::reconstruct_0k`] -> [`Self::urr_tables`] (PURR at
    /// [`URR_TABLE_SETTINGS`], 20 / 16 / 2000, no HEATR) ->
    /// [`Self::process_from_stages`] (BROADR; the raw 0 K elastic up to
    /// [`DBRC_GRID_MAX_EV`]).
    ///
    /// Not route 4 any more: [`Self::process_evaluation`] is. ~~Its other
    /// user is the browser demos' cache (`dhoby-ghaut`'s
    /// `processed_cache.rs`), which stores these stages separately and stays
    /// on this chain until gh:#932 moves it.~~ **CHANGED 2026-10-18
    /// (gh:#932):** the browser demos' cache is on `process` too; its tests
    /// call this only to show the move changed the products.
    ///
    /// # Errors
    ///
    /// RECONR or PURR refusing the evaluation.
    pub fn process_evaluation_pre_931(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temp_k: f64,
        tolerance: f64,
        broadr_errthn: f64,
    ) -> Result<crate::material::processed::ProcessedEvaluation, NjoyError> {
        let recon0 = Self::reconstruct_0k(tape, mat, tolerance)?;
        let urr = Self::urr_tables(tape, mat, temp_k)?;
        Ok(Self::process_from_stages(&recon0, urr, temp_k, broadr_errthn))
    }

    /// **Stage 1 of [`Self::process_evaluation_pre_931`]**: RECONR at 0 K, at
    /// RECONR's `tolerance`. Split out (gh:#923) so the web demos can keep
    /// it by itself: it does not depend on the temperature, so one
    /// reconstruction serves every temperature a nuclide is broadened to,
    /// and the nuclear-data demo's RECONR rung shows the same product.
    ///
    /// # Errors
    ///
    /// RECONR refusing the evaluation.
    pub fn reconstruct_0k(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        tolerance: f64,
    ) -> Result<ReconrResult, NjoyError> {
        use njoy_outram_park_fork::reconr::{reconr, ReconrConfig};
        // 2. RECONR at 0 K.
        reconr(
            tape,
            &ReconrConfig {
                mat,
                tolerance,
                temperature: 0.0,
            },
        )
    }

    /// **Stage 2 of [`Self::process_evaluation_pre_931`]**: PURR's URR probability
    /// tables at `temp_k`, with the settings every nuclide uses
    /// ([`URR_TABLE_SETTINGS`]: 20 bins, 16 ladders, 2000 samples). `None`
    /// for an evaluation with no unresolved range. They depend on the tape
    /// alone, not on RECONR (see the note at the end of `from_processed` for
    /// why they are on by default).
    ///
    /// # Errors
    ///
    /// PURR refusing the evaluation.
    pub fn urr_tables(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        temp_k: f64,
    ) -> Result<Option<UrrProbabilityTables>, NjoyError> {
        let (nbin, nladr, nsamp) = URR_TABLE_SETTINGS;
        // 8. PURR's URR probability tables.
        UrrProbabilityTables::from_endf(tape, mat, temp_k, nbin, nladr, nsamp)
    }

    /// **The rest of [`Self::process_evaluation_pre_931`]**, from its two stages: the
    /// 0 K elastic grid DBRC needs, and BROADR of `recon0` to `temp_k` at
    /// thinning tolerance `broadr_errthn`. `urr` must be
    /// [`Self::urr_tables`] at the same `temp_k`. Cheap next to the stages
    /// (no RECONR, no PURR), so a web demo holding the stages makes the
    /// product at a new temperature from them.
    pub fn process_from_stages(
        recon0: &ReconrResult,
        urr: Option<UrrProbabilityTables>,
        temp_k: f64,
        broadr_errthn: f64,
    ) -> crate::material::processed::ProcessedEvaluation {
        use njoy_outram_park_fork::broadr::broaden_result_with_tolerance;

        // 3a. Keep the 0 K ELASTIC grid before broadening replaces it. DBRC
        //     needs the unbroadened cross section -- the target motion is
        //     modelled explicitly there, so using a broadened sigma would count
        //     Doppler broadening twice. Only MT=2 is retained, and only up to
        //     `DBRC_GRID_MAX_EV`, so this costs a small table rather than a
        //     second full reconstruction.
        let elastic_0k: Vec<(f64, f64)> = recon0
            .sections
            .iter()
            .find(|sec| sec.mt == MtReaction::Mt2Elastic)
            .map(|sec| {
                sec.pairs
                    .iter()
                    .copied()
                    .filter(|(e, _)| *e <= DBRC_GRID_MAX_EV)
                    .collect()
            })
            .unwrap_or_default();

        // 3. BROADR to the material temperature (in place of the 0 K grid),
        //    bounded at upstream's `thnmax` ~~(top of the resolved region)~~
        //    **CORRECTED 2026-11-24 (gh:#622):** the top of the resolved region
        //    only for LRP=1 with a resolved range; the bottom of the URR for an
        //    unresolved-only material; for LRP=0, min(6.5 MeV, EMAX,
        //    0.99999 x the first unbroadened threshold) (njoy
        //    `broadr::joint::broadr_joint_pairs`). So SIGMA1 never runs across
        //    the resolved/unresolved seam or over the energy-averaged data
        //    above it (njoy `op-sdbk`).
        let recon = broaden_result_with_tolerance(recon0, temp_k, broadr_errthn);
        crate::material::processed::ProcessedEvaluation { recon, elastic_0k, urr, temp_k }
    }

    /// **The cheap half of [`Self::from_tape`]**: given the products of
    /// [`Self::process_evaluation`] for the same `tape`, `mat` and `temp_k`,
    /// read ν̄, χ, the angular and emission laws and the delayed data off the
    /// tape and assemble the nuclide, with URR tables and DBRC on by default.
    ///
    /// # Errors
    ///
    /// A tape section that fails to parse, or `processed` made at another
    /// temperature (it would carry another temperature's broadening).
    pub fn from_processed(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
        name: &str,
        temp_k: f64,
        processed: crate::material::processed::ProcessedEvaluation,
    ) -> Result<Self, NjoyError> {
        if processed.temp_k.to_bits() != temp_k.to_bits() {
            return Err(NjoyError::EndfParse(format!(
                "{name}: data processed at {} K, asked for at {temp_k} K",
                processed.temp_k
            )));
        }
        let crate::material::processed::ProcessedEvaluation { recon, elastic_0k, urr, .. } = processed;
        // The nuclide keeps the 0 K elastic up to `DBRC_GRID_MAX_EV`, on every
        // route (the ACE route filters the same way). `process` hands over the
        // whole range (gh:#931); DBRC applies below 1 keV by default and can
        // never be asked for above the cap (`with_dbrc` clamps to it), so
        // nothing transport reads is dropped.
        let elastic_0k: Vec<(f64, f64)> =
            elastic_0k.into_iter().filter(|&(e, _)| e <= DBRC_GRID_MAX_EV).collect();
        let awr = recon.material.awr;

        // 4. Real energy-dependent ν̄ from MF=1/452 (falls back to ν̄≡0 for a
        //    non-fissionable nuclide, which has no MF=1/452 section).
        let nu = NuBar::from_endf(tape, mat)?.unwrap_or_else(|| nubar_for(name, false));

        // 4b. Energy-dependent fission spectrum χ(E→E') from MF=5/MT=18 (LF=1). A
        //     non-fissionable nuclide (no MF=5) or an unsupported LF falls back to
        //     the thermal-Watt stand-in — harmless, since such nuclides never fission.
        let chi = FissionSpectrum::from_endf_mf5(tape, mat)?.unwrap_or_default();

        // 5. Extract the inelastic level structure (MT=51…91) once, for
        //    energy-loss scattering in transport.
        let inel = build_inelastic_levels(&recon);

        // 6. Elastic angular distribution from MF=4/MT=2 (CM frame). Absent /
        //    unparseable ⇒ isotropic-CM elastic (default empty distribution).
        let elastic_angular = tape
            .section(mat, 4, 2)
            .map(njoy_outram_park_fork::acer::angular::parse_mf4_angular)
            .transpose()?
            .filter(|a| !a.energies.is_empty())
            .unwrap_or_else(|| openmc_isotropic_angle(2, ENDF_ISOTROPIC_TOP_MEV));

        // 6b. Discrete-level inelastic angular distributions, MF=4/MT=51…90 —
        //     the same parser, because MF=4 has one record structure whatever
        //     the reaction. A level with no MF=4, or an isotropic one, gets the
        //     two-point uniform table ACER and OpenMC give it (`LAND = 0`), so
        //     it spends the same draws (gh:#2150). Ascending in MT, which
        //     `sample_inelastic_mu_cm`'s binary search relies on.
        let mut inelastic_angular: Vec<(u32, ElasticAngular)> = Vec::new();
        for mt in 51..=90u32 {
            let parsed = match tape.section(mat, 4, mt as i32) {
                Some(sec) => Some(njoy_outram_park_fork::acer::angular::parse_mf4_angular(sec)?),
                None => None,
            };
            match parsed.filter(|a| !a.energies.is_empty()) {
                Some(ang) => inelastic_angular.push((mt, ang)),
                None if inel.iter().any(|l| !l.continuum && l.mt.number() == mt as i32) => {
                    inelastic_angular.push((mt, openmc_isotropic_angle(2, ENDF_ISOTROPIC_TOP_MEV)))
                }
                None => {}
            }
        }

        // 7. Evaluated continuum emission laws from MF=6 LAW=1 (MT=91 and
        //    MT=16). RECONR gives MF=3 magnitudes but no secondary-energy law,
        //    so without these the transport layer falls back to a Weisskopf
        //    evaporation stand-in whose mean is ~33 % too hard at 2 MeV on
        //    U-238 (njoy `tests/mf6_continuum_emission_vs_tape.rs`). An
        //    evaluation with no MF=6 for a reaction falls through to step 7b.
        let mt91 = ContinuumEmission::from_endf_mf6(tape, mat, 91)?;
        let mt16 = ContinuumEmission::from_endf_mf6(tape, mat, 16)?;
        let mt17 = ContinuumEmission::from_endf_mf6(tape, mat, 17)?;
        // MT=5 lumps the unresolved high-energy channels. Its MF=6 ZAP=1
        // subsection is LAW=1 on ENDF/B-VIII.0's U-235, so the existing parser
        // reads it; what is different is the multiplicity, which is tabulated.
        let mt5 = ContinuumEmission::from_endf_mf6(tape, mat, 5)?;

        // 7b. The pre-ENDF-6 form of the same physics, for the reactions where
        //     step 7 found nothing: MF=5 outgoing energy + MF=4 cosine,
        //     uncorrelated. MF=6 wins wherever it exists, which is what ACER
        //     does, so this is tried only on a `None` above and a nuclide never
        //     carries both for one MT.
        //
        //     Added 2026-09-16 after a coverage survey measured 11 sections in
        //     `reference-data/endf/` whose evaluated law was present in MF=4/5
        //     and being replaced by the Weisskopf stand-in anyway. Both halves
        //     had exact samplers here already; only the reading was missing.
        let uncorr = |mt: i32, have_mf6: bool| -> Result<Option<UncorrelatedEmission>, NjoyError> {
            if have_mf6 {
                return Ok(None);
            }
            UncorrelatedEmission::from_endf(tape, mat, mt)
        };
        // 7c. The other neutron-emitting reactions (GitHub #365 audit): every
        //     MF=3 channel that emits a neutron and has no arm of its own --
        //     MT=22, 28, 32, 37, 41, ... Law: MF=6 (as MT=91/16 read it), else
        //     MF=4 + MF=5, else the stand-in, listed by
        //     `other_neutron_channels`. Multiplicity: MF=6's own yields, else by
        //     MT (`endf_mt_multiplicity`, ACER's table).
        let mts: Vec<i32> = recon.sections.iter().map(|sec| sec.mt.number()).collect();
        let mut other_channels = Vec::new();
        for (section, &mt) in mts.iter().enumerate() {
            if !is_other_neutron_mt(mt, &|m| mts.contains(&m)) {
                continue;
            }
            let q = recon.sections[section].qi;
            let (law, yield_) = if let Some(l) = ContinuumEmission::from_endf_mf6(tape, mat, mt)? {
                (OtherLaw::Correlated(l), OtherYield::FromLaw)
            } else if let Some(l) = UncorrelatedEmission::from_endf(tape, mat, mt)? {
                (OtherLaw::Uncorrelated(l), OtherYield::Fixed(endf_mt_multiplicity(mt)))
            } else if tape.section(mat, 6, mt).is_none() && tape.section(mat, 5, mt).is_none() {
                // No secondary-neutron data at all: an MF=3-only reaction that
                // emits no neutron the evaluation describes (e.g. a charged-
                // particle channel filed outside 102..117). Not a neutron
                // channel; leave it in the remainder as the evaluation implies.
                continue;
            } else {
                (OtherLaw::StandIn, OtherYield::Fixed(endf_mt_multiplicity(mt)))
            };
            other_channels.push(OtherChannel { mt, section, q, yield_, law });
        }

        let continuum = ContinuumLaws {
            uncorrelated: [
                (91, uncorr(91, mt91.is_some())?),
                (16, uncorr(16, mt16.is_some())?),
                (17, uncorr(17, mt17.is_some())?),
            ],
            mt91,
            mt16,
            mt17,
            mt5,
        };

        let built = Self {
            name: name.to_string(),
            awr,
            nu,
            chi,
            xs: XsSource::Pointwise {
                index: SectionIndex::new(&recon),
                grid: UnionGrid::new(&recon),
                cols: Default::default(),
                recon,
                inel,
                elastic_angular,
                inelastic_angular,
            },
            thermal: None,
            sab_binding: None,
            continuum,
            target_at_rest: false,
            data_kt_ev: Some(crate::physics::scatter::K_BOLTZMANN_EV_PER_K * temp_k),
            nu_frozen_at: None,
            chi_frozen_at: None,
            n2n_yield_one: false,
            delayed_spectra_ablated: false,
            other_channels,
            other_channels_ablated: false,
            urr: None,
            dbrc: None,
            elastic_0k,
            // Delayed-neutron data, read at the same single funnel point as
            // everything else. A nuclide with no MT=455 gets `None`, which is
            // the honest representation of "this evaluation does not say" —
            // NOT a zero delayed fraction, which would read as a measurement.
            delayed: DelayedData::from_tape(tape, mat)?,
            fission_release: None,
            derived_xs: Default::default(),
            prompt_only: false,
            prompt_fission_angle: None,
            prompt_fission_correlated: None,
            speed: SpeedTier::default(),
            multipole: None,
            other_temperatures: Vec::new(),
        };

        // CORRECT PHYSICS IS THE DEFAULT (workspace hard rule, 2026-09-20).
        //
        // Both of the following are physics the evaluation SUPPLIES and that a
        // transport code is wrong to ignore. They used to be opt-in builders
        // that almost nothing called, which meant the crate's own benchmark
        // examples ran without them and their recorded residuals were measured
        // against an incomplete model.
        //
        // They are applied here, at the single point `from_endf_file` and
        // `from_tape` both funnel through, so a caller gets correct physics
        // without having to know it exists. Ablating either is still possible
        // and is what `without_urr_probability_tables` / `without_dbrc` are
        // for -- an ablation must be an explicit, visible act.
        //
        // COST IS ACCEPTED, DELIBERATELY. PURR is a Monte Carlo over resonance
        // ladders and roughly doubles nuclide construction time (measured
        // 2026-09-20 on Godiva: 64.0 s -> 140.7 s for three actinides). Per the
        // rule, correctness outranks runtime.
        //
        // NEITHER IS A NO-OP GUARD: `with_urr_probability_tables` returns the
        // nuclide unchanged when the evaluation has no unresolved range, and
        // `with_dbrc` builds from the 0 K elastic grid already in hand.
        // An evaluation with no unresolved range yields `urr = None` and is NOT
        // an error, so `?` here propagates only a genuine parse failure --
        // which a transport code must not silently swallow.
        //
        // Since gh:#786 the tables are built in `process_evaluation` and
        // attached here. ~~(step 8, `UrrProbabilityTables::from_endf` with the
        // same 20 / 16 / 2000); `with_urr_probability_tables` is that same
        // call.~~ CORRECTED 2026-10-17 (gh:#931): `process_evaluation` is now
        // `process`, PURR at 20 / 64 / 10 000 after HEATR; the 20 / 16 / 2000
        // chain is `process_evaluation_pre_931`.
        let mut built = built;
        built.urr = urr;
        Ok(built.with_dbrc(DBRC_DEFAULT_E_MAX_EV))
    }

    /// Microscopic cross sections at incident energy `e` \[eV\] and temperature
    /// `temp_k` \[K\].
    ///
    /// - **LOW (`Core`):** below `e_max` the analytic-Doppler WMP form is used
    ///   (temperature-dependent); above `e_max` the fast MGXS constant-per-group
    ///   lookup takes over (temperature-independent — the fast range is smooth).
    /// - **HIGH (`Pointwise`):** a direct pointwise lookup on the reconstructed
    ///   σ(E). The data was already Doppler-broadened to its target temperature at
    ///   construction, so `temp_k` is ignored here, **except** inside the range
    ///   of WMP data attached with [`Self::with_multipole`] (GitHub #948), where
    ///   the windowed multipole is evaluated at `temp_k`.
    ///
    /// In both tiers the transport kernel partitions on `total`/`fission`/
    /// `absorption`; `elastic` is reported for completeness but the kernel treats
    /// `total − absorption` as the scattering channel (lumping inelastic and
    /// (n,xn) into elastic-like events — see the keff module fidelity note).
    /// The evaluated ENDF **MF=6 LAW=1** emission law for reaction `mt`, if this
    /// nuclide carries one.
    ///
    /// `mt` is 91 (continuum inelastic) or 16 ((n,2n)); anything else returns
    /// `None`, as does the LOW tier and any evaluation whose MF=6 this port does
    /// not read. A `None` here is the signal to keep the Weisskopf evaporation
    /// stand-in — see
    /// [`continuum_inelastic_scatter`](crate::physics::scatter::continuum_inelastic_scatter).
    pub fn continuum_law(&self, mt: i32) -> Option<&ContinuumEmission> {
        match mt {
            91 => self.continuum.mt91.as_ref(),
            16 => self.continuum.mt16.as_ref(),
            17 => self.continuum.mt17.as_ref(),
            5 => self.continuum.mt5.as_ref(),
            _ => None,
        }
    }

    /// Sample the outgoing state of an inelastic or multiplying collision on
    /// reaction `mt` (91, 16 or 17) at incident energy `e` \[eV\] and direction
    /// `u`, using **whichever emission law the evaluation actually supplies**.
    ///
    /// This is the single place the three-way choice is made, so a call site
    /// cannot accidentally consult one representation and miss the other:
    ///
    /// 1. **MF=6** ([`continuum_law`](Self::continuum_law)) — the correlated
    ///    energy-angle law of a modern evaluation. Preferred wherever present,
    ///    which is what ACER does.
    /// 2. **MF=4 + MF=5** ([`uncorrelated_law`](Self::uncorrelated_law)) — the
    ///    older, uncorrelated form. Reached only when there is no MF=6 for this
    ///    MT.
    /// 3. **Weisskopf evaporation stand-in** — only when the evaluation supplies
    ///    no secondary-energy law at all. Since 2026-09-16 this genuinely means
    ///    "the evaluation has nothing", where before it also covered "this port
    ///    did not look at MF=4/5".
    ///
    /// `q` is used by the stand-in and by the MF=6 path's two-body energy cap;
    /// the MF=4/5 path does not need it, because MF=5 tabulates laboratory
    /// outgoing energies directly and carries its own upper limit.
    ///
    /// # Frame
    ///
    /// Returns a **laboratory** energy and direction in every branch. The MF=6
    /// path applies the CM→lab transform when the section says `LCT >= 2`. The
    /// uncorrelated path applies it when the law's `lct >= 2`, which happens
    /// only on the **ACE** route (`TY < 0`, where ACE declares both `E'` and
    /// `mu` centre-of-mass and OpenMC transforms both). The ENDF route still
    /// never produces one: [`UncorrelatedEmission::from_endf`] refuses a
    /// centre-of-mass MF=4, because MF=5 energies are laboratory by definition
    /// and a CM cosine paired with a lab energy is a mixed frame no transform
    /// resolves exactly (ACER resolves it by declaring both CM, an
    /// approximation this route does not copy silently).
    pub fn sample_inelastic_emission(
        &self,
        mt: i32,
        e: f64,
        u: crate::geometry::position::Direction,
        q: f64,
        seed: &mut u64,
    ) -> (f64, crate::geometry::position::Direction) {
        self.sample_inelastic_emission_capped(mt, e, u, q, false, seed)
    }

    /// [`Self::sample_inelastic_emission`] with the two-body clamp of a
    /// centre-of-mass continuum law chosen by the run (`Settings::two_body_cap`).
    #[allow(clippy::too_many_arguments)]
    pub fn sample_inelastic_emission_capped(
        &self,
        mt: i32,
        e: f64,
        u: crate::geometry::position::Direction,
        q: f64,
        two_body_cap: bool,
        seed: &mut u64,
    ) -> (f64, crate::geometry::position::Direction) {
        use crate::physics::scatter::{
            continuum_inelastic_scatter, continuum_inelastic_scatter_evaluated_capped,
            inelastic_cm_to_lab_openmc, rotate_angle_openmc,
        };
        if let Some(law) = self.continuum_law(mt) {
            return continuum_inelastic_scatter_evaluated_capped(e, u, self.awr, q, Some(law), two_body_cap, seed);
        }
        if let Some(law) = self.uncorrelated_law(mt) {
            let (e_out, mu) = sample_uncorrelated_emission(law, e, seed);
            if law.lct >= 2 {
                // Centre-of-mass law: `e_out` and `mu` are CM quantities and go
                // through the same transform the correlated path uses. A port of
                // OpenMC's `inelastic_scatter` (`src/physics.cpp`):
                // `E = E_cm + (E_in + 2 mu (A+1) sqrt(E_in E_cm)) / (A+1)^2`,
                // `mu_lab = mu sqrt(E_cm/E) + sqrt(E_in/E)/(A+1)` -- which is
                // exactly `cm_to_lab`. ~~`lct == 1` is guaranteed by
                // `UncorrelatedEmission::from_endf`~~ CORRECTED 2026-09-29: no
                // longer; see that function.
                return {
                    let (e_lab, mu_lab) = inelastic_cm_to_lab_openmc(e, e_out, mu, self.awr);
                    (e_lab, rotate_angle_openmc(u, mu_lab, None, seed))
                };
            }
            // Laboratory law: both halves are already lab-frame and only the
            // rotation about the incident direction is needed.
            return (e_out, rotate_angle_openmc(u, mu, None, seed));
        }
        continuum_inelastic_scatter(e, u, self.awr, q, seed)
    }

    /// Σ of the "other" neutron-emitting channels at `e` \[eV\] on the
    /// pointwise tier (0 when ablated).
    ///
    /// `loc` is the `SpeedTier::Fast` union-grid position (gh:#1295); `None`
    /// searches each channel, as `Standard` does. Same value either way.
    fn other_xs(&self, recon: &ReconrResult, loc: Option<(&UnionGrid, Option<usize>)>, e: f64) -> f64 {
        if self.other_channels_ablated {
            return 0.0;
        }
        match loc {
            Some((grid, j)) => self.other_channels.iter().map(|c| eval_loc(recon, grid, Some(c.section), e, j)).sum(),
            None => self.other_channels.iter().map(|c| eval_section_x(recon, c.section, e)).sum(),
        }
    }

    /// A collision on the other neutron-emitting reactions (GitHub #365 audit), as OpenMC samples these reactions
    /// (gh:#2150). `scatter()` (`src/physics.cpp:754-766`) picks the reaction
    /// with the cutoff it already drew, and `inelastic_scatter` draws the
    /// primary once and emits an integral yield as copies of it (`:1192-1196`).
    ///
    /// `within` is the cutoff measured from the start of this block of the
    /// reaction walk ([`crate::physics::scatter::other_block_cutoff`]); no
    /// draw picks the channel. The extras are copies of the primary.
    ///
    /// ~~A non-integral yield is sampled as `floor(y) + [xi < frac]`.~~
    /// **CHANGED 2026-12-22 (gh:#2150):** it multiplies the weight, as upstream
    /// does ([`YieldOutcome`]).
    pub fn sample_other_emission_at(
        &self,
        within: f64,
        e: f64,
        u: crate::geometry::position::Direction,
        seed: &mut u64,
    ) -> OtherEmission {
        self.sample_other_emission_capped(within, e, u, false, seed)
    }

    /// [`Self::sample_other_emission_at`] with the run's two-body clamp.
    #[allow(clippy::too_many_arguments)]
    pub fn sample_other_emission_capped(
        &self,
        within: f64,
        e: f64,
        u: crate::geometry::position::Direction,
        two_body_cap: bool,
        seed: &mut u64,
    ) -> OtherEmission {
        let XsSource::Pointwise { recon, grid, .. } = &self.xs else {
            return OtherEmission { e, u, outcome: YieldOutcome::Copies(0), mt: 0 };
        };
        let j = self.locate_on(grid, e);
        let mut acc = 0.0;
        let mut pick = self.other_channels.len() - 1;
        for (k, c) in self.other_channels.iter().enumerate() {
            let x = eval_loc(recon, grid, Some(c.section), e, j);
            acc += x;
            if x > 0.0 && acc >= within {
                pick = k;
                break;
            }
        }
        let ch = &self.other_channels[pick];
        let (e1, u1) = self.emit_other(ch, e, u, two_body_cap, seed);
        let y = match &ch.yield_ {
            OtherYield::Fixed(n) => f64::from(*n),
            OtherYield::Tabulated { pairs, interp } => yield_table_at(pairs, interp, e).max(0.0),
            OtherYield::FromLaw => match &ch.law {
                OtherLaw::Correlated(law) => law.total_yield_at(e).max(0.0),
                _ => 1.0,
            },
        };
        OtherEmission { e: e1, u: u1, outcome: YieldOutcome::from_yield(y), mt: ch.mt }
    }

    fn emit_other(
        &self,
        ch: &OtherChannel,
        e: f64,
        u: crate::geometry::position::Direction,
        two_body_cap: bool,
        seed: &mut u64,
    ) -> (f64, crate::geometry::position::Direction) {
        use crate::physics::scatter::{
            continuum_inelastic_scatter, continuum_inelastic_scatter_evaluated_capped,
            inelastic_cm_to_lab_openmc, rotate_angle_openmc, two_body_scatter,
            two_body_scatter_with_mu,
        };
        match &ch.law {
            OtherLaw::Correlated(law) => continuum_inelastic_scatter_evaluated_capped(e, u, self.awr, ch.q, Some(law), two_body_cap, seed),
            OtherLaw::Uncorrelated(law) => {
                let (e_out, mu) = sample_uncorrelated_emission(law, e, seed);
                if law.lct >= 2 {
                    {
                    let (e_lab, mu_lab) = inelastic_cm_to_lab_openmc(e, e_out, mu, self.awr);
                    (e_lab, rotate_angle_openmc(u, mu_lab, None, seed))
                }
                } else {
                    (e_out, rotate_angle_openmc(u, mu, None, seed))
                }
            }
            OtherLaw::TwoBody(ang) => match sample_mf4_mu_cm(ang, e, seed) {
                Some(mu) => two_body_scatter_with_mu(e, u, self.awr, ch.q, mu, seed),
                None => two_body_scatter(e, u, self.awr, ch.q, seed),
            },
            OtherLaw::StandIn => {
                continuum_inelastic_scatter(e, u, self.awr, ch.q, seed)
            }
        }
    }

    /// This nuclide with the other neutron-emitting reactions **switched off**:
    /// they fall back into the elastic remainder, the behaviour before the #365
    /// audit. The ablation arm; the default applies them.
    pub fn without_other_neutron_channels(mut self) -> Self {
        self.other_channels_ablated = true;
        self
    }

    /// Whether the other neutron-emitting reactions are transported: `true`
    /// when the nuclide has any and they are not ablated.
    pub fn applies_other_neutron_channels(&self) -> bool {
        !self.other_channels_ablated && !self.other_channels.is_empty()
    }

    /// **Diagnostic**: the other neutron-emitting reactions this nuclide
    /// transports, as `(MT, law kind)`; the kind is `"correlated"`,
    /// `"uncorrelated"`, `"two-body"` or `"stand-in"` (no readable law).
    pub fn other_neutron_channels(&self) -> Vec<(i32, &'static str)> {
        self.other_channels
            .iter()
            .map(|c| {
                (
                    c.mt,
                    match c.law {
                        OtherLaw::Correlated(_) => "correlated",
                        OtherLaw::Uncorrelated(_) => "uncorrelated",
                        OtherLaw::TwoBody(_) => "two-body",
                        OtherLaw::StandIn => "stand-in",
                    },
                )
            })
            .collect()
    }

    /// Whether other-channel reaction `mt` is sampled in the centre-of-mass
    /// frame, or `None` if the nuclide does not transport it.
    pub fn other_channel_cm(&self, mt: i32) -> Option<bool> {
        let c = self.other_channels.iter().find(|c| c.mt == mt)?;
        Some(match &c.law {
            OtherLaw::Correlated(l) => l.cm_frame,
            OtherLaw::Uncorrelated(l) => l.lct >= 2,
            OtherLaw::TwoBody(_) => true,
            OtherLaw::StandIn => true,
        })
    }

    /// Mean neutron multiplicity of other-channel reaction `mt` at `e` \[eV\],
    /// or `None` if the nuclide does not transport it.
    pub fn other_channel_yield(&self, mt: i32, e: f64) -> Option<f64> {
        let c = self.other_channels.iter().find(|c| c.mt == mt)?;
        Some(match &c.yield_ {
            OtherYield::Fixed(n) => *n as f64,
            OtherYield::Tabulated { pairs, interp } => yield_table_at(pairs, interp, e),
            OtherYield::FromLaw => match &c.law {
                OtherLaw::Correlated(l) => l.total_yield_at(e),
                _ => 1.0,
            },
        })
    }

    /// The **neutron multiplicity `y(E)`** of MT=5 at incident energy `e`
    /// \[eV\] — the average number of neutrons an `(n,anything)` collision
    /// emits, read from the MF=6 subsection's own yield table on the ENDF route
    /// and from the ACE `|TY| > 100` yield TAB1 on the ACE route (since
    /// 2026-09-29; before that the ACE route returned 1 here).
    ///
    /// Unlike (n,2n) and (n,3n) this is **not a fixed integer**: MT=5 lumps
    /// channels the evaluator did not resolve, so the evaluation tabulates the
    /// average. `1.0` when no law is present, so a caller that reaches here
    /// without one conserves neutrons rather than losing or inventing them.
    pub fn mt5_yield(&self, e: f64) -> f64 {
        match self.continuum.mt5.as_ref() {
            Some(law) => law.total_yield_at(e).max(0.0),
            None => 1.0,
        }
    }
    /// Whether the evaluation supplies a real emission law for `mt`, in either
    /// representation — i.e. whether
    /// [`sample_inelastic_emission`](Self::sample_inelastic_emission) will draw
    /// from the evaluation rather than from the Weisskopf stand-in.
    ///
    /// The multiplying reactions use this to decide whether a second or third
    /// emitted neutron gets an **independent draw** (what a real law means) or a
    /// copy of the primary's state (all the stand-in can offer).
    pub fn has_evaluated_emission(&self, mt: i32) -> bool {
        self.continuum_law(mt).is_some() || self.uncorrelated_law(mt).is_some()
    }

    /// This nuclide with reaction `mt`'s (91, 16 or 17) emission law **replaced**
    /// by the uncorrelated law `law`: any correlated (MF=6 / ACE 44/61/66) law
    /// for that MT is removed, since a nuclide never carries both for one MT and
    /// [`sample_inelastic_emission`](Self::sample_inelastic_emission) would
    /// otherwise keep preferring it. An `mt` outside 91/16/17 is ignored.
    ///
    /// For substituting a law whose answer is known in closed form — how
    /// `tests/uncorrelated_cm_emission.rs` checks the centre-of-mass transform,
    /// which no held table exercises.
    pub fn with_uncorrelated_emission(mut self, mt: i32, law: UncorrelatedEmission) -> Self {
        let Some(slot) = self.continuum.uncorrelated.iter_mut().find(|(m, _)| *m == mt) else {
            return self;
        };
        slot.1 = Some(law);
        match mt {
            91 => self.continuum.mt91 = None,
            16 => self.continuum.mt16 = None,
            17 => self.continuum.mt17 = None,
            _ => {}
        }
        self
    }

    /// The **uncorrelated MF=4 + MF=5** emission law for `mt` (91, 16 or 17),
    /// present only on evaluations that carry no MF=6 for that reaction.
    ///
    /// A nuclide never has both this and [`continuum_law`](Self::continuum_law)
    /// for one MT — MF=6 is preferred wherever it exists, which is what ACER
    /// does. `None` from *both* is the signal to keep the Weisskopf evaporation
    /// stand-in, and now genuinely means the evaluation supplies no law at all
    /// rather than "this port did not look".
    pub fn uncorrelated_law(&self, mt: i32) -> Option<&UncorrelatedEmission> {
        self.continuum
            .uncorrelated
            .iter()
            .find(|(m, _)| *m == mt)
            .and_then(|(_, l)| l.as_ref())
    }

    /// Whether this nuclide's MT=91 continuum inelastic uses the **evaluated**
    /// MF=6 law rather than the Weisskopf stand-in — a diagnostic for V&V
    /// programs that price one against the other.
    pub fn has_evaluated_continuum(&self) -> bool {
        self.continuum.mt91.is_some()
    }

    pub fn xs_at_energy(&self, e: f64, temp_k: f64) -> MicroXS {
        if let Some(data) = self.other_temperature(e, temp_k) {
            return data.xs_at_energy(e, temp_k);
        }
        let base = self.base_xs_at_energy(e, temp_k);
        // Below the S(α,β) cutoff, the bound-atom thermal law replaces the
        // free-gas elastic channel entirely. The replacement is the *sum* of
        // both bound channels — σ_inel(E) + σ_el(E) — not σ_inel alone: for a
        // crystalline moderator such as graphite the coherent-elastic (Bragg)
        // channel is ~90 % of thermal scattering at 0.0253 eV, so substituting
        // only the inelastic part would drop the dominant channel and leave the
        // nuclide with less scattering than the free gas it replaced (bead
        // `op-nhoa`). For light water σ_el ≡ 0 and this reduces exactly to the
        // previous behaviour.
        //
        // Keep absorption/fission/inelastic/(n,2n) from the base evaluation and
        // swap the scattering cross section, then rebuild the total.
        if let Some(th) = &self.thermal {
            let f = self.sab_fraction();
            let sab = f * th.total_xs(e);
            if sab > 0.0 {
                let mut x = base;
                // GitHub #463 item 11: OpenMC corrects the tabulated total,
                // `total + thermal - sab_frac * elastic` (`nuclide.cpp:857`),
                // instead of rebuilding it from channels.
                x.total = base.total + sab - f * base.elastic;
                x.elastic = sab + (1.0 - f) * base.elastic;
                return x;
            }
        }
        base
    }

    /// **Total microscopic cross section only** — the hot path.
    ///
    /// # Why this exists
    ///
    /// [`xs_at_energy`](Self::xs_at_energy) fills every channel eagerly. On the
    /// `Pointwise` tier that is **~46 separate grid evaluations** for U-235 or
    /// U-238: MT=1, MT=2, MT=18, all 40 inelastic levels, MT=16, MT=17, MT=5
    /// and the MT=27 absorption. The transport loop's *flight-distance* step
    /// (`transport_csg.rs`, `materials[m].macro_xs(..).total`) reads exactly
    /// one of those and discards the rest, once per nuclide per sample.
    ///
    /// Above the S(α,β) cutoff the total is simply **MT=1**, already tabulated
    /// — so the other 45 evaluations are pure waste there. This returns that
    /// one number.
    ///
    /// # It is not a shortcut through the physics
    ///
    /// Below the cutoff the bound-atom law *replaces* the elastic channel and
    /// the total is **rebuilt** as `absorption + inelastic + n2n + σ_sab`
    /// (see [`xs_at_energy`](Self::xs_at_energy)). There is no cheaper correct
    /// answer there, so this does the full evaluation. The value is identical
    /// either way — this changes only how much work is done to reach it, never
    /// what it is.
    ///
    /// # It is NOT unresolved-resonance aware
    ///
    /// [`xs_at_energy_urr`](Self::xs_at_energy_urr) samples a probability-table
    /// band and **replaces** the total; this returns the infinitely-dilute one,
    /// exactly as `xs_at_energy` does. That matches what
    /// [`Material::macro_xs_total`](crate::material::material::Material::macro_xs_total)
    /// has always returned. ~~With URR tables attached the flight-distance
    /// path and the collision path use **different totals** in the unresolved
    /// range. That predates this function and is dormant while URR defaults
    /// off.~~ **CORRECTED 2026-09-29 (GitHub #407):** URR has been on by
    /// default since 2026-09-20, so this was not dormant, and the transport
    /// kernels now use [`Self::band_total`] for flight, nuclide choice and the
    /// reaction alike, as OpenMC does. This function stays the smooth
    /// (infinitely-dilute) total, for callers that want exactly that.
    pub fn total_at_energy(&self, e: f64, temp_k: f64) -> f64 {
        if let Some(data) = self.other_temperature(e, temp_k) {
            return data.total_at_energy(e, temp_k);
        }
        // The bound-atom override needs channels the fast path does not
        // compute, so the full evaluation is unavoidable when it is in play.
        //
        // The rebuild is spelled out rather than delegated to
        // `xs_at_energy`, which would evaluate `th.total_xs(e)` a SECOND time
        // — once in this guard and once inside. A thermal moderator is hit on
        // most collisions in a water lattice, so that duplicate S(a,b)
        // interpolation is paid in the hottest place there is.
        //
        // It must stay in lockstep with `xs_at_energy`'s own rebuild.
        // `tests/total_fast_path_matches_full.rs` asserts the two are exactly
        // equal, including through the cutoff, so a drift fails immediately
        // rather than shifting k quietly.
        if let Some(th) = &self.thermal {
            let f_sab = self.sab_fraction();
            let sab = f_sab * th.total_xs(e);
            if sab > 0.0 {
                // Item 11: `total + thermal - elastic`, two section lookups
                // where the channel rebuild needed ~46.
                let (total, elastic) = match &self.xs {
                    XsSource::Pointwise { recon, index, grid, cols, .. }
                        if self.multipole_at(e).is_none() =>
                    {
                        // gh:#2154: the total and elastic columns, as
                        // `table_xs_at_energy` reads them.
                        let j = self.locate_on(grid, e);
                        match crate::material::log_grid::grid_position(grid, e, j) {
                            Some((i, f)) => {
                                let c = cols.get_or_build(|| self.build_xs_columns());
                                ((1.0 - f) * c[i][0] + f * c[i + 1][0], (1.0 - f) * c[i][1] + f * c[i + 1][1])
                            }
                            None => (eval_loc(recon, grid, index.mt1, e, j), eval_loc(recon, grid, index.mt2, e, j)),
                        }
                    }
                    _ => {
                        let b = self.base_xs_at_energy(e, temp_k);
                        (b.total, b.elastic)
                    }
                };
                return total + sab - f_sab * elastic;
            }
        }
        if let Some(w) = self.multipole_at(e) {
            return w.evaluate(e, temp_k).total();
        }
        match &self.xs {
            XsSource::Pointwise { recon, index, grid, cols, .. } => {
                // gh:#2154: the tabulated total column, as `table_xs_at_energy`.
                let j = self.locate_on(grid, e);
                match crate::material::log_grid::grid_position(grid, e, j) {
                    Some((i, f)) => {
                        let c = cols.get_or_build(|| self.build_xs_columns());
                        (1.0 - f) * c[i][0] + f * c[i + 1][0]
                    }
                    _ => eval_loc(recon, grid, index.mt1, e, j),
                }
            }
            // The LOW tier already carries a tabulated total; its `MicroXS`
            // construction is a handful of field copies, not 46 searches, so
            // there is nothing to gain from a separate path.
            _ => self.base_xs_at_energy(e, temp_k).total,
        }
    }

    /// The total cross section \[b\] used to choose this nuclide as a
    /// collision partner at energy `e` \[eV\] and temperature `temp_k` \[K\].
    ///
    /// `xs_at_energy(e, temp_k).total` on [`SpeedTier::Standard`], the
    /// unoptimized reference, which evaluates every channel to read one;
    /// [`Self::total_at_energy`] on the faster tiers, which computes only the
    /// total and equals it exactly (pinned by
    /// `tests/total_fast_path_matches_full.rs`).
    pub(crate) fn selection_total(&self, e: f64, temp_k: f64) -> f64 {
        if let Some(data) = self.other_temperature(e, temp_k) {
            return data.selection_total(e, temp_k);
        }
        if self.speed.indexed_lookup() {
            self.total_at_energy(e, temp_k)
        } else {
            self.xs_at_energy(e, temp_k).total
        }
    }

    /// Microscopic cross sections **before** any S(α,β) thermal override — the
    /// raw free-gas / CE evaluation from the underlying [`XsSource`]. Split out so
    /// [`xs_at_energy`](Self::xs_at_energy) can layer the bound-atom thermal
    /// treatment on top without duplicating the two data-tier arms.
    //
    // (helper below the impl: `absorption_mt27`)
    fn base_xs_at_energy(&self, e: f64, temp_k: f64) -> MicroXS {
        // GitHub #948: a pointwise nuclide with multipole data answers from it
        // inside its range at the lookup temperature, as upstream's
        // `Nuclide::calculate_xs` (`src/nuclide.cpp:620-650`).
        if let Some(w) = self.multipole_at(e) {
            return self.multipole_micro(w, e, temp_k);
        }
        self.table_xs_at_energy(e, temp_k)
    }

    /// The cross-section tables' own answer (the LOW tier's WMP + fast
    /// groups, or the pointwise sections), bypassing any attached multipole
    /// set: [`Self::base_xs_at_energy`] without the GitHub #948 branch.
    /// The union-grid position of `e` for this nuclide's tier (gh:#2154):
    /// OpenMC's log index on [`SpeedTier::Fast`], a plain search on the
    /// others. The same `j` either way, so every tier gives the same value.
    fn locate_on(&self, grid: &UnionGrid, e: f64) -> Option<usize> {
        if self.speed.indexed_lookup() {
            grid.locate(e)
        } else {
            grid.locate_searched(e)
        }
    }

    /// The indexed per-reaction lookup (each channel evaluated at `e`), the
    /// values [`Self::build_xs_columns`] tabulates at the grid points.
    fn table_xs_per_reaction(&self, e: f64) -> MicroXS {
        let XsSource::Pointwise { recon, inel, index, grid, .. } = &self.xs else {
            return MicroXS::default();
        };
        let j = self.locate_on(grid, e);
        let total = eval_loc(recon, grid, index.mt1, e, j);
        let elastic = eval_loc(recon, grid, index.mt2, e, j);
        let fission = eval_loc(recon, grid, index.mt18, e, j);
        let inelastic: f64 = inel.iter().map(|l| eval_loc(recon, grid, Some(l.section), e, j)).sum();
        MicroXS {
            total,
            elastic,
            fission,
            absorption: absorption_mt27_indexed(recon, index, grid, j, fission, e),
            inelastic,
            n2n: eval_loc(recon, grid, index.mt16, e, j),
            n3n: eval_loc(recon, grid, index.mt17, e, j),
            mt5: eval_loc(recon, grid, index.mt5, e, j),
            other: self.other_xs(recon, Some((grid, j)), e),
            nu_fission: self.nu_fission_openmc(recon, Some((grid, j)), index.mt18, e, fission),
        }
    }

    /// The columns of [`crate::material::log_grid::XsColumns`]: every
    /// channel at every union energy (gh:#2154, OpenMC's `create_derived`).
    fn build_xs_columns(&self) -> Vec<[f64; crate::material::log_grid::N_XS_COLUMNS]> {
        let XsSource::Pointwise { grid, .. } = &self.xs else {
            return Vec::new();
        };
        grid.energy()
            .iter()
            .map(|&ek| {
                let x = self.table_xs_per_reaction(ek);
                [x.total, x.elastic, x.fission, x.absorption, x.inelastic, x.n2n, x.n3n, x.mt5]
            })
            .collect()
    }

    fn table_xs_at_energy(&self, e: f64, temp_k: f64) -> MicroXS {
        match &self.xs {
            XsSource::Core { e_max, wmp, fast } => {
                if e <= *e_max {
                    let x = wmp.evaluate(e, temp_k);
                    MicroXS {
                        total: x.total(),
                        elastic: x.scatter,
                        fission: x.fission,
                        absorption: x.absorption,
                        inelastic: 0.0, // LOW tier lumps inelastic into elastic
                        n2n: 0.0,       // LOW tier lumps (n,2n) into elastic (no group column yet)
                        mt5: 0.0,       // LOW tier: no per-MT data
                        other: 0.0,
                        n3n: 0.0,       // ditto (n,3n)
                        nu_fission: x.fission * self.nu_bar(e),
                    }
                } else if let Some(mg) = fast {
                    let m = mg.micro(e);
                    // The group `total` already contains inelastic, so carve it out
                    // as the non-elastic, non-absorption remainder. This lets the
                    // LOW tier down-scatter inelastically (evaporation law) instead
                    // of lumping that energy loss into elastic. Clamp at 0 to absorb
                    // group-collapse rounding where the channels slightly over-sum.
                    let inelastic = (m.total - m.elastic - m.fission - m.capture).max(0.0);
                    MicroXS {
                        total: m.total,
                        elastic: m.elastic,
                        fission: m.fission,
                        absorption: m.capture + m.fission,
                        inelastic,
                        n2n: 0.0, // LOW tier: (n,2n) still lumped in the group total
                        mt5: 0.0, // LOW tier: no per-MT data
                        other: 0.0,
                        n3n: 0.0,
                        nu_fission: m.nu_fission,
                    }
                } else {
                    // No fast set ⇒ the WMP spans the whole sublibrary; clamp.
                    let x = wmp.evaluate(*e_max, temp_k);
                    MicroXS {
                        total: x.total(),
                        elastic: x.scatter,
                        fission: x.fission,
                        absorption: x.absorption,
                        inelastic: 0.0,
                        n2n: 0.0,
                        mt5: 0.0, // LOW tier: no per-MT data
                        other: 0.0,
                        n3n: 0.0,
                        nu_fission: x.fission * self.nu_bar(e),
                    }
                }
            }
            XsSource::Pointwise {
                recon, index, grid, cols, ..
            } => {
                // gh:#2154: OpenMC's lookup, one interpolation of the
                // tabulated columns at the grid position (`calculate_xs`).
                let j = self.locate_on(grid, e);
                if let Some((i, f)) = crate::material::log_grid::grid_position(grid, e, j) {
                    let c = cols.get_or_build(|| self.build_xs_columns());
                    let [total, elastic, fission, absorption, inelastic, n2n, n3n, mt5] =
                        crate::material::log_grid::interpolate_columns(c, i, f);
                    return MicroXS {
                        total,
                        elastic,
                        fission,
                        absorption,
                        inelastic,
                        n2n,
                        n3n,
                        mt5,
                        other: self.other_xs(recon, Some((grid, j)), e),
                        nu_fission: self.nu_fission_openmc(recon, Some((grid, j)), index.mt18, e, fission),
                    };
                }
                self.table_xs_per_reaction(e)
            }
        }
    }

    /// Sample which inelastic scattering channel a collision at energy `e` \[eV\]
    /// takes, proportional to each channel's cross section at `e`.
    ///
    /// Returns an [`Inelastic::Level`] carrying the level's Q-value for a discrete
    /// level (MT=51…90), or [`Inelastic::Continuum`] for the MT=91 continuum.
    ///
    /// The HIGH (`Pointwise`) tier resolves individual levels from the
    /// reconstructed MT sections. The LOW (`Core`/group) tier carries no per-level
    /// data — its [`MicroXS::inelastic`] is the group remainder `total − elastic −
    /// fission − capture` — so this returns `Continuum` for it, and the transport
    /// kernel applies the Weisskopf evaporation energy-loss law. An empty-level
    /// call likewise defaults to `Continuum`.
    pub fn sample_inelastic(&self, e: f64, seed: &mut u64) -> Inelastic {
        self.sample_inelastic_at(e, None, seed)
    }

    /// [`Self::sample_inelastic`] with the level chosen by `cutoff` (measured from
    /// the start of the inelastic block, in barn) instead of a fresh draw: OpenMC
    /// `scatter()` walks `index_inelastic_scatter_` against the SAME cutoff that
    /// chose the group (`prob < cutoff` continues; the first `prob >= cutoff`
    /// wins). `None` draws `prn * total` (legacy).
    pub fn sample_inelastic_at(&self, e: f64, cutoff: Option<f64>, seed: &mut u64) -> Inelastic {
        let XsSource::Pointwise { recon, inel, grid, .. } = &self.xs else {
            return Inelastic::Continuum { q: 0.0 };
        };
        // `SpeedTier::Fast` evaluates each level by its stored position, at
        // one union-grid position for all of them (gh:#1295), rather than
        // searching for it; the value is the same either way.
        let indexed = true; // gh:#2154: every tier reads the grid (OpenMC's method)
        let j = if indexed { self.locate_on(grid, e) } else { None };
        let level_xs = |l: &InelasticLevel| {
            if indexed {
                eval_loc(recon, grid, Some(l.section), e, j)
            } else {
                eval_mt_x(recon, l.mt, e)
            }
        };
        let total: f64 = inel.iter().map(level_xs).sum();
        if !(total > 0.0) {
            return Inelastic::Continuum { q: 0.0 };
        }
        let (xi, upstream) = match cutoff {
            Some(c) => (c, true),
            None => (prn(seed) * total, false),
        };
        let mut cum = 0.0;
        for l in inel {
            cum += level_xs(l);
            if (upstream && cum >= xi) || (!upstream && xi < cum) {
                return if l.continuum {
                    Inelastic::Continuum { q: l.q }
                } else {
                    Inelastic::Level {
                        q: l.q,
                        mt: l.mt.number(),
                    }
                };
            }
        }
        Inelastic::Continuum { q: 0.0 }
    }

    /// Sample an elastic scattering cosine in the **centre-of-mass frame** at
    /// incident energy `e` \[eV\], returning `Some(mu_cm)` for anisotropic elastic
    /// or `None` when the distribution is isotropic (the caller then falls back to
    /// isotropic-CM elastic). Both fidelity tiers scatter forward:
    ///
    /// - **HIGH (`Pointwise`):** the full ENDF MF=4 tabulated distribution. Ported
    ///   from OpenMC `AngleDistribution::sample` (`src/distribution_angle.cpp`):
    ///   locate the incident-energy bin with interpolation factor `r`, pick the
    ///   lower or upper tabulated distribution by `r > ξ` (statistical
    ///   interpolation), then invert its cosine CDF — [`sample_tabular_mu`], itself
    ///   a port of `Tabular::sample_unbiased`.
    /// - **LOW (`Core`/group):** only the per-group **mean cosine** μ̄ is stored
    ///   (baked from MF=4 into the fast MGXS). Above `e_max` the group μ̄ drives a
    ///   maximum-entropy exponential angular law [`sample_exponential_mu`], which
    ///   reproduces μ̄ exactly and stays valid for the strongly forward-peaked
    ///   high-energy groups (where μ̄ ≫ 1/3 breaks the usual P1 law). Below `e_max`
    ///   (WMP resonance range) elastic is treated as isotropic (`None`).
    ///
    /// The cosines are in the CM frame (ENDF LCT=2), matching
    /// [`crate::physics::scatter::two_body_scatter_with_mu`].
    pub fn sample_elastic_mu_cm(&self, e: f64, seed: &mut u64) -> Option<f64> {
        let elastic_angular = match &self.xs {
            XsSource::Pointwise {
                elastic_angular, ..
            } => elastic_angular,
            // LOW tier: forward-scatter off the group mean cosine above `e_max`.
            XsSource::Core { e_max, fast, .. } => {
                if e <= *e_max {
                    return None; // resonance range: treat as isotropic-CM
                }
                let mubar = fast.as_ref()?.micro(e).mubar;
                if mubar.abs() < 1.0e-4 {
                    return None; // effectively isotropic
                }
                return Some(sample_exponential_mu(mubar, prn(seed)));
            }
        };
        sample_mf4_mu_cm(elastic_angular, e, seed)
    }

    /// Sample a **discrete inelastic** (MT=51…90) scattering cosine in the
    /// **centre-of-mass frame** at incident energy `e` \[eV\], returning
    /// `Some(mu_cm)` when this nuclide carries an MF=4 distribution for that
    /// level, or `None` when it does not — the caller then falls back to
    /// isotropic-CM, which is what this crate did for *every* inelastic
    /// collision before bead `op-tm9f`.
    ///
    /// # Why this matters
    ///
    /// Sampling inelastic isotropically makes `⟨μ⟩` too small, so the transport
    /// cross section `Σ_tr = Σ_t(1 − ⟨μ⟩)` comes out too large, the diffusion
    /// coefficient too small, leakage too low and `k` too high. On Godiva —
    /// 55.8 % leakage — inelastic is 14.8 % of all scattering with a measured
    /// `⟨μ_lab⟩ = 0.0254`, and treating it as isotropic was priced at roughly
    /// **+181 pcm** against OpenMC on identical data.
    ///
    /// # Frame
    ///
    /// The cosine is in the **CM frame** (ENDF `LCT = 2`, which is what U-235
    /// and U-238 carry for every level in ENDF/B-VIII.0), so it goes straight to
    /// [`two_body_scatter_with_mu`](crate::physics::scatter::two_body_scatter_with_mu)
    /// alongside the level's `Q`.
    ///
    /// Returns `None` on the LOW (`Core`) tier, which carries no per-level data.
    pub fn sample_inelastic_mu_cm(&self, mt: i32, e: f64, seed: &mut u64) -> Option<f64> {
        let XsSource::Pointwise {
            inelastic_angular, ..
        } = &self.xs
        else {
            return None;
        };
        let mt = u32::try_from(mt).ok()?;
        let i = inelastic_angular
            .binary_search_by_key(&mt, |(m, _)| *m)
            .ok()?;
        sample_mf4_mu_cm(&inelastic_angular[i].1, e, seed)
    }

    /// Sample a bound-atom S(α,β) thermal scatter at incident energy `e` \[eV\],
    /// returning `Some((e_out, mu_lab))` — a **laboratory-frame** outgoing energy
    /// \[eV\] and scattering cosine — when this nuclide carries a
    /// [`ThermalScattering`] table and `e` is below its cutoff, or `None`
    /// otherwise (the caller then falls back to free-gas / anisotropic elastic).
    ///
    /// Because the S(α,β) secondary distribution is tabulated in the lab frame,
    /// the returned cosine is applied directly (`rotate_direction`) with **no**
    /// CM→lab transform — unlike [`sample_elastic_mu_cm`](Self::sample_elastic_mu_cm),
    /// whose cosine is in the CM frame. The outgoing energy may exceed the
    /// incident energy (thermal up-scatter), which is exactly what drives the
    /// spectrum to a Maxwellian.
    ///
    /// For a scatterer with a thermal **elastic** channel (graphite, ZrH) the
    /// draw first chooses elastic vs inelastic in proportion to their cross
    /// sections; an elastic scatter returns `e_out == e` and only redirects the
    /// neutron. See [`ThermalScattering::sample`].
    pub fn sample_thermal(&self, e: f64, seed: &mut u64) -> Option<(f64, f64)> {
        self.thermal.as_ref().and_then(|th| th.sample(e, seed))
    }

    /// The elastic-scattering **mean cosine** μ̄ (CM frame) this nuclide's data
    /// carries at incident energy `e` \[eV\], as a plain `f64` value — the
    /// tabulation seam the GPU collision kernel needs (it cannot evaluate the full
    /// MF=4 angular distribution on device, so it drives elastic anisotropy from
    /// this single moment via the maximum-entropy exponential-μ law, exactly like
    /// [`sample_elastic_mu_cm`](Self::sample_elastic_mu_cm)'s LOW-tier arm).
    ///
    /// Per tier:
    ///
    /// - **LOW (`Core`) below `e_max`** — the WMP resonance range is
    ///   isotropic-CM, so this is `0.0`, which is the `⟨μ⟩` of a flat
    ///   distribution and therefore the right answer rather than a fallback.
    /// - **LOW (`Core`) above `e_max`** — the fast-group mean cosine
    ///   `fast.micro(e).mubar`, the same value [`sample_elastic_mu_cm`] feeds to
    ///   [`sample_exponential_mu`].
    /// - **HIGH (`Pointwise`)** — the **evaluation's own** MF=4 mean cosine, by
    ///   quadrature over the tabulated distribution (i.e. exactly
    ///   [`elastic_mubar_cm`](Self::elastic_mubar_cm)).
    ///
    /// This is the forward-elastic lever that sets a bare fast sphere's leakage,
    /// so the GPU path must reproduce it.
    ///
    /// # It used to return `0.0` on the HIGH tier, and that was GitHub #189
    ///
    /// The `Pointwise` arm returned a hard `0.0` at every energy, on **the tier
    /// every V&V case in this workspace runs**, while `sample_elastic_mu_cm` read
    /// the same nuclide's same MF=4 law and gave up to `+0.91` (U-238 at
    /// 14 MeV). CPU transport was unaffected — it calls the sampler, not this —
    /// but it meant **the GPU and CPU paths modelled different elastic physics**,
    /// and the discrepancy was invisible from the API: `0.0` and `0.91` are the
    /// same type, and the caveat lived in a comment on the match arm.
    ///
    /// The single-moment reduction the GPU kernel makes is still an
    /// approximation — a maximum-entropy exponential-μ law cannot reproduce a
    /// tabulated MF=4 distribution in full — but it now reproduces its **first
    /// moment**, which is the moment `Σ_tr = Σ_t(1 − ⟨μ⟩)` and hence leakage
    /// depends on. Feeding it zero instead did not approximate the distribution;
    /// it discarded the term.
    pub fn elastic_mubar(&self, e: f64) -> f64 {
        match &self.xs {
            XsSource::Core { e_max, fast, .. } => {
                if e <= *e_max {
                    return 0.0; // resonance range: isotropic-CM
                }
                fast.as_ref().map(|mg| mg.micro(e).mubar).unwrap_or(0.0)
            }
            XsSource::Pointwise {
                elastic_angular, ..
            } => elastic_angular.mean_cosine(e),
        }
    }

    /// The **ENDF MF=4 mean elastic cosine** in the CM frame at incident energy
    /// `e` \[eV\], read straight off the tabulated distribution by quadrature —
    /// `0.0` when the nuclide has no MF=4 data (genuinely isotropic) or is on the
    /// LOW tier.
    ///
    /// This is **not** [`elastic_mubar`](Self::elastic_mubar), which reports the
    /// per-group mu-bar of the LOW-tier fast MGXS and deliberately returns `0.0`
    /// for a pointwise nuclide because the GPU kernel treats pointwise elastic as
    /// isotropic-CM (GitHub #189). This one answers a different question: what
    /// does the CPU transport path's own angular data say?
    ///
    /// It exists so [`sample_elastic_mu_cm`](Self::sample_elastic_mu_cm) has an
    /// independent oracle. The sampler locates an incident-energy bin, picks a
    /// table by statistical interpolation and inverts a cosine CDF; this
    /// integrates the same tabulated distribution directly. They must agree, and
    /// if they do not, the sampler is wrong — a check no comparison against an
    /// external library can make, because both sides here come from one tape.
    ///
    /// A second, cruder use: a non-zero value proves the MF=4 data was parsed at
    /// all. That matters when *pricing* anisotropy by switching it off, where a
    /// null result has to be distinguished from a switch that did nothing.
    pub fn elastic_mubar_cm(&self, e: f64) -> f64 {
        match &self.xs {
            XsSource::Pointwise {
                elastic_angular, ..
            } => elastic_angular.mean_cosine(e),
            XsSource::Core { .. } => 0.0,
        }
    }

    /// Any reconstructed MF=3 reaction cross section \[barn\] at `e` \[eV\], by
    /// **MT number**, or `None` on the LOW tier or for an MT this evaluation has
    /// no section for.
    ///
    /// A general diagnostic accessor: the transport kernel branches on a fixed
    /// set of channels, and this is how a test asks what the evaluation says
    /// about the ones it does *not* branch on. Used by
    /// `tests/channel_branching_consistency.rs` to name the collisions that fall
    /// outside the kernel's partition above ~5 MeV instead of reporting only
    /// that some barns are missing.
    pub fn reaction_xs(&self, mt: i32, e: f64) -> Option<f64> {
        let XsSource::Pointwise { recon, .. } = &self.xs else {
            return None;
        };
        let r = njoy_outram_park_fork::MtReaction::from_any(mt);
        Some(eval_mt_x(recon, r, e))
    }

    /// The tabulated cross section of `mt` at `e`, interpolated as OpenMC's
    /// `Reaction::xs` does, `(1 - f) y[i] + f y[i + 1]`; zero where the
    /// reaction is not carried or `e` is outside its table.
    pub(crate) fn tabulated_xs(&self, mt: i32, e: f64) -> f64 {
        match self.derived_xs.iter().find(|(m, _)| *m == mt) {
            Some((_, pairs)) => interpolate_xs(pairs, e).unwrap_or(0.0),
            None => self.urr_competition_xs(mt, e).unwrap_or(0.0),
        }
    }

    /// The cross section of the reaction a probability table's `ILF` names,
    /// read and interpolated as OpenMC does (`Nuclide::calculate_urr_xs`,
    /// `src/nuclide.cpp`: `(1 - f) * y[i] + f * y[i + 1]` on that reaction's
    /// own table), so it is that code's value bit for bit (gh:#2150). For
    /// MT=4 this is the lump's own table, not the sum of the levels. `None`
    /// when there is no such table, or `e` is outside its grid.
    fn urr_competition_xs(&self, mt: i32, e: f64) -> Option<f64> {
        let XsSource::Pointwise { recon, .. } = &self.xs else {
            return None;
        };
        interpolate_xs(&recon.sections[recon.section_index(MtReaction::from_any(mt))?].pairs, e)
    }

    /// The **partial cross section** of one inelastic channel `mt` \[barn\] at
    /// incident energy `e` \[eV\], as the transport kernel's own channel sampler
    /// sees it — or `None` on the LOW tier, which carries no per-level data, and
    /// for an `mt` this nuclide has no level for.
    ///
    /// # Why this is public
    ///
    /// The kernel decides *whether* a collision is inelastic from
    /// [`MicroXS::inelastic`] and *which level* from these partials, in two
    /// different places. Nothing structurally forces the two to describe the same
    /// partition, and when they do not the kernel enters the inelastic arm with
    /// one probability and distributes within it using another. That is a live
    /// candidate for the `op-os8x` spectral residual, and
    /// `tests/channel_branching_consistency.rs` needs this accessor to measure
    /// it. It is a diagnostic surface, not a transport hot path.
    pub fn inelastic_channel_xs(&self, mt: i32, e: f64) -> Option<f64> {
        let XsSource::Pointwise { recon, inel, .. } = &self.xs else {
            return None;
        };
        inel.iter()
            .find(|l| l.mt.number() == mt)
            .map(|l| eval_mt_x(recon, l.mt, e))
    }

    /// The **sum** of every inelastic channel's partial cross section \[barn\] at
    /// `e` \[eV\] — exactly the normalisation
    /// [`sample_inelastic`](Self::sample_inelastic) divides by.
    ///
    /// Compare against [`MicroXS::inelastic`]: they must agree, and
    /// `tests/channel_branching_consistency.rs` asserts it. `None` on the LOW
    /// tier.
    pub fn inelastic_channel_total(&self, e: f64) -> Option<f64> {
        let XsSource::Pointwise { recon, inel, .. } = &self.xs else {
            return None;
        };
        Some(inel.iter().map(|l| eval_mt_x(recon, l.mt, e)).sum())
    }

    /// Mean **centre-of-mass** scattering cosine `⟨μ⟩` of one discrete inelastic
    /// level (ENDF MT=51…90) at incident energy `e` \[eV\], linearly
    /// interpolated between the evaluation's tabulated incident energies.
    ///
    /// The analytic counterpart of
    /// [`sample_inelastic_mu_cm`](Self::sample_inelastic_mu_cm): that draws from
    /// the table, this integrates it. Returns `0.0` — the `⟨μ⟩` of an isotropic
    /// distribution — for a level with no MF=4 data, for an MT outside 51…90,
    /// and on the LOW (`Core`) tier.
    ///
    /// # Why this exists
    ///
    /// `⟨μ⟩` is the number a leakage error lives in: `Σ_tr = Σ_t(1 − ⟨μ⟩)`, so
    /// the diffusion coefficient and hence leakage from a bare assembly are set
    /// by it. Exposing it separately from the sampler lets the parse be checked
    /// against an external code's read of the same evaluation
    /// (`tests/inelastic_mubar_vs_openmc.rs`) without going through a sampler,
    /// and lets a transport-corrected group model take the P1 moment directly.
    ///
    /// **Linear interpolation is the correct comparison against OpenMC**, not a
    /// convenience: `AngleDistribution::sample` picks table `i` or `i+1` with
    /// probability `r`, so the expectation of its draw *is* the linear
    /// interpolation. Comparing against the nearest tabulated point instead
    /// shows differences that are an artefact of the comparison — a trap this
    /// crate's V&V record hit three times.
    pub fn inelastic_mubar_cm(&self, mt: i32, e: f64) -> f64 {
        let XsSource::Pointwise {
            inelastic_angular, ..
        } = &self.xs
        else {
            return 0.0;
        };
        let Ok(mt) = u32::try_from(mt) else {
            return 0.0;
        };
        match inelastic_angular.binary_search_by_key(&mt, |(m, _)| *m) {
            Ok(i) => inelastic_angular[i].1.mean_cosine(e),
            Err(_) => 0.0,
        }
    }

    /// **Diagnostic**: the inelastic channel table this nuclide samples from —
    /// `(MT number, Q-value [eV], is-continuum)` per channel, in tape order.
    ///
    /// Exposed so a test can reconstruct what the transport kernel does with an
    /// inelastic collision and check it against two-body energy balance. Empty on
    /// the LOW tier.
    pub fn inelastic_levels_table(&self) -> Vec<(u32, f64, bool)> {
        match &self.xs {
            XsSource::Pointwise { inel, .. } => inel
                .iter()
                .map(|l| (l.mt.number() as u32, l.q, l.continuum))
                .collect(),
            XsSource::Core { .. } => Vec::new(),
        }
    }

    /// **Diagnostic**: the tape's own lumped **MT=4** total-inelastic cross
    /// section \[barn\] at incident energy `e` \[eV\], and the number of resolved
    /// levels the transport path sums instead.
    ///
    /// ENDF requires `MT=4 = Σ MT=51…91` exactly — MT=4 is a *redundant* section,
    /// the evaluator's own sum of the partials. So this pair is an oracle for the
    /// inelastic channel that needs no second code: whatever
    /// [`xs_at_energy`](Self::xs_at_energy) reports as `MicroXS::inelastic` (the
    /// sum over the resolved levels) must equal the MT=4 value on the same tape at
    /// the same energy.
    ///
    /// The failure mode it is aimed at is the one this crate has already hit once,
    /// in [`absorption_mt27`]: the RECONR path linearises every MF=3 section as it
    /// appears on the tape and does **not** mark the redundant aggregates the way
    /// an ACE reader does, so a partial summed on top of a sum — or a section
    /// appearing twice — is silently double counting.
    ///
    /// Returns `(mt4_barns, n_levels)`; `(0.0, 0)` on the LOW tier, which carries
    /// no level structure.
    pub fn inelastic_mt4_and_levels(&self, e: f64) -> (f64, usize) {
        match &self.xs {
            XsSource::Pointwise { recon, inel, .. } => {
                (eval_mt_x(recon, MtReaction::Mt4Inelastic, e), inel.len())
            }
            XsSource::Core { .. } => (0.0, 0),
        }
    }

    /// **Diagnostic**: a copy of this nuclide with its resolved inelastic levels
    /// removed, so an inelastic collision scatters **elastically** instead.
    ///
    /// # What it actually changes
    ///
    /// Only the reaction *partition*, never the total. The transport kernel
    /// splits a collision on `absorption | inelastic | (n,2n) | elastic` shares of
    /// `MicroXS::total`; with no levels, `MicroXS::inelastic` is zero and that
    /// share falls through to the elastic branch. So the collision rate, the
    /// absorption and the fission are all untouched, and what is removed is the
    /// **excitation energy loss** — the neutron keeps the energy it would have
    /// left behind in the residual nucleus.
    ///
    /// That is the right knob for pricing inelastic scattering against a
    /// slowing-down residual: inelastic scattering's entire contribution to
    /// moderation is the energy it removes per collision, and this removes exactly
    /// that while holding everything else fixed.
    ///
    /// A LOW-tier (`Core`) nuclide is unchanged — its inelastic cross section is
    /// the group remainder rather than a level list, so there is nothing to drop.
    ///
    /// Deliberately the **wrong physics**; a measurement tool, not a model option.
    pub fn without_inelastic(mut self) -> Self {
        if let XsSource::Pointwise { inel, cols, .. } = &mut self.xs {
            inel.clear();
            cols.reset();
        }
        self
    }

    /// **Diagnostic**: a copy of this nuclide with its evaluated MF=6 LAW=1
    /// continuum emission laws discarded, so MT=91 and MT=16 fall back to the
    /// Weisskopf evaporation stand-in.
    ///
    /// # Why this exists
    ///
    /// An accuracy statement about the evaluated law ("it is the evaluation's
    /// own spectrum") bounds nothing. Running the same case twice with the law
    /// switched off bounds what it is *worth* — which is the only way to say
    /// whether reading MF=6 mattered. Used by
    /// `examples/godiva_mf6_continuum_ensemble.rs`.
    pub fn without_evaluated_continuum(mut self) -> Self {
        self.continuum = ContinuumLaws::default();
        self
    }

    /// **Diagnostic**: a copy of this nuclide whose elastic scattering is
    /// isotropic in the centre of mass, by discarding the ENDF MF=4 angular
    /// distribution.
    ///
    /// # Why this exists
    ///
    /// It prices anisotropic elastic scattering. A code-to-code residual can only
    /// be attributed to a mechanism that is *worth* enough to carry it, and an
    /// accuracy statement about a mechanism ("mu-bar is within 1 % of NJOY") says
    /// nothing about its worth. Running a case twice, once with the mechanism
    /// removed, does: the difference bounds everything that mechanism can be
    /// worth, every defect in it, known and unknown, together.
    ///
    /// Anisotropy is the mechanism most likely to be mispriced by this crate's
    /// existing checks, because the slowing-down verification that covers it
    /// (`xi/xi_0 = 1.000` on eight nuclides) spans 4 eV to 10 keV, and elastic
    /// scattering is isotropic in CM throughout that band. The anisotropy that
    /// matters is at MeV energies, where it is not checked.
    ///
    /// # What it does NOT do
    ///
    /// Nothing to the cross sections — only the angular law changes, so the
    /// collision *rate* is untouched and the two runs differ in exactly one
    /// thing. On a LOW-tier (`Core`) nuclide it is a no-op, because that tier
    /// carries only a per-group mean cosine and there is no tabulated
    /// distribution to drop.
    ///
    /// This is deliberately the **wrong physics**. It is a measurement tool, not
    /// a model option.
    pub fn with_isotropic_elastic(mut self) -> Self {
        if let XsSource::Pointwise {
            elastic_angular, ..
        } = &mut self.xs
        {
            *elastic_angular = Default::default();
        }
        self
    }

    /// The upper energy \[eV\] of this nuclide's continuous-energy (WMP) range —
    /// the CE↔MG seam below which elastic is isotropic-CM and above which the
    /// fast-group forward-elastic (μ̄) law applies.
    ///
    /// For the LOW (`Core`) tier this is the WMP `e_max`. For the HIGH
    /// (`Pointwise`) tier there is no seam (continuous-energy throughout), so this
    /// returns `f64::INFINITY` — every energy is "below the seam", i.e. the GPU
    /// path treats pointwise elastic as isotropic-CM (see [`elastic_mubar`](Self::elastic_mubar)).
    pub fn e_max_ev(&self) -> f64 {
        match &self.xs {
            XsSource::Core { e_max, .. } => *e_max,
            XsSource::Pointwise { .. } => f64::INFINITY,
        }
    }

    /// The highest energy \[eV\] this nuclide's data reaches, OpenMC's
    /// `grid_[t].energy.back()`. The embedded LOW tier has no grid and takes
    /// 20 MeV.
    pub(crate) fn data_energy_max(&self) -> f64 {
        match &self.xs {
            XsSource::Core { .. } => 20.0e6,
            XsSource::Pointwise { grid, .. } => grid.top_energy().unwrap_or(20.0e6),
        }
    }

    /// Sample a fission-neutron birth energy \[eV\] given the incident energy
    /// `e_in` \[eV\] of the neutron that induced the fission.
    ///
    /// Dispatches on the nuclide's χ representation ([`FissionSpectrum`]) — see
    /// [`sample_chi`] for the per-law algorithms. HIGH-tier nuclides carry
    /// whichever ENDF MF=5 law their tape uses (LF=1/7/9/11, or a mixture);
    /// everything else (LOW tier, or a tape this port doesn't yet reconstruct)
    /// falls back to the fixed thermal-Watt stand-in.
    ///
    /// This is the fission-source birth spectrum the k-eigenvalue driver banks with.
    ///
    /// # Delayed neutrons (GitHub #365 audit)
    ///
    /// When the nuclide carries delayed-neutron spectra
    /// ([`DelayedData::spectra`]) and they have not been ablated
    /// ([`Self::without_delayed_spectra`]), this is a port of OpenMC's
    /// `sample_fission_neutron` (`src/physics.cpp`):
    ///
    /// 1. With probability `beta = nu_d(E)/nu_t(E)` the neutron is **delayed**.
    /// 2. Its group `k` is drawn in proportion to `p_k(E)`.
    /// 3. `E'` is drawn from group `k`'s spectrum.
    ///
    /// Otherwise `E'` comes from the prompt χ. The number of neutrons is still
    /// `nu_t`, the total, as upstream. The extra variant costs one uniform per
    /// fission on such nuclides.
    ///
    /// Before this, every neutron came from the prompt χ, on both routes.
    pub fn sample_fission_energy(&self, e_in: f64, seed: &mut u64) -> f64 {
        self.sample_fission_energy_below(e_in, f64::INFINITY, seed)
    }

    /// [`sample_fission_energy`](Self::sample_fission_energy), resampling
    /// until the birth energy is below `e_cap` \[eV\] as well as below this
    /// nuclide's own data top. The transport kernels pass
    /// [`library_energy_max_ev`] of the run's nuclides, which is OpenMC's
    /// `data::energy_max[neutron]` (the lowest top energy of any loaded
    /// nuclide). GitHub #463 item 2.
    pub fn sample_fission_energy_below(&self, e_in: f64, e_cap: f64, seed: &mut u64) -> f64 {
        let e_chi = self.chi_incident_energy(e_in);
        // Under the prompt-only ablation (#262) no delayed neutron is produced,
        // so none is born with a delayed spectrum.
        if !self.delayed_spectra_ablated && !self.prompt_only {
            if let Some(d) = self.delayed.as_ref().filter(|d| !d.spectra.is_empty()) {
                // beta = nu_d/nu_t is part of the BIRTH distribution, so it is
                // evaluated where chi is (`e_chi`, which the chi-freeze hook
                // moves) and from the raw nu table (so the nu-freeze hook, an
                // ablation of production, does not move the birth spectrum).
                // With no hook in force this is exactly OpenMC's
                // nu_d(E)/nu_t(E).
                let nu_t = self.nu.at_openmc(e_chi);
                let nu_d = d.nu_delayed_at(e_chi);
                if nu_t > 0.0 && prn(seed) < nu_d / nu_t {
                    let n = d.spectra.len();
                    let total: f64 = (0..n).map(|k| d.group_fraction(k, e_chi)).sum();
                    let target = prn(seed) * total;
                    let mut acc = 0.0;
                    let mut group = n - 1;
                    for k in 0..n {
                        acc += d.group_fraction(k, e_chi);
                        if target < acc {
                            group = k;
                            break;
                        }
                    }
                    return self.resample_below_data_max(&d.spectra[group], e_chi, e_cap, seed);
                }
            }
        }
        self.resample_below_data_max(&self.chi, e_chi, e_cap, seed)
    }

    /// OpenMC's `sample_fission_neutron` (`src/physics.cpp:1081`, commit `8f79d9d0`),
    /// draw for draw: returns `(delayed group, E', direction)` for a fission
    /// neutron born from incident energy `e_in` and incident direction `u`.
    ///
    /// Order of draws (gh:#1386, #1444 d): (1) `prn < beta = nu_d/nu_t` (drawn
    /// even when `beta = 0`); (2) if delayed, `xi = prn * nu_d` picks the group by
    /// the cumulative group yields (the last group takes the remainder, as the
    /// upstream loop `for group = 1; group < n_precursor_`), then ONE draw for the
    /// emission time (`-log(prn)/lambda`; the value is not stored here, the draw
    /// is what keeps the stream aligned); (3) the angle-energy law of the chosen
    /// group: `mu = -1 + 2 prn` THEN the energy (`UncorrelatedAngleEnergy::sample`),
    /// resampled together while `E' >= min(e_cap, data top)`; (4)
    /// `rotate_angle(u, mu)` (one azimuth draw). The legacy order (direction
    /// first, then energy, delayed group from a separate draw) is
    /// [`Self::sample_fission_energy_below`] plus `isotropic_direction`.
    /// Sample OpenMC's `sample_fission()` partial-fission reaction index once
    /// per collision (before `create_fission_sites`). Single-MT nuclides draw
    /// nothing; partial-fission nuclides (e.g. U234 MT=19/20/21/38) draw once.
    /// Whether [`Self::sample_partial_fission_idx`] would choose among several
    /// fission reactions (OpenMC `has_partial_fission_`), so a caller inside the
    /// URR range can take the first one without a draw, as `sample_fission` does
    /// (`src/physics.cpp:594`, gh:#2150).
    pub fn sample_partial_fission_idx_is_mixture(&self) -> bool {
        matches!(&self.chi, FissionSpectrum::Mixture(parts) if parts.len() > 1)
    }

    pub fn sample_partial_fission_idx(&self, e_in: f64, seed: &mut u64) -> Option<usize> {
        let FissionSpectrum::Mixture(parts) = &self.chi else {
            return None;
        };
        if parts.len() <= 1 {
            return None;
        }
        let weights: Vec<f64> = parts
            .iter()
            .map(|(p_k, _)| tabulated1d_eval(e_in, &p_k.interp, &p_k.pairs))
            .collect();
        let total: f64 = weights.iter().sum();
        if !(total > 0.0) {
            let _ = prn(seed);
            return Some(0);
        }
        let xi = prn(seed) * total;
        let mut cum = 0.0;
        for (i, w) in weights.iter().enumerate() {
            cum += w;
            if xi < cum {
                return Some(i);
            }
        }
        Some(parts.len() - 1)
    }

    pub fn sample_fission_neutron_openmc(
        &self,
        e_in: f64,
        e_cap: f64,
        u: crate::geometry::position::Direction,
        seed: &mut u64,
    ) -> (Option<usize>, f64, crate::geometry::position::Direction) {
        self.sample_fission_neutron_openmc_partial(e_in, e_cap, u, None, seed)
    }

    /// Like [`Self::sample_fission_neutron_openmc`], reusing the partial-fission
    /// reaction already chosen by [`Self::sample_partial_fission_idx`].
    pub fn sample_fission_neutron_openmc_partial(
        &self,
        e_in: f64,
        e_cap: f64,
        u: crate::geometry::position::Direction,
        partial_idx: Option<usize>,
        seed: &mut u64,
    ) -> (Option<usize>, f64, crate::geometry::position::Direction) {
        let (group, e, dir, _) = self.sample_fission_neutron_openmc_timed(e_in, e_cap, u, partial_idx, seed);
        (group, e, dir)
    }

    /// [`Self::sample_fission_neutron_openmc_partial`] with the fourth value
    /// OpenMC subtracts from the parent's time to get a delayed neutron's birth
    /// time, `ln(prn) / lambda` of its precursor group (`sample_fission_neutron`,
    /// `src/physics.cpp:1111-1119`, v0.16.0): `0.0` for a prompt neutron.
    pub fn sample_fission_neutron_openmc_timed(
        &self,
        e_in: f64,
        e_cap: f64,
        u: crate::geometry::position::Direction,
        partial_idx: Option<usize>,
        seed: &mut u64,
    ) -> (Option<usize>, f64, crate::geometry::position::Direction, f64) {
        const MAX_SAMPLE: usize = 100_000;
        let e_chi = self.chi_incident_energy(e_in);
        let delayed = self
            .delayed
            .as_ref()
            .filter(|d| !d.spectra.is_empty() && !self.delayed_spectra_ablated && !self.prompt_only);
        let nu_t = self.nu.at_openmc(e_chi);
        let nu_d = delayed.map_or(0.0, |d| d.nu_delayed_at(e_chi));
        let beta = if nu_t > 0.0 { nu_d / nu_t } else { 0.0 };
        let mut group: Option<usize> = None;
        let mut decay = 0.0_f64;
        if prn(seed) < beta {
            let d = delayed.expect("beta > 0 implies delayed data");
            let n = d.spectra.len();
            let xi = prn(seed) * nu_d;
            let mut prob = 0.0;
            let mut g = n - 1;
            for k in 0..n.saturating_sub(1) {
                prob += nu_d * d.group_fraction(k, e_chi);
                if xi < prob {
                    g = k;
                    break;
                }
            }
            group = Some(g);
            let xi_t = prn(seed);
            if let Some(&lambda) = d.lambda.get(g) {
                if lambda > 0.0 {
                    decay = xi_t.r_ln() / lambda;
                }
            }
        }
        let spectrum = match (group, delayed) {
            (Some(g), Some(d)) => &d.spectra[g],
            _ => match (partial_idx, &self.chi) {
                (Some(idx), FissionSpectrum::Mixture(parts)) => {
                    &parts[idx.min(parts.len() - 1)].1
                }
                _ => &self.chi,
            },
        };
        let e_top = self.pointwise_energy_max_ev().unwrap_or(f64::INFINITY).min(e_cap);
        // A correlated prompt law gives the energy and its cosine together.
        let correlated = self.prompt_fission_correlated.as_ref().filter(|_| group.is_none());
        for _ in 0..MAX_SAMPLE {
            if let Some(law) = correlated {
                let (e, mu) = crate::physics::scatter::sample_continuum_branch(
                    law,
                    e_chi,
                    crate::physics::scatter::ContinuumAngularMode::Evaluated,
                    seed,
                );
                if e < e_top {
                    let dir = crate::physics::scatter::rotate_angle_openmc(u, mu, None, seed);
                    return (group, e, dir, decay);
                }
                continue;
            }
            let mu = match self.prompt_fission_angle.as_ref().filter(|_| group.is_none()) {
                Some(ang) => sample_mf4_mu_cm(ang, e_chi, seed)
                    .unwrap_or_else(|| -1.0 + 2.0 * prn(seed)),
                None => -1.0 + 2.0 * prn(seed),
            };
            let e = sample_chi(spectrum, e_chi, seed);
            if e < e_top {
                let dir = crate::physics::scatter::rotate_angle_openmc(u, mu, None, seed);
                return (group, e, dir, decay);
            }
        }
        panic!(
            "{}: fission energy resampled {MAX_SAMPLE} times without falling below the \
             data maximum {e_top:.4e} eV (OpenMC stops with the same error)",
            self.name
        );
    }

    /// Draw from `spectrum` at `e_chi` until the birth energy is below
    /// `min(e_cap, this nuclide's pointwise data top)`, as OpenMC's
    /// `sample_fission_neutron` does (`src/physics.cpp:1091-1109`: `if
    /// (site->E < data::energy_max[neutron]) break;`, fatal after
    /// `MAX_SAMPLE` = 100000 tries). GitHub #463 item 2; ~~no resampling~~
    /// until 2026-09-30. With no finite bound (a multipole nuclide and no cap)
    /// it is one draw, as before.
    fn resample_below_data_max(
        &self,
        spectrum: &FissionSpectrum,
        e_chi: f64,
        e_cap: f64,
        seed: &mut u64,
    ) -> f64 {
        const MAX_SAMPLE: usize = 100_000;
        let e_top = self.pointwise_energy_max_ev().unwrap_or(f64::INFINITY).min(e_cap);
        if !e_top.is_finite() {
            return sample_chi(spectrum, e_chi, seed);
        }
        for _ in 0..MAX_SAMPLE {
            let e = sample_chi(spectrum, e_chi, seed);
            if e < e_top {
                return e;
            }
        }
        panic!(
            "{}: fission energy resampled {MAX_SAMPLE} times without falling below the \
             data maximum {e_top:.4e} eV (OpenMC stops with the same error)",
            self.name
        );
    }

    /// The top of this nuclide's pointwise energy grid \[eV\] (the last MT=1
    /// point), or `None` for a multipole (`Core`) nuclide.
    pub fn pointwise_energy_max_ev(&self) -> Option<f64> {
        match &self.xs {
            XsSource::Pointwise { recon, index, .. } => index
                .mt1
                .and_then(|i| recon.sections[i].pairs.last().map(|&(e, _)| e)),
            XsSource::Core { .. } => None,
        }
    }

    /// This nuclide with delayed-neutron spectra **switched off**: every fission
    /// neutron, delayed included, is born with the prompt χ — the behaviour
    /// before GitHub #365's audit. The ablation arm for pricing the delayed
    /// spectra; the default applies them.
    pub fn without_delayed_spectra(mut self) -> Self {
        self.delayed_spectra_ablated = true;
        self
    }

    /// Replace this nuclide's fission data (total ν̄, prompt χ, delayed data) with
    /// explicit tables. **A V&V constructor**: it lets a differential test hand the
    /// port and the compiled OpenMC the same synthetic fission distribution
    /// (`tests/fission_neutron_vs_openmc_code_to_code.rs`, gh:#1444 d). Real
    /// nuclides get these from the evaluation ([`Self::from_ace`],
    /// [`Self::from_tape`]); nothing in transport calls this.
    pub fn with_fission_data(
        mut self,
        nu: NuBar,
        chi: FissionSpectrum,
        delayed: Option<DelayedData>,
    ) -> Self {
        self.nu = nu;
        self.chi = chi;
        self.delayed = delayed;
        self
    }

    /// Whether fission sampling applies delayed-neutron spectra: `true` when the
    /// nuclide carries them and they have not been ablated.
    pub fn applies_delayed_spectra(&self) -> bool {
        !self.delayed_spectra_ablated
            && self.delayed.as_ref().is_some_and(|d| !d.spectra.is_empty())
    }

    /// The native energy breakpoints \[eV\] this nuclide's cross-section data
    /// actually tabulates (or is defined on), restricted to `[e_min_ev, e_max_ev]`,
    /// returned **ascending** and **deduplicated** (strictly increasing).
    ///
    /// # What this is for
    /// A caller building a *union energy grid* over all nuclides in a material —
    /// mirroring OpenMC, where each nuclide carries its own native pointwise grid
    /// (`Nuclide::grid_[T].energy`, read at `src/nuclide.cpp:234`) and a single
    /// binary search, accelerated by an equal-logarithmic mapping grid layered on
    /// top (`src/nuclide.cpp:506`), serves every lookup. The union grid merges
    /// each nuclide's native breakpoints into one global sorted set so a lookup
    /// resolves real data features. This method exposes *this* nuclide's
    /// contribution — its genuine data nodes (section breakpoints, or structural
    /// window + group edges) rather than an arbitrary mesh — so the union lands
    /// nodes where σ(E) actually has structure.
    ///
    /// # Per-tier meaning of "native"
    /// - **LOW tier (`Core`, analytic WMP):** the windowed-multipole form has **no
    ///   native pointwise grid** — it is an *analytic* Doppler evaluation, smooth
    ///   between window edges. Its genuinely-native nodes are therefore only the
    ///   data's *structural* boundaries: (1) the WMP energy-**window edges** and
    ///   (2) the fast MGXS `group_bounds`, when a fast set is present. The windows
    ///   are uniform in `√E`, so window boundary `i` sits at sqrt-energy
    ///   `√e_min + i / inv_spacing`, i.e. energy `(√e_min + i / inv_spacing)²`,
    ///   for `i = 0..=windows.len()` (`windows.len() + 1` edges).
    ///   **Limitation, stated honestly:** these window edges are **not** resonance
    ///   peaks — between them the analytic Doppler shape is still smooth, so this
    ///   grid captures the data's structural boundaries, *not* resonance detail.
    ///   A caller wanting resonance resolution inside the WMP range must
    ///   additionally densify (the union-grid caller does so with a log backbone).
    /// - **HIGH tier (`Pointwise`):** the reconstructed MF=3 sections carry the
    ///   *true* native ENDF/reconstructed breakpoints. Every section's own energy
    ///   grid (`ReconrSection::pairs`, the energy of each `(E, σ)` pair) is
    ///   unioned — these are the real pointwise nodes σ(E) is tabulated on.
    ///
    /// # Thinning: explicit, and off by default
    /// - `thin_tol = None` (or `Some(0.0)`): sort, drop exactly equal
    ///   energies, and keep every distinct node in `[e_min_ev, e_max_ev]`.
    /// - `thin_tol = Some(tol)`: also drop a node `e` when
    ///   `|e - last| <= tol * max(|last|, 1.0)`, `last` being the last node
    ///   kept. The test is **absolute below 1 eV** (a spacing of `tol` eV) and
    ///   **relative above it**.
    ///
    /// Thinning a unionized grid follows Leppänen (2009) and the Serpent
    /// user's manual, §5.3; see [`thin_energy_nodes`] for the
    /// references and what has not been checked against them.
    ///
    /// The node rule is [`thin_energy_nodes`]. Every caller in the workspace
    /// passes `Some(1e-12)`, the rule the deleted `native_energy_grid` always
    /// applied (maintainer, 2026-11-26: "for all codes, we can use thinning
    /// of 1e-12, so nothing moves").
    ///
    /// **Thinning may discard a real breakpoint.** A dropped node is one at
    /// which `Sigma_t` can bend or step, so a grid built with `Some(tol)` is
    /// not covered by the pointwise upper-bound argument of
    /// [`crate::pebble_beds::delta_tracking::Majorant::bounding`], which
    /// needs every breakpoint as a node. `Majorant::from_materials` reaches
    /// this grid at `Some(1e-12)` through [`Self::majorant_breakpoints`].
    ///
    /// # Guarantees
    /// The result is finite, strictly ascending (binary-search interpolation
    /// downstream needs it), and clamped to `[e_min_ev, e_max_ev]`, with both
    /// endpoints included in either mode (one node when they are equal).
    /// Pure: no RNG, no I/O.
    ///
    /// # Errors
    /// [`NjoyError::InvalidInput`] for a negative or non-finite `thin_tol`,
    /// a non-finite endpoint, or `e_min_ev > e_max_ev`.
    ///
    /// # Reference
    /// J. Leppänen (2009), "Two practical methods for unionized energy grid
    /// construction in continuous-energy Monte Carlo neutron transport
    /// calculation", *Annals of Nuclear Energy* 36(7), 878-885: the
    /// unionized-grid construction this grid feeds. Not in the kovan corpus;
    /// whether the `1e-12` thinning matches the paper's method is not checked
    /// here. Added 2026-11-26 at the maintainer's request.
    ///
    /// # History
    /// ~~`native_energy_grid(e_min_ev, e_max_ev) -> Vec<f64>`, thinning at a
    /// fixed `1e-12`~~ **REMOVED 2026-11-26 (gh:#1827)** (maintainer: "just
    /// delete it, yes i want the result in, it's nicer"). Its node collection
    /// is this method's; it was reviewed at rung 3 (`fn:b11e6f88048217e3`,
    /// 2026-11-26). One difference: it could drop `e_max_ev` when a node lay
    /// within `1e-12` below it, despite documenting both endpoints as
    /// included; this method keeps `e_max_ev` and drops that node instead.
    pub fn native_energy_grid_with_thinning(
        &self,
        e_min_ev: f64,
        e_max_ev: f64,
        thin_tol: Option<f64>,
    ) -> Result<Vec<f64>, NjoyError> {
        let mut nodes: Vec<f64> = Vec::new();
        match &self.xs {
            XsSource::Core { wmp, fast, .. } => {
                // WMP window edges: uniform in √E. Edge i at (√e_min + i/inv_spacing)².
                // These are structural window boundaries, not resonance peaks.
                if wmp.inv_spacing > 0.0 {
                    let sqrt_emin = wmp.e_min.sqrt();
                    for i in 0..=wmp.windows.len() {
                        let s = sqrt_emin + i as f64 / wmp.inv_spacing;
                        nodes.push(s * s);
                    }
                }
                // Fast MGXS group boundaries, when a fast set is present.
                if let Some(mg) = fast {
                    nodes.extend_from_slice(&mg.group_bounds);
                }
            }
            XsSource::Pointwise { recon, .. } => {
                // The true native ENDF/reconstructed breakpoints: union every
                // reconstructed MF=3 section's own tabulated energy grid.
                for sec in &recon.sections {
                    nodes.extend(sec.pairs.iter().map(|&(e, _)| e));
                }
            }
        }
        thin_energy_nodes(nodes, e_min_ev, e_max_ev, thin_tol)
    }
    // reviewed 1012 hrs 06 dec 2026. SG Time,
    // this is basically a dispatcher for high fidelity data (pointwise XS) 
    // and low fidelity data (windowed muiltiple) 
    //
    // This is for majorant construction

    /// Every energy \[eV\] in `[e_min_ev, e_max_ev]` at which
    /// [`Self::total_upper_bound`] changes form, unsorted and possibly with
    /// duplicates: [`Self::native_energy_grid_with_thinning`] at `Some(1e-12)`
    /// (the pointwise section grids,
    /// or the WMP window edges and group bounds), the WMP pole peak energies
    /// `Re(p)^2` on the LOW tier, the range ends, window edges and pole peaks
    /// of WMP attached to a pointwise nuclide (GitHub #948), plus the S(alpha,beta)
    /// [`ThermalScattering::breakpoints`] and the URR table energies and range
    /// ends.
    ///
    /// Kept separate from the native grid on purpose: that grid is
    /// compared node for node against NJOY's (`u238_recon_fingerprint`,
    /// `u238_resonance_integral`), and the thermal and URR nodes are not part
    /// of a reconstructed section.
    ///
    /// Used by [`crate::pebble_beds::delta_tracking::Majorant::bounding`] to
    /// put a node wherever `Sigma_t` can bend or step, which is what makes the
    /// majorant a bound by construction on the pointwise and thermal parts
    /// (GitHub #585).
    ///
    /// # Panics
    /// On a non-finite or inverted band (`e_min_ev > e_max_ev`); see the
    /// justification in the body.
    pub fn majorant_breakpoints(&self, e_min_ev: f64, e_max_ev: f64) -> Vec<f64> {
        // Panic justified: the tolerance is a fixed valid constant, so this
        // fails only on a non-finite or inverted band, for which no breakpoint
        // list exists; every caller passes an ascending grid's ends.
        let mut v = match self.native_energy_grid_with_thinning(e_min_ev, e_max_ev, Some(1.0e-12)) {
            Ok(grid) => grid,
            Err(err) => panic!("majorant_breakpoints: {err}"),
        };
        // LOW tier: the WMP form has no pointwise grid, but every resonance
        // sits at a pole. A pole `p` in sqrt(E) space peaks near
        // `E = Re(p)^2`, so put a node there. Between poles the Doppler shape
        // is not piecewise linear, so this narrows the sampling gap rather
        // than closing it; the sampled envelope in `Majorant::bounding` and
        // its margin cover the rest, and `Majorant::audit` checks it.
        if let Some(w) = &self.multipole {
            v.extend(multipole::structural_nodes(w));
        }
        if let XsSource::Core { wmp, .. } = &self.xs {
            v.extend(
                wmp.poles
                    .iter()
                    .filter(|p| p.re > 0.0)
                    .map(|p| p.re * p.re)
                    .filter(|&e| e >= wmp.e_min && e <= wmp.e_max),
            );
        }
        if let Some(th) = &self.thermal {
            v.extend(th.breakpoints());
        }
        if let Some(u) = &self.urr {
            v.extend_from_slice(u.energies());
            v.push(u.e_low);
            v.push(u.e_high);
        }
        v.retain(|&e| e.is_finite() && e >= e_min_ev && e <= e_max_ev);
        v
    }
}

/// Clip `nodes` to `[e_min_ev, e_max_ev]`, add both endpoints, sort, and drop
/// duplicates: exactly equal energies always, and with `thin_tol = Some(tol)`
/// also any node within `tol * max(|last|, 1.0)` of the last kept one
/// (absolute below 1 eV, relative above). Non-finite nodes are dropped.
///
/// The endpoints survive thinning: when `e_max_ev` falls within `tol` of the
/// last kept node, it replaces that node rather than being dropped (unless
/// that node is `e_min_ev`, which stays). `Some(0.0)` is the same as `None`.
/// The rule behind [`Nuclide::native_energy_grid_with_thinning`].
///
/// # References
/// - J. Leppänen (2009), "Two practical methods for unionized energy grid
///   construction in continuous-energy Monte Carlo neutron transport
///   calculation", *Annals of Nuclear Energy* 36(7), 878-885: unionized-grid
///   construction, with thinning of near-duplicate points to bound the
///   grid's size.
/// - J. Leppänen, *Serpent: a Continuous-energy Monte Carlo Reactor Physics
///   Burnup Calculation Code, User's Manual*, VTT Technical Research Centre
///   of Finland (2015), §5.3 (section given by the maintainer, 2026-11-26):
///   thinning the unionized energy grid. In the input the tolerance is set
///   with the `set egrid` card (from memory, not re-checked here).
///
/// Neither is in the kovan corpus, and this rule has not been checked
/// against either one: whether Serpent's tolerance is relative everywhere,
/// where this one is absolute below 1 eV, is not verified here. The
/// `1e-12` every caller passes is this workspace's own value, not Serpent's
/// default. Added 2026-11-26 at the maintainer's request.
///
/// # Errors
/// [`NjoyError::InvalidInput`] for a negative or non-finite `thin_tol`, a
/// non-finite endpoint, or `e_min_ev > e_max_ev`.
pub fn thin_energy_nodes(
    mut nodes: Vec<f64>,
    e_min_ev: f64,
    e_max_ev: f64,
    thin_tol: Option<f64>,
) -> Result<Vec<f64>, NjoyError> {
    if !(e_min_ev.is_finite() && e_max_ev.is_finite() && e_min_ev <= e_max_ev) {
        return Err(NjoyError::InvalidInput(format!(
            "energy band [{e_min_ev}, {e_max_ev}] must be finite and ascending"
        )));
    }
    let tol = match thin_tol {
        None => 0.0,
        Some(t) if t.is_finite() && t >= 0.0 => t,
        Some(t) => {
            return Err(NjoyError::InvalidInput(format!(
                "thinning tolerance {t} must be finite and non-negative"
            )))
        }
    };
    nodes.retain(|&e| e.is_finite() && e >= e_min_ev && e <= e_max_ev);
    nodes.push(e_min_ev);
    nodes.push(e_max_ev);
    nodes.sort_by(|a, b| a.partial_cmp(b).expect("finite energies"));
    let mut grid: Vec<f64> = Vec::with_capacity(nodes.len());
    for e in nodes {
        match grid.last() {
            // human read and comment:
            // comparing current energy point in nodes with the latest 
            // energy point in the union grid vector
            //
            // if there is nothing in the grid, push the energy pt first
            None => grid.push(e),
            // if there is something existing in the grid,
            // then we compare with tolerance
            Some(&last) if e == last || (e - last).abs() <= tol * last.abs().max(1.0) => {
                // don't push to union grid if energy spacing is less 
                // than tolerance
            }
            // otherwise, push the energy pt 
            // note, there is a lack of a comma here, 
            // but commas are optional,
            //
            // basically, if the last result isn't fulfilled, ie 
            // energy difference is more than tolerance, then we push the energy 
            // coord to union grid
            Some(_) => grid.push(e),
        }
        // reviewed 13:46 06 dec 2026, Theodore ong
    }
    // Sorted with e_min_ev present, so grid[0] == e_min_ev. Only e_max_ev can
    // have been thinned away; put it back in place of its near neighbour.
    if grid.last() != Some(&e_max_ev) {
        if grid.len() > 1 {
            let n = grid.len();
            grid[n - 1] = e_max_ev;
        } else {
            grid.push(e_max_ev);
        }
    }
    Ok(grid)
}

/// An ACE-shaped table as this crate's cross sections, **by OpenMC's rules**
/// (gh:#2150), for both [`Nuclide::from_ace`] and `from_hdf5`:
///
/// - the total is the sum of the non-redundant reactions, added in MT order
///   (`Nuclide::create_derived`, `src/nuclide.cpp`), not ESZ's column;
/// - absorption (stored as MT=27) is the non-redundant disappearance and
///   fission reactions added the same way, so (n,p), (n,a) and the like come
///   from their levels, not from the separately rounded lumps MT=103-107;
/// - the MT=4 table is kept when the levels replace it as channels, for a
///   probability table that names it as the competing reaction.
fn ace_cross_sections(
    ace: &njoy_outram_park_fork::acer::ce_decode::CeNeutronAce,
) -> (ReconrResult, Vec<InelasticLevel>) {
    use njoy_outram_park_fork::acer::ce_decode::PARTIAL_FISSION_MTS;
    // ── Cross sections: ACE's grid becomes a ReconrResult ──────────────
    //
    // `ReconrSection.pairs` is a lin-lin (E, sigma) grid per MT, exactly
    // what ESZ + SIG supply. Elastic comes from ESZ, not MTR -- ACE does
    // not list MT=2 in MTR at all, and a reader looking for it there finds
    // nothing and builds a nuclide that cannot scatter.
    let mut sections: Vec<ReconrSection> = Vec::with_capacity(ace.reactions.len() + 2);
    // MT=1 and MT=27, summed as OpenMC sums them; ACE lists neither.
    let (total, absorption) = openmc_total_and_absorption(ace);
    let column = |mt: i32, q: f64, xs: Vec<f64>| ReconrSection {
        lr: 0,
        mt: MtReaction::from_any(mt),
        qi: q,
        pairs: ace.energy.iter().copied().zip(xs).collect(),
    };
    sections.push(column(1, 0.0, total));
    sections.push(ReconrSection {
        lr: 0,
        mt: MtReaction::from_any(2),
        qi: 0.0,
        pairs: ace.energy.iter().copied().zip(ace.elastic.iter().copied()).collect(),
    });
    // ~~`channel_mts` drops the lumps' own levels, so MT=4 and MT=51..91 are
    // never both present -- see `ce_decode::channel_mts` for why that
    // matters (U-235 sums 30 % high without it).~~
    // **CORRECTED 2026-09-29 (GitHub #366).** `channel_mts` is the rule for
    // reconstructing the TOTAL, and it keeps the lump: on U-235 it kept
    // MT=4 (`LQR = 0`, no law of its own) and dropped the 40 levels and the
    // MT=91 continuum, so every inelastic collision was sampled with Q = 0
    // -- +1853 pcm on Godiva against OpenMC on the same tables. Transport
    // takes `transport_channel_mts`, OpenMC's redundancy rule: the levels
    // when present (MT=4 then dropped, so the two are still never both
    // here), the partial fissions when present (collapsed to one MT=18
    // below). ~~The total itself is ESZ's, above, and never summed from
    // these.~~ **CHANGED 2026-12-22 (gh:#2150):** the total is OpenMC's sum.
    let transport_mts = ace.transport_channel_mts();
    let partial_fission: Vec<i32> = transport_mts
        .iter()
        .copied()
        .filter(|mt| PARTIAL_FISSION_MTS.contains(mt))
        .collect();
    for mt in transport_mts {
        // Partial fissions are collapsed into one MT=18 section below: the
        // pointwise tier has one fission channel, and ACE gives every
        // partial the same total nu-bar, so only their spectra differ --
        // and those become the chi mixture after the reaction loop.
        if PARTIAL_FISSION_MTS.contains(&mt) {
            continue;
        }
        let Some(rx) = ace.reactions.iter().find(|r| r.mt == mt) else {
            continue;
        };
        let pairs: Vec<(f64, f64)> = ace.energy[rx.threshold_index..]
            .iter()
            .copied()
            .zip(rx.xs.iter().copied())
            .collect();
        sections.push(ReconrSection {
            lr: 0,
            mt: MtReaction::from_any(mt),
            qi: rx.q_value,
            pairs,
        });
    }
    // **Absorption levels without their lump** -- GitHub #365 audit. The
    // pointwise tier counts (n,p)/(n,d)/(n,t)/(n,He-3)/(n,alpha) through
    // the lumps MT=103..107 only. A table carrying the levels 600..849
    // but not the lump (legal ACE; NJOY happens to write the lumps) used to
    // lose that absorption into the elastic remainder. OpenMC builds the
    // lump from its components in that case (`neutron.py:617-630`), so the
    // lump is synthesised here as the sum of the levels present.
    for (lump, lo, hi) in [
        (103, 600, 649),
        (104, 650, 699),
        (105, 700, 749),
        (106, 750, 799),
        (107, 800, 849),
    ] {
        if ace.reactions.iter().any(|r| r.mt == lump) {
            continue;
        }
        let levels: Vec<&njoy_outram_park_fork::acer::ce_decode::AceReaction> = ace
            .reactions
            .iter()
            .filter(|r| (lo..=hi).contains(&r.mt))
            .collect();
        let Some(first) = levels.iter().map(|r| r.threshold_index).min() else {
            continue;
        };
        let n = ace.energy.len();
        let mut sum = vec![0.0; n];
        for r in &levels {
            for (k, x) in r.xs.iter().enumerate() {
                sum[r.threshold_index + k] += x;
            }
        }
        sections.push(ReconrSection {
            lr: 0,
            mt: MtReaction::from_any(lump),
            qi: levels[0].q_value,
            pairs: ace.energy[first..n]
                .iter()
                .copied()
                .zip(sum[first..n].iter().copied())
                .collect(),
        });
    }

    // **Fission from the partials (GitHub #366).** U-234's ACE table has
    // MT=19/20/21/38 and no MT=18; the pointwise tier reads fission from
    // MT=18 only, so the nuclide could not fission at all on the ACE route
    // (1.09 b at 1 MeV on the ENDF route, 0 here). OpenMC marks MT=18
    // redundant whenever a partial is present and samples the partials;
    // one MT=18 section equal to their sum carries the same cross section,
    // and `ce_decode::fission_xs` already computes exactly that sum.
    if !partial_fission.is_empty() {
        if let Some(sum) = ace.fission_xs() {
            let first = partial_fission
                .iter()
                .filter_map(|&mt| ace.reactions.iter().find(|r| r.mt == mt))
                .map(|r| r.threshold_index)
                .min()
                .unwrap_or(0);
            let q = ace
                .reactions
                .iter()
                .find(|r| r.mt == partial_fission[0])
                .map(|r| r.q_value)
                .unwrap_or(0.0);
            sections.push(ReconrSection {
                lr: 0,
                mt: MtReaction::from_any(18),
                qi: q,
                pairs: ace.energy[first..]
                    .iter()
                    .copied()
                    .zip(sum[first..].iter().copied())
                    .collect(),
            });
        }
    }
    sections.sort_by_key(|sec| sec.mt.number());

    let mut recon = ReconrResult {
        material: njoy_outram_park_fork::reconr::mf1::MaterialInfo {
            za: ace.za as f64,
            awr: ace.awr,
            lrp: 0,
            lfi: i32::from(ace.is_fissionable()),
            nlib: 0,
            elis: 0.0,
            nfor: 6,
            emax: *ace.energy.last().unwrap_or(&2.0e7),
        },
        sections,
        resonance_upper_limit: None,
        // ACE carries the unresolved range as probability TABLES (the UNR
        // block), not as the MF=2 parameter list this field holds, so
        // there is nothing to put here. ~~`urr` below is `None` for the same
        // reason and is documented as an omission, not a zero.~~
        // **CORRECTED 2026-09-29**: `urr` is decoded from the UNR block
        // (GitHub #307) and attached below; only this MF=2-shaped field is
        // empty.
        unresolved_table: None,
        // The ACE table's own temperature (its `TEMP` word, kT in eV here).
        temperature_k: ace.kt_ev / crate::physics::scatter::K_BOLTZMANN_EV_PER_K,
    };
    let inel = build_inelastic_levels(&recon);
    // Added after the levels are built, so neither is taken for a channel.
    recon.sections.push(column(27, 0.0, absorption));
    if recon.sections.iter().all(|sec| sec.mt.number() != 4) {
        if let Some(rx) = ace.reactions.iter().find(|r| r.mt == 4) {
            let mut full = vec![0.0; ace.energy.len()];
            full[rx.threshold_index..].copy_from_slice(&rx.xs);
            recon.sections.push(column(4, rx.q_value, full));
        }
    }
    (recon, inel)
}

/// OpenMC's total and absorption columns on the table's grid: the
/// non-redundant reactions added one at a time in MT order, elastic first.
/// Redundant is OpenMC's rule, a sum whose parts are present (`SUM_RULES`,
/// `openmc/data`), and `is_disappearance` / `is_fission` of `src/endf.cpp`
/// pick the absorbing ones.
fn openmc_total_and_absorption(
    ace: &njoy_outram_park_fork::acer::ce_decode::CeNeutronAce,
) -> (Vec<f64>, Vec<f64>) {
    let mut reactions: Vec<_> = ace.reactions.iter().filter(|r| r.mt != 2).collect();
    reactions.sort_by_key(|r| r.mt);
    let has = |lo: i32, hi: i32| reactions.iter().any(|r| (lo..=hi).contains(&r.mt));
    let redundant = |mt: i32| match mt {
        1 | 27 | 101 => true,
        3 => has(4, 5) || has(11, 11) || has(16, 17),
        4 => has(50, 91),
        16 => has(875, 891),
        18 => has(19, 21) || has(38, 38),
        103 => has(600, 649),
        104 => has(650, 699),
        105 => has(700, 749),
        106 => has(750, 799),
        107 => has(800, 849),
        // Particle production, heating and damage numbers, not reactions.
        203..=459 => true,
        _ => false,
    };
    let mut total: Vec<f64> = ace.elastic.iter().map(|x| 0.0 + x).collect();
    let mut absorption = vec![0.0; ace.energy.len()];
    for r in reactions.iter().filter(|r| !redundant(r.mt)) {
        let absorbs = matches!(r.mt, 18..=21 | 38 | 101..=117 | 155 | 182 | 191..=193 | 197 | 600..=849);
        for (k, x) in r.xs.iter().enumerate() {
            total[r.threshold_index + k] += x;
            if absorbs {
                absorption[r.threshold_index + k] += x;
            }
        }
    }
    (total, absorption)
}

/// Total absorption σ_a(E) \[barn\] — the ENDF **MT=27** quantity: every
/// reaction that removes the incident neutron with no neutron in the exit
/// channel (radiative capture + charged-particle emission) **plus fission**.
///
/// This is the OpenMC `Nuclide::create_derived` sum
/// (`src/nuclide.cpp:409-417`): every non-redundant reaction with
/// `is_disappearance(mt)` (`src/endf.cpp:59` — MT 101–117, 155, 182,
/// 191–193, 197, 600–849) plus fission.
///
/// # Redundant-section handling
///
/// [`crate::material::nuclide::Nuclide::from_endf_file`]'s RECONR path linearises
/// every MF=3 section as it appears on the tape, without stripping the aggregate
/// (\"redundant\") sums the way OpenMC's ACE reader marks `redundant_`. So this
/// takes the **most aggregated** section available and never adds a partial on
/// top of a sum that already contains it:
///
/// 1. MF=3 **MT=27** present ⇒ use it directly (already includes fission).
/// 2. else MF=3 **MT=101** (neutron-disappearance total, excludes fission)
///    present ⇒ `fission + MT101`.
/// 3. else ⇒ `fission + MT102 (n,γ) + Σ MT103…117, 155, 182, 191–193, 197`
///    (the individual charged-particle-emission partials that are present;
///    [`DISAPPEARANCE_MTS`]).
///
/// Was previously `fission + MT102` only, which classified e.g. the ~940 b
/// Li-6(n,t)α (MT=105) as *scattering* (GitHub #169).
#[cfg(test)]
fn absorption_mt27(recon: &ReconrResult, fission: f64, e: f64) -> f64 {
    use njoy_outram_park_fork::MtReaction as Mt;

    let mt27 = eval_mt_x(recon, Mt::Mt27Absorption, e);
    if mt27 > 0.0 {
        return mt27;
    }
    let mt101 = eval_mt_x(recon, Mt::Mt101AbsorptionTotal, e);
    if mt101 > 0.0 {
        return fission + mt101;
    }
    // MT 102 (n,γ) plus every charged-particle disappearance partial present
    // (the list is module-level, [`DISAPPEARANCE_MTS`], so the indexed path shares it).
    fission
        + disappearance()
            .iter()
            .map(|&mt| eval_mt_x(recon, mt, e))
            .sum::<f64>()
}

/// [`absorption_mt27`] with the section positions resolved in advance
/// ([`SpeedTier::Fast`]). Same rule, same terms, same summation order, so the
/// same value to the bit.
fn absorption_mt27_indexed(
    recon: &ReconrResult,
    index: &SectionIndex,
    grid: &UnionGrid,
    j: Option<usize>,
    fission: f64,
    e: f64,
) -> f64 {
    let mt27 = eval_loc(recon, grid, index.mt27, e, j);
    if mt27 > 0.0 {
        return mt27;
    }
    let mt101 = eval_loc(recon, grid, index.mt101, e, j);
    if mt101 > 0.0 {
        return fission + mt101;
    }
    // gh:#2150: a left fold from `fission`, OpenMC's operation order
    // (`Nuclide::create_derived`, `src/nuclide.cpp`: `((fission + 102) + 103) + ...`).
    index
        .disappearance
        .iter()
        .fold(fission, |a, &i| a + eval_loc(recon, grid, i, e, j))
}

/// The lowest top energy \[eV\] of any pointwise nuclide in `nuclides`, or
/// `f64::INFINITY` when none is pointwise: OpenMC's
/// `data::energy_max[neutron]`, the bound below which fission neutrons are
/// resampled (GitHub #463 item 2).
pub fn library_energy_max_ev(nuclides: &[Nuclide]) -> f64 {
    nuclides
        .iter()
        .filter_map(Nuclide::pointwise_energy_max_ev)
        .fold(f64::INFINITY, f64::min)
}

/// MT 102 (n,γ) plus every charged-particle disappearance partial, the parts
/// [`absorption_mt27`] sums when an evaluation carries neither MT=27 nor
/// MT=101: OpenMC's `is_disappearance` (`src/endf.cpp:60-72`), less its
/// MT=600-849 level partials, which RECONR folds into the MT=103-107 lumps
/// (`synthesise_lumped_particle_channels`) so that adding them here would
/// count them twice.
///
/// ~~MT 102-117 only~~ **CORRECTED 2026-09-30 (GitHub #463 item 1):** MT=155
/// (n,tα), 182 (n,dt), 191 (n,p³He), 192 (n,d³He), 193 (n,³Heα) and 197
/// (n,3p) were missing, so a tape carrying any of them would have scattered
/// those neutrons elastically. None of the 39 tapes in `reference-data/endf/`
/// carries one (checked 2026-09-30), so no recorded number moves. They are
/// appended after the original fifteen, so the summation order of those is
/// unchanged and every existing result rounds identically.
const DISAPPEARANCE_MTS: [i32; 21] = [
    102, 103, 104, 105, 106, 107, 108, 109, 111, 112, 113, 114, 115, 116, 117, 155, 182, 191, 192,
    193, 197,
];

/// [`DISAPPEARANCE_MTS`] as reactions.
fn disappearance() -> [MtReaction; 21] {
    DISAPPEARANCE_MTS.map(MtReaction::from_any)
}

/// Sample a fission-neutron birth energy \[eV\] from χ at incident energy `e_in`
/// \[eV\] — dispatches over every [`FissionSpectrum`] law this port reconstructs:
///
/// - [`FissionSpectrum::ContinuousTabular`] (LF=1) — [`sample_continuous_tabular`],
///   a port of OpenMC `ContinuousTabular::sample`.
/// - [`FissionSpectrum::Maxwell`] (LF=7) — [`sample_maxwell_lf7`], a port of
///   OpenMC `MaxwellEnergy::sample`.
/// - [`FissionSpectrum::Evaporation`] (LF=9) — [`sample_evaporation_lf9`], a port
///   of OpenMC `Evaporation::sample`.
/// - [`FissionSpectrum::WattEnergyDependent`] (LF=11) — [`sample_watt_lf11`], a
///   port of OpenMC `WattEnergy::sample`.
/// - [`FissionSpectrum::Mixture`] (NK>1) — sample which partition is active by
///   its `p_k(e_in)` fraction, then recurse into that partition's law.
/// - [`FissionSpectrum::Watt`] / [`FissionSpectrum::Tabulated`] — the
///   energy-independent stand-ins, unchanged by `e_in`.
///
/// All four energy-dependent laws (LF=7/9/11 plus the ContinuousTabular envelope
/// scaling) are ported from `src/distribution_energy.cpp`.
/// Sample an **uncorrelated MF=4 + MF=5 emission** at incident energy `e_in`
/// \[eV\], returning `(E' \[eV\], mu)` in the frame the law names.
///
/// # What this is
///
/// The pre-ENDF-6 representation of a continuum or multiplying reaction: the
/// outgoing energy comes from MF=5 and the cosine from MF=4, **drawn
/// independently** because the evaluation states no correlation between them.
/// Ten of the eleven such sections in `reference-data/endf/` use MF=5 `LF=1`
/// (tabulated) and one uses `LF=9` (evaporation); all eleven are `LCT = 1`
/// (laboratory).
///
/// # Why this reuses rather than converts
///
/// Both halves already have exact samplers here — [`sample_chi`] covers every
/// ported `LF` including the analytic ones, and [`sample_mf4_mu_cm`] implements
/// OpenMC's statistical-neighbour convention for the AND block on MF=4's own
/// incident grid. Converting the law into `ChiTabular` to reuse the *continuum*
/// path would have replaced two exact samplers with one tabulated
/// approximation, and would have had to resample MF=4 onto MF=5's unrelated
/// energy grid. Reuse here means calling them, not rebuilding them.
///
/// # Variate count is deliberately not fixed
///
/// Unlike [`crate::physics::scatter::continuum_inelastic_scatter_evaluated_with`],
/// this consumes a variable number of variates — ~~`sample_mf4_mu_cm` spends one
/// on its statistical neighbour pick only when the incident energy falls inside
/// the tabulated grid~~ **CORRECTED 2026-11-11 (gh:#1386):** it spends that one
/// variate on every call, as OpenMC's `AngleDistribution::sample` does; the count
/// still varies with the angular table and the energy law's rejection loop
/// (LF=7/9/11). That is correct for this law and is why it is a separate
/// entry point: the continuum path's ablation control depends on a fixed
/// one-variate cosine draw, and folding this in would have broken that
/// invariant silently.
///
/// Returns an isotropic cosine when the evaluation declares the reaction
/// isotropic (`LTT = 0` or `LI = 1`, as C-12's MT=91 does) — a statement by the
/// evaluator, not a gap in this port.
///
/// **Draw order, CORRECTED 2026-11-11 (gh:#1386):** the cosine is drawn FIRST,
/// then the energy, as OpenMC's `UncorrelatedAngleEnergy::sample` does. It was
/// energy first. Bit-identical to OpenMC on the fixed-seed differential
/// (`tests/secondary_samplers_vs_openmc_code_to_code.rs`).
pub fn sample_uncorrelated_emission(
    law: &UncorrelatedEmission,
    e_in: f64,
    seed: &mut u64,
) -> (f64, f64) {
    // OpenMC order (`UncorrelatedAngleEnergy::sample`, `src/secondary_uncorrelated.cpp`,
    // commit `8f79d9d0`): the cosine FIRST, then the energy. **CORRECTED
    // 2026-11-11 (gh:#1386):** this drew the energy first, so the same seed gave
    // a different `(E', mu)` from OpenMC's
    // (`tests/secondary_samplers_vs_openmc_code_to_code.rs`).
    // Several distributions: OpenMC picks one BEFORE the cosine
    // (`ReactionProduct::sample_dist`, `src/reaction_product.cpp`), then samples
    // that distribution's cosine and energy. Picking it inside the energy draw
    // gave the same energy from the same seed and a different cosine (gh:#2197,
    // Na-23 MT91 in mix-comp-fast-001). One angular law serves every part.
    let energy = match &law.energy {
        FissionSpectrum::Mixture(parts) if parts.len() > 1 => {
            let c = prn(seed);
            let mut prob = 0.0;
            parts
                .iter()
                .find(|(p_k, _)| {
                    prob += tabulated1d_eval(e_in, &p_k.interp, &p_k.pairs);
                    c <= prob
                })
                .or(parts.last())
                .map_or(&law.energy, |(_, part)| part)
        }
        other => other,
    };
    let mu = sample_mf4_mu_cm(&law.angular, e_in, seed).unwrap_or_else(|| 2.0 * prn(seed) - 1.0);
    let e_out = sample_chi(energy, e_in, seed);
    (e_out, mu)
}

fn sample_chi(chi: &FissionSpectrum, e_in: f64, seed: &mut u64) -> f64 {
    match chi {
        FissionSpectrum::ContinuousTabular(t) => sample_continuous_tabular(t, e_in, seed),
        FissionSpectrum::Watt { a, b } => watt(seed, *a, *b),
        FissionSpectrum::Tabulated { e_out, pdf } => sample_tabulated_energy(e_out, pdf, prn(seed)),
        FissionSpectrum::Maxwell { theta, u } => sample_maxwell_lf7(theta, *u, e_in, seed),
        FissionSpectrum::Evaporation { theta, u } => sample_evaporation_lf9(theta, *u, e_in, seed),
        FissionSpectrum::WattEnergyDependent { a, b, u } => sample_watt_lf11(a, b, *u, e_in, seed),
        FissionSpectrum::Mixture(parts) => {
            let weights: Vec<f64> = parts
                .iter()
                // gh:#688: OpenMC's `Tabulated1D` clamps to the end value outside
                // the table (`src/endf.cpp:249-252`). ~~`eval_tab1` returns 0
                // there, so every weight read 0 and the draw silently fell back
                // to `parts[0]`.~~ **CORRECTED 2026-11-19.**
                .map(|(p_k, _)| tabulated1d_eval(e_in, &p_k.interp, &p_k.pairs))
                .collect();
            let total: f64 = weights.iter().sum();
            if !(total > 0.0) {
                return sample_chi(&parts[0].1, e_in, seed);
            }
            let xi = prn(seed) * total;
            let mut cum = 0.0;
            for (w, (_, law)) in weights.iter().zip(parts.iter()) {
                cum += w;
                if xi < cum {
                    return sample_chi(law, e_in, seed);
                }
            }
            sample_chi(&parts.last().unwrap().1, e_in, seed)
        }
    }
}

/// The prompt-fission branch of a correlated (LAW=44/61) MT=18 law.
pub(crate) fn correlated_fission(spectrum: &ChiTabular, angular: &ContinuumAngular) -> ContinuumBranch {
    ContinuumBranch {
        spectrum: spectrum.clone(),
        yield_pairs: Vec::new(),
        yield_interp: Vec::new(),
        applicability: None,
        angular: angular.clone(),
    }
}

/// OpenMC's `Tabulated1D::operator()` (`src/endf.cpp`, commit `8f79d9d0`): the
/// evaluator behind `MaxwellEnergy`, `Evaporation` and `WattEnergy`'s `theta`,
/// `a`, `b`. **Not** [`eval_tab1`] (NJOY's `terp1`): OpenMC returns the first or
/// last value outside the table (no zero), finds the bin with `lower_bound_index`
/// (`x` equal to an interior abscissa belongs to the bin BELOW it), picks the
/// region by `i < NBT_j - 1`, and writes lin-lin as `y0 + r (y1 - y0)` with
/// `r = (x - x0) / (x1 - x0)`, which differs from `terp1` in the last bit.
/// Bit-identical to upstream on `tests/secondary_samplers_vs_openmc_code_to_code.rs`
/// (lin-lin; the log laws call PETIR's `ln`/`exp`, not the platform's).
/// `interp` is ENDF `(NBT, INT)` with `NBT` 1-based; empty means lin-lin.
pub(crate) fn tabulated1d_eval(x: f64, interp: &[(u32, u32)], pairs: &[(f64, f64)]) -> f64 {
    let n = pairs.len();
    if n == 0 {
        return 0.0;
    }
    if x < pairs[0].0 || n == 1 {
        return pairs[0].1;
    } else if x > pairs[n - 1].0 {
        return pairs[n - 1].1;
    }
    // lower_bound_index (search.h)
    let i = if pairs[0].0 == x {
        0
    } else {
        pairs.partition_point(|p| p.0 < x) - 1
    };
    // `int2interp` (endf.cpp): 1/11/21 histogram, 2/12/22 lin-lin, 3/13/23
    // lin-log, 4/14/24 log-lin, 5/15/25 log-log.
    let code = if interp.is_empty() {
        2
    } else {
        let mut c = interp[0].1;
        for &(nbt, int) in interp {
            if (i as i64) < nbt as i64 - 1 {
                c = int;
                break;
            }
        }
        c
    };
    let (x0, y0) = pairs[i];
    let (x1, y1) = pairs[i + 1];
    match code % 10 {
        1 => y0,
        3 => {
            let r = (x / x0).r_ln() / (x1 / x0).r_ln();
            y0 + r * (y1 - y0)
        }
        4 => {
            let r = (x - x0) / (x1 - x0);
            y0 * (r * (y1 / y0).r_ln()).r_exp()
        }
        5 => {
            let r = (x / x0).r_ln() / (x1 / x0).r_ln();
            y0 * (r * (y1 / y0).r_ln()).r_exp()
        }
        _ => {
            let r = (x - x0) / (x1 - x0);
            y0 + r * (y1 - y0)
        }
    }
}

/// **LF=7** — sample the simple Maxwellian fission spectrum at incident energy
/// `e_in` \[eV\], restricted to `E' ≤ e_in − u`. Evaluates θ(E) at `e_in`
/// ([`eval_tab1`], the full ENDF multi-region interpolation), then rejects
/// against the restriction energy — a direct port of OpenMC
/// `MaxwellEnergy::sample` (`src/distribution_energy.cpp`), which itself calls
/// [`maxwell`] (`src/random_dist.cpp` `maxwell_spectrum`).
fn sample_maxwell_lf7(theta: &Tab1, u: f64, e_in: f64, seed: &mut u64) -> f64 {
    let t = tabulated1d_eval(e_in, &theta.interp, &theta.pairs);
    loop {
        let e_out = maxwell(seed, t);
        if e_out <= e_in - u {
            return e_out;
        }
    }
}

/// **LF=9** — sample the evaporation spectrum at incident energy `e_in` \[eV\],
/// restricted to `E' ≤ e_in − u`. A direct port of OpenMC `Evaporation::sample`
/// (`src/distribution_energy.cpp`): evaluate θ(E) at `e_in`, then invert the
/// truncated-exponential-squared density by rejection
/// (`x = −ln[(1−vξ₁)(1−vξ₂)]`, accept `x ≤ y`), returning `x·θ`.
fn sample_evaporation_lf9(theta: &Tab1, u: f64, e_in: f64, seed: &mut u64) -> f64 {
    let t = tabulated1d_eval(e_in, &theta.interp, &theta.pairs);
    if !(t > 0.0) {
        return 0.0;
    }
    let y = (e_in - u) / t;
    let v = 1.0 - (-y).r_exp();
    let mut x;
    loop {
        x = -((1.0 - v * prn(seed)) * (1.0 - v * prn(seed))).r_ln();
        if x <= y {
            break;
        }
    }
    x * t
}

/// **LF=11** — sample the energy-dependent Watt fission spectrum at incident
/// energy `e_in` \[eV\], restricted to `E' ≤ e_in − u`. Evaluates a(E) and b(E)
/// at `e_in` ([`eval_tab1`]), then rejects against the restriction energy — a
/// direct port of OpenMC `WattEnergy::sample` (`src/distribution_energy.cpp`),
/// which itself calls [`watt`] (`src/random_dist.cpp` `watt_spectrum`).
fn sample_watt_lf11(a: &Tab1, b: &Tab1, u: f64, e_in: f64, seed: &mut u64) -> f64 {
    let av = tabulated1d_eval(e_in, &a.interp, &a.pairs);
    let bv = tabulated1d_eval(e_in, &b.interp, &b.pairs);
    loop {
        let e_out = watt(seed, av, bv);
        if e_out <= e_in - u {
            return e_out;
        }
    }
}

/// Sample an outgoing fission-neutron energy \[eV\] from an energy-dependent ENDF
/// MF=5 χ(E→E') at incident energy `e_in` \[eV\] — a direct port of OpenMC
/// `ContinuousTabular::sample` (`src/distribution_energy.cpp`), specialized to the
/// no-discrete-lines case (`n_discrete = 0`) that a fission spectrum always is, and
/// to a lin-lin incident-energy grid (ENDF INT=2, as the ENDF/B-VII.1 U fission
/// TAB2 uses):
///
/// 1. locate the incident-energy bin `i` and interpolation factor `r`;
/// 2. statistically pick the lower/upper table `l` (`r > ξ ? i+1 : i`);
/// 3. invert the chosen table's outgoing-energy CDF ([`sample_ct_table_indexed`]); then
/// 4. scale the sampled E' between the `i` and `i+1` tables' \[E₁, E_K\] envelopes so
///    the outgoing energy tracks the incident-energy interpolation.
pub(crate) fn sample_continuous_tabular(chi: &ChiTabular, e_in: f64, seed: &mut u64) -> f64 {
    sample_continuous_tabular_indexed(chi, e_in, seed).0
}

/// [`sample_continuous_tabular`], additionally reporting **which** tabulated
/// distribution the draw came from: `(E', table index l, outgoing row k)`.
///
/// # Why the indices are part of the answer
///
/// ENDF MF=6 LAW=1 is a *correlated* energy-angle law — the emission cosine is
/// conditional on the outgoing energy — so sampling `E'` is only half of a
/// sample. `(l, k)` is exactly the key
/// [`ContinuumAngular::row`](njoy_outram_park_fork::nuclear_data::secondary::ContinuumAngular::row)
/// is indexed by, and returning it from the same CDF search that produced `E'`
/// is what guarantees the angle belongs to the energy actually drawn. Locating
/// the row a second time from the sampled `E'` would disagree at a bin edge and
/// would be wrong wherever the envelope scaling in step (4) has moved `E'` off
/// table `l`'s own grid.
///
/// **`l` is the table whose CDF was inverted**, not the lower bracket `i`. Those
/// differ whenever the statistical pick in step (2) chooses the upper table, and
/// the angular law must follow the table that was actually sampled.
///
/// # RNG draws
///
/// Identical to [`sample_continuous_tabular`] — this consumes the same variates
/// in the same order and returns the same `E'`. That matters for a paired
/// ablation: switching the angular law off must not re-randomise the energy
/// sampling, or the measured difference includes a change of random stream.
/// Sample one outgoing energy \[eV\] from a tabulated continuum law `chi` at
/// incident energy `e_in` \[eV\].
///
/// The public entry point to the same sampling the transport kernel uses for an
/// ENDF **MF=6 LAW=1** continuum emission (`ContinuumBranch::spectrum`) and for
/// an **MF=5 LF=1** fission spectrum — the two share this representation and
/// therefore this code path.
///
/// # The inter-row rule this implements
///
/// Between two tabulated incident-energy rows the outcome is built by
/// **unit-base interpolation**, mirroring OpenMC's
/// `CorrelatedAngleEnergy::sample`: locate the bracketing rows and the
/// interpolation factor `r`; draw from the upper row with probability `r` and
/// the lower otherwise; invert that row's outgoing-energy CDF; then rescale the
/// result from its own row's `[E_1, E_k]` envelope onto the interpolated
/// envelope. Sampling the row's CDF alone, without the rescale, would be a
/// different distribution — that is the step this function exists to make
/// testable from outside the crate.
///
/// # Why it is public
///
/// `tests/mt91_transfer_vs_openmc.rs` compares the *sampled* off-grid spectrum
/// against the closed-form mean of OpenMC's construction. A row-by-row
/// comparison of the underlying tables is structurally blind to a defect in the
/// inter-row rule, so the rule has to be reachable on its own.
///
/// Units are eV throughout. `seed` is advanced as the transport RNG would
/// advance it.
pub fn sample_continuum_outgoing_energy(chi: &ChiTabular, e_in: f64, seed: &mut u64) -> f64 {
    sample_continuous_tabular_indexed(chi, e_in, seed).0
}

pub(crate) fn sample_continuous_tabular_indexed(
    chi: &ChiTabular,
    e_in: f64,
    seed: &mut u64,
) -> (f64, usize, AnglePick) {
    sample_continuous_tabular_indexed_with(chi, e_in, seed, true)
}

/// [`sample_continuous_tabular_indexed`] with the single-histogram-region rule
/// (gh:#689) switchable. `histogram_ok = true` is OpenMC's `ContinuousTabular`
/// (MF5 LF=1 / law 4); `false` always picks the lower or upper table at random,
/// which is what the Kalbach-Mann and correlated energy-angle laws (44/61) do:
/// the maintainer's meta-audit of #689 says upstream applies `histogram_interp`
/// to `ContinuousTabular` only (the vendored source is not in this checkout, so
/// not re-read).
pub(crate) fn sample_continuous_tabular_indexed_with(
    chi: &ChiTabular,
    e_in: f64,
    seed: &mut u64,
    histogram_ok: bool,
) -> (f64, usize, AnglePick) {
    let energy = &chi.incident;
    let n = energy.len();
    if n == 0 {
        return (0.0, 0, AnglePick::lower(0));
    }
    if n == 1 {
        let (e_out, k) = sample_ct_table_indexed(&chi.tables[0], prn(seed));
        return (e_out, 0, k);
    }

    // (1) incident-energy bin + interpolation factor (clamp outside the grid).
    let (i, r) = if e_in < energy[0] {
        (0usize, 0.0)
    } else if e_in > energy[n - 1] {
        (n - 2, 1.0)
    } else {
        let mut i = 0;
        while i + 1 < n && energy[i + 1] <= e_in {
            i += 1;
        }
        let i = i.min(n - 2);
        (i, (e_in - energy[i]) / (energy[i + 1] - energy[i]))
    };

    // (2) statistically pick the lower or upper table. gh:#689: when the whole
    // incident grid is ONE histogram (INT=1) region, upstream uses the lower
    // table only, with no random pick and no envelope scaling
    // (`histogram_interp`, `src/distribution_energy.cpp:153-157, 178, 255`;
    // taken from the issue's citation, the vendored source is not in this
    // checkout). ~~The pick and the scaling were unconditional.~~ **CORRECTED
    // 2026-11-19.**
    let histogram_interp = histogram_ok && chi.incident_interp.len() == 1 && chi.incident_interp[0].1 == 1;
    let l = if histogram_interp {
        i
    } else if r > prn(seed) {
        i + 1
    } else {
        i
    };

    // (3) invert table l's outgoing-energy CDF.
    let (e_out, k) = sample_ct_table_indexed(&chi.tables[l], prn(seed));
    // A discrete line is emitted at its own energy, unscaled (OpenMC:
    // `if (k < n_discrete) E_out = E_l_k;`, no envelope interpolation).
    if k.row < chi.tables[l].n_discrete || histogram_interp {
        return (e_out, l, k);
    }

    // (4) interpolate the outgoing energy between the i and i+1 table envelopes.
    // The envelope starts at the first CONTINUUM point, `e_out[n_discrete]`, as
    // upstream's `E_i_1 = e_out[n_discrete]` (0 for a pure continuum, so this is
    // the same index as before for every table without lines).
    let ti = &chi.tables[i];
    let ti1 = &chi.tables[i + 1];
    let (e_i_1, e_i_k) = (ti.e_out[ti.n_discrete], ti.e_out[ti.e_out.len() - 1]);
    let (e_i1_1, e_i1_k) = (ti1.e_out[ti1.n_discrete], ti1.e_out[ti1.e_out.len() - 1]);
    let e_1 = e_i_1 + r * (e_i1_1 - e_i_1);
    let e_k = e_i_k + r * (e_i1_k - e_i_k);
    let scaled = if l == i {
        if e_i_k > e_i_1 {
            e_1 + (e_out - e_i_1) * (e_k - e_1) / (e_i_k - e_i_1)
        } else {
            e_out
        }
    } else if e_i1_k > e_i1_1 {
        e_1 + (e_out - e_i1_1) * (e_k - e_1) / (e_i1_k - e_i1_1)
    } else {
        e_out
    };
    (scaled, l, k)
}

/// Invert one outgoing-energy table's CDF at a uniform draw `r1 ∈ [0, 1)`,
/// returning the sampled `(E' \[eV\], row index k)`. The inner CDF search +
/// interpolation of OpenMC `ContinuousTabular::sample`: walk the CDF to the bin
/// `k` with `c[k] ≤ r1 < c[k+1]`, then invert the density over that bin — the
/// quadratic lin-lin inverse
/// `E' = E_k + (√(p_k² + 2 f (r1 − c_k)) − p_k)/f` (with `f` the density slope),
/// or the linear histogram inverse `E' = E_k + (r1 − c_k)/p_k`.
///
/// **The row index is not a diagnostic** — it is the second half of the sample.
/// An ENDF MF=6 LAW=1 law is *correlated*: the emission cosine is conditional on
/// the outgoing energy, so a caller that wants the angle must know which row
/// `E'` came from. Returning it from the same search that produced `E'` is what
/// keeps the two consistent; locating the row again from the sampled energy
/// would disagree at a bin edge.
/// Invert one outgoing-energy table and report where the draw fell, as the
/// correlated angular laws need it: [`AnglePick`] carries the bin's lower row,
/// whether the draw is nearer its upper cdf edge (OpenMC's row choice for
/// `CorrelatedAngleEnergy`, lin-lin tables only), and the fractional energy
/// position (what `KalbachMann` interpolates `r`, `a` by). GitHub #365 audit.
fn sample_ct_table_indexed(t: &ChiEout, r1: f64) -> (f64, AnglePick) {
    let n = t.e_out.len();
    if n == 1 {
        return (t.e_out[0], AnglePick::lower(0));
    }
    let mut c_k = t.cdf[0];
    let mut k = 0usize;
    let mut end = n.saturating_sub(2); // n_energy_out − 2
    // Discrete portion (GitHub #365 audit), OpenMC's loop verbatim: the first
    // line whose cumulative probability exceeds r1 is emitted.
    for j in 0..t.n_discrete.min(n) {
        k = j;
        c_k = t.cdf[k];
        if r1 < c_k {
            end = j;
            break;
        }
    }
    // Continuous-portion CDF search, mirroring the C++ loop: leaves k as the
    // lower edge with c[k] ≤ r1 < c[k+1] (k clamped to n−2). With no lines
    // this is exactly the loop it always was (start 0, `end = n - 2`).
    let mut c_k1 = f64::INFINITY;
    for j in t.n_discrete..end {
        k = j;
        c_k1 = t.cdf[k + 1];
        if r1 < c_k1 {
            break;
        }
        k = j + 1;
        c_k = c_k1;
    }

    // A line (the draw fell in the discrete portion): its own energy.
    if k < t.n_discrete {
        return (t.e_out[k], AnglePick::lower(k));
    }
    // OpenMC: `r1 - c_k < c_k1 - r1 || histogram` takes row k, else k + 1.
    let upper = t.linlin && !(r1 - c_k < c_k1 - r1);

    let e_l_k = t.e_out[k];
    let p_l_k = t.pdf[k];
    let e_out = if t.linlin {
        let e_l_k1 = t.e_out[k + 1];
        let p_l_k1 = t.pdf[k + 1];
        if e_l_k == e_l_k1 {
            return (
                e_l_k,
                AnglePick {
                    row: k,
                    upper,
                    frac: 0.0,
                },
            );
        }
        let frac = (p_l_k1 - p_l_k) / (e_l_k1 - e_l_k);
        if frac == 0.0 {
            if p_l_k > 0.0 {
                e_l_k + (r1 - c_k) / p_l_k
            } else {
                e_l_k
            }
        } else {
            e_l_k + ((p_l_k * p_l_k + 2.0 * frac * (r1 - c_k)).max(0.0).sqrt() - p_l_k) / frac
        }
    } else {
        // Histogram interpolation.
        if p_l_k > 0.0 {
            e_l_k + (r1 - c_k) / p_l_k
        } else {
            e_l_k
        }
    };
    let frac = if t.linlin && k + 1 < n && t.e_out[k + 1] > t.e_out[k] {
        (e_out - t.e_out[k]) / (t.e_out[k + 1] - t.e_out[k])
    } else {
        0.0
    };
    (
        e_out,
        AnglePick {
            row: k,
            upper,
            frac,
        },
    )
}

/// Sample an energy \[eV\] from a static (energy-independent) tabulated χ pdf by
/// CDF inversion — the [`FissionSpectrum::Tabulated`] arm. Builds the lin-lin CDF
/// on the fly (this variant carries no precomputed CDF) and inverts it with the
/// same quadratic form as [`sample_ct_table_indexed`].
fn sample_tabulated_energy(e_out: &[f64], pdf: &[f64], r1: f64) -> f64 {
    let n = e_out.len();
    if n == 0 {
        return 0.0;
    }
    if n == 1 {
        return e_out[0];
    }
    // Cumulative trapezoidal integral of the pdf, normalized to 1.
    let mut cdf = vec![0.0; n];
    for k in 1..n {
        cdf[k] = cdf[k - 1] + 0.5 * (pdf[k] + pdf[k - 1]) * (e_out[k] - e_out[k - 1]);
    }
    let total = cdf[n - 1];
    if !(total > 0.0) {
        return e_out[0];
    }
    let mut k = 0usize;
    while k + 1 < n - 1 && cdf[k + 1] / total <= r1 {
        k += 1;
    }
    let c_k = cdf[k] / total;
    let p_k = pdf[k] / total;
    let p_k1 = pdf[k + 1] / total;
    let (x_k, x_k1) = (e_out[k], e_out[k + 1]);
    if x_k == x_k1 {
        return x_k;
    }
    let frac = (p_k1 - p_k) / (x_k1 - x_k);
    if frac == 0.0 {
        if p_k > 0.0 {
            x_k + (r1 - c_k) / p_k
        } else {
            x_k
        }
    } else {
        x_k + ((p_k * p_k + 2.0 * frac * (r1 - c_k)).max(0.0).sqrt() - p_k) / frac
    }
}

/// Invert a tabulated cosine CDF to sample a value, assuming lin-lin interpolation
/// between grid points — a port of OpenMC `Tabular::sample_unbiased`
/// (`src/distribution.cpp`, lin-lin branch).
///
/// `cosines`/`pdf`/`cdf` are the ascending cosine grid, its (non-negative,
/// unit-integral) density, and cumulative distribution (`cdf[0]=0`, `cdf[last]=1`);
/// `xi ∈ [0, 1)` is the uniform draw. Within the selected bin the density is linear,
/// so the CDF is quadratic and the inverse is the standard
/// `x_i + (√(p_i² + 2m(ξ − c_i)) − p_i) / m` (falling back to `x_i + (ξ−c_i)/p_i`
/// when the slope `m` vanishes).
fn sample_tabular_mu(cosines: &[f64], pdf: &[f64], cdf: &[f64], xi: f64) -> f64 {
    let n = cosines.len();
    if n == 1 {
        return cosines[0].clamp(-1.0, 1.0);
    }
    // First CDF bin whose upper edge is above the draw (clamped so `k+1` is valid).
    let mut k = 0;
    while k + 1 < n && cdf[k + 1] <= xi {
        k += 1;
    }
    let k = k.min(n - 2);

    let (x_i, x_i1) = (cosines[k], cosines[k + 1]);
    let (p_i, p_i1) = (pdf[k], pdf[k + 1]);
    let c_i = cdf[k];
    let dx = x_i1 - x_i;
    if dx <= 0.0 {
        return x_i.clamp(-1.0, 1.0);
    }
    let m = (p_i1 - p_i) / dx;
    let mu = if m == 0.0 {
        if p_i > 0.0 {
            x_i + (xi - c_i) / p_i
        } else {
            x_i
        }
    } else {
        x_i + ((p_i * p_i + 2.0 * m * (xi - c_i)).max(0.0).sqrt() - p_i) / m
    };
    mu.clamp(-1.0, 1.0)
}

/// Sample an elastic scattering cosine (CM frame) from the **maximum-entropy
/// exponential angular law** with a prescribed mean cosine `mubar` — the LOW-tier
/// forward-scatter model.
///
/// When only the mean cosine μ̄ of a group is known, the least-committal angular
/// density on `[−1, 1]` with that mean is `p(μ) ∝ exp(λμ)` (maximum entropy). Its
/// mean is the Langevin function `L(λ) = coth λ − 1/λ`, so `λ = L⁻¹(μ̄)`
/// ([`langevin_inverse`]). Unlike the linearly-anisotropic (P1) law `½(1 + 3μ̄μ)`,
/// which goes negative once `|μ̄| > 1/3`, this stays a valid density for every
/// `μ̄ ∈ (−1, 1)` — essential here because the fast groups off heavy nuclei are
/// strongly forward-peaked (μ̄ up to ~0.9).
///
/// Sampling is by CDF inversion. With `F(μ) = (e^{λ(μ+1)} − 1)/(e^{2λ} − 1)`,
/// solving `F(μ) = ξ` gives the numerically stable form
/// `μ = 1 + ln(ξ + (1 − ξ) e^{−2λ}) / λ`. `ξ ∈ [0, 1)` is the uniform draw. A
/// near-zero `μ̄` degenerates to isotropic (`μ = 2ξ − 1`).
fn sample_exponential_mu(mubar: f64, xi: f64) -> f64 {
    let mu_bar = mubar.clamp(-0.99, 0.99);
    if mu_bar.abs() < 1.0e-4 {
        return (2.0 * xi - 1.0).clamp(-1.0, 1.0);
    }
    let lambda = langevin_inverse(mu_bar);
    if lambda.abs() < 1.0e-6 {
        return (2.0 * xi - 1.0).clamp(-1.0, 1.0);
    }
    let mu = 1.0 + (xi + (1.0 - xi) * (-2.0 * lambda).r_exp()).r_ln() / lambda;
    mu.clamp(-1.0, 1.0)
}

/// Invert the Langevin function `L(λ) = coth λ − 1/λ = μ̄` for `λ`, by Newton's
/// method on `f(λ) = coth λ − 1/λ − μ̄`.
///
/// `L` is odd, monotonic, and maps `λ ∈ (−∞, ∞)` onto `μ̄ ∈ (−1, 1)`. The initial
/// guess uses the small-μ̄ slope `L(λ) ≈ λ/3` (so `λ₀ ≈ 3μ̄`) blended with the
/// `μ̄ → ±1` pole `λ ≈ 1/(1 − |μ̄|)`; a few Newton steps then converge. Used only
/// at bake-consuming time (once per elastic collision in the LOW tier), so a
/// handful of iterations is negligible.
fn langevin_inverse(mu_bar: f64) -> f64 {
    let x = mu_bar.abs();
    // Seed between the small-angle slope and the near-unity pole.
    let mut lambda = if x < 0.3 {
        3.0 * x
    } else {
        (1.0 / (1.0 - x)).min(50.0)
    };
    for _ in 0..30 {
        // coth λ − 1/λ − x, with a stable coth via 1/tanh.
        let coth = 1.0 / lambda.r_tanh();
        let f = coth - 1.0 / lambda - x;
        // L'(λ) = 1/λ² − csch²λ = 1/λ² − (coth²λ − 1).
        let d = 1.0 / (lambda * lambda) - (coth * coth - 1.0);
        if d.abs() < 1.0e-12 {
            break;
        }
        let step = f / d;
        lambda -= step;
        if lambda <= 0.0 {
            lambda = 1.0e-3; // keep the root finder on the positive branch
        }
        if step.abs() < 1.0e-10 {
            break;
        }
    }
    if mu_bar < 0.0 {
        -lambda
    } else {
        lambda
    }
}

/// Top of the two-point isotropic table on the ENDF route \[MeV\]. Only the
/// neighbour pick reads it, and both neighbours are the same law.
const ENDF_ISOTROPIC_TOP_MEV: f64 = 20.0;

/// The table OpenMC builds for a reaction that ACE flags isotropic
/// (`LAND = 0`): uniform in the cosine at two incident energies, `0` and the
/// top of the grid (`openmc/data/reaction.py`, `Reaction.from_ace`).
///
/// **It is not the same as no table.** `AngleDistribution::sample` draws once
/// to pick a neighbouring energy and once for the cosine, where a missing
/// table draws once. Treating the two alike shifted the random stream at every
/// such collision (found 2026-12-22 on Cr-50 MT=51, LEU-COMP-THERM-008).
fn openmc_isotropic_angle(lct: i32, top_mev: f64) -> ElasticAngular {
    let at = |e_mev: f64| njoy_outram_park_fork::acer::angular::EnergyAngular {
        e_mev,
        cosines: Vec::new(),
        pdf: Vec::new(),
        cdf: Vec::new(),
        histogram: false,
    };
    ElasticAngular { energies: vec![at(0.0), at(top_mev)], lct }
}

/// Reaction `i`'s AND cosine as OpenMC reads it: the stored table, the
/// two-point isotropic one for `LAND = 0`, or `None` when there is no AND block
/// or the cosine is inside the energy law (`LAND < 0`).
fn openmc_ace_angle(
    table: &njoy_outram_park_fork::acer::read::RawAceTable,
    i: usize,
    lct: i32,
    top_mev: f64,
) -> Result<Option<ElasticAngular>, NjoyError> {
    if let Some(angle) = njoy_outram_park_fork::acer::ce_laws::decode_angular(table, i, lct)? {
        return Ok(Some(angle));
    }
    let land = table.jxs[njoy_outram_park_fork::acer::jxs::LAND];
    if land <= 0 {
        return Ok(None);
    }
    match table.xss.get((land - 1) as usize + i) {
        Some(&loc) if loc as i64 == 0 => Ok(Some(openmc_isotropic_angle(lct, top_mev))),
        _ => Ok(None),
    }
}

/// Extract the inelastic scattering channels (MT=51…91) from a reconstructed
/// evaluation, for energy-loss scattering in transport.
///
/// MT=51…90 are discrete levels (each carrying its QI Q-value for two-body
/// kinematics); MT=91 is the continuum. If only the *lumped* total inelastic
/// (MT=4) is present with no resolved levels, it is used as a single continuum
/// channel so the down-scatter is still modelled.
// Used by `Nuclide::from_tape`, which is not feature-gated: the inelastic
// level structure comes off any tape, downloaded or supplied.
/// Draw a scattering cosine from a parsed ENDF MF=4 distribution at incident
/// energy `e` \[eV\], in the frame the distribution is tabulated in (CM for
/// every reaction this crate reads).
///
/// Ported from OpenMC `AngleDistribution::sample` (`src/distribution_angle.cpp`):
/// bracket the incident energy among the tabulated distributions, pick the lower
/// or upper table **statistically** with probability `r` rather than
/// interpolating the tables themselves, then invert that table's CDF. Drawing one
/// of the two with probability `r` has the linear interpolation as its
/// *expectation*, which is why reading a reference implementation's table at the
/// **nearest** incident energy disagrees with it — a trap this crate's V&V record
/// hit three times.
///
/// Returns `None` when the distribution carries no tabulated energies at all (the
/// caller falls back to isotropic), and an isotropic draw when the bracketed
/// energy is itself isotropic (ENDF locator 0, no stored cosines).
fn sample_mf4_mu_cm(dist: &ElasticAngular, e: f64, seed: &mut u64) -> Option<f64> {
    let dists = &dist.energies;
    if dists.is_empty() {
        return None;
    }

    let e_mev = e * 1.0e-6;
    let n = dists.len();
    // OpenMC's `AngleDistribution::sample` draws the neighbour-pick variate
    // (`if (r > prn(seed)) ++i`) on EVERY call, including outside the grid where
    // `r` is 0 or 1 and the pick is decided. **CORRECTED 2026-11-11 (gh:#1386):**
    // the two out-of-grid arms below drew nothing, so the stream was one variate
    // short of upstream's there.
    let chosen = if e_mev <= dists[0].e_mev {
        let _ = prn(seed);
        &dists[0]
    } else if e_mev >= dists[n - 1].e_mev {
        let _ = prn(seed);
        &dists[n - 1]
    } else {
        let mut i = 0;
        while i + 1 < n && dists[i + 1].e_mev <= e_mev {
            i += 1;
        }
        let (e0, e1) = (dists[i].e_mev, dists[i + 1].e_mev);
        let r = if e1 > e0 {
            (e_mev - e0) / (e1 - e0)
        } else {
            0.0
        };
        if r > prn(seed) {
            &dists[i + 1]
        } else {
            &dists[i]
        }
    };

    // Isotropic at this energy (ENDF locator 0 ⇒ no stored cosines).
    if chosen.cosines.is_empty() {
        return Some(2.0 * prn(seed) - 1.0);
    }
    let xi = prn(seed);
    if chosen.histogram {
        // Histogram law (ACE AND `intt = 1`, and the 32 equiprobable bins):
        // OpenMC `Tabular::sample` histogram branch. GitHub #365 audit.
        let (c, p, x) = (&chosen.cdf, &chosen.pdf, &chosen.cosines);
        let n = x.len();
        let mut k = 0usize;
        while k + 2 < n && c[k + 1] <= xi {
            k += 1;
        }
        let mu = if p[k] > 0.0 {
            x[k] + (xi - c[k]) / p[k]
        } else {
            x[k]
        };
        return Some(mu.clamp(-1.0, 1.0));
    }
    Some(sample_tabular_mu(
        &chosen.cosines,
        &chosen.pdf,
        &chosen.cdf,
        xi,
    ))
}

/// Route one fission reaction's outgoing-energy law to where it belongs: a
/// partial fission (MT=19/20/21/38) into `partial`, for the cross-section
/// weighted mixture [`partial_fission_chi`] builds; MT=18 (and anything else
/// flagged fission) into `chi`, with the rule the single-law path always had —
/// a tabulated law replaces a not-yet-tabulated one, and the first tabulated
/// law stays. GitHub #366.
fn take_fission_law(
    chi: &mut FissionSpectrum,
    partial: &mut Vec<(i32, FissionSpectrum)>,
    mt: i32,
    law: FissionSpectrum,
) {
    use njoy_outram_park_fork::acer::ce_decode::PARTIAL_FISSION_MTS;
    if PARTIAL_FISSION_MTS.contains(&mt) {
        if !partial.iter().any(|(m, _)| *m == mt) {
            partial.push((mt, law));
        }
    } else if !matches!(chi, FissionSpectrum::ContinuousTabular(_)) {
        *chi = law;
    }
}

/// The fission spectrum of a table whose fission is carried by **partials**
/// (MT=19/20/21/38): a [`FissionSpectrum::Mixture`] whose weight for partial
/// `k` is `sigma_k(E)`, tabulated on the table's own energy grid; the samplers
/// divide by the sum. GitHub #366.
///
/// # Why this is OpenMC's distribution
///
/// OpenMC marks MT=18 redundant when partials exist (`neutron.py:634-640`) and
/// samples a fission *reaction*: each `sigma_k` interpolated lin-lin, the first
/// whose running sum passes `prn * sigma_f` (`sample_fission`,
/// `src/physics.cpp:607-619`), then that reaction's product law. This is that
/// walk, so the pick agrees between grid points too; nu-bar is the table's
/// single NU block for every partial on both codes.
///
/// ~~The weights were the shares `sigma_k / sum sigma_j`, interpolated
/// lin-lin, "far below any statistical resolution"~~ **CORRECTED 2026-12-23
/// (gh:#2201):** a ratio of two lin-lin functions is not lin-lin, and a
/// full-length run met it (heu-met-fast-019 case-2, batch 22).
///
/// A partial with no law in the table is left out; `sample_chi` renormalises
/// over the rest.
fn partial_fission_chi(
    ace: &njoy_outram_park_fork::acer::ce_decode::CeNeutronAce,
    laws: Vec<(i32, FissionSpectrum)>,
) -> FissionSpectrum {
    let n = ace.energy.len();
    let xs: Vec<Vec<f64>> = laws
        .iter()
        .map(|(mt, _)| ace.xs_on_grid(*mt).unwrap_or_else(|| vec![0.0; n]))
        .collect();
    let mut parts = Vec::with_capacity(laws.len());
    for (k, (_, law)) in laws.into_iter().enumerate() {
        // The cross section itself, not its share: OpenMC interpolates each
        // partial and picks with `prn * micro.fission` (`sample_fission`,
        // `src/physics.cpp:607-619`). The samplers divide by the sum.
        // ~~The share `xs_k/total` was stored~~ until 2026-12-23, and its
        // interpolation differs between grid points (gh:#2201,
        // heu-met-fast-019 case-2: U-234 took MT=19 where OpenMC took MT=20).
        let pairs: Vec<(f64, f64)> = (0..n).map(|j| (ace.energy[j], xs[k][j])).collect();
        let np = pairs.len();
        let p = Tab1 {
            head: njoy_outram_park_fork::endf::records::Cont {
                c1: 0.0,
                c2: 0.0,
                l1: 0,
                l2: 0,
                n1: 1,
                n2: np as i32,
            },
            interp: vec![(np as u32, 2)],
            pairs,
        };
        parts.push((p, law));
    }
    FissionSpectrum::Mixture(parts)
}

/// The emission law of one "other" neutron-emitting reaction — see
/// [`Nuclide::sample_other_emission_at`]. An enum per the workspace design rules.
#[derive(Debug, Clone)]
enum OtherLaw {
    /// A correlated energy-angle law (ENDF MF=6 LAW=1/6/7; ACE 44/61/66 or
    /// an LNW chain of them), with the frame it names.
    Correlated(ContinuumEmission),
    /// MF=5 energy + MF=4 cosine, drawn independently (ACE 4/7/9/11 + AND).
    Uncorrelated(UncorrelatedEmission),
    /// Two-body kinematics with the reaction Q and the AND/MF=4 CM cosine.
    TwoBody(ElasticAngular),
    /// No law this port can read for the reaction: the Weisskopf evaporation
    /// stand-in, as MT=91/16 use in that case. Listed by
    /// [`Nuclide::other_neutron_channels`] so it is never silent.
    StandIn,
}

/// The neutron multiplicity of one "other" reaction.
#[derive(Debug, Clone)]
enum OtherYield {
    /// An integer number of neutrons (ACE `|TY| <= 100`; ENDF by MT).
    Fixed(u32),
    /// An energy-dependent average `y(E)` as `(E [eV], y)` pairs on the
    /// table's own `(NBT, INT)` regions (ACE `|TY| > 100`), sampled as
    /// `floor(y) + [xi < frac]`. GitHub #365 audit: a non-lin-lin region used
    /// to be refused; it is now evaluated as OpenMC's `Tabulated1D` does.
    Tabulated {
        pairs: Vec<(f64, f64)>,
        interp: Vec<(u32, u32)>,
    },
    /// The yield carried by the correlated law's own branches (ENDF MF=6).
    FromLaw,
}

/// One "other" neutron-emitting reaction: its section in `recon`, its `Q`
/// \[eV\], multiplicity and emission law.
#[derive(Debug, Clone)]
struct OtherChannel {
    mt: i32,
    section: usize,
    q: f64,
    yield_: OtherYield,
    law: OtherLaw,
}

/// What a reaction's neutron yield `y(E)` does to the particle, as OpenMC's
/// `inelastic_scatter` does it (`src/physics.cpp:1192-1202`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum YieldOutcome {
    /// A whole yield `y > 0`: the particle goes on and `y - 1` copies of it
    /// (same energy and direction) join it.
    Copies(usize),
    /// Any other yield: no copies; the particle's weight is multiplied by `y`
    /// (zero ends the history).
    Weight(f64),
}

impl YieldOutcome {
    /// Upstream's test: `floor(y) == y && y > 0`.
    pub fn from_yield(y: f64) -> Self {
        if y.floor() == y && y > 0.0 {
            YieldOutcome::Copies(y.round() as usize - 1)
        } else {
            YieldOutcome::Weight(y)
        }
    }
}

/// What an "other"-channel collision produced: the primary's new state, up to
/// three extra neutrons (drawn unconditionally, so the RNG stream does not
/// depend on the multiplicity), and how many neutrons in all (`0` kills the
/// primary).
#[derive(Debug, Clone, Copy)]
pub struct OtherEmission {
    /// The primary's outgoing energy \[eV\].
    pub e: f64,
    /// The primary's outgoing direction.
    pub u: crate::geometry::position::Direction,
    /// Copies or a weight factor, from the yield.
    pub outcome: YieldOutcome,
    /// The reaction's MT.
    pub mt: i32,
}

/// Whether reaction `mt` is one of the "other" neutron-emitting channels, given
/// which MTs are present. The exclusions are every channel the kernel already
/// has an arm for, every absorption, and every lump beside its components
/// (the SUM_RULES families), so nothing is counted twice.
fn is_other_neutron_mt(mt: i32, has: &dyn Fn(i32) -> bool) -> bool {
    use njoy_outram_park_fork::acer::ce_decode::ALWAYS_REDUNDANT_MTS;
    if ALWAYS_REDUNDANT_MTS.contains(&mt) {
        return false;
    }
    match mt {
        2 | 4 | 5 | 10 | 16 | 17 | 18 | 19 | 20 | 21 | 38 => false,
        50..=91 => false,
        102..=117 => false,
        600..=849 => false,
        875..=891 if has(16) => false,
        // Photon-production and heating/damage bookkeeping MTs.
        150 | 151 => false,
        m if m >= 200 => false,
        _ => true,
    }
}

/// Neutron multiplicity of reaction `mt` when the evaluation carries no yield
/// of its own (MF=4 + MF=5), from ACER's table (`acefc.f90:5859-5868`) plus
/// the ENDF definition of MT=30 (n,2n2alpha), which ACER lists as 1.
fn endf_mt_multiplicity(mt: i32) -> u32 {
    match mt {
        6..=9 | 11 | 16 | 24 | 26 | 30 | 41 | 46..=49 => 2,
        17 | 25 | 42 => 3,
        37 => 4,
        _ => 1,
    }
}

/// The law of one "other" neutron-emitting ACE reaction (GitHub #365 audit),
/// from its decoded DLW entry. Correlated laws and phase space become an
/// `OtherLaw::Correlated` (a single branch, or the LNW mixture); MF=5-style
/// laws (4/7/9/11, or a chain of them) an `OtherLaw::Uncorrelated` with the AND
/// cosine; LAW=3 two-body kinematics with the AND cosine. The frame is the
/// sign of TY, as for every other ACE reaction.
fn ace_other_law(
    decoded: &njoy_outram_park_fork::acer::ce_laws::AceEnergyLaw,
    table: &njoy_outram_park_fork::acer::read::RawAceTable,
    i: usize,
    ty: i32,
    ctx: &AceLawContext,
) -> Result<OtherLaw, NjoyError> {
    use njoy_outram_park_fork::acer::ce_laws::{
        ace_phase_space_chi, to_chi_and_angular, AceEnergyLaw,
    };
    let lct = if ty < 0 { 2 } else { 1 };
    let cm_frame = ty < 0;
    let single = |spectrum: ChiTabular, angular: ContinuumAngular| {
        OtherLaw::Correlated(ContinuumEmission {
            branches: vec![ContinuumBranch {
                spectrum,
                yield_pairs: Vec::new(),
                yield_interp: Vec::new(),
                applicability: None,
                angular,
            }],
            cm_frame,
        })
    };
    Ok(match decoded {
        AceEnergyLaw::Tabulated { law: code @ (44 | 61), rows, incident_interp } => {
            let (chi, ang) = to_chi_and_angular(rows, *code, incident_interp);
            single(chi, ang)
        }
        AceEnergyLaw::PhaseSpace { npsx, apsx } => {
            match ace_phase_space_chi(*npsx, *apsx, ctx.awr, ctx.q, ctx.e_lo, ctx.e_hi) {
                Some(chi) => single(chi, ContinuumAngular::NBodyPhaseSpace { n_bodies: *npsx, mass_ratio: *apsx, awr: ctx.awr, q_value: ctx.q }),
                None => OtherLaw::StandIn,
            }
        }
        AceEnergyLaw::TwoBodyLevel { .. } => {
            OtherLaw::TwoBody(openmc_ace_angle(table, i + 1, lct, ctx.e_hi / 1.0e6)?.unwrap_or_default())
        }
        AceEnergyLaw::DiscretePhoton { .. } => OtherLaw::StandIn,
        other => match other.as_fission_spectrum() {
            Some(energy) => OtherLaw::Uncorrelated(UncorrelatedEmission {
                energy,
                angular: openmc_ace_angle(table, i + 1, lct, ctx.e_hi / 1.0e6)?.unwrap_or_default(),
                lct,
                yield_n: 1,
            }),
            None => match other {
                AceEnergyLaw::Mixture(parts) => OtherLaw::Correlated(ContinuumEmission {
                    branches: ace_lnw_mixture(parts, table, i, ctx)?,
                    cm_frame,
                }),
                _ => OtherLaw::StandIn,
            },
        },
    })
}

/// The reaction-level numbers an ACE law needs beyond its own DLW words, for
/// [`ace_lnw_mixture`]: the target mass and `Q` (LAW=66's `E'_max(E)`) and the
/// incident range the reaction is open over (LAW=66's synthesised grid).
///
/// Scalars only — the table itself is passed alongside rather than held, so the
/// struct needs no lifetime (root `CLAUDE.md`, Rust design rules).
#[derive(Debug, Clone, Copy)]
struct AceLawContext {
    /// Target-to-neutron mass ratio, from the table header.
    awr: f64,
    /// Reaction `QI` \[eV\], from LQR.
    q: f64,
    /// Lowest incident energy the reaction is open at \[eV\] (its threshold).
    e_lo: f64,
    /// Top of the table's energy grid \[eV\].
    e_hi: f64,
}

/// Turn an ACE DLW **`LNW` chain** that is not all MF=5-style laws into one
/// [`ContinuumBranch`] per link, each carrying its applicability `p_k(E)` —
/// the transport form of OpenMC's `ReactionProduct { distribution_,
/// applicability_ }` (`src/reaction_product.cpp`, read by
/// `openmc/data/reaction.py:1082-1092`). GitHub #365.
///
/// # Which links convert, and why the rest refuse
///
/// | link | branch | exact? |
/// |---|---|---|
/// | LAW=44 (Kalbach-Mann) | `ChiTabular` + `ContinuumAngular::KalbachMann` | yes — same conversion as a single law 44 |
/// | LAW=61 (tabulated cosine) | `ChiTabular` + `ContinuumAngular::LabTabulated` | yes — same conversion as a single law 61 |
/// | LAW=66 (phase space) | `ace_phase_space_chi` + `EvaluatedIsotropic` | yes — same conversion as a single law 66 |
/// | LAW=4 with an isotropic (or absent, `LAND <= 0`) AND cosine | `ChiTabular` + `EvaluatedIsotropic` | yes |
/// | LAW=4 with an **anisotropic** AND cosine | refused | — |
/// | LAW=7/9/11 in a chain with a correlated law | refused | — |
/// | LAW=3 / LAW=2 in a chain | refused | — |
///
/// A chain made **only** of LAW=4/7/9/11 never reaches here: it is an
/// uncorrelated MF=5 mixture and goes to `UncorrelatedEmission` whole, with
/// the AND cosine, as before.
///
/// The refused links are refused because **no producer writes them and no
/// representation here carries them exactly**, not because they are hard:
///
/// - NJOY2016's ACER writes a reaction's DLW chain from *either* MF=6
///   (`acelf6`: links are always 44/61/66/67 — `acefc.f90:7389-7395` sets the
///   law to 44 for LAW=1, 67 for LAW=7, 66 for LAW=6) *or* MF=5 (`acelf5`: 4/7/9/11), never both, because
///   an ENDF reaction's neutron is described by MF=6 or by MF=4+MF=5. So a
///   correlated+uncorrelated chain has no generator to test against.
/// - An analytic law (7/9/11) has no exact `ChiTabular` form — tabulating it
///   would be an approximation — and `ContinuumBranch` holds a `ChiTabular`.
/// - An anisotropic AND cosine for a LAW=4 link lives on the AND block's own
///   incident grid, uncorrelated with `E'`; `ContinuumAngular` is indexed by the
///   *energy* law's `(table, row)`, so carrying it would mean resampling it onto
///   another grid. (OpenMC applies AND to the uncorrelated links only, and the
///   format sets `LAND = -1` whenever a correlated law carries the angle, so in
///   practice a mixed chain's LAW=4 link is isotropic — which *is* converted.)
///
/// Refusing keeps the failure loud; the message names the link.
fn ace_lnw_mixture(
    parts: &[(Tab1, njoy_outram_park_fork::acer::ce_laws::AceEnergyLaw)],
    table: &njoy_outram_park_fork::acer::read::RawAceTable,
    reaction_index: usize,
    ctx: &AceLawContext,
) -> Result<Vec<ContinuumBranch>, NjoyError> {
    use njoy_outram_park_fork::acer::ce_laws::{
        ace_phase_space_chi, decode_angular, to_chi_and_angular, AceEnergyLaw,
    };
    let mut branches = Vec::with_capacity(parts.len());
    for (applicability, law) in parts {
        let (spectrum, angular) = match law {
            AceEnergyLaw::Tabulated {
                law: code @ (44 | 61),
                rows,
                incident_interp,
            } => to_chi_and_angular(rows, *code, incident_interp),
            AceEnergyLaw::Tabulated {
                law: 4,
                rows,
                incident_interp,
            } => {
                // The AND cosine, if there is one, belongs to this link. `lct`
                // only labels the frame of the returned table; isotropy does not
                // depend on it.
                if let Some(and) = decode_angular(table, reaction_index + 1, 1)? {
                    if !and.is_all_isotropic() {
                        return Err(NjoyError::NotPorted(
                            "ACE DLW LNW chain with a LAW=4 link whose AND cosine is \
                             anisotropic, alongside a correlated law: the cosine is on \
                             the AND grid and no branch representation carries it (no \
                             NJOY-written table does this; see ace_lnw_mixture)",
                        ));
                    }
                }
                to_chi_and_angular(rows, 4, incident_interp)
            }
            AceEnergyLaw::PhaseSpace { npsx, apsx } => {
                let Some(chi) =
                    ace_phase_space_chi(*npsx, *apsx, ctx.awr, ctx.q, ctx.e_lo, ctx.e_hi)
                else {
                    return Err(NjoyError::NotPorted(
                        "ACE DLW LNW chain with a LAW=66 link whose phase space is \
                         empty over the reaction's range (NPSX outside 3..=5, or \
                         E'max <= 0 everywhere); dropping one link of a mixture \
                         would renormalise the others",
                    ));
                };
                (chi, ContinuumAngular::NBodyPhaseSpace { n_bodies: *npsx, mass_ratio: *apsx, awr: ctx.awr, q_value: ctx.q })
            }
            AceEnergyLaw::Analytic { .. } => {
                return Err(NjoyError::NotPorted(
                    "ACE DLW LNW chain mixing an analytic law (7/9/11) with a correlated \
                     or phase-space law: no exact tabulated form, and ACER never writes \
                     one (MF=5 and MF=6 laws are not chained together)",
                ))
            }
            AceEnergyLaw::Tabulated { .. }
            | AceEnergyLaw::TwoBodyLevel { .. }
            | AceEnergyLaw::DiscretePhoton { .. }
            | AceEnergyLaw::Mixture(_) => {
                return Err(NjoyError::NotPorted(
                    "ACE DLW LNW chain containing a two-body, discrete-photon or nested \
                     chain link: not a continuum neutron law",
                ))
            }
        };
        branches.push(ContinuumBranch {
            spectrum,
            yield_pairs: Vec::new(),
            yield_interp: Vec::new(),
            applicability: Some(applicability.clone()),
            angular,
        });
    }
    Ok(branches)
}

/// The fission-MT counterpart of [`ace_lnw_mixture`]: an `LNW` chain on a
/// fission reaction that is not all MF=5-style laws, as a
/// [`FissionSpectrum::Mixture`] over its links.
///
/// A tabulated link (4/44/61) contributes its outgoing-energy table and **drops
/// its angle** — exactly what the single-law fission path above does, because
/// ACER forces fission into the laboratory frame and fission emission is
/// isotropic there (`acefc.f90` `acelf6`: `if (mth.eq.18) lct=1`). An analytic
/// link keeps its law. Anything else is refused: a phase space or a two-body
/// law is not a fission spectrum.
fn ace_lnw_fission_mixture(
    parts: &[(Tab1, njoy_outram_park_fork::acer::ce_laws::AceEnergyLaw)],
) -> Result<FissionSpectrum, NjoyError> {
    use njoy_outram_park_fork::acer::ce_laws::{to_chi_and_angular, AceEnergyLaw};
    let mut out = Vec::with_capacity(parts.len());
    for (p, law) in parts {
        let spectrum = match law {
            AceEnergyLaw::Tabulated {
                law: code,
                rows,
                incident_interp,
            } => FissionSpectrum::ContinuousTabular(
                to_chi_and_angular(rows, *code, incident_interp).0,
            ),
            AceEnergyLaw::Analytic { spectrum, .. } => spectrum.clone(),
            _ => {
                return Err(NjoyError::NotPorted(
                    "ACE DLW LNW chain on a fission MT with a phase-space, two-body or \
                     nested link: not a fission spectrum",
                ))
            }
        };
        out.push((p.clone(), spectrum));
    }
    Ok(FissionSpectrum::Mixture(out))
}

fn build_inelastic_levels(recon: &ReconrResult) -> Vec<InelasticLevel> {
    let mut levels: Vec<InelasticLevel> = recon
        .sections
        .iter()
        .enumerate()
        .filter_map(|(section, s)| {
            let n = s.mt.number();
            if (51..=90).contains(&n) {
                Some(InelasticLevel {
                    mt: s.mt,
                    q: s.qi,
                    continuum: false,
                    section,
                level_params: None,
                })
            } else if n == 91 {
                Some(InelasticLevel {
                    mt: s.mt,
                    q: s.qi,
                    continuum: true,
                    section,
                level_params: None,
                })
            } else {
                None
            }
        })
        .collect();

    // Fallback: only the lumped MT=4 total inelastic is present (no resolved
    // levels) — treat it as one continuum channel rather than dropping it.
    if levels.is_empty() {
        if let Some((section, s)) = recon.sections.iter().enumerate().find(|(_, s)| s.mt.number() == 4) {
            levels.push(InelasticLevel {
                mt: s.mt,
                q: s.qi,
                continuum: true,
                section,
                level_params: None,
            });
        }
    }
    levels
}

/// A constant-in-energy ν̄ table for one nuclide — the stopgap secondary-data
/// source until ACER 4b (ENDF MF=1/452) is wired through njoy.
///
/// The fast MGXS already folds an energy-dependent ν̄ into its `nu_fission`
/// column, so this table only governs the sub-`e_max` resonance range, where a
/// bare fast sphere fissions rarely; a single representative value is adequate.
/// Non-fissionable nuclides get ν̄ ≡ 0.
///
/// Values are total (prompt + delayed) ν̄ near threshold, from ENDF/B evaluations.
fn nubar_for(name: &str, fissionable: bool) -> NuBar {
    if !fissionable {
        return NuBar {
            energy: vec![1.0e-3, 2.0e7],
            nu_total: vec![0.0, 0.0],
            poly: None,
            interp: Vec::new(),
        };
    }
    let nu = match name {
        "U233" => 2.49,
        "U235" => 2.44,
        "U238" => 2.49, // fast-threshold fission; negligible below e_max
        "Pu239" => 2.88,
        "Pu241" => 2.94,
        "Th232" => 2.45,
        _ => 2.50,
    };
    NuBar {
        energy: vec![1.0e-3, 2.0e7],
        nu_total: vec![nu, nu],
        poly: None,
        interp: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// gh:#689: with `incident_interp = [(2, 1)]` (one histogram region) every
    /// draw between two incident energies comes from the LOWER table; with
    /// lin-lin (`INT = 2`) both tables are drawn from (control).
    #[test]
    fn a_histogram_incident_grid_uses_the_lower_table_only() {
        use njoy_outram_park_fork::nuclear_data::secondary::{ChiEout, ChiTabular};
        let one = |e: f64| ChiEout { e_out: vec![e], pdf: vec![1.0], cdf: vec![1.0], linlin: true, n_discrete: 0 };
        let mk = |int: u32| ChiTabular {
            incident: vec![1.0e6, 2.0e6],
            tables: vec![one(1.0e6), one(5.0e6)],
            incident_interp: vec![(2, int)],
        };
        let draws = |chi: &ChiTabular| {
            let mut seed = 3u64;
            (0..200).map(|_| sample_continuous_tabular(chi, 1.5e6, &mut seed)).collect::<Vec<f64>>()
        };
        assert!(draws(&mk(1)).iter().all(|&e| e == 1.0e6), "histogram: lower table only");
        let lin = draws(&mk(2));
        assert!(lin.contains(&1.0e6) && lin.contains(&5.0e6), "control: lin-lin draws both");
        // The Kalbach-Mann / correlated laws (44/61) call the sampler with the
        // histogram rule off: a single INT=1 region still picks at random.
        let mut seed = 3u64;
        let both: Vec<f64> = (0..200)
            .map(|_| sample_continuous_tabular_indexed_with(&mk(1), 1.5e6, &mut seed, false).0)
            .collect();
        assert!(both.contains(&1.0e6) && both.contains(&5.0e6), "histogram_ok = false: random pick");
    }

    /// gh:#688: mixture weights `p_k(E)` clamp to the end value outside their
    /// table, as OpenMC's `Tabulated1D` does. Law 0 has weight 0 and law 1 weight
    /// 1 everywhere in `[1, 10]` eV, so at `E = 100` eV (above the table) the
    /// draw must come from law 1. Before, both weights read 0 and the draw fell
    /// back to `parts[0]`.
    #[test]
    fn mixture_weights_clamp_outside_their_table() {
        let tab = |w: f64| njoy_outram_park_fork::endf::Tab1 { head: njoy_outram_park_fork::endf::Cont { c1: 0.0, c2: 0.0, l1: 0, l2: 0, n1: 0, n2: 2 }, interp: vec![], pairs: vec![(1.0, w), (10.0, w)] };
        let law = |v: f64| FissionSpectrum::Tabulated { e_out: vec![v], pdf: vec![1.0] };
        let mix = FissionSpectrum::Mixture(vec![(tab(0.0), law(1.0)), (tab(1.0), law(10.0))]);
        let mut seed = 1u64;
        for e_in in [0.5, 5.0, 100.0] {
            assert_eq!(sample_chi(&mix, e_in, &mut seed), 10.0, "e_in = {e_in}");
        }
    }

    /// GitHub #463 item 1: the absorption fallback counts OpenMC's full
    /// disappearance set, MT=155/182/191-193/197 included, on both the
    /// searched and the indexed path. Fails before 2026-09-30, where MT=155
    /// and MT=197 fell into the elastic remainder and the sum read 1 b
    /// instead of 1 + 2 + 4 b.
    #[test]
    fn absorption_fallback_counts_every_disappearance_mt() {
        let flat = |mt: i32, v: f64| ReconrSection {
            lr: 0,
            mt: MtReaction::from_any(mt),
            qi: 0.0,
            pairs: vec![(1.0e-5, v), (2.0e7, v)],
        };
        let recon = ReconrResult {
            material: njoy_outram_park_fork::reconr::mf1::MaterialInfo {
                za: 3006.0,
                awr: 5.9,
                lrp: 0,
                lfi: 0,
                nlib: 0,
                elis: 0.0,
                nfor: 6,
                emax: 2.0e7,
            },
            sections: vec![flat(1, 10.0), flat(2, 3.0), flat(102, 1.0), flat(155, 2.0), flat(197, 4.0)],
            resonance_upper_limit: None,
            unresolved_table: None,
            temperature_k: 0.0,
        };
        let e = 1.0e6;
        assert_eq!(absorption_mt27(&recon, 0.0, e), 7.0);
        let index = SectionIndex::new(&recon);
        let grid = UnionGrid::new(&recon);
        assert_eq!(absorption_mt27_indexed(&recon, &index, &grid, grid.locate(e), 0.0, e), 7.0);
        assert_eq!(absorption_mt27_indexed(&recon, &index, &grid, None, 0.0, e), 7.0);
    }

    /// The exponential angular sampler must reproduce its target mean cosine μ̄ —
    /// the whole point of a maximum-entropy model with a prescribed first moment.
    /// Averaging many CDF-inverted draws over uniform ξ recovers μ̄ for values that
    /// span the P1-valid range and well beyond it (μ̄ = 0.6, 0.85), where a linear
    /// law would be invalid.
    #[test]
    fn exponential_sampler_reproduces_mean_cosine() {
        let n = 200_000usize;
        for &target in &[0.05_f64, 0.2, 0.333, 0.6, 0.85] {
            let mut sum = 0.0;
            for i in 0..n {
                // Deterministic low-discrepancy sweep of ξ ∈ (0,1) for a stable mean.
                let xi = (i as f64 + 0.5) / n as f64;
                let mu = sample_exponential_mu(target, xi);
                assert!((-1.0..=1.0).contains(&mu), "μ in range");
                sum += mu;
            }
            let mean = sum / n as f64;
            assert!(
                (mean - target).abs() < 5.0e-3,
                "μ̄ target {target}, sampled {mean}"
            );
        }
    }

    /// A negative mean cosine (backscatter) is handled symmetrically, and a
    /// near-zero μ̄ degenerates to isotropic (mean ≈ 0).
    #[test]
    fn exponential_sampler_handles_backward_and_isotropic() {
        let n = 100_000usize;
        let mean = |target: f64| -> f64 {
            (0..n)
                .map(|i| sample_exponential_mu(target, (i as f64 + 0.5) / n as f64))
                .sum::<f64>()
                / n as f64
        };
        assert!((mean(-0.4) + 0.4).abs() < 5.0e-3, "backward μ̄ reproduced");
        assert!(mean(0.0).abs() < 5.0e-3, "isotropic mean ≈ 0");
    }

    /// The MF=5 outgoing-energy CDF inversion ([`sample_ct_table_indexed`]) reproduces the
    /// distribution it was built from. A uniform outgoing spectrum on [0, 2 MeV]
    /// (histogram pdf, CDF = [0, ½, 1]) must sample uniformly, so a deterministic
    /// low-discrepancy sweep of ξ recovers the analytic mean of 1 MeV and every
    /// draw lands inside the tabulated support.
    #[test]
    fn ct_table_uniform_reproduces_mean() {
        let t = ChiEout {
            e_out: vec![0.0, 1.0e6, 2.0e6],
            pdf: vec![5.0e-7, 5.0e-7, 5.0e-7], // ∫ = 1 over [0, 2 MeV]
            cdf: vec![0.0, 0.5, 1.0],
            linlin: false,
            n_discrete: 0,
        };
        let n = 100_000usize;
        let mut sum = 0.0;
        for i in 0..n {
            let r1 = (i as f64 + 0.5) / n as f64;
            let e = sample_ct_table_indexed(&t, r1).0;
            assert!(
                (0.0..=2.0e6).contains(&e),
                "E' {e} outside tabulated support"
            );
            sum += e;
        }
        let mean = sum / n as f64;
        assert!((mean - 1.0e6).abs() < 1.0e4, "uniform mean {mean} ≈ 1 MeV");
    }

    /// The energy-dependent χ hardens with incident energy — the whole point of the
    /// MF=5 law over a fixed Watt spectrum. With a low-energy table on [0, 2 MeV]
    /// and a high-energy table on [0, 4 MeV], the incident-energy envelope
    /// interpolation ([`sample_continuous_tabular`]) must lift the mean outgoing
    /// energy as the incident energy sweeps from the bottom to the top of the grid.
    #[test]
    fn continuous_tabular_hardens_with_incident_energy() {
        let low = ChiEout {
            e_out: vec![0.0, 1.0e6, 2.0e6],
            pdf: vec![5.0e-7, 5.0e-7, 5.0e-7],
            cdf: vec![0.0, 0.5, 1.0],
            linlin: false,
            n_discrete: 0,
        };
        let high = ChiEout {
            e_out: vec![0.0, 2.0e6, 4.0e6],
            pdf: vec![2.5e-7, 2.5e-7, 2.5e-7],
            cdf: vec![0.0, 0.5, 1.0],
            linlin: false,
            n_discrete: 0,
        };
        let chi = ChiTabular {
            incident: vec![1.0e5, 2.0e7],
            tables: vec![low, high],
            // Synthetic fixture: no evaluation TAB2 behind it.
            incident_interp: Vec::new(),
        };
        let mean_at = |e_in: f64| -> f64 {
            let mut seed = 12345u64;
            let n = 200_000usize;
            (0..n)
                .map(|_| sample_continuous_tabular(&chi, e_in, &mut seed))
                .sum::<f64>()
                / n as f64
        };
        let m_lo = mean_at(1.0e5);
        let m_hi = mean_at(2.0e7);
        assert!(
            (m_lo - 1.0e6).abs() < 2.0e4,
            "low-incident mean {m_lo} ≈ 1 MeV"
        );
        assert!(
            (m_hi - 2.0e6).abs() < 2.0e4,
            "high-incident mean {m_hi} ≈ 2 MeV"
        );
        assert!(m_hi > 1.5 * m_lo, "χ must harden: {m_lo} → {m_hi}");
    }

    /// A flat (energy-independent) `Tab1`: two points at the same `y`, spanning
    /// well past the `e_in` used in the tests below (including the "restriction
    /// far above the spectrum scale" cases) — [`eval_tab1`] returns `0.0` outside
    /// a table's range, so the span must cover every incident energy queried.
    fn flat_tab1(y: f64) -> Tab1 {
        Tab1 {
            head: njoy_outram_park_fork::endf::Cont {
                c1: 0.0,
                c2: 0.0,
                l1: 0,
                l2: 0,
                n1: 1,
                n2: 2,
            },
            interp: vec![(2, 2)],
            pairs: vec![(1.0e-5, y), (1.0e9, y)],
        }
    }

    /// **LF=7 (Maxwell).** With a restriction energy far below the fission-spectrum
    /// scale (rejection essentially never fires), the sampled mean must match the
    /// closed-form Maxwellian mean `⟨E'⟩ = 1.5θ`, and every draw must respect
    /// `E' ≤ e_in − u`.
    #[test]
    fn maxwell_lf7_matches_theoretical_mean_and_respects_restriction() {
        let theta = flat_tab1(1.0e6);
        let (u, e_in) = (0.0, 5.0e7); // restriction far above the spectrum scale
        let mut seed = 42u64;
        let n = 200_000usize;
        let mut sum = 0.0;
        for _ in 0..n {
            let e = sample_maxwell_lf7(&theta, u, e_in, &mut seed);
            assert!(
                e <= e_in - u,
                "E'={e} exceeds restriction e_in-u={}",
                e_in - u
            );
            sum += e;
        }
        let mean = sum / n as f64;
        assert!(
            (mean - 1.5e6).abs() < 3.0e4,
            "Maxwell mean {mean} ≈ 1.5θ = 1.5 MeV"
        );
    }

    /// **LF=9 (evaporation).** Unrestricted, the evaporation pdf `E'e^{-E'/θ}` is a
    /// Gamma(2,θ) distribution with mean `2θ`; every draw must respect `E' ≤ e_in −
    /// u`.
    #[test]
    fn evaporation_lf9_matches_theoretical_mean_and_respects_restriction() {
        let theta = flat_tab1(1.0e6);
        let (u, e_in) = (0.0, 5.0e7);
        let mut seed = 7u64;
        let n = 200_000usize;
        let mut sum = 0.0;
        for _ in 0..n {
            let e = sample_evaporation_lf9(&theta, u, e_in, &mut seed);
            assert!(
                e <= e_in - u,
                "E'={e} exceeds restriction e_in-u={}",
                e_in - u
            );
            sum += e;
        }
        let mean = sum / n as f64;
        assert!(
            (mean - 2.0e6).abs() < 4.0e4,
            "evaporation mean {mean} ≈ 2θ = 2 MeV"
        );
    }

    /// **LF=9, restricted.** With `u` chosen so `e_in − u` sits well inside the
    /// unrestricted spectrum's support, every draw must still respect the cutoff —
    /// the rejection loop actually has to reject, not just pass through.
    #[test]
    fn evaporation_lf9_restriction_actually_bites() {
        let theta = flat_tab1(1.0e6);
        let (u, e_in) = (0.0, 5.0e5); // e_in - u = 0.5 MeV, well below 2θ mean
        let mut seed = 99u64;
        for _ in 0..10_000 {
            let e = sample_evaporation_lf9(&theta, u, e_in, &mut seed);
            assert!(
                e <= e_in - u + 1.0,
                "E'={e} exceeds tight restriction {}",
                e_in - u
            );
        }
    }

    /// **LF=11 (energy-dependent Watt).** Every draw respects the restriction
    /// energy, and the sampled mean is in the right ballpark for a Watt spectrum
    /// with `a = 1 MeV`, `b = 2.249e-6 eV⁻¹` (unrestricted mean
    /// `1.5a + 0.25a²b ≈ 1.5 + 0.56 = 2.06` MeV, same closed form as the
    /// energy-independent [`FissionSpectrum::Watt`]).
    #[test]
    fn watt_lf11_matches_theoretical_mean_and_respects_restriction() {
        let a = flat_tab1(1.0e6);
        let b = flat_tab1(2.249e-6);
        let (u, e_in) = (0.0, 5.0e7);
        let mut seed = 123u64;
        let n = 200_000usize;
        let mut sum = 0.0;
        for _ in 0..n {
            let e = sample_watt_lf11(&a, &b, u, e_in, &mut seed);
            assert!(
                e <= e_in - u,
                "E'={e} exceeds restriction e_in-u={}",
                e_in - u
            );
            sum += e;
        }
        let mean = sum / n as f64;
        let expected = 1.5e6 + 0.25 * 1.0e6 * 1.0e6 * 2.249e-6;
        assert!(
            (mean - expected).abs() < 5.0e4,
            "Watt mean {mean} ≈ {expected}"
        );
    }

    /// **Mixture (NK>1).** Two Maxwell partitions with very different θ, mixed by
    /// a constant `p_k` — the overall sampled mean must land at the p_k-weighted
    /// average of the two partitions' means, confirming [`sample_chi`] both
    /// dispatches by `p_k(e_in)` and recurses into the chosen law correctly.
    ///
    /// `e_in` is set to 20θ for the larger partition (`θ₂ = 1e7`): with only ~5×
    /// headroom the LF=7 restriction-energy rejection genuinely truncates the
    /// Gamma(1.5,θ) tail and pulls the mean down — that was tried first and is
    /// correct *sampler* behaviour, not a bug, but it isn't what this test is
    /// checking, so enough headroom is used that truncation is negligible.
    #[test]
    fn mixture_dispatches_by_partition_weight() {
        let p1 = flat_tab1(0.8);
        let p2 = flat_tab1(0.2);
        let law1 = FissionSpectrum::Maxwell {
            theta: flat_tab1(1.0e5),
            u: 0.0,
        };
        let law2 = FissionSpectrum::Maxwell {
            theta: flat_tab1(1.0e7),
            u: 0.0,
        };
        let chi = FissionSpectrum::Mixture(vec![(p1, law1), (p2, law2)]);

        let mut seed = 55u64;
        let n = 2_000_000usize;
        let e_in = 2.0e8; // 20× θ₂ — negligible restriction truncation
        let sum: f64 = (0..n).map(|_| sample_chi(&chi, e_in, &mut seed)).sum();
        let mean = sum / n as f64;
        let expected = 0.8 * 1.5e5 + 0.2 * 1.5e7;
        assert!(
            (mean - expected).abs() < 8.0e4,
            "mixture mean {mean} ≈ {expected}"
        );
    }

    /// **V&V — native union-grid breakpoints.**
    ///
    /// *Methodology.* Build the LOW-tier (`from_core`) nuclide U-238 — the CORE
    /// WMP set's richest window structure — and ask for its native energy grid on
    /// `[1e-3, 2e7]` eV. This exercises [`Nuclide::native_energy_grid_with_thinning`]'s `Core`
    /// arm: the WMP window edges (uniform in `√E`) plus the fast MGXS
    /// `group_bounds`, clamped to the band with both endpoints pinned. Pass
    /// criterion: the returned grid is (a) strictly ascending (required for
    /// binary-search interpolation on the union grid), (b) entirely within
    /// `[1e-3, 2e7]`, (c) starts exactly at `1e-3` and ends exactly at `2e7`
    /// (endpoints pinned), and (d) has length ≥ 3 — proving genuine WMP
    /// window-edge nodes survived between the two endpoints (U-238 has many
    /// windows), not just the pinned endpoints.
    ///
    /// *Results* (measured 2026-07-17, CORE WMP `wmp_core.wmpl`, ENDF/B-VII.1
    /// U-238): the grid has **4321** strictly-increasing nodes spanning exactly
    /// `[1e-3, 2e7]` eV — the WMP window edges of U-238 dominate, confirming the
    /// structural breakpoints are captured. (This is *not* resonance-peak
    /// resolution; see the method's honesty note — the analytic Doppler shape is
    /// smooth between these window edges.)
    #[test]
    fn native_energy_grid_is_sorted_and_bounded() {
        let nuc = Nuclide::from_core("U238").expect("U238 in CORE WMP set");
        let (e_min, e_max) = (1.0e-3_f64, 2.0e7_f64);
        let grid = match nuc.native_energy_grid_with_thinning(e_min, e_max, Some(1.0e-12)) {
            Ok(grid) => grid,
            Err(err) => panic!("valid band and tolerance: {err}"),
        };

        assert!(
            grid.len() >= 3,
            "expected window edges beyond the two endpoints, got {}",
            grid.len()
        );
        assert_eq!(grid[0], e_min, "grid must start exactly at e_min");
        assert_eq!(
            grid[grid.len() - 1],
            e_max,
            "grid must end exactly at e_max"
        );
        for w in grid.windows(2) {
            assert!(
                w[1] > w[0],
                "grid must be strictly ascending: {} !> {}",
                w[1],
                w[0]
            );
        }
        for &e in &grid {
            assert!(
                (e_min..=e_max).contains(&e),
                "node {e} outside [{e_min}, {e_max}]"
            );
        }
    }

    /// [`thin_energy_nodes`] on inputs the test knows are valid.
    fn thinned(nodes: Vec<f64>, lo: f64, hi: f64, tol: Option<f64>) -> Vec<f64> {
        match thin_energy_nodes(nodes, lo, hi, tol) {
            Ok(grid) => grid,
            Err(err) => panic!("valid band and tolerance: {err}"),
        }
    }

    /// **Explicit thinning (2026-11-26).** Two distinct energies 5e-13
    /// apart (relative) at 1 keV, plus an exact duplicate. Prediction: the
    /// duplicate goes in both modes; the default (`None`) and `Some(0.0)`
    /// keep both distinct nodes; `Some(1e-12)`, the old rule, merges them.
    #[test]
    fn thinning_is_off_by_default_and_merges_only_when_asked() {
        let (a, b) = (1.0e3_f64, 1.0e3 * (1.0 + 5.0e-13));
        assert!(b > a && (b - a).abs() <= 1.0e-12 * a, "the old rule merges a and b");
        let nodes = vec![b, a, a];
        let none = thinned(nodes.clone(), 1.0, 1.0e4, None);
        assert_eq!(none, vec![1.0, a, b, 1.0e4]);
        let zero = thinned(nodes.clone(), 1.0, 1.0e4, Some(0.0));
        assert_eq!(zero, none);
        let thin = thinned(nodes, 1.0, 1.0e4, Some(1.0e-12));
        assert_eq!(thin, vec![1.0, a, 1.0e4]);
    }

    /// The requested endpoints survive thinning, the test is absolute below
    /// 1 eV, and equal endpoints give one node.
    #[test]
    fn thinning_keeps_both_endpoints() {
        let (lo, hi) = (1.0e-5_f64, 2.0e7_f64);
        let near_hi = hi * (1.0 - 5.0e-13);
        let near_lo = lo + 5.0e-13; // within 1e-12 eV absolute, far relatively
        for tol in [None, Some(1.0e-12)] {
            let g = thinned(vec![near_lo, 1.0, near_hi], lo, hi, tol);
            assert_eq!(g[0], lo, "{tol:?}");
            assert_eq!(*g.last().unwrap(), hi, "{tol:?}");
        }
        let thin = thinned(vec![near_lo, 1.0, near_hi], lo, hi, Some(1.0e-12));
        assert_eq!(thin, vec![lo, 1.0, hi]);
        let none = thinned(vec![near_lo, 1.0, near_hi], lo, hi, None);
        assert_eq!(none, vec![lo, near_lo, 1.0, near_hi, hi]);
        assert_eq!(thinned(vec![], 3.0, 3.0, Some(1.0)), vec![3.0]);
        assert_eq!(thinned(vec![], 3.0, 3.5, Some(1.0)), vec![3.0, 3.5]);
    }

    /// Negative and non-finite tolerances, and a bad band, are refused.
    #[test]
    fn thinning_refuses_bad_tolerances() {
        for t in [-1.0e-12, f64::NAN, f64::INFINITY] {
            assert!(matches!(
                thin_energy_nodes(vec![1.0], 0.1, 10.0, Some(t)),
                Err(NjoyError::InvalidInput(_))
            ));
        }
        assert!(thin_energy_nodes(vec![1.0], 10.0, 0.1, None).is_err());
        assert!(thin_energy_nodes(vec![1.0], 0.1, f64::NAN, None).is_err());
    }

    /// On U-238's CORE grid the unthinned grid holds every node of the
    /// `Some(1e-12)` one, and a bad tolerance is refused through the method.
    #[test]
    fn unthinned_native_grid_holds_every_thinned_node() {
        let nuc = Nuclide::from_core("U238").expect("U238 in CORE WMP set");
        let (e_min, e_max) = (1.0e-3_f64, 2.0e7_f64);
        let thin = match nuc.native_energy_grid_with_thinning(e_min, e_max, Some(1.0e-12)) {
            Ok(grid) => grid,
            Err(err) => panic!("valid band and tolerance: {err}"),
        };
        let full = match nuc.native_energy_grid_with_thinning(e_min, e_max, None) {
            Ok(grid) => grid,
            Err(err) => panic!("valid band: {err}"),
        };
        assert!(full.len() >= thin.len());
        assert!(full.windows(2).all(|w| w[1] > w[0]));
        assert!(thin.iter().all(|e| full.binary_search_by(|x| x.partial_cmp(e).unwrap()).is_ok()));
        assert!(nuc.native_energy_grid_with_thinning(e_min, e_max, Some(-1.0)).is_err());
    }

    /// The Langevin inverse round-trips: L(L⁻¹(μ̄)) = μ̄, where L(λ)=coth λ − 1/λ.
    #[test]
    fn langevin_inverse_round_trips() {
        for &mu in &[-0.85_f64, -0.3, 0.05, 0.333, 0.6, 0.9] {
            let lambda = langevin_inverse(mu);
            let l = 1.0 / lambda.r_tanh() - 1.0 / lambda;
            assert!((l - mu).abs() < 1.0e-6, "L(L⁻¹({mu})) = {l}");
        }
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// Delayed-neutron data (GitHub #262)
// ═══════════════════════════════════════════════════════════════════════════

/// Per-nuclide fission quantities the tallies read (gh:#2201).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FissionRelease {
    /// `Q` of the first fission reaction \[eV\] (`fission_rx_[0]->q_value_`),
    /// what `kappa-fission` multiplies.
    pub q_reaction: f64,
    /// Prompt fission energy release \[eV\] against incident energy.
    pub q_prompt: Option<njoy_outram_park_fork::hdf5::function1d::Function1D>,
    /// Recoverable fission energy release \[eV\] against incident energy.
    pub q_recoverable: Option<njoy_outram_park_fork::hdf5::function1d::Function1D>,
    /// Fission-fragment and delayed-beta energy release \[eV\], the fission
    /// part of an eigenvalue run's neutron kerma.
    pub fragments: Option<njoy_outram_park_fork::hdf5::function1d::Function1D>,
    /// See [`Self::fragments`].
    pub betas: Option<njoy_outram_park_fork::hdf5::function1d::Function1D>,
    /// The prompt fission neutron yield against incident energy.
    pub prompt_nu: Option<njoy_outram_park_fork::hdf5::function1d::Function1D>,
}

/// A polynomial or tabulated function at `e` \[eV\], as OpenMC's
/// `Function1D` evaluates it (`src/endf.cpp`): clamped outside a table.
pub(crate) fn function_at(f: Option<&njoy_outram_park_fork::hdf5::function1d::Function1D>, e: f64) -> f64 {
    use njoy_outram_park_fork::hdf5::function1d::Function1D;
    match f {
        None => 0.0,
        Some(Function1D::Polynomial(p)) => p.coef.iter().rev().fold(0.0, |acc, c| acc * e + c),
        Some(Function1D::Tabulated(t)) => {
            if t.interpolation.iter().all(|&i| i == 2) {
                interp_table(&t.x, &t.y, e)
            } else {
                let regions: Vec<(u32, u32)> = t.breakpoints.iter().zip(&t.interpolation).map(|(&n, &i)| (n as u32, i as u32)).collect();
                njoy_outram_park_fork::nuclear_data::secondary::tabulated1d_at_xy(&regions, &t.x, &t.y, e)
            }
        }
    }
}

/// Delayed-neutron data for one nuclide: ENDF **MF=1/455** (precursor decay
/// constants and ν̄_d(E)) and **MF=5/455** (per-group share p_k(E)).
///
/// # Why this is on `Nuclide` and not derived at the tally
///
/// β_eff, Λ and every point-kinetics parameter downstream of them are
/// properties of *which* fission neutrons are delayed and *how long* their
/// precursors live. Neither is recoverable from a total-ν̄ transport run: a
/// code that transports prompt and delayed neutrons together, born at the same
/// instant, produces exactly the right `k` and has **no information at all**
/// about β. That is what this crate did before #262, and why
/// `DelayedGroupFilter` could only ever tally zero (GitHub #278).
///
/// # What is and is not modelled
///
/// The **yields and lifetimes** are here. The delayed neutrons are still born
/// at the same instant as the prompt ones in the eigenvalue path — the
/// standard `k`-eigenvalue approximation — so this supports the *ratio* route
/// to β_eff (`1 − k_p/k`), which is what #262 scope item 3 asks for. It does
/// **not** by itself give a time-dependent solution.
#[derive(Debug, Clone)]
pub struct DelayedData {
    /// Precursor decay constants λ_k \[s⁻¹\], in ENDF tape order.
    pub lambda: Vec<f64>,
    /// Incident-energy grid \[eV\] for ν̄_d, ascending.
    pub energy: Vec<f64>,
    /// Total delayed yield ν̄_d aligned with [`Self::energy`].
    pub nu_delayed: Vec<f64>,
    /// Per-group share `p_k(E)` as `(E [eV], fraction)`, one table per group.
    /// Empty when the evaluation carries MF=1/455 but no usable MF=5/455, in
    /// which case [`Self::group_fraction`] falls back to an equal split and
    /// says so.
    pub group_fraction: Vec<Vec<(f64, f64)>>,
    /// Interpolation regions `(NBT, INT)` of [`Self::nu_delayed`] and of each
    /// [`Self::group_fraction`] table, as the evaluation states them; empty
    /// means lin-lin. Honoured as OpenMC's `Tabulated1D` does (GitHub #365
    /// audit: both routes used to drop them).
    pub nu_delayed_interp: Vec<(u32, u32)>,
    /// See [`Self::nu_delayed_interp`]; one per group, or empty.
    pub group_fraction_interp: Vec<Vec<(u32, u32)>>,
    /// Each group's own yield table `y_k(E)` as `(E [eV], yield)`, where the
    /// data file gives one (OpenMC HDF5); empty otherwise, when the yield is
    /// `nu_d p_k`. The tallies read it, as `Nuclide::nu(E, delayed, d)` does
    /// (gh:#2201).
    pub group_yield: Vec<Vec<(f64, f64)>>,
    /// `true` when the tape used the energy-dependent decay-constant form
    /// (`LDG=1`) and [`Self::lambda`] holds only the lowest-energy set.
    /// Carried so a consumer can refuse rather than silently use a λ that is
    /// wrong at its energy.
    pub lambda_is_lowest_energy_only: bool,
    /// Per precursor group, the **delayed-neutron energy spectrum**, one per
    /// group in the same order as [`Self::lambda`] — GitHub #365 audit. Empty
    /// when the data does not carry them exactly. Transport then births every
    /// fission neutron with the prompt χ, which is what it did for all nuclides
    /// before this field existed.
    ///
    /// - ACE route: DNED, via `acer::delayed::decode_delayed`.
    /// - ENDF route: MF=5/455, via `nuclear_data::delayed::DelayedChiGroup::law`.
    ///   LF=5 with θ ≡ 1 and LF=1 are exact; anything else leaves this empty
    ///   for the whole nuclide.
    ///
    /// Sampled by [`Nuclide::sample_fission_energy`] as OpenMC's
    /// `sample_fission_neutron` (`src/physics.cpp`) samples: delayed with
    /// probability `nu_d(E)/nu_t(E)`, group by `p_k(E)`, energy from that
    /// group's law.
    pub spectra: Vec<FissionSpectrum>,
}

impl DelayedData {
    /// Read MF=1/455 and MF=5/455 off a tape. `Ok(None)` when the evaluation
    /// has no delayed-neutron data at all.
    /// Build from an **ACE** table's DNU/BDD blocks — GitHub #307 item 1.
    ///
    /// The ACE analogue of [`Self::from_tape`]. `Ok(None)` when the table has no
    /// delayed data (`JXS(24) == 0`), which is every non-fissionable nuclide —
    /// not an error, and not the same as "not decoded".
    ///
    /// `lambda_is_lowest_energy_only` is **false**: ACE stores one decay
    /// constant per group with no energy dependence, so there is no `LDG=1`
    /// analogue to flag. The ENDF route sets it when the tape used that form.
    pub fn from_ace(
        table: &njoy_outram_park_fork::acer::read::RawAceTable,
    ) -> Result<Option<Self>, NjoyError> {
        let Some(d) = njoy_outram_park_fork::acer::delayed::decode_delayed(table)? else {
            return Ok(None);
        };
        let spectra = if d.spectra.len() == d.lambda.len() { d.spectra } else { Vec::new() };
        Ok(Some(Self {
            lambda: d.lambda,
            energy: d.energy,
            nu_delayed: d.nu_delayed,
            group_fraction: d.group_fraction,
            nu_delayed_interp: d.nu_delayed_interp,
            group_fraction_interp: d.group_fraction_interp,
            lambda_is_lowest_energy_only: false,
            spectra,
            group_yield: Vec::new(),
        }))
    }

    pub fn from_tape(
        tape: &njoy_outram_park_fork::endf::tape::Tape,
        mat: i32,
    ) -> Result<Option<Self>, NjoyError> {
        use njoy_outram_park_fork::nuclear_data::delayed::{DelayedChi, DelayedNuBar};
        let Some(nu_d) = DelayedNuBar::from_endf(tape, mat)? else {
            return Ok(None);
        };
        let chi = DelayedChi::from_endf(tape, mat)?;
        // Spectra only when EVERY group has an exact law and the group count
        // matches the decay constants; a partial set would mix exact and
        // prompt-substituted groups.
        let spectra: Vec<FissionSpectrum> = match chi.as_ref() {
            Some(c)
                if c.groups.len() == nu_d.lambda.len()
                    && c.groups.iter().all(|g| g.law.is_some()) =>
            {
                c.groups.iter().filter_map(|g| g.law.clone()).collect()
            }
            _ => Vec::new(),
        };
        let (group_fraction, group_fraction_interp): (Vec<_>, Vec<_>) = chi
            .map(|c| {
                c.groups
                    .into_iter()
                    .map(|g| (g.fraction, g.fraction_interp))
                    .unzip()
            })
            .unwrap_or_default();
        Ok(Some(Self {
            lambda: nu_d.lambda,
            energy: nu_d.energy,
            nu_delayed: nu_d.nu_delayed,
            group_fraction,
            nu_delayed_interp: nu_d.interp,
            group_fraction_interp,
            lambda_is_lowest_energy_only: nu_d.ldg1_energy_dependent,
            spectra,
            group_yield: Vec::new(),
        }))
    }

    /// Number of precursor groups.
    pub fn n_groups(&self) -> usize {
        self.lambda.len()
    }

    /// Total delayed yield ν̄_d at incident energy `e` \[eV\], on the table's
    /// own regions ([`Self::nu_delayed_interp`]), clamped at the table ends.
    pub fn nu_delayed_at(&self, e: f64) -> f64 {
        if !njoy_outram_park_fork::nuclear_data::secondary::is_lin_lin(&self.nu_delayed_interp) {
            return njoy_outram_park_fork::nuclear_data::secondary::tabulated1d_at_xy(
                &self.nu_delayed_interp,
                &self.energy,
                &self.nu_delayed,
                e,
            );
        }
        interp_table(&self.energy, &self.nu_delayed, e)
    }

    /// Group `k`'s delayed yield at `e` \[eV\]: the file's own table where it
    /// has one, else `nu_d(e) p_k(e)`.
    pub fn group_yield_at(&self, k: usize, e: f64) -> f64 {
        let Some(table) = self.group_yield.get(k).filter(|t| !t.is_empty()) else {
            return self.nu_delayed_at(e) * self.group_fraction(k, e);
        };
        if let Some(r) = self.group_fraction_interp.get(k) {
            if !njoy_outram_park_fork::nuclear_data::secondary::is_lin_lin(r) {
                return njoy_outram_park_fork::nuclear_data::secondary::tabulated1d_at(r, table, e);
            }
        }
        let xs: Vec<f64> = table.iter().map(|&(x, _)| x).collect();
        let ys: Vec<f64> = table.iter().map(|&(_, y)| y).collect();
        interp_table(&xs, &ys, e)
    }

    /// Group `k`'s share of the delayed emission at incident energy `e`.
    ///
    /// Falls back to `1 / n_groups` when the evaluation carried no MF=5/455.
    /// That is a stated approximation, not a measurement: it gives the right
    /// *total* delayed fraction and the wrong *per-group* split, so a β_k
    /// spectrum built on it is not a result to quote.
    pub fn group_fraction(&self, k: usize, e: f64) -> f64 {
        if k >= self.n_groups() {
            return 0.0;
        }
        let Some(table) = self.group_fraction.get(k) else {
            return 1.0 / self.n_groups() as f64;
        };
        if table.is_empty() {
            return 1.0 / self.n_groups() as f64;
        }
        if let Some(r) = self.group_fraction_interp.get(k) {
            if !njoy_outram_park_fork::nuclear_data::secondary::is_lin_lin(r) {
                return njoy_outram_park_fork::nuclear_data::secondary::tabulated1d_at(r, table, e);
            }
        }
        let xs: Vec<f64> = table.iter().map(|&(x, _)| x).collect();
        let ys: Vec<f64> = table.iter().map(|&(_, y)| y).collect();
        interp_table(&xs, &ys, e)
    }

    /// Whether the per-group split came from the evaluation (`true`) or is the
    /// equal-split fallback (`false`).
    pub fn has_evaluated_group_split(&self) -> bool {
        self.group_fraction.len() == self.n_groups()
            && self.group_fraction.iter().all(|t| !t.is_empty())
    }
}

/// Lin-lin interpolation on an ascending grid, clamped at both ends.
/// A yield table at `e`: the lin-lin path it always took when the table is
/// lin-lin (bit-identical), OpenMC's `Tabulated1D` on its regions otherwise.
fn yield_table_at(pairs: &[(f64, f64)], interp: &[(u32, u32)], e: f64) -> f64 {
    if njoy_outram_park_fork::nuclear_data::secondary::is_lin_lin(interp) {
        interp_pairs(pairs, e)
    } else {
        njoy_outram_park_fork::nuclear_data::secondary::tabulated1d_at(interp, pairs, e)
    }
}

/// Lin-lin interpolation of `(x, y)` pairs, clamped at the ends.
fn interp_pairs(p: &[(f64, f64)], x: f64) -> f64 {
    match p.len() {
        0 => 0.0,
        1 => p[0].1,
        n => {
            if x <= p[0].0 {
                return p[0].1;
            }
            if x >= p[n - 1].0 {
                return p[n - 1].1;
            }
            let k = p.partition_point(|q| q.0 <= x);
            let ((x0, y0), (x1, y1)) = (p[k - 1], p[k]);
            if x1 > x0 { y0 + (y1 - y0) * (x - x0) / (x1 - x0) } else { y1 }
        }
    }
}

/// `(1 - f) y[i] + f y[i + 1]` on a reaction's own table, as `Reaction::xs`;
/// `None` outside it.
fn interpolate_xs(p: &[(f64, f64)], e: f64) -> Option<f64> {
    let hi = p.partition_point(|&(x, _)| x <= e);
    if hi == 0 || hi == p.len() {
        return None;
    }
    let ((e0, s0), (e1, s1)) = (p[hi - 1], p[hi]);
    let f = (e - e0) / (e1 - e0);
    Some((1.0 - f) * s0 + f * s1)
}

fn interp_table(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    if xs.is_empty() || ys.len() != xs.len() {
        return 0.0;
    }
    if x <= xs[0] {
        return ys[0];
    }
    if x >= xs[xs.len() - 1] {
        return ys[ys.len() - 1];
    }
    let i = xs.partition_point(|&g| g <= x).max(1) - 1;
    let (x0, x1) = (xs[i], xs[i + 1]);
    if x1 == x0 {
        return ys[i];
    }
    ys[i] + (ys[i + 1] - ys[i]) * (x - x0) / (x1 - x0)
}

impl Nuclide {
    /// What the fission-energy tallies read, or `None` for a nuclide with no
    /// fission or a data route that does not carry it.
    pub(crate) fn fission_release(&self) -> Option<&FissionRelease> {
        self.fission_release.as_deref()
    }

    /// The nuclide's delayed-neutron data, or `None` when its evaluation
    /// carries none.
    pub fn delayed(&self) -> Option<&DelayedData> {
        self.delayed.as_ref()
    }

    /// **Ablation control: transport with the PROMPT yield only.**
    ///
    /// Deliberately incomplete physics; a measurement tool, not a model
    /// option. An eigenvalue run over a set of prompt-only nuclides gives
    /// `k_p`, and `β_eff ≈ 1 − k_p / k` is the ratio route to the effective
    /// delayed fraction (GitHub #262 scope item 3).
    ///
    /// # This silently does nothing on a nuclide with no delayed data
    ///
    /// `ν̄_d` is zero there, so `k_p == k` and the resulting β is zero. That
    /// is not a measurement of "no delayed neutrons"; it is the absence of
    /// MT=455 on the tape. [`crate::physics::kinetics`] checks for it and
    /// refuses rather than reporting the zero.
    pub fn with_prompt_only_nubar(mut self) -> Self {
        self.prompt_only = true;
        self
    }

    /// Whether this nuclide is currently in the prompt-only ablation.
    pub fn is_prompt_only(&self) -> bool {
        self.prompt_only
    }

    /// Whether this nuclide can fission at all, judged by its ν̄ being
    /// non-zero somewhere on the fast range.
    ///
    /// Used to decide whether missing delayed data *matters*: a
    /// non-fissionable nuclide has no delayed neutrons to be missing.
    pub fn is_fissionable(&self) -> bool {
        [0.0253, 1.0e3, 1.0e6, 1.4e7]
            .iter()
            .any(|&e| self.nu_bar(e) > 0.0)
    }

    /// Delayed yield ν̄_d(E), and 0 for a nuclide with no delayed data.
    pub fn nu_delayed(&self, e: f64) -> f64 {
        self.delayed.as_ref().map_or(0.0, |d| d.nu_delayed_at(e))
    }

    /// Prompt yield ν̄_p(E) = ν̄(E) − ν̄_d(E).
    ///
    /// # The subtraction, and why it is floored at zero
    ///
    /// ν̄ comes from MF=1/452 (total) and ν̄_d from MF=1/455; they are separate
    /// tabulations on separate grids, so their difference can go very slightly
    /// negative at a grid point through interpolation alone. A negative prompt
    /// yield is unphysical and would make `k_prompt` exceed `k`, inverting the
    /// sign of β. Flooring is the right fix and is stated rather than hidden;
    /// it has never been observed to bite by more than ~1e-6 on the
    /// evaluations in `reference-data/endf/`.
    pub fn nu_prompt(&self, e: f64) -> f64 {
        (self.nu_bar(e) - self.nu_delayed(e)).max(0.0)
    }

    /// Delayed fraction β(E) = ν̄_d(E) / ν̄(E) for this nuclide alone.
    ///
    /// **This is not β_eff.** It is the nuclide's bare delayed fraction, with
    /// no spatial or energy weighting by the adjoint flux. β_eff for a system
    /// is what [`crate::physics::kinetics`] computes.
    pub fn delayed_fraction(&self, e: f64) -> f64 {
        let nu = self.nu_bar(e);
        if nu > 0.0 {
            self.nu_delayed(e) / nu
        } else {
            0.0
        }
    }

    /// Sample whether a fission neutron born at incident energy `e` is
    /// **delayed**, and from which precursor group — gh:#262.
    ///
    /// Returns `None` for a prompt neutron and `Some(k)` for a delayed one from
    /// 0-based group `k`. `None` is also returned when the evaluation carries no
    /// MF=1/455 at all, which is the honest answer for *"this evaluation does
    /// not say"* rather than a claim that the nuclide emits no delayed neutrons.
    ///
    /// # Method
    ///
    /// Two variates. The first decides delayed vs prompt against
    /// [`Self::delayed_fraction`] — `nu_d(E) / nu(E)`, the evaluation's own
    /// `beta` at that energy. The second picks the group from the
    /// **normalised** `p_k(E)` table by inverse transform.
    ///
    /// # Why `p_k` is normalised here rather than trusted
    ///
    /// `DelayedData::group_fraction` interpolates each group's table
    /// independently, so the shares at an arbitrary `E` need not sum to exactly
    /// 1 — interpolation of six independent curves does not preserve their sum,
    /// and a tape may carry slightly inconsistent tables. Dividing by the
    /// realised sum makes the draw a proper distribution at every energy. The
    /// alternative — comparing a cumulative against a raw sum below 1 — silently
    /// biases the last group, which is the one a naive inverse transform hands
    /// the leftover probability to.
    ///
    /// A non-positive sum means the tables carry nothing usable at this energy;
    /// the neutron is then reported prompt rather than assigned to an arbitrary
    /// group, because "which group" has no answer there.
    ///
    /// # What this does NOT do
    ///
    /// * ~~It does **not** change the emission spectrum: a delayed neutron is
    ///   still born from the prompt `chi`.~~ **CORRECTED 2026-11-19** (gh:#693): `sample_fission_energy_below`
    ///   samples the delayed spectra (MF=5/455).
    /// * ~~Nothing in the transport loop calls this yet; `Site` has no field for
    ///   a precursor group.~~ **CORRECTED 2026-11-19** (gh:#693): `transport_csg.rs` calls it at fission
    ///   and `Site::delayed_group` carries the tag across generations.
    pub fn sample_delayed_group(&self, e: f64, seed: &mut u64) -> Option<usize> {
        let d = self.delayed()?;
        let beta = self.delayed_fraction(e);
        if beta <= 0.0 || crate::rng::lcg::prn(seed) >= beta {
            return None;
        }
        let n = d.n_groups();
        if n == 0 {
            return None;
        }
        let shares: Vec<f64> = (0..n).map(|k| d.group_fraction(k, e).max(0.0)).collect();
        let sum: f64 = shares.iter().sum();
        if sum <= 0.0 {
            return None;
        }
        let xi = crate::rng::lcg::prn(seed) * sum;
        let mut acc = 0.0;
        for (k, s) in shares.iter().enumerate() {
            acc += s;
            if xi < acc {
                return Some(k);
            }
        }
        // Round-off at the top of the cumulative: the last group owns it.
        Some(n - 1)
    }
}

#[cfg(test)]
mod uncorrelated_mixture_tests {
    use super::*;
    use njoy_outram_park_fork::acer::angular::ElasticAngular;
    use njoy_outram_park_fork::endf::{Cont, Tab1};

    /// gh:#2197: with several energy distributions, the distribution is picked
    /// first, then the cosine, then the energy, as OpenMC's
    /// `ReactionProduct::sample` does.
    #[test]
    fn the_distribution_is_picked_before_the_cosine() {
        let head = Cont { c1: 0.0, c2: 0.0, l1: 0, l2: 0, n1: 1, n2: 2 };
        let half = Tab1 { head, interp: vec![(2, 2)], pairs: vec![(0.0, 0.5), (2.0e7, 0.5)] };
        let line = |e: f64| FissionSpectrum::Tabulated { e_out: vec![e, 2.0 * e], pdf: vec![1.0 / e, 1.0 / e] };
        let law = UncorrelatedEmission {
            energy: FissionSpectrum::Mixture(vec![(half.clone(), line(1.0e5)), (half, line(1.0e6))]),
            angular: ElasticAngular { energies: Vec::new(), lct: 1 },
            lct: 1,
            yield_n: 1,
        };
        for start in 1..20u64 {
            let (mut seed, mut expect) = (start, start);
            let (e_out, mu) = sample_uncorrelated_emission(&law, 8.0e6, &mut seed);
            let low = prn(&mut expect) <= 0.5;
            assert_eq!(mu.to_bits(), (2.0 * prn(&mut expect) - 1.0).to_bits());
            let scale = if low { 1.0e5 } else { 1.0e6 };
            assert!(e_out >= scale && e_out <= 2.0 * scale);
        }
    }
}

#[cfg(test)]
mod correlated_fission_tests {
    use super::*;

    /// gh:#2197: a correlated prompt-fission law gives the energy and the
    /// cosine from one draw sequence, energy first, as OpenMC's
    /// `CorrelatedAngleEnergy::sample` does.
    #[test]
    fn a_correlated_prompt_law_is_sampled_energy_first() {
        let mut nuc = match Nuclide::from_core("U235") {
            Ok(n) => n,
            Err(e) => panic!("U235 is core data: {e:?}"),
        };
        let table = ChiEout {
            e_out: vec![1.0e6, 3.0e6],
            pdf: vec![5.0e-7, 5.0e-7],
            cdf: vec![0.0, 1.0],
            linlin: false,
            n_discrete: 0,
        };
        let spectrum = ChiTabular { incident: vec![0.0, 2.0e7], tables: vec![table.clone(), table], incident_interp: Vec::new() };
        let law = correlated_fission(&spectrum, &ContinuumAngular::EvaluatedIsotropic);
        nuc.prompt_fission_correlated = Some(law.clone());
        nuc.delayed_spectra_ablated = true;
        let u = crate::geometry::position::Direction::new(0.0, 0.6, 0.8);
        for start in 1..20u64 {
            let (mut seed, mut expect) = (start, start);
            let (_, e, dir) = nuc.sample_fission_neutron_openmc_partial(2.0e6, 2.0e7, u, None, &mut seed);
            let _delayed_test = prn(&mut expect);
            let (want_e, mu) = crate::physics::scatter::sample_continuum_branch(
                &law,
                2.0e6,
                crate::physics::scatter::ContinuumAngularMode::Evaluated,
                &mut expect,
            );
            let want_dir = crate::physics::scatter::rotate_angle_openmc(u, mu, None, &mut expect);
            assert_eq!(e.to_bits(), want_e.to_bits());
            assert_eq!((dir.u.to_bits(), seed), (want_dir.u.to_bits(), expect));
        }
    }
}
