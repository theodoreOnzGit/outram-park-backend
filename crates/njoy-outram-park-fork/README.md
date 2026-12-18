# njoy-outram-park-fork

<!-- vv-unverified-banner -->
> ⚠️ **Unverified until validated.** All code in this workspace is **unverified and untrusted** unless a specific verification & validation (V&V) case demonstrates otherwise. V&V cases are human-reviewed and are intended for journal / arXiv publication — that is the trust workflow. See the workspace `VERIFICATION_AND_VALIDATION.md` and `RESPONSIBLE_USE.md`. Not for nuclear facility operation, reactor control, safety-critical, or licensing decisions.

## Bookkeeping status

> Maintainer sign-off tracker (see the workspace `CLAUDE.md` "Bookkeeping pass" command). A crate is **complete** only once the maintainer has personally signed off on BOTH axes below.

| Axis | Status |
|---|---|
| Verification & Validation (V&V) — human-reviewed | ❌ Not yet manually checked |
| Human / user interface — human-reviewed | ❌ Not yet manually checked |

**Status: INCOMPLETE** until both axes are manually checked and cleared by the maintainer.

Pure-Rust port (**work in progress**) of [NJOY2016] — the modular nuclear-data
processing system that turns evaluated ENDF data into libraries for transport
codes. In OUTRAM PARK its job is to produce the **ACE** continuous-energy
libraries that [`outram-mc-libs`] consumes: NJOY is the data-prep step *upstream* of
an OpenMC calculation.

What this crate makes studyable and challengeable is how an evaluated nuclear
data file becomes the cross sections a transport code samples: a line-by-line
translation of NJOY2016's modules (RECONR's resonance formalisms, BROADR's
SIGMA1 Doppler kernel, PURR's probability tables, THERMR, ACER and the rest)
that a student can read beside the Fortran, with routines cited to their
upstream `file:line` and each module's theory summarised from the NJOY2016
manual. Byte- and word-level comparisons against NJOY2016's own output make
every claim of agreement checkable, and the recorded corrections (the `LSSF`
flag, the `thnmax` limit) show how a port's discrepancies were traced to
upstream.

## Knowledge in this crate

See the workspace [vision](../../VISION.md).

| Knowledge artifact | In this crate |
|---|---|
| Scientific literature | NJOY2016 v2016.80 (`njoy/NJOY2016` commit `ab27c641`, modified BSD 3-Clause, `LICENSE.njoy`, `upstream_source/README.md`); the NJOY2016 manual, LA-UR-17-20093 (`njoy/NJOY2016-manual` commit `9a2951f`, logged in `crates/kovan-literature/CATALOGUE.md` as `2022laur1720093`); OpenMC's `WindowedMultipole.from_endf` (commit `8f79d9d`, MIT) for `wmp::generate`; the WMP evaluator after MIT CRPG's windowed multipole work. Evaluations: ENDF/B-VIII.0 tapes in `reference-data/endf/`. |
| Mathematical equations | `src/<module>/README.md` for each module (24 of them, theory from the manual), `docs/lessons/` (a lesson book: where sigma comes from, RECONR, BROADR, PURR, THERMR, HEATR, GROUPR, ERRORR, ACER, WMP, physics functions), and `docs/porting-plan.md`. |
| Source code | One module per NJOY2016 program under `src/` (`moder`, `reconr`, `broadr`, `unresr`, `purr`, `heatr`, `gaspr`, `thermr`, `leapr`, `samm`, `acer`, `groupr`, `gaminr`, `errorr`, `covr`, `dtfr`, `resxsr`, `mixr`, `matxsr`, `ccccr`, `powr`, `wimsr`, `plotr`, `viewr`), plus `endf/`, `deck/` (the input-deck driver), `wmp/`, `hdf5/`, `nuclear_data/`, `isomeric_branching/`. |
| Interactive simulations | `njoy-tui` (**deprecated 2026-12-18**), a touchscreen terminal cross-section browser (`docs/njoy-tui.md`); the `lesson_*` examples; `dhoby-ghaut`'s `nuclear_data_web` demo is built on this crate. |
| Visualisations | PLOTR, VIEWR and ACER `aplots` translations that write plot files, compared with NJOY2016 in `verification_and_validation/viewr/` and `aplots/` (no plot output is committed there); `verification_and_validation/urr_interpolation_study/fig1_convergence.png`. |
| Verification and validation evidence | 50 entries under `verification_and_validation/`, mostly against NJOY2016 run on the same decks. As recorded in the root `CLAUDE.md`: BROADR at 293.6 K reproduces NJOY2016's own PENDFs word for word on 8 nuclides (2026-09-26, corrected 2026-10-06, `tests/pendf_stages_vs_njoy2016.rs`), and grid-independent band integrals below `thnmax` agree to 7.8e-12 on U-235 (re-run 2026-10-06, gh:#616, gated by `tests/acer_broadening_vs_njoy2016.rs`). The Status note below records POWR, MATXSR, PLOTR, CCCCR and VIEWR output identical to NJOY2016.80 on upstream or own decks. Code to code only: nothing here is a benchmark validation. |
| Human reviews and corrections | 0 functions carry a kovan human-review stamp. No entry in `docs/human-corrections-to-ai-work.md` names this crate. Struck-through corrections in this README track the `NotPorted` list shrinking and the upstream sync from 2016.79 to 2016.80; the root `CLAUDE.md` records the U-238 `LSSF=1` lesson and the `thnmax` correction history for this crate. |

**Status in one sentence:** most NJOY2016 modules are ported and compared code
to code with NJOY2016, many word for word; none has had human review, and no
library made here is validated against a benchmark on its own.

## `no_std` + `alloc` (gh:#1592)

The default `std` feature can be turned off: the library is then `no_std` +
`alloc` and builds for bare metal
(`cargo check --release -p njoy-outram-park-fork --no-default-features --target x86_64-unknown-none`,
gated by `scripts/check-nostd.sh`). What it keeps: the ENDF parser and every
processing module on in-memory tapes (`Tape::from_bytes` in, `Tape::to_text`
out), the deck driver with memory-only units, the embedded WMP and MGXS
libraries, ACE reading from bytes, and (since 2026-11-18, gh:#1648) the
OpenMC depletion chain from XML text (`hdf5::depletion_chain_xml::DepletionChainXml::parse`,
`hdf5::depletion_chain_ops`, `hdf5::depletion_chain_from_endf`,
`isomeric_branching::apply_to_chain`). What `std` adds: files and the deck work
directory, the download/cache layer (`acquire::EndfCache`), HDF5 files
(and reading the chain from a file, `DepletionChainXml::read_file`), `rayon`
threads (without them RECONR and BROADR run the same work serially, as on
wasm), the GPU path, clocks (HEATR's listing times read 0.0 s, `dater` reads
`01/01/70` unless the deck fixes a date) and the two binaries. With `std` on
(the default) nothing changes.

One semantic difference, by design: upstream's Fortran `save` state (RECONR's
`errmax`/`errint` override and scratch mode, GROUPR's weight-function state,
ACER's binary-units flag) is per-thread with `std` and **one global behind a
spin lock without it**, so a bare-metal build is single-context.

## `njoy-tui` — terminal nuclear-data browser (deprecated)

> **DEPRECATED 2026-12-18 (gh:#2083, maintainer: "i think NJOY can deprecate
> TUI, cos ... it was to run on phone. Now web apps can do that").** The
> phone use it was built for is served by `dhoby-ghaut`'s `nuclear_data_web`
> demo. It still builds and its tests still run; nothing new goes into it,
> and it may be removed later. `endf_library::fuzzy_score` stays: the
> browser's ACE picker uses it.

This crate ships a **mobile-first, touchscreen** terminal UI — a JANIS-like
browser over the embedded WMP/MGXS data: fuzzy nuclide finder, log-log
cross-section plot, and a °C/K Doppler-temperature stepper. It is a `[[bin]]`
**inside this crate** (not a separate crate); ~~`ratatui` is an unconditional
dependency~~ **CORRECTED 2026-11-16 (gh:#1592):** `ratatui` comes with the default `std` feature, so
it builds with a plain `cargo build` — no feature flags.

```bash
# run from a checkout
cargo run -p njoy-outram-park-fork --bin njoy-tui --release
# install the standalone binary (also works on Termux/Android)
cargo install --path crates/njoy-outram-park-fork
```

Full design notes, the mobile-first/touch interaction model, and Termux usage
live in [`docs/njoy-tui.md`](docs/njoy-tui.md).

## GPU compute — precision / performance tradeoff (opt-in)

njoy ships an **optional GPU compute path** (~~Cargo feature `gpu`~~ **CORRECTED
2026-11-27**: there is no `gpu` feature; `wgpu` comes with the default `std`
feature, checked in `Cargo.toml` `[features]`; **desktop only**
— `wgpu` is a target-gated dependency, so Android stays lean and CPU-only). It
accelerates the *compute-bound* windowed-multipole (WMP) cross-section
evaluation — the complex Faddeeva pole-sum — on the GPU.

**The tradeoff, stated plainly (accepted design choice):**

- **GPU = `f32` (single precision), fast.** On large energy grids the
  compute-bound Faddeeva kernel is dramatically faster than the CPU (measured on
  an NVIDIA RTX 3050: ~3× at 1e4 energies, ~23× at 1e5, ~60× at 1e6; below ~1e4
  the CPU wins because kernel-launch overhead dominates).
- **CPU = `f64` (double precision), trusted.** The CPU path is the
  **deterministic reference**. The GPU `f32` result introduces accuracy loss that
  grows on dense grids near sharp resonances — max relative error ≈ 3e-3 at 2000
  energies, rising to ≈ 2e-2 at 1e6. So **GPU is acceleration only**; the trusted
  / V&V / publication path stays on the CPU.
- **Graceful fallback.** The GPU path falls back to CPU with a debug message when
  no GPU adapter is present; on Android there is no GPU code compiled at all.

Choose GPU when you want throughput on large energy grids and can accept `f32`
precision; keep CPU for the reference/validated result. (Beads `op-0m5`,
`op-0nh`.)

> **Status — most of the pipeline is ported (translation-level; V&V is the trust
> gate, see banner above).** RECONR reconstructs all five ENDF-6 resolved-resonance
> formalisms: no resonances (LRU=0, e.g. H-2), SLBW/MLBW (LRF=1/2, e.g. Ar-37),
> Reich-Moore (LRF=3, e.g. U-235, incl. the fissile two-channel / 3×3 complex
> R-matrix path), Adler-Adler (LRF=4), and R-Matrix-Limited (LRF=7) — the last
> dispatched to the full `samm` port (`reconr/mf2.rs` routes LRF=7 → `samm`).
> BROADR performs **full SIGMA1 free-gas Doppler broadening**. The unresolved
> region is covered by **UNRESR** (infinite-dilution average σ) and **PURR** (URR
> probability tables, incl. the `unrest` Monte Carlo core). Ported downstream of
> RECONR/BROADR: **HEATR** (KERMA H1–H5 + damage-energy H7 two-body channels; the
> full photon energy-balance H6 is deferred), **GASPR** (gas production MT=203–207),
> **THERMR** (MF=7 S(α,β): coherent/incoherent elastic + inelastic), **SAMM** (all
> six phases of the R-matrix-limited formalism, for the RECONR-reachable scope),
> and **ACER** in full (4a cross-section core, 4c elastic angular, 4d energy
> distributions, 4e heating column, 4f thermal S(α,β) tables, 4g Windowed
> Multipole import). The **WMP** evaluator (`src/wmp/`, independent MIT CRPG
> work — not NJOY) is a ~1276-line port with a 125-nuclide CORE library baked in.
> **Since 2026-11-14 (gh:#1390) the crate also generates WMP data from an ENDF
> tape:** `wmp::generate::from_endf` translates OpenMC's
> `WindowedMultipole.from_endf` (vector fitting, windowing, curve fit; OpenMC
> `8f79d9d`, MIT) on this crate's own RECONR/GASPR/ACER. Checked against
> OpenMC's generator on Mg-26: `verification_and_validation/wmp_generate/`.
> The Phase-5 multigroup/covariance set is also ported: **GROUPR** (~9.4k lines),
> **GAMINR**, **ERRORR**, **COVR**, and **LEAPR**; plus the Phase-6 formatters
> **DTFR**, **RESXSR**, and **MIXR**. The `NuclearDataLibrary` OOP API supports the
> `from_file → reconstruct → broaden` pipeline with uom-typed cross-section
> queries and a `ContinuousEnergyData` export. The remaining `NjoyError::NotPorted`
> stubs are only **~~CCCCR,~~ ~~MATXSR,~~ ~~POWR,~~ ~~PLOTR~~, ~~VIEWR~~, ~~and WIMSR~~** (output formats
> OUTRAM PARK does not target). **CORRECTED 2026-11-14 (gh:#1373):** POWR `lib = 1` (fast) and `lib = 2` (thermal) are translated (`src/powr/`) and run from a deck; their libraries are NJOY2016.80's line for line on seven decks of our own (`tests/deck_driver_powr_vs_njoy2016.rs`). `lib = 3` (EPRI-CPM) is not translated and is refused by name. **CORRECTED 2026-11-13 (gh:#1369):** MATXSR is translated (`src/matxsr/`); the MATXS files of upstream decks 03 and 30 are NJOY2016.80's line for line (`tests/deck_driver_photon_vs_njoy2016.rs`). **CORRECTED 2026-11-13 (gh:#1369):** PLOTR is translated (`src/plotr/`) and runs from a deck; upstream decks 06 and 12 are identical to NJOY2016.80 line for line (`tests/deck_driver_plotr_vs_njoy2016.rs`). Only its card-less `plotr::run()` still returns `NotPorted`. **CORRECTED 2026-11-13 (gh:#1369):** CCCCR is ported (`src/ccccr/`; ISOTXS, BRKOXS and DLAYXS byte-identical to NJOY2016.80 on upstream decks 02 and 76). **CORRECTED 2026-11-10 (gh:#1365):** WIMSR *is*
> ported: `wimsr::run_gendf` (2,053 lines under `src/wimsr/`), checked by
> `tests/wimsr_u238_njoy_golden.rs`. Only the argument-less `wimsr::run()` deck
> entry point still returns `NotPorted`. **CORRECTED 2026-11-12 (gh:#1369):** VIEWR
> and `graph.f90` are ported (`src/viewr/`; PostScript identical to NJOY2016.80,
> see its V&V README). All ported modules are translation-level until a
> V&V case demonstrates otherwise — see the banner and
> [`docs/porting-plan.md`](docs/porting-plan.md).

## Patch notes

### 2026-06-29 — Reich-Moore (LRF=3) + SIGMA1 Doppler broadening

- **RECONR Phase 2c — Reich-Moore (LRF=3).** Ported `csrmat`/`frobns`/`thrinv`
  from `reconr.f90`: per-l 3×3 complex R-matrix inversion for fissile nuclides
  (two fission channels GFA/GFB) plus a scalar fast path for non-fissile cases.
  U-235 reconstructs to its accepted 2200 m/s thermal cross sections from raw
  resonance parameters: σ_fission ≈ 586 b, σ_capture ≈ 99 b, σ_elastic ≈ 14 b,
  σ_total ≈ 700 b. Validated by `tests/reconr_u235.rs` (11 tests).
- **BROADR — SIGMA1 free-gas Doppler broadening.** Pure-Rust SIGMA1 with both
  kernel terms (the dominant `exp(-(x-y)²)` pass and the `exp(-(x+y)²)`
  near-thermal correction), analytic panel integrals via the f/h functions, and
  a pure-Rust `erfc` (no C ABI). Verified against a brute-force numerical
  integration of the kernel and confirmed to preserve a 1/v cross section
  exactly — the true physical invariant.
- **Bug fix — resonance/background merge.** The previous point-merge
  interpolated a half-built, unsorted grid while appending to it, causing
  runaway accumulation (U-235 fission read ~1.79 M b instead of ~586 b). The
  merge now snapshots the background once and rebuilds each reaction as
  `background(E) + resonance(E)`. Also fixed a `doppler_broaden` panic when
  reactions carried different-length grids.

## License and provenance — please read

This crate is a **derivative work** (a translation) of NJOY2016 v~~2016.79~~ **2016.80** (synced 2026-11-10, gh:#1368)
([`njoy/NJOY2016`](https://github.com/njoy/NJOY2016), commit
~~`ac5adf5f33d893e42f2eed7fb286b0d51c7580da`~~ `ab27c6414a0f25b173f2b637e6dc7e428fdaff00` — see `upstream_source/README.md`
for the full provenance record).

- **Upstream license:** NJOY2016 is under a *modified BSD 3-Clause* license (the
  LANL/DOE variant), preserved verbatim in [`LICENSE.njoy`](LICENSE.njoy). Its
  terms continue to apply to everything derived from NJOY2016.
- **This crate's license:** ~~`GPL-3.0-only`~~ **`AGPL-3.0-only`** (relicensed 2026-10-20, gh:#973), matching the rest of the OUTRAM PARK
  workspace. The modified BSD 3-Clause license is permissive (GPL- and AGPL-compatible), so the combined
  work may be distributed under the AGPL.
- **Not the LANL version.** This is **not** endorsed by or affiliated with Los
  Alamos National Laboratory, LANL, Los Alamos National Security LLC, or the U.S.
  Government. Do **not** report issues with this port to the NJOY developers.
- **Documentation source (theory).** The per-module `README.md` files under
  ~~`src/modules/*/`~~ `src/<module>/` (**CORRECTED 2026-11-27**: there is no
  `src/modules/` folder; the 24 READMEs are `src/reconr/README.md` and so on,
  checked with `find src -name README.md`) summarise their theory from the **NJOY2016 users manual**,
  taken from the published repository
  [`njoy/NJOY2016-manual`](https://github.com/njoy/NJOY2016-manual) (commit
  `9a2951f`, 2022-03-02), which corresponds to LANL document **LA-UR-17-20093**.
  The manual is © 2016 Los Alamos National Security, LLC, under the same modified
  BSD 3-Clause (LANL/DOE) terms as the code. Full credit to the NJOY authors
  (R. E. MacFarlane, A. C. Kahler, D. W. Muir, et al.); this port paraphrases the
  manual for documentation and claims no authorship of the underlying methods.

The full provenance, modification statement, and no-endorsement notice are in
[`NOTICE`](NOTICE). Redistributions must keep both `LICENSE.njoy` and `NOTICE`.

## The pipeline

```
MODER → RECONR → BROADR → [HEATR] → [GASPR] → [PURR] → [THERMR] → ACER → ACE file → OpenMC
```

Modules in `[brackets]` are optional depending on what physics the ACE library
needs (heating/damage, gas production, unresolved-resonance probability tables,
thermal scattering).

## Verifying against upstream

The reference Fortran NJOY2016 lives at `upstream_source/NJOY2016` and is used as a
golden oracle: run a module in upstream NJOY on a reference ENDF evaluation,
then assert the Rust port reproduces the same tape/ACE output within tolerance.
See the porting plan for the test strategy.

[NJOY2016]: https://github.com/njoy/NJOY2016
[`outram-mc-libs`]: https://github.com/theodoreOnzGit/outram-park-backend

## Copyright

Copyright (C) 2026 Ong Kay Chen Theodore, Professor Per F. Peterson,
University of California, Berkeley Thermal Hydraulics Lab,
Singapore Nuclear Research and Safety Institute (SNRSI),
National University of Singapore (NUS), Repository Contributors.
