//! RECONR — Reconstruct pointwise cross sections from resonance parameters.
//!
//! Ported from `reconr.f90` in NJOY2016 (~5 700 lines of Fortran 90).
//!
//! RECONR converts an ENDF evaluation into a PENDF tape: all MF=3 cross sections
//! become fully pointwise (lin-lin TAB1), with resonance contributions from MF=2
//! added to the smooth background. The result is a fine-grid representation ready
//! for Doppler broadening in BROADR.
//!
//! ## Porting phases
//!
//! | Phase | Content | Status |
//! |-------|---------|--------|
//! | 2a | MF=1/MF=2 headers, linearisation, LRU=0 (H-2) | done |
//! | 2b | SLBW/MLBW resonance evaluation (Ar-37 LRU=1, LRF=2) | done |
//! | 2c | Reich-Moore (LRF=3, e.g. U-235) | done |
//! | 2d | Unresolved resonances (LRU=2): UNRESR then PURR | ~~**next to port** (blocks σ above the resolved region — 20 keV for U-238; see `docs/porting-plan.md` §8)~~ **CORRECTED 2026-11-24 (gh:#667):** done — `urr::add_unresolved_ranges` (`csunr1`/`csunr2`, `sigunr`); UNRESR and PURR are ported |
//! | 2e | R-Matrix Limited (LRF=7, via `crate::samm`) | ~~**wired, unverified** (2026-07-07 — compiles/type-checks, not yet run against a real evaluation; see `../samm/README.md`)~~ **CORRECTED 2026-11-24 (gh:#667):** compared with NJOY2016 on Cl-35 and Sr-88 (`tests/reconr_cl35_rml_njoy_golden.rs`, `tests/reconr_sr88_lrf7_kbk_njoy_golden.rs`) |
//! | 2f | Adler-Adler (LRF=4, `crate::reconr::aa`) | ~~**wired, unverified** (2026-07-07 — zero-temperature only, matching SLBW/Reich-Moore's Doppler-deferred-to-BROADR architecture; compiles/type-checks, not yet run against a real evaluation)~~ **CORRECTED 2026-11-24 (GitHub #1323):** 0 K and `tempr > 0` compared with NJOY2016 on a hand-built range (`tests/reconr_temperature_and_lrx_vs_njoy2016.rs`); no held evaluation is Adler-Adler |
//! | 2g | `tempr > 0` (psi/chi, `csmlbw2`) and the LRX competitive width (`csbw`) | done 2026-11-24 (GitHub #1323, #1731); RM/RML refused at `tempr > 0` |
//!
//! All resolved-resonance formalisms ENDF-6 defines (LRF=1/2/3/4/7) are now
//! parsed and reconstructed by RECONR.
//!
//! ## Entry point
//!
//! ```no_run
//! use std::fs::File;
//! use njoy_outram_park_fork::{endf::tape::Tape, reconr::{reconr, ReconrConfig}};
//!
//! let tape = Tape::read(File::open("n-018_Ar_37-tendl2023.endf").unwrap()).unwrap();
//! let config = ReconrConfig { mat: 1828, tolerance: 0.001, temperature: 0.0 };
//! let result = reconr(&tape, &config).unwrap();
//! println!("Material ZA = {}", result.material.za);
//! ```

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
pub mod aa;
mod csbw;
pub mod csunr;
pub mod linearize;
pub mod lunion;
pub mod mf1;
pub mod mf2;
pub mod rm;
pub mod urr;
pub mod rml;
mod seam;
mod sigma_walk;
pub mod slbw;

pub use mf1::MaterialInfo;
pub use mf2::{
    EnergyRange, LState, ResonanceFormalism, ResonanceInfo, RmLState, RmResonance, SlbwResonance,
};

use petir::mathf::RealMath;
use crate::{
    endf::{records::SectionCursor, tape::Tape, MtReaction},
    mixr::mix::sigfig,
    NjoyError,
};
use slbw::{channel_radius, csslbw_elastic_step, eval_mlbw_lstate, eval_mlbw_lstate_radii, eval_slbw_lstate_parts};

// ── Public configuration and result types ─────────────────────────────────────

/// Configuration for one RECONR run on a single material.
#[derive(Debug, Clone)]
pub struct ReconrConfig {
    /// Material number (MAT) to process.
    pub mat: i32,
    /// Fractional reconstruction tolerance.
    ///
    /// Cross sections are linearised until the linear interpolation error is
    /// below this fraction of the local value. NJOY default: `0.001` (0.1%).
    pub tolerance: f64,
    /// Reconstruction temperature \[K\]. `0.0` = 0 K (no Doppler shift).
    ///
    /// ~~(Read nowhere: any value returned 0 K data.)~~ **CHANGED 2026-11-10
    /// (GitHub #662):** ~~only `0.0` is accepted; [`reconr`] refuses anything
    /// else.~~ **CHANGED 2026-11-24 (GitHub #1323):** `T > 0` is reconstructed
    /// as upstream does it for SLBW, MLBW and Adler-Adler, and refused for
    /// Reich-Moore and R-Matrix Limited. Upstream RECONR's `tempr > 0`
    /// Doppler-broadens SLBW and
    /// Adler-Adler through the ψ/χ line shapes and switches MLBW to
    /// `csmlbw2` (`reconr.f90:2613-2618, 2775, 3167, 4352`), ~~none of which is
    /// ported~~ all ported; for Reich-Moore and R-Matrix Limited it reaches `cssammy`,
    /// which never reads `tempr`, so NJOY2016 itself returns 0 K resonances
    /// under a `tempr` label there (`csrmat`'s refusal, `:3232`, is reached
    /// only when the SAMMY method is off). Reconstruct at 0 K and broaden
    /// with [`crate::broadr`], as every caller in this workspace does. Also
    /// refused at `T > 0`: an MLBW range with `NRO != 0` ~~or adjoining another
    /// resolved range~~ (**CHANGED 2026-11-24, GitHub #340:** reconstructed by
    /// the one walk).
    pub temperature: f64,
}

/// One reconstructed MF=3 section, ready for Doppler broadening.
#[derive(Debug, Clone)]
pub struct ReconrSection {
    /// ENDF MF=3 breakup flag `LR` (the TAB1 header's `L2`), carried through
    /// verbatim from the evaluation.
    ///
    /// `0` for an ordinary two-body or lumped channel. A **non-zero** value on
    /// an inelastic level (MT=51-91) names a *second*, simultaneous breakup of
    /// the residual nucleus, using the same numbering as the MT it stands for:
    /// e.g. `LR=22` is `(n,n'alpha)`, `LR=32` is `(n,n'd)`, `LR=33` is
    /// `(n,n't)`. It is **not** redundant with `mt` and it is not rare on light
    /// nuclides -- in ENDF/B-VIII.0, Li-6 carries `LR=32` on 30 of its levels,
    /// Li-7 `LR=33` on 31, B-10 a mix of `LR=22/28/35`, C-12 `LR=23`. GASPR
    /// needs it to credit those breakup particles (`gaspr.f90:565-608`).
    pub lr: i32,
    /// Reaction type. Use `MtReaction::try_from(n)` or `MtReaction::from_any(n)`
    /// to convert from a raw integer if needed.
    pub mt: MtReaction,
    /// Reaction Q-value QI \[eV\] from the MF=3 TAB1 header (the energy released,
    /// or `< 0` threshold for endothermic reactions). Carried through so ACER can
    /// fill the ACE LQR block (which stores QI in MeV). `0.0` for elastic.
    pub qi: f64,
    /// Fully lin-lin (energy \[eV\], σ \[b\]) grid, sorted by energy.
    pub pairs: Vec<(f64, f64)>,
}

impl ReconrSection {
    /// The energy grid \[eV\], as its own contiguous vector.
    ///
    /// [`Self::pairs`] carries the same numbers interleaved, which is the
    /// natural Rust shape and an awkward one for array consumers: NumPy, a
    /// plotting call, or anything else that wants two columns has to
    /// transpose it. These two accessors hand over the columns directly.
    #[must_use]
    pub fn energies(&self) -> Vec<f64> {
        self.pairs.iter().map(|&(e, _)| e).collect()
    }

    /// The cross sections \[b\], aligned with [`Self::energies`].
    #[must_use]
    pub fn xs(&self) -> Vec<f64> {
        self.pairs.iter().map(|&(_, s)| s).collect()
    }

    /// Number of points on the grid.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pairs.len()
    }

    /// Whether the grid is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }
}

/// Result of running RECONR on one material.
#[derive(Debug, Clone)]
pub struct ReconrResult {
    /// Material header from MF=1/MT=451.
    pub material: MaterialInfo,
    /// Reconstructed MF=3 sections, sorted by MT.
    pub sections: Vec<ReconrSection>,
    /// Upper limit \[eV\] of the resonance region as upstream RECONR records it
    /// on the PENDF MF=2/MT=151 range record — the value BROADR reads back as
    /// its default `thnmax` (top energy for Doppler broadening). See
    /// [`ResonanceInfo::pendf_resonance_upper_limit`]. `None` when the
    /// material has no MF=2 at all (BROADR then defaults to 6.5 MeV).
    ///
    /// For U-238 this is 2e4 eV: the top of the resolved range. Broadening
    /// above it would run SIGMA1 over the unresolved region's energy-*averaged*
    /// MF=3 values, which is not what the kernel assumes — upstream never does
    /// (`broadr.f90:107-124`), and neither does
    /// [`crate::broadr::doppler_broaden_below`].
    pub resonance_upper_limit: Option<f64>,
    /// The **MF=2/MT=152** unresolved table, as ENDF rows ready to write to a
    /// PENDF — `genunr`'s output (`reconr.f90:1628-1735`). `None` when the
    /// material has no `LRU = 2` range.
    ///
    /// This is the infinitely-dilute unresolved cross section on `eunr`, the
    /// grid RECONR evaluates on; GROUPR reads it back through
    /// [`crate::groupr::urr_pendf::read_urr_from_tape`]. It is **0 K** — RECONR
    /// writes it before any broadening, and UNRESR/PURR later write their own
    /// temperature-dependent MT=152 in its place.
    ///
    /// Carried through [`crate::broadr::broaden_result`] unchanged, because
    /// BROADR does not touch MF=2 (`broadr.f90` copies it through). A broadened
    /// result therefore still carries the 0 K table, which is what upstream
    /// produces — not an oversight.
    pub unresolved_table: Option<Vec<[f64; 6]>>,
    /// The temperature \[K\] these cross sections represent: `0.0` from
    /// RECONR, the broadening temperature after [`crate::broadr`].
    ///
    /// It is the PENDF's own temperature (MF=1/MT=451's `TEMP`, which BROADR
    /// reads as `temp`, `broadr.f90:381`), and BROADR broadens by the
    /// difference `T − tempin` from it (`tempef=tempk-tempin`,
    /// `broadr.f90:605-610`). Before 2026-11-10 (GitHub #617) the port had no
    /// such field and always broadened by the full `T`, which over-broadens an
    /// already-broadened input (293.6 K data taken "to" 900 K came out at
    /// about 1194 K).
    pub temperature_k: f64,
}

impl ReconrResult {
    /// This result as a module downstream of RECONR sees it: written to a
    /// PENDF tape and read back. Every energy, cross section and Q passes
    /// through ENDF's 11-column float field (`a11`, `endf.f90:882-981`, ported
    /// as [`crate::endf::parse::format_endf_float`]).
    ///
    /// NJOY's modules talk through tapes, so this rounding is part of what
    /// ACER sees. It matters below `1e-9`, where a two-digit exponent leaves
    /// the mantissa **6** figures: measured on U-235 0 K, 246 768 SIG words
    /// (MT=51-89, 103, 107, 649, 800-835) differed from NJOY2016's in exactly
    /// that last figure before this was applied at the ACER boundary.
    pub fn through_pendf_text(&self) -> ReconrResult {
        use crate::endf::parse::{format_endf_float, parse_endf_float};
        let rt = |x: f64| parse_endf_float(&format_endf_float(x)).unwrap_or(x);
        let mut out = self.clone();
        for s in &mut out.sections {
            s.qi = rt(s.qi);
            for p in &mut s.pairs {
                *p = (rt(p.0), rt(p.1));
            }
        }
        out
    }

    /// Evaluate cross section \[b\] for a reaction at energy `e` \[eV\].
    ///
    /// Uses linear interpolation on the lin-lin grid. Returns `0.0` if
    /// `mt` is not present or `e` is outside the tabulated range.
    pub fn eval_mt(&self, mt: MtReaction, e: f64) -> f64 {
        match self.section_index(mt) {
            Some(idx) => self.eval_section(idx, e),
            None => 0.0,
        }
    }

    /// Position of reaction `mt`'s section in [`Self::sections`], or `None` if
    /// the evaluation does not carry it.
    ///
    /// For callers that evaluate the same reaction many times: look the section
    /// up once here, then call [`Self::eval_section`] with the index, instead of
    /// [`Self::eval_mt`], which repeats this linear search on every call.
    pub fn section_index(&self, mt: MtReaction) -> Option<usize> {
        self.sections.iter().position(|s| s.mt == mt)
    }

    /// Evaluate the cross section \[b\] of section `idx` at energy `e` \[eV\].
    ///
    /// Exactly what [`Self::eval_mt`] computes once it has found the section:
    /// `eval_mt` delegates here, so the two give the same value to the bit.
    /// Zero below a threshold section's first point; lin-lin interpolation
    /// inside; clamped to the endpoint above the last point.
    ///
    /// # Panics
    ///
    /// If `idx` is not a valid index into [`Self::sections`]. Take it from
    /// [`Self::section_index`] on this same result.
    pub fn eval_section(&self, idx: usize, e: f64) -> f64 {
        let sec = &self.sections[idx];
        // BELOW THE FIRST TABULATED POINT THE CROSS SECTION IS ZERO, NOT THE
        // FIRST POINT'S VALUE.
        //
        // An MF=3 section that begins above the evaluation's lower bound is a
        // THRESHOLD reaction, and a threshold reaction cannot occur below its
        // threshold. [`eval_lin_lin`] clamps to the endpoint, which is right for
        // the top of the grid and right for a section that spans the whole range,
        // and wrong here — it propagates the threshold value down to zero energy.
        //
        // It is wrong by more than round-off because evaluations do not all start
        // their threshold sections at zero. ENDF/B-VIII.0 F-19 opens MT=51 at
        // `(115 840 eV, 0.018129 b)` and MT=52 at `(207 460 eV, 0.0042683 b)`, so
        // the clamp gave F-19 a **constant 0.0224 b of inelastic scattering at
        // every energy below 115 keV**, all the way into the thermal range.
        //
        // That is not a small error in a cross section, it is a channel that
        // should not exist, and the kinematics make it worse: `two_body_scatter`
        // clamps a negative outgoing CM energy to zero, so a sub-threshold
        // "inelastic" collision drops the neutron to `E/(A+1)²` — a factor of 394
        // for fluorine, nearly six units of lethargy in one collision. Roughly
        // 0.6 % of F-19 collisions through the whole resonance region were
        // teleporting the neutron past it. See GitHub #193.
        // The test is `e0 > THRESHOLD_FLOOR_EV` and not simply `e < e0` so that a
        // section spanning the whole evaluation still CLAMPS at its bottom. Every
        // ENDF neutron sublibrary starts its full-range sections at 1e-5 eV, and
        // nothing thresholds below a keV, so any floor between them separates the
        // two cases; a neutron that slows below 1e-5 eV must keep seeing a finite
        // total cross section rather than a zero one and an infinite flight.
        match sec.pairs.first() {
            Some(&(e0, _)) if e < e0 && e0 > THRESHOLD_FLOOR_EV => 0.0,
            _ => eval_lin_lin(&sec.pairs, e),
        }
    }
}

/// Lowest first-abscissa \[eV\] an MF=3 section may have and still count as
/// spanning the whole evaluation rather than opening at a threshold.
///
/// ENDF neutron sublibraries start full-range sections at `1e-5 eV`, and the
/// lowest reaction thresholds in any evaluation are tens of keV, so the two
/// populations are separated by nine orders of magnitude. `1e-3 eV` sits in that
/// gap with room to spare in both directions.
pub const THRESHOLD_FLOOR_EV: f64 = 1.0e-3;

/// Linear interpolation on a sorted lin-lin (x,y) grid.
///
/// Returns the linearly interpolated y at `x`, **clamped to the endpoint values**
/// outside `[x_min, x_max]`; `0.0` only if the grid is empty. Callers that need a
/// threshold reaction to vanish below its threshold must test the first abscissa
/// themselves — [`ReconrResult::eval_mt`] does, and says why.
pub fn eval_lin_lin(pairs: &[(f64, f64)], x: f64) -> f64 {
    if pairs.is_empty() {
        return 0.0;
    }
    if x <= pairs[0].0 {
        return pairs[0].1;
    }
    if x >= pairs[pairs.len() - 1].0 {
        return pairs[pairs.len() - 1].1;
    }

    let idx = pairs.partition_point(|&(xi, _)| xi <= x);
    if idx == 0 {
        return pairs[0].1;
    }
    let (x0, y0) = pairs[idx - 1];
    let (x1, y1) = pairs[idx];
    if (x1 - x0).abs() < 1e-30 {
        return y0;
    }
    y0 + (y1 - y0) * (x - x0) / (x1 - x0)
}

// ── Main entry point ──────────────────────────────────────────────────────────

/// Reconstruct pointwise cross sections for one material.
///
/// Reads the material identified by `config.mat` from `tape`, linearises every
/// MF=3 section to lin-lin within `config.tolerance`, and adds resonance
/// contributions from MF=2 (~~SLBW/MLBW/Reich-Moore, Phases 2b/2c~~
/// **CORRECTED 2026-11-24, gh:#667:** SLBW, MLBW, Reich-Moore,
/// Adler-Adler and R-matrix-limited, and the unresolved range; see
/// `add_resonance_contributions` and `urr::add_unresolved_ranges`).
///
/// # Errors
///
/// - [`NjoyError::SectionNotFound`] — MF=1/MT=451 or MF=3 sections absent.
/// - ~~[`NjoyError::NotPorted`] — MF=2 contains LRF=4 (Adler-Adler).~~
///   **CORRECTED 2026-11-10:** Adler-Adler is reconstructed
///   ([`aa`]). [`NjoyError::NotPorted`] is returned for
///   `config.temperature > 0` (GitHub #662, see
///   [`ReconrConfig::temperature`]) ~~and for a multi-isotope (`NIS > 1`)
///   MF=2: the resolved ranges are rebuilt one at a time on the tape's own
///   background, so overlapping isotopes would replace rather than add to
///   each other, and the unresolved walk reads the first isotope only.~~
///   **CORRECTED 2026-11-24 (GitHub #1324):** a multi-isotope MF=2 is
///   reconstructed by one walk over every section ([`sigma_walk`]); it is
///   refused only with an R-matrix-limited range. ~~Also refused: an SLBW/MLBW
///   l-state with `LRX != 0` (competitive width, GitHub #666), which upstream
///   adds to MT=51, to the total and to every resonance's total width.~~
///   **CORRECTED 2026-11-24 (GitHub #1731, #1323):** `LRX != 0` is
///   reconstructed; `config.temperature > 0` is reconstructed for SLBW, MLBW
///   and Adler-Adler and refused for Reich-Moore, R-matrix-limited, and an MLBW
///   range with `NRO != 0` ~~or adjoining another resolved range~~ (**CHANGED
///   2026-11-24, GitHub #340:** that one is reconstructed by the one walk).
/// - [`NjoyError::InvalidInput`] — a negative or non-finite temperature, or
///   an MF=2 `NRO ≠ 0` range upstream refuses
///   ([`mf2::parse_resonance_info`]).
pub fn reconr(tape: &Tape, config: &ReconrConfig) -> Result<ReconrResult, NjoyError> {
    let mat = config.mat;
    let eps = config.tolerance;
    // GitHub #662: the temperature was read nowhere, so T > 0 silently gave
    // 0 K data. ~~T > 0 refused~~ ported for SLBW, MLBW and Adler-Adler
    // (GitHub #1323, 2026-11-24); see `refuse_hot` for what stays refused.
    if !(config.temperature >= 0.0 && config.temperature.is_finite()) {
        return Err(NjoyError::InvalidInput(format!(
            "RECONR temperature must be finite and >= 0 K, got {} K",
            config.temperature
        )));
    }
    let bw_ctx = csbw::BwContext::new(config.temperature);

    // MF=1/MT=451 — material header
    let mf1_sec = tape
        .section(mat, 1, 451)
        .ok_or(NjoyError::SectionNotFound {
            mat,
            mf: 1,
            mt: 451,
        })?;
    let material = mf1::parse_material_info(mf1_sec)?;

    // MF=2/MT=151 — resonance parameters (may be absent for charged-particle data)
    let res_info = if let Some(mf2_sec) = tape.section(mat, 2, 151) {
        mf2::parse_resonance_info(mf2_sec)?
    } else {
        ResonanceInfo::default()
    };
    // GitHub #666: `LRX != 0` gives SLBW/MLBW a competitive channel. ~~Not
    // ported, so refused.~~ Ported 2026-11-24 (GitHub #1731, `csbw`): its
    // width enters every resonance's total width and `sigp(5)` goes to MT=51.
    if config.temperature > 0.0 {
        refuse_hot(&res_info)?;
    }

    // AWI, the incident particle's mass ratio (MF=1/MT=451, third record);
    // `lunion`'s `awin`. 1 for a neutron sublibrary.
    //
    // ~~`rows.get(2)` for every format version~~ **CORRECTED 2026-11-11
    // (gh:#1369)**: upstream reads AWI only `if (iverf.ge.6)`
    // (`reconr.f90:247-256`) and keeps `awin = 1` below that. For ENDF/B-V
    // (`iverf = 5`) the third record is `hdatio`'s `(TEMP, 0, ...)`, so this
    // took the temperature (0) for AWI, which switched off `lunion`'s
    // kinematic threshold raise: C-nat (tape 511) lost 4 points in MT=1/2/102
    // and every inelastic threshold (4 812 000 eV against NJOY's 4 812 123).
    let awin = lunion_awin(mf1_sec);

    // MF=3 — background cross sections, as tabulated (after `lunion`'s
    // threshold raise). Every section is evaluated on RECONR's union grid
    // below, as `emerge` does (GitHub #340).
    let raw_mf3: Vec<(i32, crate::endf::records::Tab1)> = tape
        .sections()
        .iter()
        .filter(|s| s.key.mat == mat && s.key.mf == 3)
        .map(|sec| {
            let mut cur = SectionCursor::new(&sec.rows);
            let head = cur.read_cont()?; // MF=3 HEAD: ZA, AWR, 0, 0, 0, 0
            let mut tab1 = cur.read_tab1()?; // TAB1 header carries QM (c1), QI (c2)
            raise_threshold_to_kinematic(&mut tab1.pairs, tab1.head.c2, head.c2, awin)?;
            Ok((sec.key.mt, tab1))
        })
        .collect::<Result<Vec<_>, NjoyError>>()?;

    // The LRU=2 ranges of every isotope, parsed once for both phases below.
    // ~~`parse_lru2_ranges(&sec.rows[1..])`~~ read the first isotope only
    // (**CORRECTED 2026-11-24**, GitHub #1324).
    let urr_ranges = match tape.section(mat, 2, 151) {
        Some(sec) if sec.rows.len() > 1 => crate::unresr::mf2::parse_lru2_ranges_every_isotope(&sec.rows)?,
        _ => Vec::new(),
    };
    let bounds = sigma_walk::Rdfil2Bounds::new(&res_info, &urr_ranges);
    // `tempr > 0` with an MLBW range on a seam takes the one walk too: `csmlbw2`
    // keeps state between `sigma` calls, and only the one walk calls it in
    // `resxs`'s order across the seam (GitHub #340).
    let one_walk = bounds.needs_one_walk(&res_info) || (config.temperature > 0.0 && mlbw_on_resolved_seam(&res_info));
    if one_walk {
        sigma_walk::check_supported(&res_info)?;
    }

    let union = union_grid(tape, mat, &raw_mf3, &res_info, &urr_ranges, eps, awin, material.lrp)?;
    // `lunion` builds the grid from its in-memory TAB1s, but writes them to
    // its scratch tape `nscr1` (`tab1io(0,nout,...)`, `reconr.f90:1940`),
    // and `emerge` reads that tape. ~~So `emerge` sees a raised threshold as
    // printed~~ **CORRECTED 2026-11-12 (gh:#1496)**: `nscr1` is coded only
    // when `npend > 0` (`reconr.f90:155,193`); then `emerge` sees a raised
    // threshold as printed: `sigfig(thr,7,+1)` carries sigfig's 1e-13 bias,
    // which the 11-column field drops. Sr-88 (ENDF/B-VIII.1, `reconr 20 22`)
    // MT=63/66/72 were one unit off in the 7th figure at the point above the
    // threshold before this (2026-09-26). With `npend < 0` the scratch is
    // binary and the bias survives: Zr-90's MT=52/53/58 on decks 32/49/69
    // (`reconr -21 -22`) were one unit off the other way when this round
    // trip was unconditional. See [`reconr_for_deck`].
    let raw_mf3: Vec<(i32, crate::endf::records::Tab1)> = raw_mf3
        .into_iter()
        .map(|(mt, mut t)| {
            as_emerge_reads(&mut t);
            (mt, t)
        })
        .collect();
    // `emerge`'s resonance reactions (`itype != 0`) and the first resonance
    // point (`reconr.f90:4755-4775`).
    // `nrtot = 0` for LRP != 1 (`reconr.f90:304`): no resonance reactions.
    // And none when `resxs` returns early on an unresolved-only `lssf = 1`
    // material (`nrtot = 0`, `:2275-2279`; GitHub #666).
    let res_mts = if material.lrp == 1 && !bounds.no_resonance_points() { resonance_mts(&res_info) } else { Vec::new() };
    // `itype = 5` for MT=51 when `emerge` finds `lrx != 0` (`reconr.f90:4769`).
    let competitive_mts: Vec<i32> = if res_mts.is_empty() || csbw::final_lrx(&res_info.ranges) == 0 { Vec::new() } else { vec![51] };
    let res_mts: Vec<i32> = res_mts.into_iter().chain(competitive_mts.iter().copied()).collect();
    let first_res = rdfil2_nodes(&res_info, &urr_ranges).first().copied();
    let first_res_for = |mt: i32| first_res.filter(|_| res_mts.contains(&mt));
    let iverf_out = tape.section(mat, 1, 451).map_or(6, |s| crate::moder::layout::iverf_from_mf1(&s.rows));
    let mut sections: Vec<ReconrSection> = raw_mf3
        .iter()
        .filter(|(mt, _)| !not_on_pendf(*mt, iverf_out))
        .map(|(mt, t)| ReconrSection {
            lr: t.head.l2,
            mt: MtReaction::from_any(*mt),
            qi: t.head.c2,
            pairs: evaluate_on_union(t, &union, first_res_for(*mt)),
        })
        .collect();
    sections.sort_by_key(|s| i32::from(s.mt));

    // Phase 2a-bis: MF=2/MT=152 -- `genunr` (reconr.f90:1628-1735).
    //
    // BUILT BEFORE ANY RESONANCE CONTRIBUTION IS ADDED, and the ordering is
    // load-bearing. `genunr` reads the evaluation's own MF=3 off the input tape
    // (`:1698`, `call findf(mata,3,0,nin)`) -- the background, with nothing
    // reconstructed into it. Building from `sections` after Phase 2b instead
    // feeds it the resolved-range reconstruction as though it were background,
    // which on U-234 overstates the stored total and elastic by 32 % and 36 %
    // at 1.5e3 eV, the energy the resolved and unresolved ranges share.
    // `genunr` reads the tape's own MF=3 with `gety1` (`:1698-1722`).
    let raw_bkg = |mt: i32, e: f64| {
        raw_mf3.iter().find(|(m, _)| *m == mt).map(|(_, t)| {
            let mut g = crate::endf::gety1::Gety1::new(t);
            let _ = g.get(0.0);
            g.get(e).y
        })
    };
    // ~~`SunrTable::build`~~: `rdfil2`'s `eunr` (overlap window and negation)
    // and its one `lssf` (**CORRECTED 2026-11-24**, GitHub #666, #1324).
    let sunr = if urr_ranges.is_empty() {
        None
    } else {
        urr::SunrTable::build_rdfil2(&urr_ranges, bounds.lssf, bounds.intunr, (bounds.eresu, bounds.eresr, bounds.eresh), raw_bkg)?
    };
    // `sunr(7)=tempr` (`reconr.f90:1657`).
    let unresolved_table = sunr.as_ref().map(|t| t.rows(material.za, material.awr, config.temperature));

    // Phase 2a-ter: upstream's `mtr18` rule (`anlyzd`, `reconr.f90:557-561`).
    // When the evaluation carries MT=19, MT=18 is a REDUNDANT reaction:
    // `lunion` drops the tape's own MT=18 (`:1893`), `emerge` adds resonance
    // fission to MT=19 (`itype=3`, `:4760`), and MT=18 is rebuilt as the sum
    // of 19/20/21/38 (`:4886-4887`) carrying MT=19's Q (`q18`, `:1916`,
    // `:5281`). Done after `genunr`, which reads the tape's MF=3 as-is.
    let mtr18 = sections.iter().any(|s| s.mt.number() == 19);
    if mtr18 {
        sections.retain(|s| s.mt.number() != 18);
    }

    // Snapshot before the resonance phases: a section they leave untouched is
    // re-evaluated on the final grid afterwards.
    let before: Vec<(MtReaction, Vec<(f64, f64)>)> =
        sections.iter().map(|s| (s.mt, s.pairs.clone())).collect();

    if one_walk {
        // NIS > 1, or a resolved-unresolved overlap: one `resxs` walk on
        // `sigma`'s sum over every section (GitHub #1324, #666).
        sigma_walk::walk_every_section(&mut sections, &res_info, sunr.as_ref(), &bounds, eps, &raw_mf3, &bw_ctx, &competitive_mts);
    } else {
    // Phase 2b: add SLBW/MLBW resonance contributions
    add_resonance_contributions(&mut sections, &res_info, eps, &raw_mf3, &bw_ctx, &competitive_mts);
    // `csnorp` (`reconr.f90:2669-2690`): an `LRU = 0` range of an `LRP = 1`
    // material adds `4 pi AP^2` to the elastic on `[el, eh)` (GitHub #1731).
    if material.lrp == 1 {
        for range in res_info.ranges.iter().filter(|r| r.lru == 0) {
            add_csnorp_range(&mut sections, range, eps, &raw_mf3);
        }
    }
    // `resxs` walks every resolved range in one pass, so the panel across a
    // boundary between two of them is tested too (gh:#1369 round 5, deck 17).
    seam::refine_resolved_seams(&mut sections, &res_info, eps, &raw_mf3, &bw_ctx, &competitive_mts, material.lrp == 1);

    // Phase 2c: add the infinitely-dilute unresolved (LRU=2) contribution for
    // LSSF=0 ranges. Without this those ranges come back at ZERO cross
    // section; see `urr`'s module doc.
    if let Some(table) = &sunr {
        // `[eresr, eresh)` (`rdfil2`, `reconr.f90:742-846`). ~~Each range's
        // own LSSF~~ upstream's one `lssf`, set by the last range read
        // (**CORRECTED 2026-11-24**, GitHub #666).
        urr::add_unresolved_ranges(
            &mut sections,
            &urr_ranges,
            table,
            eps,
            &raw_mf3,
            (bounds.eresr, bounds.eresh),
            bounds.lssf,
        );
    }
    }

    // `emerge` evaluates EVERY section at every point of the final grid --
    // the union plus the resonance points (`reconr.f90:4786-4815`) -- with
    // the section's own law. Sections the resonance phases did not touch
    // hold only the union grid until here, and a consumer would otherwise
    // interpolate them lin-lin at the resonance points: measured on U-235
    // 0 K, 2e-4 against NJOY on a log-log section. MT=1 is then rebuilt as
    // the sum of its parts on the same grid.
    let mut final_grid: Vec<f64> = sections
        .iter()
        .flat_map(|s| s.pairs.iter().map(|p| p.0))
        .collect();
    final_grid.sort_by(|a, b| a.partial_cmp(b).unwrap());
    final_grid.dedup();
    for sec in sections.iter_mut() {
        let untouched = before
            .iter()
            .any(|(mt, p)| *mt == sec.mt && *p == sec.pairs);
        if !untouched {
            continue;
        }
        if let Some((_, t)) = raw_mf3.iter().find(|(mt, _)| MtReaction::from_any(*mt) == sec.mt) {
            sec.pairs = evaluate_on_union(t, &final_grid, first_res_for(sec.mt.number()));
        }
    }
    seed_redundant_total(&mut sections, &final_grid);
    // MT=3 is written only as a redundant sum, and only when MF=12 carries
    // an MT=3 section (`anlyzd`, `reconr.f90:589-591`). Otherwise `lunion`
    // and `recout` both drop it (`:1882`). U-234 (ENDF/B-VIII.0) has no
    // MF=12/MT=3, and NJOY's PENDF has no MT=3; ours carried the tape's.
    // Where it is kept the tape's values and Q are not: it is summed with
    // MT=1 below, on the whole grid, with Q = 0 (`:5281`). Yb-172
    // (gh:#2249; ~~the sum was not ported~~).
    sections.retain(|s| s.mt.number() != 3);
    if tape.section(mat, 12, 3).is_some() {
        let at = sections.partition_point(|s| s.mt.number() < 3);
        let pairs = final_grid.iter().map(|&e| (e, 0.0)).collect();
        sections.insert(at, ReconrSection { lr: 0, mt: MtReaction::from_any(3), qi: 0.0, pairs });
    }
    rebuild_total_as_sum_of_parts(&mut sections, &final_grid);

    // `emerge` writes each section from its last zero before the first
    // positive value (`ith`, `reconr.f90:4808, 4919`). Before the redundant
    // sums below, which then start where their first non-zero part does, as
    // upstream's `mtrt` makes them (`:4888-4891`).
    for sec in sections.iter_mut() {
        if !matches!(sec.mt.number(), 1 | 3) {
            trim_leading_zeros_to_ith(&mut sec.pairs);
        }
    }

    // Phase 2d: rebuild the lumped charged-particle channels MT=103-107 from
    // the discrete MT=600-849 levels, as the redundant reactions they are.
    synthesise_lumped_particle_channels(&mut sections, &final_grid);

    if mtr18 {
        synthesise_total_fission(&mut sections, &final_grid);
    }

    let lrp = material.lrp;
    Ok(ReconrResult {
        material,
        sections,
        // LRP != 1: RECONR's PENDF carries `eresh = ehigh` = 20 MeV
        // (`reconr.f90:307-309`), which BROADR reads back as its limit. The
        // LRU=0 range's own EH (C-12: 1e5 eV) left C-12 and Li-6 unbroadened
        // above 1e5 eV where NJOY broadens to 4.8 and 1.75 MeV.
        resonance_upper_limit: if lrp == 1 {
            res_info.pendf_resonance_upper_limit()
        } else {
            Some(20.0e6)
        },
        unresolved_table,
        temperature_k: config.temperature,
    })
}

// reviewing 2230, 06 dec 2026,
//
// I suppose this is where the real magic happens for RECONR, the main 
// driver file

/// What RECONR at `tempr > 0` still refuses (GitHub #1323). Reich-Moore and
/// R-matrix-limited ranges reach `cssammy`, which never reads `tempr`
/// (`reconr.f90:2619-2624, 2633`): NJOY2016 returns 0 K resonances under a
/// `tempr` label there, which this port declines to copy (`csrmat`'s and
/// `cshybr`'s own refusals, `:3232, 3638`, are reached only without SAMMY).
/// `csmlbw2` does not skip an energy-dependent radius table (`NRO != 0`), so it
/// would read the table as parameters (`:3054-3058`). And its stored g/h depend
/// on the order of `sigma` calls, ~~which the seam pass between two adjacent
/// resolved ranges does not reproduce~~ which only the one walk reproduces across
/// a seam, so [`reconr`] takes it there (**CHANGED 2026-11-24**, GitHub #340).
fn refuse_hot(res_info: &ResonanceInfo) -> Result<(), NjoyError> {
    let resolved: Vec<&EnergyRange> = res_info.ranges.iter().filter(|r| r.lru == 1).collect();
    if resolved.iter().any(|r| matches!(r.formalism, Some(ResonanceFormalism::ReichMoore | ResonanceFormalism::RMatrixLimited))) {
        return Err(NjoyError::NotPorted(
            "RECONR at temperature > 0 with a Reich-Moore or R-matrix-limited range: NJOY2016's \
             cssammy ignores tempr; reconstruct at 0 K and broaden with BROADR",
        ));
    }
    let mlbw = |r: &&&EnergyRange| matches!(r.formalism, Some(ResonanceFormalism::Mlbw));
    if resolved.iter().filter(mlbw).any(|r| r.nro != 0) {
        return Err(NjoyError::NotPorted(
            "RECONR at temperature > 0 for an MLBW range with an energy-dependent radius (NRO != 0): \
             csmlbw2 does not read the radius table",
        ));
    }
    // ~~An MLBW range adjoining another resolved range refused: `csmlbw2`'s g/h
    // state across the seam pass~~ **CHANGED 2026-11-24 (GitHub #340):** such a
    // material takes `sigma_walk`'s one walk ([`mlbw_on_resolved_seam`]), which
    // tests the seam panel in `resxs`'s own call order.
    Ok(())
}

/// Whether an MLBW range adjoins another `LRU <= 1` range (`eh(a) = el(b)` or the
/// reverse). At `tempr > 0` `csmlbw2`'s stored g/h make the order of `sigma` calls
/// part of the answer, and the per-range path tests the seam panel only after
/// every range is rebuilt ([`seam`]), so [`reconr`] sends such a material through
/// [`sigma_walk`]'s one walk, whose order is `resxs`'s (GitHub #340, #1323).
fn mlbw_on_resolved_seam(res_info: &ResonanceInfo) -> bool {
    let near = |x: f64, y: f64| (x - y).abs() <= 1.0e-10 * y;
    res_info.ranges.iter().filter(|r| r.lru == 1 && matches!(r.formalism, Some(ResonanceFormalism::Mlbw))).any(|a| {
        res_info.ranges.iter().filter(|b| b.lru <= 1).any(|b| near(a.eh, b.el) || near(b.eh, a.el))
    })
}

/// The MF=3 sections `emerge` treats as resonance reactions (`itype != 0`,
/// `reconr.f90:4755-4768`): MT=2, 18, 19 and 102, plus each RML range's
/// extra particle-pair channels (`mmtres(3..)`, MT=103-107 remapped to
/// 600-800). Empty when the material has no resonance ranges (`nrtot = 0`).
/// ~~`lrx != 0` makes MT=51 one too~~: **not ported**. This crate does not
/// add the SLBW/MLBW competitive width to MT=51 at all, ~~and does not say so~~
/// and since 2026-11-24 [`reconr`] refuses `LRX != 0` (GitHub #666).
/// **CORRECTED 2026-11-24 (GitHub #1731):** [`reconr`] adds MT=51 when
/// `emerge`'s `lrx` is non-zero (`csbw::final_lrx`).
/// ~~Empty when every range is `LRU = 0`~~ **CORRECTED 2026-11-24 (GitHub
/// #1731):** an `LRP = 1` material whose ranges are all `LRU = 0` still has
/// resonance points (`csnorp`'s, `reconr.f90:2669`), so `nrtot != 0`; only a
/// material with no range at all has none.
fn resonance_mts(res_info: &ResonanceInfo) -> Vec<i32> {
    if res_info.ranges.is_empty() {
        return Vec::new();
    }
    let mut mts = vec![2, 18, 19, 102];
    for range in res_info.resolved_rml_ranges() {
        mts.extend(rml::other_channel_mts(range));
    }
    mts
}

/// `rdfil2`'s nodes (`reconr.f90:740-775, 835-838`, and each formalism's
/// `rdf2*`/`rdsammy`), sorted and de-duplicated by upstream's `order`.
fn rdfil2_nodes(res_info: &ResonanceInfo, urr_ranges: &[crate::unresr::mf2::UnresolvedRange]) -> Vec<f64> {
    const ELOW_NODE: f64 = 1.0e-5;
    let mut nodes: Vec<f64> = Vec::new();
    for range in &res_info.ranges {
        let (el, eh) = (range.el, range.eh);
        if range.lru != 0 {
            if (el - ELOW_NODE).abs() <= 1.0e-6 {
                nodes.push(el);
            } else {
                nodes.push(sigfig(el, 7, -1));
                nodes.push(sigfig(el, 7, 1));
            }
            nodes.push(sigfig(eh, 7, -1));
            nodes.push(sigfig(eh, 7, 1));
        }
        if range.lru == 1 {
            match range.formalism {
                Some(ResonanceFormalism::Slbw) | Some(ResonanceFormalism::Mlbw) => {
                    add_resonance_halo_energies(&mut nodes, &range.l_states, el, eh)
                }
                Some(ResonanceFormalism::ReichMoore) => {
                    add_rm_halo_energies(&mut nodes, &range.rm_l_states, el, eh)
                }
                Some(ResonanceFormalism::AdlerAdler) => {
                    if let Some(aa) = &range.aa {
                        add_aa_halo_energies(&mut nodes, &aa.l_states, el, eh);
                    }
                }
                _ => {
                    if let Some(rml) = &range.rml {
                        rml::add_rml_halo_energies(&mut nodes, &rml.section, el, eh);
                    }
                }
            }
        }
    }
    for r in urr_ranges {
        nodes.extend(urr::unresolved_grid(r));
    }
    order(&mut nodes);
    nodes
}

/// `order` (`reconr.f90:1542-1586`): selection sort, dropping an entry within
/// `1e-10` relative of the one before it. Upstream's quirks are kept: nothing
/// happens for two or fewer entries, and the final entry is never compared
/// with its predecessor.
fn order(x: &mut Vec<f64>) {
    let mut n = x.len();
    if n <= 2 {
        return;
    }
    let mut m = n;
    let mut i = 0usize; // 1-based upstream index
    while i + 1 < m {
        i += 1;
        let mut j = i;
        while j < m {
            j += 1;
            if x[j - 1] < x[i - 1] {
                x.swap(j - 1, i - 1);
            }
        }
        if i > 1 && (x[i - 1] - x[i - 2]).abs() <= 1.0e-10 * x[i - 1] {
            m -= 1;
            if i >= m {
                n = m;
                x.truncate(n);
                return;
            }
            x.remove(i - 1);
            i -= 1;
        }
    }
    x.truncate(m);
}

/// Build RECONR's union grid: `rdfil2`'s nodes folded with every section
/// `lunion` reads (`reconr.f90:1871-1900`) -- MF=3 minus the redundant and
/// derived MTs, then the first TAB1 of each MF=12 (`LO=1`) and MF=13 section.
/// `lunion`'s grid for a tape with **no MF=3** (an IRDFF-II dosimetry file:
/// MF=1, 2, 8, 10 and 40 only; upstream tests 30, 60 and 64, gh:#1369).
/// [`reconr`]'s sections, and so its MT=1 energies, are empty then, but
/// `emerge` still evaluates every MF=10/12/13 section on the union grid that
/// `lunion` built from them (`reconr.f90:1866-2190`, `:4752-4790`). This is
/// [`union_grid`] with no MF=3 inputs, as [`reconr`] calls it.
///
/// # Errors
/// A tape without MF=1/MT=451, or a malformed MF=2/MF=10 section.
pub(crate) fn union_grid_without_mf3(tape: &Tape, mat: i32, eps: f64) -> Result<Vec<f64>, NjoyError> {
    let mf1_sec = tape.section(mat, 1, 451).ok_or(NjoyError::SectionNotFound { mat, mf: 1, mt: 451 })?;
    let material = mf1::parse_material_info(mf1_sec)?;
    let res_info = match tape.section(mat, 2, 151) {
        Some(s) => mf2::parse_resonance_info(s)?,
        None => ResonanceInfo::default(),
    };
    let urr_ranges = match tape.section(mat, 2, 151) {
        Some(sec) if sec.rows.len() > 1 => crate::unresr::mf2::parse_lru2_ranges_every_isotope(&sec.rows)?,
        _ => Vec::new(),
    };
    union_grid(tape, mat, &[], &res_info, &urr_ranges, eps, lunion_awin(mf1_sec), material.lrp)
}

fn union_grid(
    tape: &Tape,
    mat: i32,
    raw_mf3: &[(i32, crate::endf::records::Tab1)],
    res_info: &ResonanceInfo,
    urr_ranges: &[crate::unresr::mf2::UnresolvedRange],
    eps: f64,
    awin: f64,
    lrp: i32,
) -> Result<Vec<f64>, NjoyError> {
    let nodes = rdfil2_nodes(res_info, urr_ranges);
    let mts: Vec<i32> = raw_mf3.iter().map(|(mt, _)| *mt).collect();
    let has = |lo: i32, hi: i32| mts.iter().any(|&m| (lo..=hi).contains(&m));
    let iverf = tape.section(mat, 1, 451).map_or(6, |s| crate::moder::layout::iverf_from_mf1(&s.rows));
    let skip = |mt: i32| -> bool {
        matches!(mt, 1 | 3 | 101 | 120 | 151)
            || (mt == 4 && has(51, 91))
            || (mt == 103 && has(600, 649))
            || (mt == 104 && has(650, 699))
            || (mt == 105 && has(700, 749))
            || (mt == 106 && has(750, 799))
            || (mt == 107 && has(800, 849))
            || (mt == 18 && mts.contains(&19))
            || not_on_pendf(mt, iverf)
    };
    let mut inputs: Vec<lunion::UnionInput> = raw_mf3
        .iter()
        .filter(|(mt, _)| !skip(*mt))
        .map(|(mt, t)| lunion::UnionInput {
            interp: t.interp.clone(),
            pairs: t.pairs.clone(),
            keep_leading_zeros: matches!(mt, 2 | 18 | 19 | 102),
        })
        .collect();
    // MF=10: every subsection (`nss = n1h`, `reconr.f90:1848`, looped at
    // `:2187`), each with the same kinematic threshold raise as MF=3
    // (`:1913-1938`). Ar-37 (TENDL-2023) lost two of NJOY's union points
    // above 22 MeV without this: MF=10/MT=33's raised threshold, 2.219324e7 eV.
    for sec in tape.sections().iter().filter(|s| s.key.mat == mat && s.key.mf == 10) {
        let mut cur = SectionCursor::new(&sec.rows);
        let head = cur.read_cont()?;
        for _ in 0..head.n1.max(0) {
            let mut t = cur.read_tab1()?;
            raise_threshold_to_kinematic(&mut t.pairs, t.head.c2, head.c2, awin)?;
            inputs.push(lunion::UnionInput {
                interp: t.interp,
                pairs: t.pairs,
                keep_leading_zeros: matches!(sec.key.mt, 2 | 18 | 19 | 102),
            });
        }
    }
    for mf in [12, 13] {
        for sec in tape.sections().iter().filter(|s| s.key.mat == mat && s.key.mf == mf) {
            if sec.key.mt == 460 {
                continue;
            }
            let mut cur = SectionCursor::new(&sec.rows);
            let head = cur.read_cont()?;
            if mf == 12 && head.l1 != 1 {
                continue;
            }
            let t = cur.read_tab1()?;
            inputs.push(lunion::UnionInput {
                interp: t.interp,
                pairs: t.pairs,
                keep_leading_zeros: sec.key.mt == 102,
            });
        }
    }
    let mut eresl: f64 = 9.0e9;
    let mut eresh = 0.0f64;
    let mut eresr = 0.0f64;
    let mut eresu: f64 = 9.0e9;
    let mut eresm: f64 = 9.0e9;
    for r in &res_info.ranges {
        eresl = eresl.min(r.el);
        eresh = eresh.max(r.eh);
        if r.lru <= 1 {
            eresr = eresr.max(r.eh);
        }
        if r.lru == 2 {
            // ~~`eresu = eresu.min(r.el)` always~~: upstream lowers it only
            // when `el` is not `elow` (`reconr.f90:745-755`; **CORRECTED
            // 2026-11-24**, GitHub #666).
            if (r.el - 1.0e-5).abs() > 1.0e-6 {
                eresu = eresu.min(r.el);
            }
            eresm = eresm.min(r.eh);
        }
    }
    if eresr < eresl {
        eresr = eresl;
    }
    if eresr > eresh {
        eresr = eresh;
    }
    // ~~`urr_ranges.iter().any(|r| r.lssf > 0)`~~: upstream's one `lssf`,
    // set by the last range read (`:353`; **CORRECTED 2026-11-24**, #666).
    if sigma_walk::Rdfil2Bounds::new(res_info, urr_ranges).lssf > 0 {
        eresh = eresr;
    }
    // A material with LRP != 1 never reaches `rdfil2`: no nodes, and fixed
    // bounds (`reconr.f90:303-311`: `eresl=elow`, `eresr=eresh=ehigh`,
    // `eresu=eresm=elarge`). Taking them from an LRU=0 range instead gave
    // C-12 and Li-6 (ENDF/B-VIII.0) `elim = 1e5` where upstream's is 0.99e6,
    // and cost them the 1e5 decade point and the step-capped points above
    // it (measured 2026-09-26 against NJOY's PENDF).
    let mut nodes = nodes;
    if lrp != 1 {
        nodes.clear();
        eresl = 1.0e-5;
        eresr = 20.0e6;
        eresh = 20.0e6;
        eresu = 9.0e9;
        eresm = 9.0e9;
    }
    let elim = 0.99e6f64.min(eresr);
    lunion::lunion(
        &nodes,
        &inputs,
        eps,
        lunion::RangeBounds { eres: [eresl, eresr, eresu, eresm, eresh], elim },
    )
}

// reviewing at 2232 hrs 06 dec 2026 
//
// I suppose this is where the union grid code is,
// union grid isn't only a concept to build majorants, but total cross section 
// too,
//
// Though yeah, total cross section is a summation of multiple XS evaluated 
// each at their own grid energies 
// whereas majorant cross section is the max (plus some buffer) of multiple 
// total XS evaluated at their own energy grids. It makes sense that 
// union grids plus thinning is the common method for nonuniform energy 
// grids

/// `emerge`'s evaluation of one section on the union grid: `gety1` at every
/// grid energy from the section's own start, rounded to 7 figures
/// (`sn=sigfig(sn,7,0)`, `reconr.f90:4815`).
///
/// `first_res` is `Some(er)` for a **resonance reaction** (`itype != 0`,
/// `reconr.f90:4755-4768`): MT=2, 18, 19, 102 and the extra RML channels,
/// when the material has resonance points. `er` is the first resonance point.
/// Two things then change:
///
/// - the threshold drops to `sigfig(er, 7, 0)` (`:4774`);
/// - no grid point is skipped below it: the skip at `:4784` tests
///   `itype.eq.0`.
///
/// Without this, a resolved range whose MF=3 background is zero lost every
/// grid point below the first non-zero background point. U-234
/// (ENDF/B-VIII.0) has zero backgrounds up to 100 keV, and its sections came
/// out starting at 0.0253 eV, the first resonance node above `el`. The
/// 1e-5 to 0.0253 eV range was missing, so the 293.6 K elastic was +1.7 %
/// off NJOY's at 0.0253 eV (measured 2026-09-26).
fn evaluate_on_union(t: &crate::endf::records::Tab1, union: &[f64], first_res: Option<f64>) -> Vec<(f64, f64)> {
    const TEST: f64 = 1.0e-10;
    let mut g = crate::endf::gety1::Gety1::new(t);
    let mut thresh = sigfig(g.get(0.0).xnext, 7, 0);
    if let Some(er) = first_res {
        if er < thresh {
            thresh = sigfig(er, 7, 0);
        }
    }
    let resonance = first_res.is_some();
    union
        .iter()
        .filter(|&&e| resonance || thresh - e <= TEST * thresh)
        .map(|&e| {
            let mut sn = g.get(e).y;
            // `if (thresh.gt.one.and.abs(thresh-eg).lt.test*thresh) sn=0`
            if thresh > 1.0 && (thresh - e).abs() < TEST * thresh {
                sn = 0.0;
            }
            (e, sigfig(sn, 7, 0))
        })
        .collect()
}

/// `emerge`'s output start (`reconr.f90:4808, 4919-4932`): `ith` is the first
/// point whose value is positive (`if (ith.eq.0.and.sn.gt.zero) ith=in`),
/// moved back one (`if (ith.gt.1) ith=ith-1`), and the TAB1 is written from
/// there. So every leading zero but the last is dropped.
///
/// [`evaluate_on_union`]'s threshold filter already does this for an
/// ordinary section. It cannot for a **resonance reaction** (`itype != 0`),
/// which is evaluated from the first resonance point down: the extra
/// particle-pair channels of an `LRF=7` range can have a threshold inside the
/// range. ENDF/B-VIII.0 Fe-57's MT=51 (n,n'₁, threshold 14 668.34 eV) came out
/// with 3 206 extra leading zeros from 1e-5 eV, and its MT=4 sum with them, where
/// NJOY2016's PENDF starts both at 14 668.32 eV (GitHub #339, 2026-10-01).
///
/// A section with no positive value is left whole: upstream's `ith` then
/// stays 0 and its write loop reads index 0, which is not a defined result.
fn trim_leading_zeros_to_ith(pairs: &mut Vec<(f64, f64)>) {
    if let Some(first_pos) = pairs.iter().position(|&(_, y)| y > 0.0) {
        if first_pos > 1 {
            pairs.drain(..first_pos - 1);
        }
    }
}

/// MF=3 sections `lunion` leaves off the PENDF altogether (`reconr.f90:1875-1900`,
/// the `go to 150` skips that do not depend on other sections): MT=101, 120,
/// 151, 460, 501, MT=251-300 except 261 (`mubar`, `xi`, `gamma` ... that ENDF/B-V and
/// older tapes carry in MF=3), and the non-cross-section ranges: for `iverf < 6`
/// MT=451-699 and MT>=800, else 451-599, 851-870 and above 891.
///
/// ~~Only the union grid honoured these skips; the sections list was built from
/// every MF=3 section on the tape~~ **CORRECTED 2026-11-11 (gh:#1369)**: C-nat
/// (ENDF/B-V tape 511) carried MT=251-253 onto the PENDF, which NJOY's does not.
fn not_on_pendf(mt: i32, iverf: i32) -> bool {
    if matches!(mt, 101 | 120 | 151 | 460 | 501) || ((251..=300).contains(&mt) && mt != 261) {
        return true;
    }
    if iverf < 6 {
        (451..700).contains(&mt) || mt >= 800
    } else {
        (451..600).contains(&mt) || (mt > 850 && mt <= 870) || mt > 891
    }
}

/// `lunion`'s threshold check (`reconr.f90:1913-1938`): a section whose first
/// tabulated energy lies below the kinematic threshold
/// `-Q (A+1)/A`, rounded **up** at 7 figures, has that first energy raised to
/// it, and any following energies it now overtakes are pushed up by one unit
/// each. NJOY prints `changed threshold from ... to ...` when it does this.
///
/// Measured 2026-09-26 on U-234 (ENDF/B-VIII.0): every one of the 40 discrete
/// levels' thresholds came out one unit lower in the 7th figure than NJOY's
/// table (`4.368748e-2` against `4.368749e-2` MeV for MT=51), which is exactly
/// the evaluation's own threshold against its `sigfig(thr, 7, +1)`.
fn raise_threshold_to_kinematic(
    pairs: &mut [(f64, f64)],
    qx: f64,
    awr: f64,
    awin: f64,
) -> Result<(), NjoyError> {
    let thrx = if awin != 0.0 {
        let awrx = awr / awin;
        -qx * (awrx + 1.0) / awrx
    } else {
        -qx
    };
    if thrx <= 0.0 || pairs.is_empty() {
        return Ok(());
    }
    let thrxx = sigfig(thrx, 7, 1);
    if pairs[0].0 >= thrxx {
        return Ok(());
    }
    pairs[0].0 = thrxx;
    let mut l = 0;
    while l + 1 < pairs.len() && pairs[l + 1].0 <= pairs[l].0 {
        if l > 10 {
            return Err(NjoyError::EndfParse("lunion: ill-behaved threshold.".into()));
        }
        pairs[l + 1].0 = sigfig(pairs[l].0, 7, 1);
        l += 1;
    }
    Ok(())
}

/// Rebuild MT=18 as the sum of MT=19/20/21/38, upstream's redundant `mtr=18`
/// (`reconr.f90:4886-4893`), on the union of the parts' grids, with MT=19's Q
/// (`q18`, `:1916`, written at `:5281`). Only called when MT=19 is present,
/// after the tape's own MT=18 was dropped as `lunion` drops it (`:1893`).
fn synthesise_total_fission(sections: &mut Vec<ReconrSection>, final_grid: &[f64]) {
    let parts: Vec<&ReconrSection> = sections
        .iter()
        .filter(|s| matches!(s.mt.number(), 19 | 20 | 21 | 38))
        .collect();
    if parts.is_empty() {
        return;
    }
    let mut grid: Vec<f64> = parts
        .iter()
        .flat_map(|s| s.pairs.iter().map(|&(e, _)| e))
        .collect();
    grid.sort_by(|a, b| a.partial_cmp(b).unwrap());
    grid.dedup_by(|a, b| (*a - *b).abs() <= SAME_ENERGY_REL * b.abs());
    // Written as `sigfig(sum, 7)` (`recout`, `reconr.f90:5308`).
    let pairs: Vec<(f64, f64)> = grid
        .iter()
        .map(|&e| {
            let sum: f64 = parts.iter().map(|s| eval_lin_lin(&s.pairs, e)).sum();
            (e, sigfig(sum, 7, 0))
        })
        .collect();
    let sum = [pairs.clone()];
    let pairs = start_at_mtrt(pairs, &[&sum[0]], final_grid);
    let qi = parts
        .iter()
        .find(|s| s.mt.number() == 19)
        .map(|s| s.qi)
        .unwrap_or(0.0);
    sections.retain(|s| s.mt.number() != 18);
    sections.push(ReconrSection {
        lr: 0,
        mt: MtReaction::Mt18Fission,
        qi,
        pairs,
    });
    sections.sort_by_key(|s| i32::from(s.mt));
}

/// Where `recout` starts a redundant sum: `mtrt`, an index on the **final
/// grid** (`emerge`, `reconr.f90:4888-4891`). `emerge` walks the partials in
/// MT order, and at each non-zero point does
/// `if (it.lt.mtrt) then; mtrt=it; if (mtrt.gt.1) mtrt=mtrt-1`. So `mtrt`
/// depends on that order: a partial starting exactly at the current `mtrt`
/// does not move it back. Nd-150's MT=103: MT=600 is first non-zero at 7 MeV
/// (`mtrt` = 6 MeV) and MT=601 at 6 MeV, so the sum starts at 6 MeV, not at
/// the point below it (gh:#2249).
///
/// The parts are stored from their own first non-zero point, so when the sum
/// starts at the point before every part, that point belongs to none of them
/// and gets 0. Pu-241 ENDF/B-VI.3 (deck test 19): NJOY's MT=4 has 115 points
/// from 4.019999e4 eV, the port had 114 from 4.020001e4 (gh:#1369).
fn start_at_mtrt(
    mut pairs: Vec<(f64, f64)>,
    parts: &[&[(f64, f64)]],
    final_grid: &[f64],
) -> Vec<(f64, f64)> {
    // 1-based grid indices, as upstream counts them.
    let mut mtrt = usize::MAX;
    for part in parts {
        let Some(first_nz) = part.iter().position(|p| p.1 != 0.0) else {
            continue;
        };
        let e = part[first_nz].0;
        let at = 1 + final_grid.partition_point(|&g| g < e - 1.0e-10 * e.abs());
        // A rising edge from a stored zero is non-zero from the next grid
        // point after that zero.
        let it = match first_nz.checked_sub(1).and_then(|k| part.get(k)) {
            Some(&(zero, _)) => {
                1 + final_grid.partition_point(|&g| g <= zero + 1.0e-10 * zero.abs())
            }
            None => at,
        };
        if it < mtrt {
            mtrt = if it > 1 { it - 1 } else { it };
        }
    }
    let Some(&start) = mtrt.checked_sub(1).and_then(|k| final_grid.get(k)) else {
        return pairs;
    };
    pairs.retain(|p| p.0 >= start);
    if pairs.first().is_none_or(|p| p.0 > start) {
        pairs.insert(0, (start, 0.0));
    }
    pairs
}

/// The five lumped charged-particle channels and the discrete MF=3 level
/// ranges each one sums, for ENDF-6 (`reconr.f90:522-531`).
const LUMPED_PARTICLE_CHANNELS: [(i32, i32, i32); 6] = [
    // MT=4 is redundant in exactly the same way when the levels exist
    // (`mtr4`, `anlyzd`, `reconr.f90:554-558`), with Q = 0 (`recout`,
    // `:5281`). It used to keep the tape's section and Q (U-234: -43.5 keV
    // where NJOY writes 0).
    (4, 51, 91),     // (n,n')
    (103, 600, 649), // (n,p)
    (104, 650, 699), // (n,d)
    (105, 700, 749), // (n,t)
    (106, 750, 799), // (n,³He)
    (107, 800, 849), // (n,α)
];

/// Build MT=103-107 as the sum of their discrete MT=600-849 levels whenever
/// the evaluation carries any of the levels (~~only when it lacks the lumped
/// section~~ -- see the correction below).
///
/// # Why this is needed
///
/// `anlyzd` (`reconr.f90:566-590`) adds MT=103, 104, 105, 106 or 107 to
/// RECONR's redundant-reaction list `mtr` as soon as *any* section in the
/// corresponding discrete range is present on the tape, and `emerge` then
/// reconstructs it as the sum of its parts. An evaluation is free to carry the
/// levels alone, and several do — so a port that only copies the MF=3 sections
/// it finds silently loses the whole channel.
///
/// # Measured
///
/// B-10 (ENDF/B-VIII.0, MAT 525) carries MT=700 but **no MT=105**. NJOY2016
/// `ac5adf5f`'s PENDF has MT=105 = 3.0068978570e-2 b at 7.6986e5 eV and
/// 2.1783660360e-1 b at 5.5909e6 eV, both equal to its MT=700 to every printed
/// digit; before this pass the crate produced no MT=105 at all. The visible
/// consequence was in GASPR: B-10's tritium production came out 3.19e-5 b
/// against NJOY's 3.01e-2 b — a factor of 940 — and its alpha production
/// 0.568 b against 1.004 b, because MT=105 on B-10 leaves ⁸Be and so counts
/// **two** alphas on top of its triton. Found by
/// `tests/gaspr_vs_njoy2016.rs`, 2026-09-17.
///
/// # Upstream recomputes it unconditionally, with Q = 0
///
/// ~~Where the lumped section **is** present it is left alone rather than
/// recomputed from the levels, even though upstream recomputes it
/// unconditionally. On B-10 the evaluation's own MT=103 already equals NJOY's
/// recomputed sum to every printed digit, so recomputing would be churn with
/// no measured gain.~~ **CORRECTED 2026-09-26** -- the gain was there, just
/// not in the cross section. `lunion` drops the tape's own lumped section
/// (`reconr.f90:1883-1887`) and `recout` writes the rebuilt one with
/// **`Q = 0`** (`scr(2)=0`, `:5280`; only MT=18 gets a Q). Keeping the tape's
/// section kept its Q: NJOY2016's U-235 ACE table stores `Q = 0` for MT=103
/// and MT=107 where this crate stored -0.8199998 and 11.1165 MeV. The
/// synthesised case was wrong the same way -- it took the ground-state
/// level's Q. Both now follow upstream.
fn synthesise_lumped_particle_channels(sections: &mut Vec<ReconrSection>, final_grid: &[f64]) {
    for (lumped, lo, hi) in LUMPED_PARTICLE_CHANNELS {
        if !sections.iter().any(|s| (lo..=hi).contains(&s.mt.number())) {
            continue;
        }
        sections.retain(|s| s.mt.number() != lumped);
        let levels: Vec<&ReconrSection> = sections
            .iter()
            .filter(|s| (lo..=hi).contains(&s.mt.number()))
            .collect();
        if levels.is_empty() {
            continue;
        }

        let mut grid: Vec<f64> = levels
            .iter()
            .flat_map(|s| s.pairs.iter().map(|&(e, _)| e))
            .collect();
        grid.sort_by(|a, b| a.partial_cmp(b).unwrap());
        grid.dedup_by(|a, b| (*a - *b).abs() <= SAME_ENERGY_REL * b.abs());

        // Written as `sigfig(sum, 7)` (`recout`, `reconr.f90:5308`).
        let pairs: Vec<(f64, f64)> = grid
            .iter()
            .map(|&e| {
                let sum: f64 = levels.iter().map(|s| eval_lin_lin(&s.pairs, e)).sum();
                (e, sigfig(sum, 7, 0))
            })
            .collect();
        let mut ordered = levels.clone();
        ordered.sort_by_key(|s| s.mt.number());
        let parts: Vec<&[(f64, f64)]> = ordered.iter().map(|s| s.pairs.as_slice()).collect();
        let pairs = start_at_mtrt(pairs, &parts, final_grid);

        // A redundant reaction is written with Q = 0 (`recout`,
        // `reconr.f90:5280`). ~~The ground-state level's Q.~~
        let qi = 0.0;

        sections.push(ReconrSection {
            lr: 0,
            mt: MtReaction::from_any(lumped),
            qi,
            pairs,
        });
    }
    sections.sort_by_key(|s| i32::from(s.mt));
}

/// Relative energy tolerance below which two grid energies count as *the same*
/// energy — upstream's `small` in `lunion` (`reconr.f90`), used to detect a
/// tabulated discontinuity (two consecutive points at one energy).
/// **Relative**, at every energy: until gh:#2249 (2026-12-31) it was
/// `1e-10 * max(|E|, 1)`, an absolute 1e-10 eV below 1 eV, which merged
/// 1.000000e-4 with the evaluation's 1.000001e-4 (Ar-37).
const SAME_ENERGY_REL: f64 = 1.0e-10;

// reviewing at 1040 hrs 06 dec 2026 
//
// tolerance is 1e-10? this is much bigger than 1e-12 thinning tolerance 
// for majorants in OutramMC!

/// Lowest energy of any ENDF grid, `elow` in `rdfil2` (`reconr.f90`). A range
/// boundary sitting *at* `elow` is not shaded (there is nothing below it).
const ELOW: f64 = 1.0e-5;

/// Represent every tabulated discontinuity as two *distinct* energies.
///
/// ENDF writes a step in σ(E) as two consecutive points at the same energy.
/// Upstream RECONR never lets that reach the PENDF: `lunion` ("check ahead for
/// discontinuity", `reconr.f90`) rewrites the pair as
/// `sigfig(E,7,-1)` / `sigfig(E,7,+1)` — the energy shaded down and up by one
/// unit in the seventh significant figure (2.0e4 → 1.999999e4 / 2.000001e4) —
/// and simply drops the second point when the two σ values are identical
/// (`if (abs(srnext-sr).lt.small*sr) go to 260`).
///
/// This matters downstream: BROADR's grid walk is index-based, and a genuinely
/// duplicated energy is degenerate in it (a zero-width panel). With the two
/// sides at distinct energies a bound such as `thnmax` can fall *between* them,
/// so the lower side is broadened and the upper side copied through untouched
/// — which is exactly how upstream preserves the resolved/unresolved seam
/// (U-238, 20 keV: `op-sdbk`).
///
/// The lower point is left where it is if shading it down would cross the
/// preceding grid point (only possible for a grid finer than 1 part in 10⁷).
pub fn shade_discontinuities(pairs: &mut Vec<(f64, f64)>) {
    if pairs.len() < 2 {
        return;
    }
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(pairs.len());
    let mut i = 0;
    while i < pairs.len() {
        let (e, s) = pairs[i];
        if i + 1 < pairs.len() {
            let (e2, s2) = pairs[i + 1];
            if (e2 - e).abs() <= SAME_ENERGY_REL * e.abs() {
                if (s2 - s).abs() <= SAME_ENERGY_REL * s.abs() {
                    // Identical values: not a discontinuity, drop the duplicate.
                    out.push((e, s));
                } else {
                    let mut lo = sigfig(e, 7, -1);
                    if let Some(&(prev, _)) = out.last() {
                        if lo <= prev {
                            lo = e;
                        }
                    }
                    out.push((lo, s));
                    out.push((sigfig(e2, 7, 1), s2));
                }
                i += 2;
                continue;
            }
        }
        out.push((e, s));
        i += 1;
    }
    *pairs = out;
}

/// Reconstruct **only the MF=3 background** — no MF=2 resonance contributions.
///
/// This is the fast-range path used by the MGXS bake
/// ([`crate::nuclear_data::Mgxs::collapse_from_reconr`]). Above a nuclide's WMP
/// `e_max` the incident energy is beyond the resolved-resonance region, so the
/// smooth linearised MF=3 grid *is* the cross section there. Skipping MF=2 avoids
/// the (potentially expensive, R-matrix-inversion-heavy for LRF=7) resonance
/// reconstruction entirely in a region where it wouldn't change the result anyway.
///
/// Returns the same [`ReconrResult`] shape as [`reconr`] — linearised MF=3
/// sections sorted by MT — but with **no** resonance additions. Do **not** use it
/// below the resonance ceiling; there it omits the resonance cross section.
///
/// It also does **not** run [`synthesise_lumped_particle_channels`], so an
/// evaluation carrying only the discrete MT=600-849 levels comes back with no
/// MT=103-107 here. That asymmetry with [`reconr`] is deliberate and matches
/// upstream: `genunr` reads the evaluation's own MF=3 off the input tape
/// (`reconr.f90:1698`), before `emerge` writes any redundant sum, and the
/// MT=152 writer that consumes this function needs exactly that pre-`emerge`
/// state. A caller that wants the PENDF-equivalent section list — which is
/// what HEATR, GASPR and ACER read — must use [`reconr`].
pub fn reconr_background(tape: &Tape, mat: i32, tolerance: f64) -> Result<ReconrResult, NjoyError> {
    let mf1_sec = tape
        .section(mat, 1, 451)
        .ok_or(NjoyError::SectionNotFound {
            mat,
            mf: 1,
            mt: 451,
        })?;
    let material = mf1::parse_material_info(mf1_sec)?;

    let mut sections: Vec<ReconrSection> = tape
        .sections()
        .iter()
        .filter(|s| s.key.mat == mat && s.key.mf == 3)
        .map(|sec| {
            let mut cur = SectionCursor::new(&sec.rows);
            let _head = cur.read_cont()?; // MF=3 HEAD
            let tab1 = cur.read_tab1()?; // TAB1 header carries QM (c1), QI (c2)
            let mut pairs = linearize::linearize_tab1(&tab1.interp, &tab1.pairs, tolerance);
            shade_discontinuities(&mut pairs);
            Ok(ReconrSection {
                lr: tab1.head.l2,
                mt: MtReaction::from_any(sec.key.mt),
                qi: tab1.head.c2,
                pairs,
            })
        })
        .collect::<Result<Vec<_>, NjoyError>>()?;
    sections.sort_by_key(|s| i32::from(s.mt));
    // The broadening limit only needs the MF=2 range bounds, which are cheap
    // to parse even for formalisms whose reconstruction is expensive.
    let resonance_upper_limit = tape
        .section(mat, 2, 151)
        .map(mf2::parse_resonance_info)
        .transpose()?
        .and_then(|info| info.pendf_resonance_upper_limit());
    Ok(ReconrResult {
        material,
        sections,
        resonance_upper_limit,
        // Background-only: no resonance reconstruction ran, so there is no
        // unresolved table to store either.
        unresolved_table: None,
        temperature_k: 0.0,
    })
}

// ── Phase 2b: resonance contribution ─────────────────────────────────────────

/// Add ~~SLBW/MLBW and Reich-Moore~~ SLBW/MLBW, Reich-Moore,
/// R-matrix-limited and Adler-Adler (**CORRECTED 2026-11-24, gh:#667**: the
/// body walks all four range lists) resonance contributions to the MF=3
/// background.
///
/// For each resolved resonance range (LRU=1), builds a dense energy grid around
/// each resonance and evaluates the cross sections. The contributions are merged
/// with the existing lin-lin background grid.
///
/// Dispatches to SLBW evaluation (LRF=1/2) or Reich-Moore evaluation (LRF=3).
/// MT mapping: elastic (MT=2), capture (MT=102), fission (MT=18), total (MT=1).
/// The tape's own MF=3 TAB1s, by MT: `emerge` takes a section's background
/// from these (`gety1`, `reconr.f90:4791`), never from a rounded copy.
pub(crate) type RawMf3 = [(i32, crate::endf::records::Tab1)];

fn add_resonance_contributions(
    sections: &mut Vec<ReconrSection>,
    res_info: &ResonanceInfo,
    eps: f64,
    raw: &RawMf3,
    ctx: &csbw::BwContext,
    competitive_mts: &[i32],
) {
    for range in res_info.resolved_slbw_ranges() {
        add_slbw_range(sections, range, eps, raw, ctx, competitive_mts);
    }
    for range in res_info.resolved_rm_ranges() {
        add_rm_range(sections, range, eps, raw);
    }
    for range in res_info.resolved_rml_ranges() {
        rml::add_rml_range(sections, range, eps, raw);
    }
    for range in res_info.resolved_aa_ranges() {
        add_aa_range(sections, range, eps, raw, ctx);
    }
}

/// `csnorp` (`reconr.f90:2669-2690`) on the per-range path: `4 pi AP^2` added to
/// the elastic of an `LRU = 0` range, clamped and times its abundance as `sigma`
/// does (GitHub #1731). [`sigma_walk`] has the same term.
fn add_csnorp_range(sections: &mut Vec<ReconrSection>, range: &EnergyRange, eps: f64, raw: &RawMf3) {
    let sigp2 = 4.0 * crate::common::phys::PI * range.ap * range.ap;
    rebuild_range(sections, range.el, range.eh, Vec::new(), eps, &[], raw, range.abn, |_| RangeDelta { elastic: sigp2, ..RangeDelta::default() });
}

/// Add Adler-Adler (LRF=4) resonance contributions.
///
/// Unlike [`add_slbw_range`]/[`add_rm_range`], `aa::eval_aa_range` takes
/// the whole range (not one l-state at a time) — see that function's doc
/// comment for why Adler-Adler doesn't decompose per-l-state the way
/// SLBW/Reich-Moore do.
fn add_aa_range(sections: &mut Vec<ReconrSection>, range: &EnergyRange, eps: f64, raw: &RawMf3, ctx: &csbw::BwContext) {
    let Some(aa) = &range.aa else { return };
    if aa.l_states.is_empty() {
        return;
    }

    let mut halo = Vec::new();
    add_aa_halo_energies(&mut halo, &aa.l_states, range.el, range.eh);

    rebuild_range(sections, range.el, range.eh, halo, eps, &[], raw, range.abn, |e| {
        let s = aa_sigmas(e, aa, range.ap, ctx);
        RangeDelta {
            total: s.total,
            elastic: s.elastic,
            fission: s.fission,
            capture: s.capture,
            other: [0.0; MAX_OTHER],
        }
    });
}

/// Upper bound on the extra (non-elastic, non-fission, non-capture)
/// R-matrix-limited reaction channels carried per energy: `mmtres(10)`
/// upstream minus the three fixed slots.
pub(crate) const MAX_OTHER: usize = 7;

/// Resonance cross-section contributions at one energy, by reaction \[b\].
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct RangeDelta {
    pub(crate) total: f64,
    pub(crate) elastic: f64,
    pub(crate) fission: f64,
    pub(crate) capture: f64,
    /// Extra LRF=7 particle-pair channels (`mmtres(3..)` that are not
    /// fission), in the order of `other_mts` handed to [`rebuild_range`];
    /// unused entries stay zero.
    pub(crate) other: [f64; MAX_OTHER],
}

impl RangeDelta {
    /// Every slot set to zero where it is negative, each independently —
    /// upstream `sigma`'s guard on a resolved section's contribution
    /// (`reconr.f90:2641-2645`):
    ///
    /// ```fortran
    /// do j=1,nsig
    ///    if (sigp(j).lt.zero) sigp(j)=0
    ///    sig(j)=sig(j)+sigp(j)*abn
    /// enddo
    /// ```
    ///
    /// It runs for every resolved formalism (modes 0-7) and **not** for the
    /// unresolved contribution, which `sigma` adds afterwards from `sigunr`
    /// without a guard (`:2660-2666`); hence it is applied in
    /// [`rebuild_range`] (the four resolved callers) and not in
    /// [`rebuild_range_with`] (which [`urr`] calls directly). A slot is
    /// clamped on its own — upstream does not recompute the total when a
    /// partial is clamped, and neither does this.
    ///
    /// Why it matters beyond the value: `resxs`'s midpoint test is
    /// `dm(j) > errn*sig(j+1)`, which a **negative** `sig` fails at every
    /// panel, so an unclamped negative partial makes RECONR bisect every
    /// panel down to the significant-figure floor. Missing until 2026-10-01
    /// (GitHub #339), when a separate kernel defect gave Fe-57 a negative
    /// LRF=7 capture and the reconstruction exhausted memory.
// ANCHOR: lesson_clamp
    pub(crate) fn clamp_negative_to_zero(mut self) -> Self {
        let z = |v: &mut f64| {
            if *v < 0.0 {
                *v = 0.0;
            }
        };
        z(&mut self.total);
        z(&mut self.elastic);
        z(&mut self.fission);
        z(&mut self.capture);
        self.other.iter_mut().for_each(z);
        self
    }
// ANCHOR_END: lesson_clamp

    /// Every slot multiplied by the isotope abundance `abn`, the `*abn` of
    /// `sig(j)=sig(j)+sigp(j)*abn` (`reconr.f90:2645`), applied after
    /// [`Self::clamp_negative_to_zero`] as upstream orders it. GitHub #664.
    pub(crate) fn times_abundance(mut self, abn: f64) -> Self {
        self.total *= abn;
        self.elastic *= abn;
        self.fission *= abn;
        self.capture *= abn;
        self.other.iter_mut().for_each(|v| *v *= abn);
        self
    }
}

/// `csaa` at `ctx`'s temperature: [`aa::eval_aa_range`] at 0 K, else its psi/chi
/// branch (GitHub #1323).
pub(crate) fn aa_sigmas(e: f64, aa_range: &mf2::AaRange, ap: f64, ctx: &csbw::BwContext) -> aa::AaSigmas {
    match ctx.wtab() {
        Some((tempr, table)) => aa::eval_aa_range_doppler(e, aa_range, ap, tempr, table),
        None => aa::eval_aa_range(e, aa_range, ap),
    }
}

fn add_slbw_range(sections: &mut Vec<ReconrSection>, range: &EnergyRange, eps: f64, raw: &RawMf3, ctx: &csbw::BwContext, competitive_mts: &[i32]) {
    if range.l_states.is_empty() {
        return;
    }

    // Hoist the per-l-state channel radius and resonance tuples out of the
    // energy loop — they do not depend on energy. (Moved to `seam::slbw_prepare`
    // and `seam::slbw_delta` 2026-11-13, unchanged, so the seam pass and the
    // range rebuild evaluate one function.) `csbw::prepare` keeps them, beside
    // `rdf2bw`'s competitive-width table (GitHub #1731, #1323).
    let prepared = csbw::prepare(range);

    let mut halo = Vec::new();
    add_resonance_halo_energies(&mut halo, &range.l_states, range.el, range.eh);

    // LRF=1 -> csslbw, LRF=2 -> csmlbw, or csmlbw2 at tempr > 0 (upstream
    // `sigma`, reconr.f90:2610-2618). csmlbw2's stored g/h make the walk
    // order matter, so that range is walked in order.
    let opts = RebuildOpts { in_order: csbw::needs_ordered_walk(range, ctx), ..RebuildOpts::default() };
    rebuild_range_with(sections, range.el, range.eh, halo, eps, competitive_mts, raw, opts, |e| {
        csbw::bw_delta(range, &prepared, e, ctx).clamp_negative_to_zero().times_abundance(range.abn)
    });
}

fn add_rm_range(sections: &mut Vec<ReconrSection>, range: &EnergyRange, eps: f64, raw: &RawMf3) {
    if range.rm_l_states.is_empty() {
        return;
    }

    let mut halo = Vec::new();
    add_rm_halo_energies(&mut halo, &range.rm_l_states, range.el, range.eh);

    // One call over the whole range: `csrmat` sums every l before applying
    // `pifac`, and its `gf` flag spans the l-states (`seam::rm_delta`, shared with
    // the seam pass since 2026-11-13).
    rebuild_range(sections, range.el, range.eh, halo, eps, &[], raw, range.abn, |e| seam::rm_delta(range, e));
}

/// Rebuild the elastic/capture/fission/total sections over a resonance range.
///
/// For each of the four reactions, the new grid is the union of (a) the existing
/// background energies inside `[el, eh]` and (b) the resonance `halo` points.
/// At every grid energy the new cross section is `background(e) + resonance(e)`,
/// where `background(e)` is interpolated from the **original** (pre-merge)
/// section and `resonance(e)` comes from `delta_at`. Points outside `[el, eh]`
/// are copied through untouched.
///
/// Interpolating the background from an immutable snapshot — rather than from
/// the section as it is being modified — is essential: appending points and then
/// interpolating the half-built (unsorted) vector causes runaway accumulation.
///
/// The seed grid (background energies ∪ resonance `halo`) is then **adaptively
/// refined** ([`refine_resonance_grid`]) so linear interpolation of the
/// resonance contribution reproduces the directly-evaluated value to within
/// `eps` everywhere — this is what fills the multi-eV inter-resonance gaps the
/// fixed halo leaves, where the Lorentzian wing would otherwise be grossly
/// over-linearised (the U-238 capture-wing pedestal bug; see this crate's
/// `docs/porting-plan.md`).
///
/// This is the entry point for the **resolved** formalisms, so `delta_at`'s
/// result passes through [`RangeDelta::clamp_negative_to_zero`] first, as
/// upstream `sigma` clamps every resolved section's `sigp`
/// (`reconr.f90:2641-2645`). The unresolved range calls
/// [`rebuild_range_with`] directly and is not clamped, as upstream.
///
/// `abn` is the isotope's abundance ([`EnergyRange::abn`]): the clamped
/// contribution is multiplied by it, `sig(j)=sig(j)+sigp(j)*abn`
/// (`reconr.f90:2641-2645`). It was dropped until 2026-11-10 (GitHub #664).
/// With `abn = 1.0`, the value on every evaluation held here, the product is
/// exact, so no reconstructed number moves.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rebuild_range(
    sections: &mut Vec<ReconrSection>,
    el: f64,
    eh: f64,
    halo: Vec<f64>,
    eps: f64,
    other_mts: &[i32],
    raw: &RawMf3,
    abn: f64,
    delta_at: impl Fn(f64) -> RangeDelta + Sync,
) {
    rebuild_range_with(sections, el, eh, halo, eps, other_mts, raw, RebuildOpts::default(), |e| {
        delta_at(e).clamp_negative_to_zero().times_abundance(abn)
    });
}

/// How [`rebuild_range_with`] differs between the resolved and unresolved
/// parts of `resxs`'s one walk.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RebuildOpts {
    /// `resxs`'s step-increase rule (`if (in.gt.3.and.dx.gt.est.and.
    /// xm.lt.eresr) go to 175`, `reconr.f90:2413`) — on below `eresr` only.
    pub(crate) widen: bool,
    /// `[eresr, eresh)`, where `emerge` zeroes the MF=3 background of
    /// MT=1, 2, 18/19 and 102 (`:4789-4790`), or `None`.
    pub(crate) zero_background: Option<(f64, f64)>,
    /// Energies whose crossing panel `resxs` accepts without a test, the walk
    /// state carrying on (`if (x(2).lt.eresu.and.x(1).gt.eresu) go to 150`,
    /// `reconr.f90:2351-2353`). Only [`sigma_walk`] sets them (GitHub #666,
    /// #1324): `eresu` and `eresm` inside a stretch below `eresr`.
    pub(crate) untested_crossings: [Option<f64>; 2],
    /// Evaluate `delta_at` in exactly the order `resxs` calls `sigma`, one
    /// panel after another, instead of the parallel two-phase refinement:
    /// needed when the evaluation keeps state between calls (`csmlbw2`'s g/h,
    /// GitHub #1323). The grid is the same either way.
    pub(crate) in_order: bool,
}

impl Default for RebuildOpts {
    fn default() -> Self {
        RebuildOpts {
            widen: true,
            zero_background: None,
            untested_crossings: [None, None],
            in_order: false,
        }
    }
}

/// [`rebuild_range`] with explicit [`RebuildOpts`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn rebuild_range_with(
    sections: &mut Vec<ReconrSection>,
    el: f64,
    eh: f64,
    halo: Vec<f64>,
    eps: f64,
    other_mts: &[i32],
    raw: &RawMf3,
    opts: RebuildOpts,
    delta_at: impl Fn(f64) -> RangeDelta + Sync,
) {
    // Range-boundary nodes, shaded as upstream `rdfil2` does ("shade nodes to
    // prevent discontinuities", `reconr.f90:745-777`): the resonance
    // contribution stops abruptly at `eh`, so the top of the range is carried
    // at `sigfig(eh,7,-1)` (with resonances) and the first point beyond it at
    // `sigfig(eh,7,+1)` (background only). Likewise at `el`, unless `el` is the
    // grid floor `elow` (`if (abs(el-elow).le.small)` — nothing below it).
    // Those nodes reach the table only through `lunion`'s union grid, which can
    // drop one (gh:#1498; see below), so nothing here adds them.
    let eh_lo = sigfig(eh, 7, -1);
    let shade_el = (el - ELOW).abs() > SAME_ENERGY_REL * ELOW;
    let el_hi = sigfig(el, 7, 1);
    let same = |a: f64, b: f64| (a - b).abs() <= SAME_ENERGY_REL * b.abs();

    // Union energy grid inside [el, eh]: background energies + resonance halo.
    // A background point sitting exactly on a shaded boundary moves onto the
    // in-range shaded node.
    let mut egrid: Vec<f64> = collect_background_energies(sections, el, eh)
        .into_iter()
        .map(|e| {
            if same(e, eh) {
                eh_lo
            } else if shade_el && same(e, el) {
                el_hi
            } else {
                e
            }
        })
        .collect();
    // ~~`egrid.push(eh_lo)`~~ REMOVED 2026-10-15 (GitHub #875):
    // `resxs` walks the union grid's own nodes below `eresh` and ends on
    // the last of them (label 190, `reconr.f90:2513-2521`). `rdfil2` puts
    // `sigfig(eh,7,-1)` among the nodes, but `lunion` can replace it: Zn-64
    // and Zn-67's MT=107 has a histogram step at `eh`, and its histogram
    // rule writes `sigfig(sigfig(eh,7,-1),7,-1)` instead (`:2048-2060`). The
    // background energies here are that union grid, so the shaded node is
    // already in `egrid` exactly when upstream has it; adding it put one extra
    // energy in the table (0.1299999 MeV on Zn-64). So nothing is pushed.
    if shade_el {
        egrid.push(el_hi);
    }
    // ~~`egrid.extend(halo ∩ (el, eh))`~~ **REMOVED 2026-11-11 (gh:#1449)**:
    // `resxs` walks `lunion`'s grid and nothing else (`reconr.f90:2240-2569`);
    // `rdfil2`'s nodes (including 0.0253 eV) reach it only through `lunion`,
    // which may replace a node (Ni-61 ENDF/B-VI.1: the MT=102 histogram point
    // at 0.0253 eV becomes the pair 2.529999e-2/2.530001e-2). Adding the nodes
    // again put 2.53e-2 and 2.530004e-2 into the table (4 827 points against
    // NJOY's 4 825). `union_grid` already folds the nodes in as upstream does.
    let _ = halo;
    egrid.sort_by(|a, b| a.partial_cmp(b).unwrap());
    egrid.dedup_by(|a, b| (*a - *b).abs() < 1e-10 * b.abs());
    if egrid.is_empty() {
        return;
    }

    // Adaptively refine so lin-lin interpolation of the resonance contribution
    // is within `eps` everywhere; returns the (denser) grid and the resonance
    // deltas already evaluated at every point (so `delta_at` is not called again).
    let (egrid, deltas) = if opts.in_order {
        refine_resonance_grid_in_order(&egrid, &delta_at, eps, opts.widen, opts.untested_crossings)
    } else {
        refine_resonance_grid(&egrid, &delta_at, eps, opts.widen, opts.untested_crossings)
    };

    // The four fixed reactions, then the extra LRF=7 channels by MT; a
    // channel with no MF=3 section on the tape is dropped, as upstream
    // `emerge` only adds resonance terms to sections it finds
    // (reconr.f90:4755-4767).
    let targets: Vec<(MtReaction, Option<usize>)> = [
        MtReaction::Mt1Total,
        MtReaction::Mt2Elastic,
        MtReaction::Mt18Fission,
        // `itype = 3` for MT=19 too (`reconr.f90:4760`). The two never
        // coexist here: MT=18 is dropped when MT=19 is present (`mtr18`).
        MtReaction::Mt19FirstChanceFission,
        MtReaction::Mt102Capture,
    ]
    .into_iter()
    .map(|m| (m, None))
    .chain(
        other_mts
            .iter()
            .enumerate()
            .map(|(k, &mt)| (MtReaction::from_any(mt), Some(k))),
    )
    .collect();
    for (mt, other_k) in targets {
        let sec = match sections.iter_mut().find(|s| s.mt == mt) {
            Some(s) => s,
            None => continue,
        };

        // Immutable snapshot of the background for interpolation.
        let bg = sec.pairs.clone();

        // Keep points strictly outside the resonance range as-is.
        let mut new_pairs: Vec<(f64, f64)> = bg
            .iter()
            .copied()
            .filter(|&(e, _)| e < el || e > eh)
            .collect();

        // ~~Background-only shaded nodes just outside the range (`eh_hi`, and
        // `el_lo` when `el` is shaded), unless the background already carries
        // a point there.~~ **REMOVED 2026-11-12 (gh:#1498):** `emerge` writes
        // `lunion`'s union grid and nothing else (`reconr.f90:4646-4982`).
        // `rdfil2` puts `sigfig(eh,7,+1)` and `sigfig(el,7,-1)` among the nodes
        // (`:751-767`), and when `lunion` keeps them the background `bg`
        // (on that grid) already carries them, outside `[el, eh]`, so the
        // filter above keeps them. `lunion` can drop one: Co-58 ENDF/B-VIII.0
        // (upstream test 37) has MF=3 steps `(24900, 0) -> (24900, 15.11)` on a
        // region boundary at the URR top, the look-ahead shading
        // (`if (ir.lt.nbta)`, `:2021`) does not fire, and the node
        // `24900.01` is not carried (measured with an instrumented NJOY2016.80).
        // Pushing it here put a point NJOY does not have, at a lin-lin
        // background of 6.19e-4 b (MT=2), into every resonance reaction.

        // Add background + resonance for every in-range grid energy, as
        // `emerge` does: the background is `gety1` of the tape's own TAB1 at
        // `e` (its own law, unrounded), the sum rounded once to 7 figures
        // (`reconr.f90:4791-4815`). ~~Lin-lin of the already-rounded union
        // values~~ -- that rounds twice and interpolates the wrong law
        // between union points (U-235 0 K: 4 554 SIG words off NJOY2016 by
        // one unit in the 7th figure, CHANGED 2026-09-26).
        let raw_t = raw
            .iter()
            .find(|(m, _)| MtReaction::from_any(*m) == mt)
            .map(|(_, t)| t);
        let mut g = raw_t.map(crate::endf::gety1::Gety1::new);
        let itype_1_to_4 = other_k.is_none();
        for (i, &e) in egrid.iter().enumerate() {
            let mut base = match g.as_mut() {
                Some(g) => g.get(e).y,
                None => eval_lin_lin(&bg, e),
            };
            if let Some((lo, hi)) = opts.zero_background {
                if itype_1_to_4 && e >= lo && e < hi {
                    base = 0.0;
                }
            }
            let add = match (mt, other_k) {
                (_, Some(k)) => deltas[i].other[k],
                (MtReaction::Mt1Total, _) => deltas[i].total,
                (MtReaction::Mt2Elastic, _) => deltas[i].elastic,
                (MtReaction::Mt18Fission, _) => deltas[i].fission,
                (MtReaction::Mt19FirstChanceFission, _) => deltas[i].fission,
                (MtReaction::Mt102Capture, _) => deltas[i].capture,
                _ => 0.0,
            };
            let mut sn = base + add;
            // `emerge`: a non-positive or tiny elastic cross section of a
            // resonance material is replaced by the lower limit before it is
            // rounded and summed into the total (`reconr.f90:4838-4851`:
            // `if (itype.eq.2.and.sn.le.small) ... sn=small`, `small = 1e-8`).
            // Missing until 2026-11-11: Pu-238 ENDF/B-IV (deck test 10) has
            // elastic dips to zero where NJOY writes 1.000000-8 (gh:#1369).
            if mt == MtReaction::Mt2Elastic && sn <= 1.0e-8 {
                sn = 1.0e-8;
            }
            new_pairs.push((e, sigfig(sn, 7, 0)));
        }

        // The same lower limit applies at EVERY point `emerge` writes for
        // MT=2, not only inside the range: the background-only point above
        // `eh` (Ni-61 ENDF/B-VI.1: 7.43547e5 eV, 0 from the tape, NJOY
        // 1.000000-8; gh:#1449).
        if mt == MtReaction::Mt2Elastic {
            for p in &mut new_pairs {
                if p.1 <= 1.0e-8 {
                    p.1 = 1.0e-8;
                }
            }
        }

        new_pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        new_pairs.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-10 * b.0.abs());
        sec.pairs = new_pairs;
    }

    rebuild_total_as_sum_of_parts(sections, &egrid);
}

/// `test = 1.e-10_kr` of `emerge` (`reconr.f90:4665`): the relative window of a threshold.
const SUM_THRESHOLD_TEST: f64 = 1.0e-10;

/// Rebuild MF=3 MT=1 as the **sum of its parts**, which is what RECONR means by
/// a redundant reaction: *"Redundant reactions are reconstructed to be the sum
/// of their parts"* (`reconr.f90:72-73`).
///
/// # Why this is not the same as `background + resonance total`
///
/// The obvious-looking assembly — take MF=3 MT=1's own background and add the
/// resonance total to it — is wrong whenever a **partial** carries an MF=3
/// background that MT=1's own section does not. Sr-88 (ENDF/B-VIII.1, MAT 3837)
/// is exactly that case: its MF=3 MT=1 and MT=2 backgrounds are identically
/// zero while MT=102 carries a `1/v` remainder, so building the total that way
/// silently dropped the capture background from it — 2.1629e-2 b at 1e-5 eV,
/// 0.24 % of the total. `bn:op-u9jp`.
///
/// It is not wrong everywhere, which is why it survived: on Si-30
/// (ENDF/B-VIII.0) the evaluation's MT=1 background already contains the
/// partials' backgrounds, so the two constructions agree to every digit and
/// this function is a no-op.
///
/// # Which sections count as parts
///
/// Mirrors `emerge`'s accumulation loop (`reconr.f90:4840-4893`). For the
/// `mtr = 1` target upstream falls straight through to label 400 with no
/// per-MT test of its own, so every MF=3 section contributes except those the
/// loop excludes before that point:
///
/// - **MT=10** (`:4845`) — the lumped `(n,continuum)` special case.
/// - **MT=46..49** (`:4847`) — reserved/derived.
/// - **MT > 200 and MT < 600** (`:4848`, `mpmin = 600` for ENDF-6) — derived
///   quantities such as `mubar`/`xi`/damage, which are not cross sections.
///
/// and, additionally, the **redundant sums themselves**, which would otherwise
/// be double-counted with the partials they stand for:
///
/// - **MT=3** (nonelastic) and **MT=4** (sum of MT=51..91).
/// - **MT=18** where the evaluation also carries MT=19..21 or 38.
/// - **MT=103..107** where the evaluation also carries the corresponding
///   discrete MT=600..849 levels. Where it does *not* — as Sr-88 does not —
///   MT=103..107 **are** the parts and are summed.
///
/// # Verified
///
/// Reproduces NJOY2016's MT=1 exactly on both materials with a committed
/// RECONR oracle: Si-30 (where it changes nothing) and Sr-88 (where it
/// restores the missing 2.1629e-2 b). See
/// `tests/reconr_mt1_is_the_sum_of_its_parts.rs`.
/// `anlyzd` makes MT=1 a redundant reaction as soon as the tape has any MF=3
/// section (`reconr.f90:550-556`), whether or not it carries an MT=1 of its
/// own, and `emerge` sums it from the first grid point (`mtrt = 1`, `:624`).
/// A photo-nuclear evaluation (He-3, Bi-209, Pu-239: MF=3 MT=5 and 18 only)
/// has none, so seed an MT=1 on `egrid` for [`rebuild_total_as_sum_of_parts`]
/// to fill. Nothing changes for a tape that has MT=1.
fn seed_redundant_total(sections: &mut Vec<ReconrSection>, egrid: &[f64]) {
    if sections.is_empty() || sections.iter().any(|s| s.mt == MtReaction::Mt1Total) {
        return;
    }
    sections.insert(0, ReconrSection { lr: 0, mt: MtReaction::Mt1Total, qi: 0.0, pairs: egrid.iter().map(|&e| (e, 0.0)).collect() });
}

fn rebuild_total_as_sum_of_parts(sections: &mut [ReconrSection], egrid: &[f64]) {
    if egrid.is_empty() || !sections.iter().any(|s| s.mt == MtReaction::Mt1Total) {
        return;
    }

    let present: Vec<i32> = sections.iter().map(|s| s.mt.number()).collect();
    let has_discrete = |lo: i32, hi: i32| present.iter().any(|&m| (lo..=hi).contains(&m));
    let has_total_fission = present.iter().any(|&m| m == 18);

    // `emerge`'s exclusions (reconr.f90:4845-4848), plus the redundant sums.
    let is_part = |mt: i32| -> bool {
        if mt == 1 || mt == 3 || mt == 4 || mt == 10 {
            return false;
        }
        if (46..=49).contains(&mt) {
            return false;
        }
        if mt > 200 && mt < 600 {
            return false;
        }
        // Fission: sum MT=19/20/21/38 when the evaluation carries MT=19,
        // otherwise MT=18 -- upstream's `mtr18` rule.
        //
        // ~~Take MT=18, not MT=19/20/21/38 -- the OPPOSITE of upstream,
        // deliberately, because this crate reconstructed resonance fission on
        // MT=18 only and left MT=19..21/38 as pure background (on U-234 that
        // made summing the parts lose 3.448 b at 1e-5 eV).~~ **CORRECTED
        // 2026-09-26** -- that was the port's defect, not a reason to diverge.
        // Upstream drops the tape's MT=18 when MT=19 exists (`lunion`,
        // `reconr.f90:1893`), puts the resonance fission on MT=19 (`itype=3`,
        // `:4760`) and rebuilds MT=18 from the parts afterwards. `reconr` now
        // does all three, so by the time this runs MT=18 is absent whenever
        // MT=19 is present and `has_total_fission` selects the parts.
        if (19..=21).contains(&mt) && has_total_fission {
            return false;
        }
        if mt == 38 && has_total_fission {
            return false;
        }
        match mt {
            103 => !has_discrete(600, 649),
            104 => !has_discrete(650, 699),
            105 => !has_discrete(700, 749),
            106 => !has_discrete(750, 799),
            107 => !has_discrete(800, 849),
            _ => true,
        }
    };

    // MT=1, then MT=3 (nonelastic), which is the same sum without elastic
    // (`emerge`, `reconr.f90:4872-4876`).
    for target in [1, 3] {
        // Sum the parts on the reconstruction grid. Sections are read before the
        // total is written, so the borrow is split rather than interleaved.
        let sums: Vec<(f64, f64)> = egrid
            .iter()
            .map(|&e| {
                let total = sections
                    .iter()
                    .filter(|s| is_part(s.mt.number()) && !(target == 3 && s.mt.number() == 2))
                    // `emerge`: `if (thresh-eg.gt.test*thresh.and.itype.eq.0) go to 370`
                    // -- below its threshold a non-resonance section adds nothing
                    // to the redundant sums (`reconr.f90:4786`, `:4872`). Its first
                    // pair is that threshold; `eval_lin_lin` would return the first
                    // value for any lower energy (2.08e-7 b of Pu-241 MT=51 at
                    // 2.5e4 eV, one unit in the 7th figure of MT=1; gh:#1448).
                    .filter(|s| s.pairs.first().is_none_or(|&(t, _)| t - e <= SUM_THRESHOLD_TEST * t))
                    .map(|s| eval_lin_lin(&s.pairs, e))
                    .sum();
                (e, total)
            })
            .collect();

        let Some(total_sec) = sections.iter_mut().find(|s| s.mt.number() == target) else {
            continue;
        };
        // The match rule is "the FIRST pair within 1e-10 relative of e".
        // ~~`pairs.iter_mut().find(..)` per grid energy~~ (CHANGED 2026-09-27): a
        // linear scan per energy is O(N^2), and on U-235's ~1.2 M-point grid it
        // was 51 % of Godiva's whole-run CPU time (perf, see
        // `docs/profiling/icsbep_2026_09_27.md`). TAB1 abscissae are
        // non-decreasing, so a binary search to just below the window, then the
        // SAME predicate scanned forward, finds the same first match. The window
        // is taken at twice the tolerance so rounding in `e - tol` cannot skip a
        // pair the exact predicate would accept.
        let pairs = &mut total_sec.pairs;
        for (e, v) in sums {
            // Replace the value at this grid energy; points outside the
            // reconstruction grid keep whatever the background gave them, exactly
            // as every other target does.
            let tol = 1e-10 * e.abs();
            let start = pairs.partition_point(|&(x, _)| x < e - 2.0 * tol);
            let hit = pairs[start..]
                .iter()
                .take_while(|&&(x, _)| x <= e + 2.0 * tol)
                .position(|&(x, _)| (x - e).abs() <= tol)
                .map(|k| start + k);
            if let Some(slot) = hit.map(|i| &mut pairs[i]) {
                // `recout` writes each redundant sum as `sigfig(tot, 7, 0)`
                // (reconr.f90:5308), MT=1 included.
                slot.1 = sigfig(v, 7, 0);
            }
        }
    }
}

/// Safety cap on bisection depth per interval. Upstream terminates a stack by
/// the significant-figure test (`reconr.f90:2374-2379`: a panel whose
/// midpoint is not distinguishable from its ends at 9 significant figures is
/// converged), which this port reproduces; the cap only guards against a
/// pathological `delta_at`.
const RES_MAX_BISECTION_DEPTH: u32 = 64;

/// Upstream `estp` (`reconr.f90:2267`): a converged panel more than `estp`
/// times wider than the previous accepted one is split anyway ("don't allow
/// big increases in the energy step, they may be misconvergences",
/// `:2419-2421`).
const RES_STEP_INCREASE: f64 = 4.1;

/// Upstream `trange` (`reconr.f90:2270`): below 0.4999 eV the tolerances are
/// tightened five-fold (`:2390-2393`).
const RES_TIGHT_RANGE_EV: f64 = 0.4999;

/// The `resxs` convergence tolerances (`reconr.f90:2388-2407`).
#[derive(Debug, Clone, Copy)]
struct RefineTolerances {
    /// `err` — the fractional tolerance every reaction must meet.
    err: f64,
    /// `errmax` — the looser tolerance allowed when the resonance-integral
    /// criterion is met (card 4, default `10*err`, `reconr.f90:428-429`).
    errmax: f64,
    /// `errint` — the maximum resonance-integral error per grid point \[b\]
    /// (card 4, default `err/20000`, `reconr.f90:430`).
    errint: f64,
}

#[cfg(any(feature = "std", test))]
thread_local! {
    /// Whether `lunion`'s scratch tape `nscr1` is coded (formatted) on this
    /// thread: `nscr1 = -10` (binary) unless `npend > 0`, then `10`
    /// (`reconr.f90:155,193`). `true` (coded, as before gh:#1496) unless
    /// [`reconr_for_deck`] set it from a deck's `npend`. A direct [`reconr`]
    /// call therefore models `npend > 0`; some committed goldens compared that
    /// way were made with `reconr -21 -22` (`reference-data/{gaspr,heatr}`,
    /// Ca-40), which is the binary mode. Not re-checked whether any of them
    /// has a raised threshold where the mode matters (2026-11-12).
    static CODED_SCRATCH: core::cell::Cell<bool> = const { core::cell::Cell::new(true) };}
#[cfg(not(any(feature = "std", test)))]
/// Whether `lunion`'s scratch tape `nscr1` is coded (formatted) on this
/// thread: `nscr1 = -10` (binary) unless `npend > 0`, then `10`
/// (`reconr.f90:155,193`). `true` (coded, as before gh:#1496) unless
/// [`reconr_for_deck`] set it from a deck's `npend`. A direct [`reconr`]
/// call therefore models `npend > 0`; some committed goldens compared that
/// way were made with `reconr -21 -22` (`reference-data/{gaspr,heatr}`,
/// Ca-40), which is the binary mode. Not re-checked whether any of them
/// has a raised threshold where the mode matters (2026-11-12).
static CODED_SCRATCH: crate::nostd_sync::Local<core::cell::Cell<bool>> = crate::nostd_sync::Local::new(core::cell::Cell::new(true));

/// [`reconr_with_errtol`] for a deck's `reconr nendf npend` card: `npend`'s
/// sign picks the mode of `lunion`'s scratch tape `nscr1`, which `emerge`
/// reads back (`reconr.f90:155` `nscr1=-10`, `:193` `if (npend.gt.0)
/// nscr1=10`). On a binary scratch a threshold `lunion` raised to
/// `sigfig(thr,7,+1)` (`:1925-1936`) keeps sigfig's `1.0000000000001` bias
/// (`util.f90:372,390`); on a coded one the 11-column field drops it. The
/// bias moves the first interpolated point above the threshold by one unit
/// in the 7th figure: Zr-90 MT=52/53/58 on NJOY2016 decks 32, 49 and 69
/// (`npend = -22`), gh:#1496.
///
/// # Errors
/// As [`reconr`].
pub fn reconr_for_deck(tape: &Tape, config: &ReconrConfig, errmax: f64, errint: f64, npend: i32) -> Result<ReconrResult, NjoyError> {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CODED_SCRATCH.with(|c| c.set(true));
        }
    }
    CODED_SCRATCH.with(|c| c.set(npend > 0));
    let _reset = Reset;
    reconr_with_errtol(tape, config, errmax, errint)
}

/// A TAB1 as `emerge` reads it back from `lunion`'s scratch tape `nscr1`:
/// rounded to the 11-column ENDF field when the scratch is coded
/// (`npend > 0`), untouched when it is binary. See [`reconr_for_deck`].
pub(crate) fn as_emerge_reads_scratch(t: &mut crate::endf::records::Tab1, coded: bool) {
    use crate::endf::parse::{format_endf_float, parse_endf_float};
    if !coded {
        return;
    }
    let rt = |x: f64| parse_endf_float(&format_endf_float(x)).unwrap_or(x);
    for p in &mut t.pairs {
        *p = (rt(p.0), rt(p.1));
    }
}

/// [`as_emerge_reads_scratch`] in the scratch mode of the RECONR call running
/// on this thread.
fn as_emerge_reads(t: &mut crate::endf::records::Tab1) {
    as_emerge_reads_scratch(t, CODED_SCRATCH.with(|c| c.get()));
}

/// `lunion`'s TAB1 of one MF=3 section or MF=10 subsection as `emerge` reads it
/// back (`reconr.f90:1913-1940`): first energy raised to the kinematic
/// threshold from the TAB1's own `QI` ([`raise_threshold_to_kinematic`]),
/// then through the scratch tape in mode `coded`
/// ([`as_emerge_reads_scratch`]). `awr` is the section head's `AWR`, `awin`
/// MF=1's `AWI`.
///
/// # Errors
/// `lunion`'s `ill-behaved threshold`.
pub(crate) fn lunion_tab1_for_emerge(t: &mut crate::endf::records::Tab1, awr: f64, awin: f64, coded: bool) -> Result<(), NjoyError> {
    raise_threshold_to_kinematic(&mut t.pairs, t.head.c2, awr, awin)?;
    as_emerge_reads_scratch(t, coded);
    Ok(())
}

/// `lunion`'s `awin` (`reconr.f90:247-256`): MF=1's `AWI` for `iverf >= 6`,
/// else 1.
pub(crate) fn lunion_awin(mf1: &crate::endf::tape::Section) -> f64 {
    if crate::moder::layout::iverf_from_mf1(&mf1.rows) >= 6 {
        mf1.rows.get(2).map_or(1.0, |r| r[0])
    } else {
        1.0
    }
}

#[cfg(any(feature = "std", test))]
thread_local! {
    /// Card-3 `errmax`/`errint` of the RECONR call running on this thread
    /// (`None`: upstream's defaults). Set only by [`reconr_with_errtol`].
    static ERRTOL_OVERRIDE: core::cell::Cell<Option<(f64, f64)>> = const { core::cell::Cell::new(None) };}
#[cfg(not(any(feature = "std", test)))]
/// Card-3 `errmax`/`errint` of the RECONR call running on this thread
/// (`None`: upstream's defaults). Set only by [`reconr_with_errtol`].
static ERRTOL_OVERRIDE: crate::nostd_sync::Local<core::cell::Cell<Option<(f64, f64)>>> = crate::nostd_sync::Local::new(core::cell::Cell::new(None));

/// [`reconr`] with the card-3 `errmax` and `errint` of the NJOY deck
/// (`reconr.f90:428-430`: `errmax` defaults to `10*err` and is raised to at
/// least `err`, `errint` to `err/20000`; pass those values for the defaults).
///
/// Both enter only the resonance-grid refinement (`resxs`, `reconr.f90:2388-2407`).
///
/// # Errors
/// As [`reconr`].
pub fn reconr_with_errtol(tape: &Tape, config: &ReconrConfig, errmax: f64, errint: f64) -> Result<ReconrResult, NjoyError> {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            ERRTOL_OVERRIDE.with(|c| c.set(None));
        }
    }
    ERRTOL_OVERRIDE.with(|c| c.set(Some((errmax, errint))));
    let _reset = Reset;
    reconr(tape, config)
}

impl RefineTolerances {
    /// Upstream's card-4 defaults for a deck that gives only `err`.
    fn defaults(err: f64) -> Self {
        let errmax = (10.0 * err).max(err);
        Self {
            err,
            errmax,
            errint: err / 20000.0,
        }
    }
}

/// Why a panel was accepted (`reconr.f90:2398-2421`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PanelAccept {
    /// Every reaction within `err` — the step-increase rule still applies.
    Converged,
    /// Accepted by the resonance-integral check (`nmax`); upstream skips the
    /// step-increase rule for these (`go to 150`).
    Integral,
    /// Forced by the significant-figure test; nothing finer is representable.
    SigFig,
}

/// Upstream's per-panel decision (`reconr.f90:2361-2407`): the rounded
/// midpoint `xm`, its resonance contribution, and whether the panel is
/// accepted or must be split.
struct PanelTest {
    xm: f64,
    d_mid: RangeDelta,
    accept: Option<PanelAccept>,
}

/// Evaluate upstream's midpoint test on the panel `[e1, e2]` (lower `x(i)`,
/// upper `x(i-1)` in the Fortran stack).
fn test_panel(
    e1: f64,
    d1: RangeDelta,
    e2: f64,
    d2: RangeDelta,
    delta_at: &impl Fn(f64) -> RangeDelta,
    tol: RefineTolerances,
) -> PanelTest {
    let dx = e2 - e1;
    let xm0 = 0.5 * (e1 + e2);
    // Significant-figure convergence (reconr.f90:2371-2379).
    let ndig = if xm0 > 0.1 && xm0 < 1.0 { 8 } else { 9 };
    if xm0 <= sigfig(e1, ndig, 1) || xm0 >= sigfig(e2, ndig, -1) {
        return PanelTest {
            xm: xm0,
            d_mid: RangeDelta::default(),
            accept: Some(PanelAccept::SigFig),
        };
    }
    let xm = if xm0 > sigfig(e1, 7, 1) && xm0 < sigfig(e2, 7, -1) {
        sigfig(xm0, 7, 0)
    } else {
        sigfig(xm0, ndig, 0)
    };
    let d_mid = delta_at(xm);
    // Linear interpolation at the (rounded) midpoint (reconr.f90:2382-2383,
    // 2395-2396) and the per-reaction deviations; upstream tests the
    // `nsig-1` partials (elastic, fission, capture, and for LRF=7 every
    // extra particle-pair channel, reconr.f90:331-340), not the total. An
    // unused `other` slot is zero on both sides and passes trivially.
    let fr2 = (xm - e1) / dx;
    let fr1 = 1.0 - fr2;
    const NP: usize = 3 + MAX_OTHER;
    let parts: [(f64, f64, f64); NP] = core::array::from_fn(|j| match j {
        0 => (d1.elastic, d2.elastic, d_mid.elastic),
        1 => (d1.fission, d2.fission, d_mid.fission),
        2 => (d1.capture, d2.capture, d_mid.capture),
        k => (d1.other[k - 3], d2.other[k - 3], d_mid.other[k - 3]),
    });
    let dm: [f64; NP] = core::array::from_fn(|j| {
        let (lo, hi, t) = parts[j];
        (t - (fr1 * lo + fr2 * hi)).abs()
    });
    let sig: [f64; NP] = core::array::from_fn(|j| parts[j].2);
    let (errn, errm) = if e2 < RES_TIGHT_RANGE_EV {
        (tol.err / 5.0, tol.errmax / 5.0)
    } else {
        (tol.err, tol.errmax)
    };
    let not_converged = (0..NP).any(|j| dm[j] > errn * sig[j]);
    if !not_converged {
        return PanelTest {
            xm,
            d_mid,
            accept: Some(PanelAccept::Converged),
        };
    }
    if (0..NP).any(|j| dm[j] > errm * sig[j]) {
        return PanelTest {
            xm,
            d_mid,
            accept: None,
        };
    }
    // Resonance-integral check (reconr.f90:2403-2412).
    let tsti = 2.0 * tol.errint * xm / dx;
    if (0..NP).any(|j| dm[j] >= tsti) {
        return PanelTest {
            xm,
            d_mid,
            accept: None,
        };
    }
    PanelTest {
        xm,
        d_mid,
        accept: Some(PanelAccept::Integral),
    }
}

/// Sequential state of the upstream stack walk: how many points have been
/// written (`in`) and the energy of the last one (`res(1)`).
#[derive(Debug, Clone, Copy)]
struct WalkState {
    written: usize,
    last_written: f64,
}

/// Recursive refinement of one panel with upstream's full test, including
/// the step-increase rule when `state` is given (`reconr.f90:2361-2470`).
/// Interior points (and their deltas) are pushed in ascending order; the
/// caller owns the endpoints. Every accepted panel "writes" its lower end.
#[allow(clippy::too_many_arguments)]
fn refine_panel(
    e1: f64,
    d1: RangeDelta,
    e2: f64,
    d2: RangeDelta,
    delta_at: &impl Fn(f64) -> RangeDelta,
    tol: RefineTolerances,
    depth: u32,
    state: Option<&mut WalkState>,
    out_e: &mut Vec<f64>,
    out_d: &mut Vec<RangeDelta>,
    out_flag: &mut Vec<PanelAccept>,
) {
    let split = |accept: Option<PanelAccept>, state: Option<&WalkState>| -> bool {
        match accept {
            None => true,
            Some(PanelAccept::Converged) => match state {
                // reconr.f90:2419-2421: in > 3 and dx > estp*(x(i) - res(1)).
                Some(st) => {
                    st.written > 3 && (e2 - e1) > RES_STEP_INCREASE * (e1 - st.last_written)
                }
                None => false,
            },
            Some(_) => false,
        }
    };
    let t = test_panel(e1, d1, e2, d2, delta_at, tol);
    let mut state = state;
    if depth < RES_MAX_BISECTION_DEPTH && split(t.accept, state.as_deref()) {
        refine_panel(
            e1,
            d1,
            t.xm,
            t.d_mid,
            delta_at,
            tol,
            depth + 1,
            state.as_deref_mut(),
            out_e,
            out_d,
            out_flag,
        );
        out_e.push(t.xm);
        out_d.push(t.d_mid);
        refine_panel(
            t.xm,
            t.d_mid,
            e2,
            d2,
            delta_at,
            tol,
            depth + 1,
            state,
            out_e,
            out_d,
            out_flag,
        );
        return;
    }
    // Accepted: upstream writes the lower end (reconr.f90:2426-2431).
    out_flag.push(t.accept.unwrap_or(PanelAccept::SigFig));
    if let Some(st) = state {
        st.written += 1;
        st.last_written = e1;
    }
}

/// Adaptively refine `seed_grid` the way upstream `resxs` does
/// (`reconr.f90:2240-2570`): split a panel until linear interpolation of the
/// resonance contribution `delta_at` at its (7-figure-rounded) midpoint is
/// within `err` for elastic, fission and capture, unless the resonance-integral
/// check (`errmax`/`errint`) accepts it, or the significant-figure test says
/// nothing finer is representable; then, walking the grid in order, split any
/// converged panel more than `estp` times wider than the previous one.
/// Returns the refined, ascending grid together with the [`RangeDelta`]
/// already evaluated at every returned point (so callers never re-evaluate
/// `delta_at` — important since it is expensive, especially for LRF=7 which
/// runs a full R-matrix inversion per energy).
///
/// The seed windows are refined in parallel with the midpoint/integral test
/// only (that test is local to a panel), and the sequential step-increase
/// rule — which needs the previous *accepted* panel — is applied in a second,
/// ordered walk that re-tests anything it splits. The result is the grid the
/// single Fortran stack produces, in the same order.
fn refine_resonance_grid(
    seed_grid: &[f64],
    delta_at: &(impl Fn(f64) -> RangeDelta + Sync),
    eps: f64,
    allow_widen: bool,
    untested_crossings: [Option<f64>; 2],
) -> (Vec<f64>, Vec<RangeDelta>) {
    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    use rayon::prelude::*;
    #[cfg(any(target_arch = "wasm32", not(feature = "std")))]
    use crate::wasm_par::*;

    let mut tol = RefineTolerances::defaults(eps);
    if let Some((errmax, errint)) = ERRTOL_OVERRIDE.with(|c| c.get()) {
        tol.errmax = errmax;
        tol.errint = errint;
    }
    let n = seed_grid.len();

    // Phase 1: every seed window independently (`delta_at` is a pure function
    // of energy). Each window yields its left endpoint plus interior points,
    // and one acceptance flag per panel.
    let per_window: Vec<(Vec<f64>, Vec<RangeDelta>, Vec<PanelAccept>)> = (0..n - 1)
        .into_par_iter()
        .map(|i| {
            let e1 = seed_grid[i];
            let e2 = seed_grid[i + 1];
            let d1 = delta_at(e1);
            let d2 = delta_at(e2);
            let mut we: Vec<f64> = vec![e1];
            let mut wd: Vec<RangeDelta> = vec![d1];
            let mut wf: Vec<PanelAccept> = Vec::new();
            // A crossing `resxs` does not test (`go to 150`, `:2351-2353`):
            // written as it stands, never widened (GitHub #666).
            if untested_crossings.iter().flatten().any(|&c| e1 < c && e2 > c) {
                wf.push(PanelAccept::SigFig);
                return (we, wd, wf);
            }
            refine_panel(
                e1, d1, e2, d2, delta_at, tol, 0, None, &mut we, &mut wd, &mut wf,
            );
            (we, wd, wf)
        })
        .collect();

    let mut pts: Vec<(f64, RangeDelta)> = Vec::new();
    let mut flags: Vec<PanelAccept> = Vec::new();
    for (we, wd, wf) in per_window {
        pts.extend(we.into_iter().zip(wd));
        flags.extend(wf);
    }
    pts.push((seed_grid[n - 1], delta_at(seed_grid[n - 1])));
    debug_assert_eq!(flags.len() + 1, pts.len());

    // Phase 2: the ordered walk with the step-increase rule.
    let mut out_e: Vec<f64> = Vec::with_capacity(pts.len());
    let mut out_d: Vec<RangeDelta> = Vec::with_capacity(pts.len());
    let mut state = WalkState {
        written: 0,
        last_written: pts[0].0,
    };
    for k in 0..pts.len() - 1 {
        let (e1, d1) = pts[k];
        let (e2, d2) = pts[k + 1];
        out_e.push(e1);
        out_d.push(d1);
        let widen = allow_widen
            && flags[k] == PanelAccept::Converged
            && state.written > 3
            && (e2 - e1) > RES_STEP_INCREASE * (e1 - state.last_written);
        if widen {
            let mut ignored = Vec::new();
            refine_panel(
                e1,
                d1,
                e2,
                d2,
                delta_at,
                tol,
                0,
                Some(&mut state),
                &mut out_e,
                &mut out_d,
                &mut ignored,
            );
        } else {
            state.written += 1;
            state.last_written = e1;
        }
    }
    let (el, dl) = pts[pts.len() - 1];
    out_e.push(el);
    out_d.push(dl);

    (out_e, out_d)
}

/// [`refine_resonance_grid`] as one sequential walk, `resxs`'s own order
/// (`reconr.f90:2328-2470`): `sigma` at each grid point, then at the midpoints
/// of the panel below it, depth first from the bottom, with the step-increase
/// rule applied as each panel is accepted. For an evaluation that keeps state
/// between calls (`csmlbw2`, GitHub #1323).
fn refine_resonance_grid_in_order(
    seed_grid: &[f64],
    delta_at: &impl Fn(f64) -> RangeDelta,
    eps: f64,
    allow_widen: bool,
    untested_crossings: [Option<f64>; 2],
) -> (Vec<f64>, Vec<RangeDelta>) {
    let mut tol = RefineTolerances::defaults(eps);
    if let Some((errmax, errint)) = ERRTOL_OVERRIDE.with(|c| c.get()) {
        tol.errmax = errmax;
        tol.errint = errint;
    }
    let mut out_e = vec![seed_grid[0]];
    let mut d1 = delta_at(seed_grid[0]);
    let mut out_d = vec![d1];
    let mut state = WalkState { written: 0, last_written: seed_grid[0] };
    for w in seed_grid.windows(2) {
        let (e1, e2) = (w[0], w[1]);
        let d2 = delta_at(e2);
        if untested_crossings.iter().flatten().any(|&c| e1 < c && e2 > c) {
            state.written += 1;
            state.last_written = e1;
        } else {
            let mut flags = Vec::new();
            let st = if allow_widen { Some(&mut state) } else { None };
            refine_panel(e1, d1, e2, d2, delta_at, tol, 0, st, &mut out_e, &mut out_d, &mut flags);
        }
        out_e.push(e2);
        out_d.push(d2);
        d1 = d2;
    }
    (out_e, out_d)
}

/// Collect all energies in `[el, eh]` already present in any section's grid.
fn collect_background_energies(sections: &[ReconrSection], el: f64, eh: f64) -> Vec<f64> {
    let mut energies = Vec::new();
    for sec in sections {
        for &(e, _) in &sec.pairs {
            if e >= el && e <= eh {
                energies.push(e);
            }
        }
    }
    energies.sort_by(|a, b| a.partial_cmp(b).unwrap());
    energies.dedup();
    energies
}

/// `rdf2bw`'s resonance nodes (`reconr.f90:975-999`): `E_r` and `E_r ± hw`, each
/// rounded to `ndig = 2 + nint(log10(E_r/(hw/10)))` figures clamped to 5..9,
/// kept only inside `(el, eh]` (`E_r - hw > el`, `E_r + hw < eh`). Plus
/// 0.0253 eV when the range starts below it (`:835-838`).
///
/// ~~A halo of `E_r + k·Γ/2` for k in ±{0.25, 0.5, 1, 2, 5, 10}, unrounded.~~
/// **REPLACED 2026-09-26** (GitHub #340): that was this crate's own seed, and
/// `resxs` refines from whatever it is seeded with, so the reconstructed grid
/// could never be NJOY's. Measured on U-235 0 K before the change: 14.5 % of
/// NJOY's grid energies present in ours, and unrounded energies such as
/// 1.06313123764e-5 eV that no `resxs` step can produce.
fn push_rdf2_nodes(grid: &mut Vec<f64>, er: f64, hw: f64, el: f64, eh: f64) {
    if !(er > el && er <= eh) {
        return;
    }
    let mut ndig = 5;
    if er > 0.0 {
        ndig = 2 + (er / (hw / 10.0)).r_log10().round() as i32;
    }
    let ndig = ndig.clamp(5, 9);
    grid.push(sigfig(er, ndig, 0));
    if er + hw < eh {
        grid.push(sigfig(er + hw, ndig, 0));
    }
    if er - hw > el {
        grid.push(sigfig(er - hw, ndig, 0));
    }
}

/// `rdfil2` adds 0.0253 eV to the nodes of any range starting below it.
const THERM_NODE: f64 = 0.0253;

fn push_therm_node(grid: &mut Vec<f64>, el: f64) {
    if el < THERM_NODE {
        grid.push(THERM_NODE);
    }
}

/// SLBW/MLBW nodes: `hw = Γ_total / 2` (`rdf2bw`, mode 1/2).
fn add_resonance_halo_energies(grid: &mut Vec<f64>, l_states: &[LState], el: f64, eh: f64) {
    for ls in l_states {
        for res in &ls.resonances {
            push_rdf2_nodes(grid, res.er, res.gt / 2.0, el, eh);
        }
    }
    push_therm_node(grid, el);
}

/// Reich-Moore nodes: `rdf2bw` mode 3 (`reconr.f90:975-999`),
/// `hw = Γ_n/2 + (Γ_γ + |Γ_fA| + |Γ_fB|)/2`.
///
/// Not `rdsammy`: RECONR sets `Want_SAMRML_RM = .false.` (`reconr.f90:152`),
/// so `nmtres` stays 0 for mode 3 and Reich-Moore is read by `rdf2bw` and
/// evaluated by `csrmat` (this crate's `rm.rs`). Only mode 7 (R-Matrix
/// Limited) goes through SAMMY.
fn add_rm_halo_energies(grid: &mut Vec<f64>, rm_l_states: &[RmLState], el: f64, eh: f64) {
    for ls in rm_l_states {
        for res in &ls.resonances {
            let hw = res.gn / 2.0 + (res.gg + res.gfa.abs() + res.gfb.abs()) / 2.0;
            push_rdf2_nodes(grid, res.er, hw, el, eh);
        }
    }
    push_therm_node(grid, el);
}

/// `rdsammy`'s node rule (`samm.f90:985-1010, 1150-1177`), used for R-Matrix
/// Limited: each of `E_r`, `E_r ± hw` kept on its own if strictly inside
/// `(el, eh)`.
pub(crate) fn push_sammy_nodes(grid: &mut Vec<f64>, er: f64, hw: f64, el: f64, eh: f64) {
    let mut ndig = 5;
    if er > 0.0 {
        ndig = 2 + (er / (hw / 10.0)).r_log10().round() as i32;
    }
    let ndig = ndig.clamp(5, 9);
    for (e, keep) in [(er, er > el && er < eh), (er + hw, er + hw > el && er + hw < eh), (er - hw, er - hw > el && er - hw < eh)] {
        if keep {
            grid.push(sigfig(e, ndig, 0));
        }
    }
}

/// Adler-Adler nodes (`rdf2aa`, `reconr.f90:1084-1109`): the total-reaction
/// `(DET, DWT)` of the **first** l-state's first J only, `hw = DWT`, and the
/// upper node kept when `E + hw <= eh` (`<=` here, `<` in `rdf2bw`).
fn add_aa_halo_energies(
    grid: &mut Vec<f64>,
    l_states: &[crate::reconr::mf2::AaLState],
    el: f64,
    eh: f64,
) {
    // ~~every J group of the first l-state~~ the first J only
    // (**CORRECTED 2026-11-24**, GitHub #1323: `AaLState` flattened the J
    // groups, so the code took them all while this doc said "first J").
    if let Some(ls) = l_states.first() {
        for res in &ls.resonances[..ls.first_j_len.min(ls.resonances.len())] {
            let (er, hw) = (res.de_total, res.dw_total);
            if !(er > el && er <= eh) {
                continue;
            }
            let mut ndig = 5;
            if er > 0.0 {
                ndig = 2 + (er / (hw / 10.0)).r_log10().round() as i32;
            }
            let ndig = ndig.clamp(5, 9);
            grid.push(sigfig(er, ndig, 0));
            if er + hw <= eh {
                grid.push(sigfig(er + hw, ndig, 0));
            }
            if er - hw > el {
                grid.push(sigfig(er - hw, ndig, 0));
            }
        }
    }
    push_therm_node(grid, el);
}

/// Run the RECONR card-input driver (NJOY module entry point).
///
/// **Status:** this module's processing physics is ported (see its `README.md`
/// and the typed API above); the NJOY *card-input driver* itself is not yet
/// ported, so this returns [`crate::NjoyError::NotPorted`]. Use the module's
/// typed API directly rather than this driver.
pub fn run() -> Result<(), crate::NjoyError> {
    Err(crate::NjoyError::NotPorted(
        "reconr driver (physics ported — use the module API)",
    ))
}
