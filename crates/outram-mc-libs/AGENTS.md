# AGENTS.md — outram-mc-libs


Pure-Rust port of the OpenMC Monte Carlo neutron transport kernels.

The reference C++ source lives at:
`/home/teddy0/Documents/research/openmc/`

## `no_std` + `alloc`, with a default `std` feature (gh:#1605, 2026-11-16)

Without its default `std` feature this crate is `no_std` + `alloc`, checked on
a bare-metal target by `scripts/check-nostd.sh`. The README lists what `std`
carries. Keep it that way:

- New code uses `core::` / `alloc::` paths and the `crate::nostd_prelude::*`
  glob in `no_std` builds (copy the line from any module).
- `HashMap` / `HashSet` from `crate::hash` (`hashbrown` without `std`);
  `RwLock` / `PoisonError` from `crate::sync`; `env::var` from `crate::env`;
  `available_parallelism` from `crate::thread`. Each is the `std` item itself
  in a `std` build.
- A `rayon` import or anything else the wasm build already swaps out takes
  `#[cfg(all(feature = "std", not(target_arch = "wasm32")))]`, with the
  `wasm_par` / serial branch on `any(target_arch = "wasm32", not(feature =
  "std"))`; GPU code likewise reuses the Android branches.
- Printing is a `#[cfg(feature = "std")]` statement, not a gated function;
  files, HDF5 and LEAPR are `#[cfg(feature = "std")]` items. The depletion
  chain from parsed XML (`DepletionChain::from_chain_xml*`) and
  `depletion::spectrum_depletion` build without `std` (gh:#1648); only
  `from_chain_xml_file` and the live decay-library reads are `std`.
- Tests that read files or use threads are `#[cfg(feature = "std")]`; the
  rest also build with `--no-default-features`.


## Reactor geometry is DRAWN for a human to check before it is trusted (HARD RULE)

**Maintainer direction, 2026-09-25.** Binds this crate. The same rule is in the
`CLAUDE.md` of `outram-mc-libs`, `nee_soon`, every `outram-foam-*` crate and
every crate downstream of them; a crate that newly depends on one of those
takes the rule into its own `CLAUDE.md` (check with `cargo metadata`).

**Whenever you build or change a complex reactor geometry** — CSG cells and
surfaces, lattices, pebble beds, TRISO particles, reflector zones, control-rod
bands, a CFD/FEM mesh, anything a solver will transport or integrate through —
**draw it, as images a human can open (PNG, or JPG/SVG), and hand them over**
before any result computed on it is reported as more than tentative.

- **Draw what the solver sees, not what you meant.** Render from the ASSEMBLED
  geometry (cell / material lookup at each pixel, or the mesh itself), never
  from the named constants. A picture of the constants hides exactly the
  defects this rule exists to catch.
- **Minimum set:** an axial slice (R-Z / x-z) of the whole model; radial (x-y)
  slices at the heights that matter; and, for nested geometry, zoomed slices at
  every level down to the smallest (pebble, TRISO particle). Colour by
  material, with a legend and the key dimensions marked.
- **Commit the images with the change** (beside the V&V record or the
  manuscript package) and point the human at them by path in your summary.
  Regenerate them whenever the geometry changes.
- **Say what you checked in them, and what you could not** — an image nobody
  was told to look at checks nothing.

### SHOW the pictures to the maintainer, every time (HARD RULE, this crate)

**Maintainer direction, 2026-09-27:** *"whenever u make changes to geometry or
new geometry, show me visuals of what the geometry is like."* Binds
`outram-mc-libs` only (geometry built with this crate's CSG, lattices, TRISO
and pebble-bed types, including models assembled in other crates such as
`nee_soon::htr10_rmc`).

- **Trigger:** any change to an existing geometry, or any new geometry. That
  covers surfaces, cells, universes, lattices, fills, pebble or TRISO
  arrangements, reflector zones, and channels. A refactor that should not
  change the geometry counts too: show the before and after so the "no
  change" is visible.
- **Committing the images is not showing them.** Hand them over in the
  conversation itself: send the PNGs to the maintainer (e.g. `SendUserFile`
  with `display: "render"`), or publish a page that shows them. Do this
  **before** reporting any result computed on the geometry, and before calling
  the change done.
- **Draw with the ported plotter** (`geometry::plot`: `ModelPlot` for the
  OpenMC-`Model.plot` look, or `render_material_slice`) from the assembled
  geometry. Colour by material, with a legend and cm axes. For nested
  geometry, go down to the smallest level.
- **One line per image** saying what it shows and what you checked in it. Say
  what you could not check.
- **Not a substitute for tests.** The pictures are for a human to catch what no
  diagnostic reports. Keep the tests.

**Why.** On 2026-09-24/25 the HTR-10 model carried, at once: a bottom reflector
mirrored from the top and up to 107 cm short; a core cavity that grew with the
bed; pebbles interpenetrating by 1.1 cm with 4.8 % of core carbon clipped away
(gh:#309, #310); and a TRISO lattice holding 8240 particles while reporting
8340 (gh:#316, +353 pcm). Every run completed with green diagnostics. Each was
found by looking at the built geometry, not by the eigenvalue.

**Tools.** ~~`outram_mc_libs::geometry::plot` samples a slice of an assembled
CSG geometry; OpenMC-parity image output (PNG/JPG) is the preferred path once
it lands.~~ **UPDATED 2026-09-25 — it has landed (gh:#268):**
`outram_mc_libs::geometry::plot` is a port of OpenMC's plotter that writes PNG
directly — slices, wireframe and solid ray traces — verified pixel-for-pixel
against `openmc --plot`
(`crates/outram-mc-libs/verification_and_validation/geometry_plotting/`).
`render_material_slice` draws a material-coloured slice with a legend and cm
axes in one call; `crates/nee_soon/examples/htr10_geometry_images.rs` is the
worked example. For meshes, plot the mesh itself (cells, patches, zones).

## Testing is deterministic code-to-code against OpenMC (HARD RULE, this crate)

**Maintainer direction, 2026-12-25.**

- **Surface tracking must match PETIR-shimmed OpenMC bit for bit.** Every test
  of a surface-tracked algorithm compares with OpenMC (`upstream/openmc`, with
  PETIR answering its maths calls): source sites, fission bank, `k` and tallies
  as they apply.
- **Check for performance defects too**, not only for wrong numbers: time the
  same model in both codes, record the hardware, and trace an unexplained gap
  to the algorithm that causes it. A timing within 5-10 % of OpenMC needs no
  tracing into upstream (maintainer, 2026-12-25). A timing is noisy and
  depends on what else the machine is running: it is a check to record, never a
  pass/fail test. Time both codes on an otherwise idle machine, more than once.
- **No non-deterministic test, such as agreement within statistical noise,
  where the upstream source and a deterministic code-to-code comparison are
  available.**
- **Agreement within noise is a last resort**, for when no other option exists,
  for example delta tracking, which OpenMC does not do. Say in the test why no
  deterministic comparison is possible.

## Every timing carries its hardware (HARD RULE, this crate)

**Maintainer direction, 2026-09-27:** *"when doing timing runs, make sure to
record hardware specs. Otherwise timing numbers r useless."* This binds
`outram-mc-libs`, including models from other crates that run on its
transport (e.g. `nee_soon::htr10_rmc`) and the V&V records under this crate.

- **Trigger:** any wall-clock, throughput or speed-up number that gets
  recorded or quoted. That covers V&V docs, doc comments, issue comments,
  `CLAUDE.md` and summaries to the maintainer.
- **Record, next to the number:** CPU model, logical cores, the thread count
  the run actually used, RAM, OS, and GPU (or "CPU only"). Add whether the
  machine was shared or loaded when that is known.
  `perf_report::HardwareInfo::headline()` gives all of these except threads
  and load. CPU model and RAM are **detected on Linux only**. Elsewhere they
  read "unknown", and you write them in by hand.
- **Automatic for `RunDiagnostics`:** since 2026-09-27 every record, and the
  console summary, carries a `hardware` line. It is pinned by
  `run_diagnostics::tests::every_record_names_its_hardware`. Copy that line
  into the V&V doc with the timing. The record itself is gitignored.
- **Compare timings across machines only as ratios measured on the same
  machine.** For example, "3.2× faster" is only meaningful when both arms ran
  on one host. Never compare absolute seconds from two hosts.
- **Timings recorded before this rule mostly have no hardware.** Some were
  taken on a faster desktop and some in cloud containers. When you quote one,
  mark it `hardware not recorded`. Do not guess the host.

**Why.** Seconds are a property of the machine as much as of the code. HTR-10
runs in this crate were timed on both the maintainer's desktop and 4-core
cloud containers, and without the host a slowdown or a speed-up cannot be told
apart from a change of computer.

## Maturity: DECLARED MATURE (2026-09-05)

The API-usability rules in the root `CLAUDE.md` ("Human interface layer",
and the Haiku dogfooding hard rule) **are in force for this crate**. See the
maturity gate in that file for what this means and how the bar is revised.

- **2026-09-05 — mature.** Bar: k-eff within **500 pcm** of the ICSBEP Godiva
  bare-HEU-sphere benchmark (HEU-MET-FAST-001), reconstructed from an ENDF
  evaluation rather than a pre-built ACE library. Evidence class: **cross-code
  comparison** (this crate is a port of OpenMC's kernels), supported by unit
  tests and internal consistency.

  Measured at declaration: **k_eff = 0.99659 ± 0.00300, i.e. −341 pcm**, via
  `examples/endf_to_keff.rs` reading `n-092_U_235`/`n-092_U_238` from disk. **286 tests pass** (13 ignored).

  The bar is set at 500 pcm because that is what the crate demonstrably
  achieves today, not because 500 pcm is a good criticality tolerance — it is
  not. Expect this to tighten once the scatter matrix and unstructured-mesh
  tallies land.

- **2026-09-12 — evidence moved to `examples/godiva_keff_endf_local.rs`.
  The bar itself is unchanged at 500 pcm.** Maintainer decision.

  **Why.** Writing a V&V gate around the declaration exposed that
  `endf_to_keff.rs` *cannot test the bar it was cited for*. It runs
  3000 histories × 70 active generations, giving **σ ≈ 330 pcm**, so a 500 pcm
  bar is 1.5 σ wide. Gating that at 4 σ needs σ ≤ 125 pcm — roughly seven times
  the histories. On a re-run (2026-09-12) it gave **k_eff = 0.99327 ± 0.00329,
  i.e. −673 pcm**, *outside* the 500 pcm bar. Against the −341 pcm recorded at
  declaration that is 0.75 σ of combined statistics, so it is **not** a
  regression — but neither run can establish compliance either way. The
  evidence was too noisy for the claim resting on it.

  It is also a **two-nuclide** model (U-235 + U-238). Godiva's ICSBEP
  specification carries three; U-234 at 4.9184e-4 /b·cm is absent.

  **New evidence: `k_eff = 1.00057 ± 0.00173, i.e. +57 ± 173 pcm** — 0.33 σ from
  a benchmark that is an *experiment*, not another code. Via
  `examples/godiva_keff_endf_local.rs` on ENDF/B-VIII.0 from
  `reference-data/endf/`, all **three** ICSBEP nuclides, 5000 histories ×
  [40 inactive + 120 active]. At σ = 173 pcm the 500 pcm bar is 2.9 σ wide, so
  this run can actually resolve it. Suites: outram-mc-libs **350 passed / 0
  failed** (12 binaries), njoy-outram-park-fork **773 passed / 0 failed**
  (49 binaries).

  `endf_to_keff.rs` keeps a gate, but one sized to what its statistics can
  resolve, and its doc comment now says plainly that it is a tutorial and no
  longer the maturity evidence.

  **The bar was deliberately NOT tightened in this change**, though +57 ±
  173 pcm would support something nearer 200–300 pcm. Moving the evidence and
  moving the bar are separate maintainer decisions, and only the first was made.

- **2026-09-13 — the +57 ± 173 pcm evidence above is superseded. The bar itself
  is still unchanged at 500 pcm, and still holds.**

  **Why.** `+57 ± 173 pcm` was a **single seed's draw**, not the code's answer.
  A paired 96-seed study at that example's own settings (5000 histories ×
  [40 inactive + 120 active], all three ICSBEP nuclides, ENDF/B-VIII.0 from
  `reference-data/endf/`, single-threaded CPU; 57.6 M active histories per arm)
  measured the then-current code's true mean at **+228 ± 18 pcm**, seed-to-seed
  **sd 178 pcm**. That puts the recorded +57 at **−0.97 sigma**. Two single runs
  of that program differ by ~√2 × 180 ≈ 250 pcm from re-randomisation alone.

  **Current evidence: `+314 pcm, sem ±21, sd 205 pcm` over 96 seeds** — the same
  study run on HEAD, i.e. after the MT=91 continuum Q-value cap (gh:#192). The
  cap itself is worth **+85 ± 26 pcm (3.2 sigma)**: a physically correct fix
  that moves this case *further* from a measured criticality experiment. It is
  the honest statement of the tension, and it is stated rather than smoothed.

  **Against the 500 pcm bar:** +314 ± 21 pcm is **8.9 sigma inside** it on the
  pooled number, so the declaration stands with more margin than a single run
  suggests. It is outside the ICSBEP ±100 pcm band, and was before the cap too.
  The likeliest home for the remaining +314 pcm is the *shape* of the MT=91
  continuum law — a Weisskopf evaporation stand-in covering 10–25 % of Godiva's
  collisions — not its bound.

  `examples/godiva_keff_endf_local.rs` now records `RECORDED_PCM = 314.0` with
  the full method in its doc comment. **The bar was again deliberately NOT
  moved**; the remaining single-seed baselines elsewhere in the repo (Jemima,
  `godiva_keff_endf`, `endf_to_keff`) have not been re-measured, and the
  citation sweep plus the `assert_reproduces_keff` gate-sizing defect (it uses
  4 sigma of *one* run where independent arms need √2 sigma) are tracked in
  gh:#196 / `bn:op-awwi`.

- **2026-09-13 (same day, later) — evidence updated again to `+214 ± 20 pcm`.
  The bar is still 500 pcm and still not moved.**

  **What changed.** MT=91 (continuum inelastic) and MT=16 ((n,2n)) had been
  modelled with a **Weisskopf evaporation stand-in**, because RECONR gives MF=3
  magnitudes but no secondary-energy law. The evaluation's own
  `f₀(E→E')` — ENDF **MF=6 LAW=1** — is now read and sampled instead
  (`ContinuumEmission` in `njoy-outram-park-fork`), and the second (n,2n)
  neutron is an independent draw from it rather than a copy of the primary.
  (**CHANGED 2026-12-20, gh:#2150:** the copy is the default again, as OpenMC
  does it; ~~the independent draw is opt-in, `OUTRAM_MC_INDEPENDENT_NXN=1`~~
  deleted 2026-12-22.)

  **Worth, measured rather than asserted:** a paired 64-seed ensemble with the
  law switched off in one arm (`examples/godiva_mf6_continuum_ensemble.rs`,
  same settings as above) gives

  | arm | n | mean | sd | sem |
  |---|---|---|---|---|
  | MF=6 evaluated law | 64 | **+214 pcm** | 160 | ±20 |
  | Weisskopf stand-in | 64 | **+319 pcm** | 204 | ±25 |
  | **difference** | | **−105 pcm** | | **±32 (3.3 sigma)** |

  The stand-in arm's `+319 ± 25` reproduces the independently measured
  `+314 ± 21` above to 0.15 sigma, which is a check on the harness rather than a
  restatement of it.

  **Two corrections worth keeping on the record.** First, the predicted *sign*
  was wrong: the evaluated law is softer where MT=91 opens (`⟨E'/E⟩` 0.2095 vs
  0.2787 at 2 MeV on U-238), and the stated expectation was that this would cut
  leakage and push *k* up. It went down. In a bare fast metal sphere the
  spectrum-hardness terms — `ν̄(E)` and U-238 threshold fission — evidently
  outweigh the leakage term; that decomposition is a hypothesis, not a measured
  result. Second, the two physics fixes of this day pull opposite ways and both
  are correct: gh:#192's two-body cap moved Godiva **+85 pcm away** from the
  experiment, reading MF=6 moved it **−105 pcm back toward** it. Neither was
  chosen for its direction.

  **Against the 500 pcm bar:** +214 ± 20 pcm is **14 sigma inside** it. Still
  outside the ICSBEP ±100 pcm band, as it has been throughout.
  `examples/godiva_keff_endf_local.rs` records `RECORDED_PCM = 214.0`.


- **2026-09-15 — `+214` superseded by `+16 ± 11 pcm`. The bar stays at 500 pcm;
  moving it is a maintainer decision and has not been made.**

  **What changed.** Every inelastic collision drew `mu_cm = 2*prn − 1` —
  isotropic in the centre of mass — while elastic correctly used the
  evaluation's ENDF MF=4 tabulated cosine. The discrete levels are not
  isotropic (U-238 MT=51 has CM `⟨μ⟩` from `+0.033` at 1 MeV to `+0.510` at
  14 MeV; 39 of 40 levels carry anisotropic data on each of U-235 and U-238).
  Sampling them isotropically understates `⟨μ⟩`, inflates
  `Σ_tr = Σ_t(1 − ⟨μ⟩)`, suppresses leakage and raises `k`. Godiva is 55.8 %
  leakage. Wiring in MF=4/MT=51…90 is bead `op-tm9f`.

  **Current evidence: `+16 pcm, sem ±11, sd 173` over 256 seeds**, via the new
  `examples/godiva_keff_ensemble.rs` at the same settings as before (5000
  histories × [40 inactive + 120 active], all three ICSBEP nuclides,
  ENDF/B-VIII.0 from `reference-data/endf/`). That is a **−198 pcm** move from
  `+214`, against **−168 / −181 / −219 pcm predicted three independent ways
  before the work** — from the elastic ablation scaled by the `⟨μ⟩` budget,
  from the `k_eff`/`k_inf` leakage split, and from one-group diffusion on the
  measured `P_NL`. A prediction of sign and magnitude made in advance and then
  met is the reason to believe this, more than the size of what is left.

  **Against the 500 pcm bar:** `+16 ± 11 pcm` is 44 sigma inside it. **For the
  first time this case is also inside the ICSBEP ±100 pcm band**, which it had
  been outside of throughout its history.

  **Re-measured 2026-09-16 at 16 seeds: `+46 ± 44 pcm`**, 0.7 sigma from the
  256-seed `+16 ± 11` and 1.0 sigma from the benchmark. Both gates in
  `examples/godiva_keff_ensemble.rs` pass. Quote the 256-seed number; this one
  exists to show the result reproduces at a seed count someone will actually
  run.

  **The diagnosis was checked, not only the answer.** Four confirmations, the
  first two specified on `op-tm9f` before the work and the last two added when
  "is the physics right" was asked directly:

  - **`k_inf` must not move.** It uses a reflective boundary, so it has no
    leakage; a leakage fix has to leave it alone. Measured `2.26558 → 2.26587`,
    i.e. **`+13 ± 71 pcm`, 0.2 sigma** — consistent with zero while `k_eff`
    moved `−198 pcm`. Had `k_inf` moved materially, the `k_eff` agreement would
    be two errors cancelling rather than one removed.
  - **Direct ablation.** `examples/godiva_inelastic_anisotropy_ablation.rs`,
    32 seeds per arm: ANISO `+45 ± 32`, ISO `+269 ± 30`, difference
    **`−224 ± 44 pcm` (5.1 sigma)**. The ISO arm reproduces the old `+214 ± 20`
    to 1.5 sigma, which checks the harness.
  - **Per-level `⟨μ_cm⟩` against OpenMC's ACE**
    (`tests/inelastic_mubar_vs_openmc.rs`): worst **3.1e-3** over 32 points,
    differences random in sign. Both codes independently agree that U-235's
    MT=51/52/54/55 are near-isotropic while its MT=53/56 and all of U-238's low
    levels are not — the structural fact a naive parse would flatten.
  - **Aggregate `⟨μ⟩` and `Σ_tr`** (`tests/ablation_suite.rs`): `⟨μ_elastic⟩`
    0.2631 vs 0.2645, `⟨μ_inelastic⟩` 0.0236 vs 0.0245, and the **MT=91
    continuum share 0.3135 vs 0.3140** — the last being the one that makes the
    `⟨μ⟩` comparison meaningful at all, since the continuum scores `μ = 0` on
    both sides and dilutes the mean directly.

  **A correction to this study's own reference values, found by that check.**
  `transport_decomposition.py` read OpenMC's angular tables at the bracketing
  index rather than interpolating, which biased `⟨μ_el⟩` to 0.2740 (true 0.2645)
  and `⟨μ_inel⟩` to 0.0254 (true 0.0245), and `Σ_tr` to 0.37141 (true 0.37457).
  This is the **fourth** appearance of the nearest-point trap in this study and
  the first in our own script. The one-group diffusion price moves +219 → +209
  pcm against −198 measured, so the conclusion is robust — but a reference is
  not right merely for being external.

  **Four qualifications, none of which the number above should be read past.**

  1. **±11 pcm is our sampling uncertainty, not the comparison's.** ICSBEP
     quotes `1.0000 ± 0.0010`. Nothing on our side sees past a ±100 pcm band on
     the reference, so `+16` is agreement but is **not meaningfully better than
     `+80`**. Do not quote this as "16 pcm accuracy".
  2. **The physics underneath is not cleared.** The `~69 pcm` spectral residual
     found by the OpenMC cross-code study lives in `k_inf`, has no leakage
     component, and is untouched by this — our flux spectrum is still 0.45 %
     harder than OpenMC's in mean `E` (3.5 sigma), with 1.31 % less flux below
     300 keV (5.2 sigma) — **re-measured after the fix and unchanged**: mean `E`
     still +0.45 %, mean `ln E` still +0.05 %, exactly as a leakage-only fix
     predicts. `k_inf` against OpenMC is `+82 ± 55 pcm` after this
     change against `+69 ± 23 pcm` before — the same number within statistics,
     i.e. untouched. Tracked as `op-os8x`. **Two offsetting errors land on the


     **Re-measured again 2026-09-16 on HEAD, and LOCALISED.** Both codes were
     rebuilt in-session (NJOY2016 `ac5adf5f` → ACE → HDF5 → OpenMC 0.15.3
     `27e38e89`) and run 8 seeds a side: mean `E` **+0.42 %** (4.6 sigma), mean
     `ln E` **+0.05 %** (8.9 sigma), flux below 300 keV **−1.22 %** (6.0
     sigma). So `op-os8x` survives `op-og56` intact, as that change's own
     spectral ablation predicted it would.

     The per-bin comparison now says **where**: we carry **+0.88 % too much
     flux at 1.9–3.0 MeV** (4.7 sigma, 13.8 % of the flux) and **1.4–1.9 % too
     little at 67–174 keV**. That is a deficit of down-scatter out of the MeV
     window, and the only channel that moves a 2 MeV neutron to ~100 keV in one
     collision is **inelastic** — elastic off U-238 loses at most 1.7 % per
     collision. It is *not* the angular law (both `op-tm9f` and `op-og56` are
     in) and *not* the cross sections (≤ 0.06 % flux-weighted). The leading
     suspect was the MT=91 continuum `f₀(E→E')` shape.

     **That suspect is now measured and REJECTED (2026-09-17).** The transfer
     comparison had run on **U-238 only**, while Godiva is **93.7 % U-235**;
     `tests/mt91_transfer_vs_openmc.rs` now runs both, and over 1.5–10 MeV both
     agree with OpenMC to **0.0000 %** in `⟨E'⟩`, median and `P(E' < 300 keV)`
     — 37 rows on U-238, 25 on U-235. Exactly equal, not merely consistent. It
     is the fifth time in this study that an exclusion proved only as wide as
     the window it was measured in, and the first where the missing axis was
     the **nuclide**; the two laws are genuinely unalike (at 2 MeV U-235 puts
     18.4 % below 300 keV against U-238's ~30 %), so the substitution was never
     safe.

     Also checked and worth having: **no U-235 or U-238 discrete level has
     `|Q|` in 1.75–2.95 MeV** (39 levels each, MT=51–89; MT=90 is absent from
     both evaluations), so no discrete level can move a 2.5 MeV neutron to
     ~100 keV in one collision. That is what made MT=91 the leading suspect,
     and is why rejecting it leaves the **mechanism genuinely open** rather
     than merely narrowed. The suspect list is now competing-channel branching
     on U-235, **U-234** (which has never appeared in any oracle), the discrete
     levels' `Q` and selection probabilities, and the MT=16/17/5 spectra above
     ~6 MeV. Full record:
     `verification_and_validation/openmc_godiva_cross_code/README.md`.
     right `k` too**; what rules that out *here* is the `k_inf` check above, not
     the size of the residual.
  3. **The continuum angular correlation is still dropped** (MF=6 LANG=1/2,
     `op-og56`), as is the `EnergyAngular` interpolation flag. This fixed the
     *discrete* levels only.

     **Partly resolved 2026-09-16 — `LANG = 1` (Legendre) is now read and
     sampled; `LANG = 2` (Kalbach-Mann) is not.** The MF=6 parser was
     discarding `f₁ … f_NA` at parse time and never reading `LANG`, so every
     MT=91 and MT=16 neutron left isotropically. It now carries the
     coefficients, linearises them through the same routine MF=4 uses, and
     samples the cosine correlated with the outgoing-energy row actually drawn.
     `ContinuumAngular` distinguishes *evaluated-isotropic* from *unported*
     from *ablated*, which the old `0.0` could not.

     Measured on ENDF/B-VIII.0: 8652 of U-238's 8654 MT=91 rows carry
     `NA > 0`. But weighted by each row's own `f₀` the law is **exactly
     isotropic below 1.2 MeV** and only reaches `⟨μ_cm⟩ = +0.073` at 8.5 MeV
     and `+0.272` at 14 MeV — so unlike `op-tm9f`'s discrete levels this is a
     *high-energy* correction and the predicted worth on Godiva is small
     (recorded before measuring: down, well under 50 pcm).

     **Priced 2026-09-16 at `−38 ± 23 pcm`** (128 seeds per arm,
     `examples/godiva_continuum_anisotropy_ablation.rs`): ANISO `−26 ± 17`
     against ISO `+11 ± 15`. The prediction held on direction and magnitude,
     **but at 1.6 σ this is a bound, not a measurement** — consistent with zero,
     and excluding an `op-tm9f`-sized effect at 7 σ. Do not quote `−38` as the
     worth; quote it as *bounded below 70 pcm at 3 σ*. Resolving it to 3 σ needs
     ~400 seeds per arm. (An earlier 32-seed run gave `−41 ± 43`; its seeds are
     a **subset** of these, so it is superseded, not confirmatory.)

     **Re-measured 2026-09-26 at 400 seeds per arm** (commit `3f141992e`):
     ANISO `−1 ± 9`, ISO `−2 ± 10`, difference **`+2 ± 13 pcm` (0.1 σ)**,
     unpaired. That supersedes `−38 ± 23`: the worth is consistent with zero
     and **bounded below 40 pcm at 3 σ**; the predicted negative sign is not
     supported. Arm means are not comparable with 2026-09-16's -- URR/DBRC
     became default in between -- only the difference is.

     The ISO arm independently reproduces the pre-`op-og56` `+16 ± 11 pcm` to
     **0.3 σ**, which checks the instrument. `RECORDED_PCM = 16.0` predates
     `op-og56` and ~~this says the current mean is near `−22`~~ (**CORRECTED
     2026-09-26**: the 400-seed ANISO arm puts the current mean at `−1 ± 9`,
     0.1 σ from zero and 1.4 σ from 16); it is **not**
     changed on a 1.6 σ shift, and the drift gate built on it (~693 pcm for a
     single run) is nowhere near tripping.

     **A predicted sign that did not survive measurement.** This was recorded
     as hardening the spectrum (for a CM law `⟨E'_lab⟩` rises with `⟨μ_cm⟩`) and
     therefore moving `op-os8x` the wrong way. Measured 2026-09-16
     (`examples/godiva_continuum_spectrum_ablation.rs`, 8 seeds per arm): mean
     `E` **−0.076 % ± 0.109**, mean `ln E` **−0.008 % ± 0.008**, flux below
     300 keV **+0.157 % ± 0.226** — nothing resolved at 2 σ and every central
     value pointing the *other* way. The prediction is **not supported**, and
     the honest statement is a bound: below ~0.22 % in mean `E`, against
     `op-os8x`'s +0.45 %. **This law is not the explanation for `op-os8x` in
     either direction.** The discriminating follow-up is the same comparison
     under a reflective boundary, where only the per-collision term survives.

     **`LANG = 2` (Kalbach-Mann) landed the same day**, reusing
     `groupr::kinematics::bach` (already in the crate as an NJOY port) for the
     slope and inverting the Kalbach cumulative in closed form, one variate, so
     the ablation's RNG-stream invariant still holds. Verified against the
     density's own closed-form mean `⟨μ⟩ = r(coth a − 1/a)`. O-16's MT=91
     threshold is ~10 MeV, far above a fission spectrum, so this changes
     nothing for the reactor cases here — it closes the representation gap.

     Still dropped: the `EnergyAngular` interpolation flag, and `LANG = 11…15`
     (tabulated cosines), which no evaluation in `reference-data/endf/` uses on
     a neutron subsection.
  4. **One benchmark.** A bare fast HEU metal sphere, one geometry, one
     temperature. Says nothing about thermal systems or the crate's other cases.

  **`RECORDED_PCM` now lives in `examples/godiva_keff_ensemble.rs`** and is
  ~~`16.0`~~ `-6.0` since 2026-10-05 (see that date's entry below). That example is new and closes a real gap: the previous `+214` and
  `+314` rested on pooled studies run ad hoc that **nothing in the repository
  could reproduce**. Its gates are sized off what a run can resolve rather than
  off the accuracy achieved — a `|mean| ≤ 30 pcm` gate would fail a correct
  build about a third of the time at the default 32 seeds.

  ~~`examples/godiva_keff_endf_local.rs` still records `RECORDED_PCM = 214.0`
  and is **stale**; re-pointing it is follow-up work.~~ **CORRECTED 2026-09-18
  — this claim was itself stale.** Verified on that date: the file records
  `RECORDED_PCM = 16.0` and `RECORDED_SEM_PCM = 11.0` (`:267`, `:269`) and
  gates through `RecordedKeff::pooled` (`:192`), i.e. it was re-pointed at the
  256-seed pooled result at some point after this paragraph was written. The
  follow-up it describes is **done**. (Both constants were re-pointed again on
  2026-10-05, to `-6.0` / `5.0`; see below.)

  It remains a **single-seed tutorial** whose own docs say it cannot resolve
  the 500 pcm bar — that part was and is true, and is why it gates against the
  pooled number rather than its own draw.

- **2026-10-05 — `+16 ± 11` superseded by `−6 ± 5 pcm` over 1024 seeds
  (GitHub #546). The bar stays at 500 pcm; moving it is a maintainer
  decision and has not been made.**

  **Why re-measured.** `+16` predates the URR/DBRC defaults (2026-09-20) and
  the OpenMC-parity audit (#407), and the five-route study's route 4 had
  recorded `−52 ± 27` (32 seeds, 2026-09-30) on the same model.

  **Measured:** `examples/godiva_keff_ensemble.rs`, `OUTRAM_GODIVA_SEEDS=1024`,
  commit `6faff1ed8`, 5000 × [40 + 120], ENDF/B-VIII.0, single-threaded per
  seed: **mean −6 pcm, sd 165, sem ±5** (`k = 0.99994 ± 0.00005`);
  `χ²/dof 0.97`, no outlier seed. Intel Xeon @ 2.10 GHz, 2 of 4 shared
  logical cores (two seed workers), 15.7 GB RAM, Linux 6.18, CPU only; data
  114 s, transport 2995 s.

  **The route-4 `−52 ± 27` was a 32-seed low draw, checked:** the route
  driver at `8b17079bc` reproduces its 32 per-seed `k` to every printed digit
  (the code did not move), and seeds 33–288 give `−5 ± 12` (all 288:
  `−10 ± 11`). Against `+16 ± 11` the new value is `−22 ± 12` (1.8 σ), not
  decomposed. Against OpenMC (route 1, `+16 ± 21`): `−22 ± 22`, 1.0 σ.

  **Against the 500 pcm bar:** inside it with ~100 σ of margin. Inside the
  ICSBEP ±100 pcm band; the same caveat as before applies — `−6` is not "6 pcm
  accuracy" against a reference known to ±100.

  `godiva_keff_endf_local.rs` (and its CI smoke copy) gate against
  `RECORDED_PCM = -6.0`, `RECORDED_SEM_PCM = 5.0`; the ensemble's own
  `RECORDED_PCM` / `RECORDED_SD` are `-6.0` / `165.0`.

**Upstream license:** OpenMC is MIT-licensed. This Rust port is ~~GPL-3.0-only~~
**AGPL-3.0-only** (relicensed 2026-10-20, gh:#973) per the workspace default; the port constitutes new copyrightable expression.

## Standing goal: OpenMC-like API + notebooks-as-verification-tests (MANDATORY)

`outram-mc-libs` should **eventually function API-wise like OpenMC** (mirror its
Python / `capi` surface in idiomatic Rust), and **every notebook in
https://github.com/openmc-dev/openmc-notebooks becomes a verification test** for
the OUTRAM PARK Monte Carlo path. This is a durable direction, not a one-off.

- **This crate owns** the transport / geometry / tally / depletion /
  variance-reduction notebooks: `pincell`, `hexagonal-lattice`, `triso`,
  `candu`, `cad-based-geometry`, `unstructured-mesh-part-i/ii`,
  `tally-arithmetic`, `tally-power-normalization`, `expansion-filters`,
  `flux-spectrum`, `gamma-detector`, `post-processing`, `pandas-dataframes`,
  `mg-mode-part-i/ii/iii`, `depletion`, `shielded_room_weight_window`, `capi`.
- **njoy-outram-park-fork owns** the data notebooks (`nuclear-data`,
  `nuclear-data-resonance-covariance`, `search`, mgxs/mdgxs generation).
- Approach: a notebook→test→required-API **mapping doc**, then a
  `tests/openmc_notebooks/` harness — tractable notebooks as live tests, the
  rest `#[ignore]` with a documented "requires API X" reason + a per-notebook
  issue. `pincell`/Godiva k_eff (op-u6s.1) is the natural first live case.
- Notebooks are OpenMC-project open-source (MIT) — cite provenance
  (source notebook + commit) per RESPONSIBLE_USE.md; V&V docs state methodology
  **and** measured results. Tracked under beads epic **op-6tz**.

### Reference values + comparison outputs (MANDATORY)

- **For ALL outram-mc comparisons, reference values come from the openmc
  `.ipynb` files themselves** — the k-effective / tally results stored in the
  notebook cell outputs (fetch the raw notebook; cite the notebook + commit).
  Do not invent or approximate a reference; use the number the notebook printed,
  and match the notebook's geometry / material / data as closely as the
  available data allows so the comparison is apples-to-apples.
- **Write each comparison as a CSV** to
  `verification_and_validation/openmc_notebook_comparisons/` (one CSV per
  notebook; columns: date, notebook, case, our k ± σ, reference k ± σ, Δk (pcm),
  combined σ, σ-distance, data used on each side, stats note). That folder is
  **gitignored** — the CSVs are reproducible generated outputs, kept local, not
  committed. The interpretation/write-up still goes in the committed V&V docs +
  the relevant issue.

### Code-to-code verification: commit the OpenMC input scripts (MANDATORY)

**Whenever a V&V case runs OpenMC itself** to produce the reference — as
distinct from reading a notebook's stored cell output — **the exact Python
scripts that generated the OpenMC output must be captured in the V&V record**,
not merely cited. A cited-but-absent deck is a reference a reader cannot
reproduce or check.

- **Snapshot the scripts** used for that run into
  `verification_and_validation/<topic>/openmc_inputs/` (verbatim copies, as
  they were when the run was made — do not point at a mutable working tree).
  Carry the upstream `LICENSE`/notice with them; the maintainer's decks
  (`~/Documents/research/openmc_fuel_perf_project`, GitLab
  `theodore_ong/openmc_fuel_perf_project`) are BSD-3-Clause © 2024
  theodoreOnzGit — own work, GPL-3-compatible, so the copy is fine with the
  notice preserved.
- **Embed the driver script inline** in the `.md` (the top-level script that
  builds the model and calls `openmc.run()`) as a fenced ` ```python ` block,
  so the reader sees the geometry/materials/settings without opening another
  file. Larger factory/helper modules may stay as the committed snapshot and
  be linked by relative path.
- **State the provenance block** in the `.md`: the deck's source URL + commit
  hash, the OpenMC version and commit, the cross-section library + version, the
  chain file (if depletion), particle/batch/inactive counts, the Shannon-entropy
  convergence check, and the statistical uncertainty on every reported number.
- **`openmc_inputs/` is committed** (unlike the gitignored CSV outputs) — the
  scripts are small, and they are the reproducibility artefact for the
  reference side of the comparison.

The `.venv-openmc` + `openmcbin` setup for actually running these lives in the
workspace-root `CLAUDE.md` reference notes / session memory.

---

## Porting rule (mandatory) — mirror the canonical source, do not reinvent

**Every transport / physics / geometry behaviour in this crate must be ported
from the canonical OpenMC C++ source at `/home/teddy0/Documents/research/openmc/`
(`src/*.cpp`, `include/openmc/*.h`).** Before implementing anything, grep the
OpenMC source for the corresponding function and mirror its logic — do not
re-derive or reinvent physics that already exists upstream. Cite the reference
`file:line` in the Rust doc comment so a reader can diff against the original.

**Only when a behaviour is genuinely absent upstream** (e.g. the pebble-bed
`delta_tracking` / `stochastic_media` specialization) do you scaffold new parts
and build them out — and mark them clearly as new work, not a port.

Rationale: the crate's entire value is *fidelity* to OpenMC. Reinvented logic
silently drifts from the reference. The C++ is the source of truth; this crate is
a translation of it.

---

## Scope

**Reactor models live in `nee_soon`, not here (maintainer, 2026-11-24;
gh:#1737, moved 2026-11-25).** ~~`vv::msre_n1`~~ is now `nee_soon::msre_n1`
(with `examples/msre_n1_first_criticality.rs`, `msre_n1_parameter_images.rs`
and `verification_and_validation/msre_n1_first_criticality/`), and
~~`examples/common/ebr2_fresh_driver_model.rs`~~ is
`nee_soon::ebr2_fresh_driver` (with `examples/ebr2_fresh_driver_kinf.rs`,
`tests/model_ebr2_fresh_driver.rs` and
`verification_and_validation/ebr2_fresh_driver/`). Neither is re-exported
here: `nee_soon` depends on this crate, so a re-export would be a cycle.
What stays: the ICSBEP and tutorial models that pin this crate's transport
(`vv::{godiva, jemima, hst009, lct008, ugraphite}`, `examples/common/`).

**CHANGED 2026-12-18 (maintainer: "The same Seker bed library should exist
as a library under htr10 ... in outram-mc-libs, reused in all simulations.
then we can consolidate code across dhoby ghaut, or the web demos"):** the
Şeker & Çolak bed is a library module here,
`pebble_beds::htr10::seker` (the bed in the core) and `seker::layer` (one
layer, materials, TRISO particle), moved from `examples/common/
seker_{bed,layer}_model.rs` unchanged but for paths. It is the one copy for
new HTR-10 work; `nee_soon::htr10_rmc`'s own Şeker bed and the web demos are
to move onto it (the consolidation the maintainer asked for next). The
other reactor models stay in `nee_soon` as above.

**CHANGED 2026-12-26 (gh:#2234, maintainer: "Rewrite the bed"):** the library's
bed is now written with `outrammc` (`seker::bed`, `seker::BedMaterials`), and
`seker::layer` holds only the case data and material recipes. The assembly
builder's construction (`seker::build`, the builder `layer`) moved back to
`examples/common/seker_{bed,layer}_model.rs`, for tutorials 7 and 8 and the
builder's tests. `tests/seker_bed_outrammc_vs_assembly.rs` holds the two bit
for bit: change them together.

### In scope
| Module | C++ source | What it does |
|---|---|---|
| RNG | `src/random_lcg.cpp` | LCG with O(log n) jump-ahead for particle splitting. **Moved 2026-10-02 to `petir::rng::lcg`** (Rust) and `petir::wgsl::LCG` (WGSL), re-exported here as `rng::lcg`; see "The RNG lives in PETIR" below |
| Distributions | `src/random_dist.cpp` | Maxwell, Watt, tabulated samplers |
| Geometry (all six rows below) | — | **MOVED 2026-10-02 to `outram_blender::csg` (GitHub #486)** with the pure navigation kernel; re-exported here under the same `geometry::*` paths. Transport-state work stays here: see "Geometry lives in outram-blender" below |
| Geometry / position | `include/openmc/position.h` | 3-D position and direction vectors (cm) |
| Geometry / surfaces | `src/surface.cpp` | Quadric CSG surfaces + distance/sense |
| Geometry / cells | `src/cell.cpp` | Boolean RPN region evaluation |
| Geometry / universes | `src/universe.cpp` | Universe nesting hierarchy |
| Geometry / lattices | `src/lattice.cpp` | Rect + hex lattice indexing |
| Geometry / geometry | `src/geometry.cpp` | `locate_particle`, `distance_to_boundary` |
| Particle state | `src/particle.cpp` | Phase-space state (r, u, E, wgt, seed, …) |
| Particle bank | `src/bank.cpp` | Fission site banking for k-eigenvalue |
| Material | `src/material.cpp` | Nuclide mixture, macroscopic XS |
| Nuclide XS | `src/nuclide.cpp` | Point-energy grid + log-log interpolation; the logarithmic union-grid index (`init_grid`, `calculate_xs`'s search) in `material::log_grid` since 2026-11-24 (gh:#1295) |
| Reactions | `src/reaction.cpp` | MT table, Q-value, secondary sampling |
| S(α,β) thermal | `src/thermal.cpp` | Thermal scattering law tables |
| Source sampling | `src/source.cpp` | External source: spatial/energy/angle |
| Tallies | `src/tallies/tally.cpp` | Filter composition + accumulator |
| Tally filters | `src/tallies/filter_*.cpp` | Cell, energy, material, universe, mesh |
| Scoring | `src/tallies/tally_scoring.cpp` | Flux, reaction rate, current accumulation |
| Transport loop | `src/physics.cpp` | `collision()`, `transport_history_based()` |
| Scattering | `src/physics_common.cpp` | Elastic, inelastic, CM-frame kinematics |
| Fission | `src/physics.cpp` | ν sampling, fission bank creation |
| Multigroup | `src/physics_mg.cpp`, `src/mgxs.cpp` | Group-averaged cross-section transport — ~~stub — pending~~ **CORRECTED 2026-09-22**: implemented in `src/physics/physics_mg.rs` (771 lines) as `Mgxs` / `MgxsLibrary` + `run_keff_mg`, exercised live by `tests/openmc_notebooks/mg_mode_part_i.rs`. ~~Still absent: anisotropic MG scattering (`src/scattdata.cpp`, `max_order`)~~ **CORRECTED 2026-09-22 (gh:#265)** — anisotropic MG scattering is ported: `src/physics/scattdata.rs` carries `LegendreKernel` (rejection sampling, upstream's 10 % bounding-box margin and its `f > 0` negativity truncation) and `TabularKernel` (`convert_legendre_to_tabular`, the clamp-and-renormalise path), and `Mgxs::with_legendre_scattering` wires them into `run_keff_mg`. Paired P0-vs-P3 worth on a bare 35 cm cube: **−4371 ± 44 pcm (99.6 σ)** at 128 seeds against **−4200 predicted before the run**, with the zero-leakage control at −1 ± 38 pcm (0.0 σ), and agreement with OpenMC's own MG mode within 1.3 σ on every arm (~~a 32-seed first pass gave −4308 ± 93~~ superseded by the 128-seed run, which it agrees with) — `verification_and_validation/mg_anisotropic_scattering/`. Still absent: MGXS *generation* from CE data (the `njoy-outram-park-fork` track). **(n,xn) scattering multiplicity since 2026-10-13 (gh:#682):** `Mgxs::with_scattering_multiplicity` takes upstream's per-transfer `multiplicity_matrix`. The kernel then weights each scatter by the **row** multiplicity `nu_row / s_row`, where upstream uses `wgt *= mult[g][g']` (`src/scattdata.cpp:367`). That is a deliberate divergence: upstream samples g' from the nu-scatter row, so its weighting is exact only for a row-uniform multiplicity. On a two-group set it would give 1.578 against the analytic 1.517; this port gives 1.516 ± 0.003 (`physics_mg::tests::multiplicity_weights_by_the_row_and_matches_analytic_kinf`). A non-fissile set may carry chi = 0 (gh:#848, as `src/xsdata.cpp:40-63`) |
| Depletion | `src/chain.cpp`, `openmc/deplete/` | **Implemented** — CRAM `exp(A·dt)` burnup, `DepletionChain`, transmutation matrix, one-group operator (`src/depletion/`: `chain.rs`, `cram.rs`, `matrix.rs`, `operator.rs`, `integrators.rs`); live one-group burnup test vs the `depletion` notebook. **The math moved to PETIR 2026-10-17 (gh:#950, maintainer: "All math moved to petir")**: `petir::depletion` holds the burnup matrix type, IPF CRAM and all eight OpenMC integrators; this crate keeps the chain, `build_matrix`, the operators (`OneGroupOperator` implements PETIR's `TransportOperator`) and transfer rates, and re-exports the moved items at their old paths. `tests/depletion_move_fingerprints.rs` pins the move bit-identical; CF4 deliberately changed (it had followed upstream's docstring, not its code: order 1.94 → 3.93). **OpenMC's `TransferRates` / `ExternalSourceRates` since 2026-11-17 (gh:#1622):** `depletion::external_rates` ports removal, feed (exact, by matrix augmentation), material-to-material transfer (block system) and redox from `transfer_rates.py`, `chain.py` and `pool.py` at `e4febe9`; ~~analytic tests only, not yet run against OpenMC~~ **CORRECTED 2026-11-17: run against OpenMC** (2.8e-15 on the same inputs; 2.0e-15 on upstream's regression files; the feed case 1.5e-8 is PETIR CRAM-48, gh:#1645). It strips the augmented entry only from materials augmented that step, where upstream strips any material with a source at any step (a finding, read from the source). **OpenMC's `CoupledOperator` (flux mode) since 2026-11-17 (gh:#1626):** `depletion::coupled_operator`; on OpenMC's pincell depletion example it agrees with OpenMC within statistics (`tests/pincell_depletion_vs_openmc.rs`, `verification_and_validation/spectrum_depletion/`) **k-eigenvalue search coupled to depletion (added 2026-11-17, gh:#1616, composed with `deplete_coupled` in gh:#1618):** `src/depletion/keff_search.rs` ports OpenMC's `_KeffSearchControl` (`openmc/deplete/keff_search_control.py`, upstream PR #4083): an opt-in hook that, at the beginning of every burnup step, adjusts one scalar parameter (soluble boron, enrichment, rod position) until the system is critical, then depletes at that value. `KeffSearchControl` carries the settings; `deplete_independent_with_keff_search` and `deplete_coupled_with_keff_search` run it. **GRsecant (`physics::search_grsecant`, Price and Roskoff) is the default method**, as upstream; the workspace bracketed search (`physics::search_for_keff`) is selectable through `KeffSearchMethod::Bracketed`. Test: `tests/keff_search_depletion_1616.rs`. |

### Out of scope (will NOT be ported)
- **ENDF nuclear data parsing** — `src/endf.cpp`, `include/openmc/endf.h`
- ~~**HDF5 I/O** — cross-section library loading; data arrives pre-loaded~~
  **CORRECTED 2026-09-22 (maintainer direction), and the claim moved again on
  2026-09-23.** HDF5 read *and* write is in scope **for the workspace**, and
  lives in `njoy-outram-park-fork`, "cos it deals with nuclear data"
  (gh:#270) — that crate depends on the pure-Rust `hdf5-pure`, so no C
  toolchain, Android or wasm problem.

  ~~writing does not exist anywhere in the workspace yet~~ — **that was true
  when written and is no longer.** `njoy-outram-park-fork::hdf5` now has
  `mgxs.h5` and nuclide `.h5` writers (both verified by **OpenMC reading them
  back and transporting**), a `cross_sections.xml` reader, and
  statepoint/summary/source writers. **CORRECTED 2026-11-14:** a nuclide
  `.h5` **reader** exists too, `njoy_outram_park_fork::hdf5::nuclide_read::
  read_nuclide` (landed 2026-09-24, gh:#303), exercised by
  `njoy-outram-park-fork/tests/nuclide_h5_vs_openmc.rs` and, from this crate,
  `tests/band_xs_from_hdf5_reader.rs`. ~~What does not exist is a
  `ReadNuclide` -> `Nuclide` conversion, so transport still cannot start from
  an OpenMC `.h5` library. Verified by `grep`: no use of `ReadNuclide` in
  `src/` here.~~ **CORRECTED 2026-11-14 (gh:#303):** `Nuclide::from_hdf5`
  (`src/material/nuclide/hdf5_read.rs`) converts a `ReadNuclide`. It reproduces
  `Nuclide::from_ace`'s cross sections bit for bit
  (`tests/nuclide_from_hdf5.rs`) and transports elastic, MT=51..90 `level` and
  Watt/Maxwell/evaporation fission. ~~It **refuses by name** every other
  neutron-emitting law, URR tables, delayed products and polynomial nu, so a
  real OpenMC U-235 library (continuous and correlated laws) is still refused.~~
  **CORRECTED 2026-11-18 (gh:#303):** it also decodes `continuous`,
  `correlated`, `kalbach-mann`, `nbody` and `LNW` chains, URR tables, delayed
  groups, polynomial nu and the `0K` elastic (DBRC), mapped onto what `from_ace`
  builds (`src/material/nuclide/hdf5_laws.rs`). The 11-nuclide LCT-008 NJOY
  library, U-235 and U-238 included, converts and matches `from_ace` on the ACE it
  was built from (record: `verification_and_validation/hdf5_library_303/`). Still
  refused: `madland-nix` and unknown laws; thermal `.h5` files are not read.
  Verified: `Nuclide::from_hdf5` is exercised on all 11 files by
  `material::nuclide::hdf5_real_tests` (env-gated).

  **The part that still holds for this crate:** it takes its data pre-loaded,
  captures run state (`physics::state_point`) and hands it to that codec at
  the **run boundary**. Its inner transport loop opens no file.
- **XML configuration parsing** — `src/xml_interface.cpp`
- **CMFD accelerator** — `src/cmfd_solver.cpp`
- **Random ray extension** — `src/random_ray/`
- ~~**Photon/electron transport** — `src/photon.cpp`~~ **CORRECTED 2026-10-16 (maintainer decision): photons are IN scope here, electrons are not.** "Charged particles go thru boon lay, uncharged thru OutramMC." Photon transport (`src/photon.cpp`, `src/bremsstrahlung.cpp`) may be ported into this crate; electrons and every other charged particle go to `boon-lay` (see "Particle split" below). ~~Nothing is ported yet.~~ **CORRECTED 2026-11-21 (gh:#1685):** OpenMC's photon samplers, TTB and reaction sampling are ported in `punggol::openmc_photon` and differentially tested for U and H; the coupled n-γ path (this crate recording photon birth sites for `punggol`) is not built. **CORRECTED AGAIN 2026-10-20 (maintainer): this crate is neutrons only.** Photons, electrons and positrons go to **PUNGGOL** (`punggol`); ions stay in `boon-lay`. See "Particle split" below.
- **Python/ctypes C API** — `openmc/lib/` Python package
- **Geometry overlap checker** — `src/geometry_aux.cpp` (overlap detection only; the core intersection logic is in scope). *Note 2026-09-25:* the plotter's per-pixel overlap test (`check_cell_overlap`, `src/geometry.cpp:38-90`) IS ported, as `geometry::plot::slice::check_cell_overlap`, because `<show_overlaps>` needs it; transport still does no overlap checking.

**Brought INTO scope 2026-09-22 (maintainer direction), tracked under the
capability-parity epic gh:#257:**

- **Track files, state points and particle restart** — `src/track_output.cpp`,
  `src/state_point.cpp`, `src/particle_restart.cpp` (gh:#271). This crate
  captures the run state; the file codec is `njoy-outram-park-fork`'s
  (gh:#270), so the transport loop still does no file I/O itself.
- **Geometry plotting** — ~~but **only** as a generated standalone matplotlib
  Python script (gh:#268). OpenMC's native rasteriser `src/plot.cpp` stays out
  of scope.~~ **REVERSED 2026-09-25 (maintainer direction: "make sure the
  plotting capabilities of openmc are properly ported over (to jpg or PNG)").**
  `src/plot.cpp`'s slice and ray-trace rasterisers, its default colour stream
  and a PNG/PPM writer are ported in ~~`src/geometry/plot/`~~
  `outram_blender::csg::plot` (moved 2026-10-02, GitHub #486; re-exported here
  as `geometry::plot`) and match
  `openmc --plot` pixel-for-pixel on 17 reference images
  (`verification_and_validation/geometry_plotting/README.md`). Voxel plots
  (HDF5 output) remain out of scope; the matplotlib-script emitter is kept.

The other gaps that audit found are enhancements to things already in scope, not
scope changes: variance reduction (#258), the White/Periodic boundary-condition
defect (#259), curvilinear tally meshes (#260), the 16 missing filters (#261),
the 11 missing scores including the kinetics group (#262), tally triggers and
derivatives (#263), source types (#264), anisotropic multigroup scattering
(#265), depletion integrators and transfer rates (#266), stochastic volume
calculation (#267), and multi-temperature treatment (#269, P3 — NJOY is the
standing workaround).

---

## Design decisions

### The CHEAPEST correct path is the default, not an opt-in (HARD RULE)

**Maintainer direction, 2026-09-25: "the optimisations shld be default in
future."** This is the performance twin of the root `CLAUDE.md`'s "correct
physics is the default" rule, and it works the same way: an optimisation
nobody reaches for is, in practice, an optimisation the code does not have.

**Concretely, for cross sections:**

- **Need only `Σ_t`? Call [`Nuclide::total_at_energy`], never
  `xs_at_energy(..).total`.** The latter fills every channel eagerly — on the
  `Pointwise` tier that is **~46 grid evaluations** for U-235 or U-238 (MT=1,
  MT=2, MT=18, all 40 inelastic levels, MT=16/17/5, MT=27) — and then throws
  45 of them away. `Material::macro_xs_total` already does this, so the
  flight-distance path and all five delta-tracking sites are covered.
- **Measured worth, LCT-008, 11 nuclides, 5000 × [30 + 70]:** transport
  **64.2 s → 20.1 s (3.2×)**, `k_eff` **byte-identical** (hardware not recorded). That closed most of
  the 8.4× gap against OpenMC the 2026-09-24 sweep measured.
- **An optimisation that changes the answer is a bug, not a trade.**
  `tests/total_fast_path_matches_full.rs` asserts the two paths are **exactly**
  equal — no tolerance — across 501 energies for U-235, U-238, H-1 free-gas
  and H-1 carrying `c_H_in_H2O`. Add the equivalent test before adding the
  equivalent shortcut.
- **Watch the S(α,β) branch.** Below the cutoff the total is *not* MT=1: the
  bound-atom law replaces elastic and the total is rebuilt as
  `absorption + inelastic + n2n + σ_sab`. A fast path that misses this shifts
  `k` on a thermal lattice in the way that is hardest to notice.

**If you find another eager evaluation on a hot path, the same three steps
apply:** make the cheap path the default, prove it exact with a test, and
record the measured worth rather than asserting one.

### Resonance elastic scattering: on, upstream's RVS method (2026-11-09, gh:#1311)

Maintainer decision: resonance scattering stays **on** by default (the root
`CLAUDE.md` correct-physics rule), and its **method follows upstream's
default**, OpenMC's `rvs` (`settings.cpp`: `res_scat_method {ResScatMethod::rvs}`).
`physics::scatter::ResonanceScatteringMethod::{Rvs, Dbrc}` lives on the 0 K
table (`DbrcTable`); `Nuclide::with_resonance_scattering_method(Dbrc)` selects
DBRC by name. Window, 0.01 eV / 1 keV bounds and the nuclide set (every
nuclide with 0 K elastic) are upstream's.

- **RVS is a port of upstream's `rvs` branch** and the `√E σ₀K` CDF from
  `nuclide.cpp`. Checked against OpenMC's single-scatter spectra
  (`tests/dbrc_single_scatter_vs_openmc.rs`, U-238 at 6.4/20.5/36.4 eV):
  worst |z| 3.4 with RVS, against 3.6 recorded for the DBRC kernel.
- **The change moves random-number paths**, so every bit-identity pin with a
  resonant nuclide below 1 keV was re-pinned in the same change, each with
  its reason. The physics is the same distribution: k moves only within
  statistics.
- OpenMC comparison decks in `verification_and_validation/` use `rvs` and
  0.01 eV since the same change (they used `dbrc` from 1e-5 eV before).

### `SpeedTier`: Standard / Fast / VeryFast (2026-09-27, gh:#349)

Maintainer request: one selector for a faster transport and nuclear-data
path. `material::speed::SpeedTier`, chosen per nuclide with
`Nuclide::from_endf_file_with_speed` (or `with_speed`, lookup only), and by
`OUTRAM_SPEED=standard|fast|very-fast` in the four ICSBEP examples.

- **`Fast` is the default**, by the rule above: it is exact. Two changes, both
  in the lookup:
  - `Material::sample_nuclide` uses `total_at_energy` (the rule above was not
    applied there; it evaluated every nuclide's full set **twice** per
    collision to read `.total`);
  - reaction sections are found by position resolved at construction
    (`ReconrResult::section_index` / `eval_section`), not by a linear search
    per call. `eval_mt` delegates to the same `eval_section`, so both tiers
    run one interpolation.
  - **since 2026-11-24 (gh:#1295):** a HIGH-tier nuclide's energy is found
    once per lookup on its union grid with OpenMC's logarithmic index
    (`material::log_grid`), and every reaction is read at that position.
    Godiva transport 1.85x faster single-thread, 1.87x on 3 threads, k
    bit-identical (Intel Xeon @ 2.10 GHz, 4 cores, 15 GB, Linux 6.18, CPU
    only; `docs/profiling/log_grid_index_1295.md` at the workspace root).
    **Since 2026-11-25 (gh:#1732):** the bin's `ln(E)` is taken once per
    energy, a per-thread memo shared by every nuclide (`log_grid::shared_ln`):
    1.09x more on 3 threads, 1.04x single-thread (not resolved), k
    bit-identical; same record.
- **`Standard`** is the unoptimized reference, kept so `Fast` can be checked
  against it. `tests/speed_tier_fast_is_exact.rs` requires **bit identity**:
  every `MicroXS` field, `total_at_energy`, `sample_inelastic`, and
  `sample_nuclide`'s picks, on U-238, U-234, F-19 and H-1 with
  `c_H_in_H2O`.
- **`VeryFast`** is `Fast` plus RECONR and BROADR at tolerance **0.01**
  instead of NJOY's 0.001. That is an approximation, so it is never a
  default. `0.01` was fixed in advance as "one decade coarser" and not tuned.
  Its measured Δk per benchmark is in `docs/profiling/speed_tiers_2026_09_27.md`;
  read it before quoting a `VeryFast` k. From 32-seed ensembles:
  - fast systems: Godiva +7 ± 41 pcm, Jemima −18 ± 42 pcm, no shift;
  - thermal systems: HST-009 −57 ± 35 pcm and LCT-008 −65 ± 40 pcm, both
    low, combined −61 ± 26 pcm (a combination chosen after seeing the
    data).

**Decision recorded:** the maintainer's first framing was "Standard, Fast,
VeryFast" with Standard implicitly the default. The rule above ("the
cheapest correct path is the default") was applied instead, because `Fast`
is exact. ~~Flip `#[default]` in `speed.rs` if that is not what was meant~~
**CONFIRMED 2026-09-28:** the maintainer chose `Fast` as the default ("Fast
lah"). `ordinary_constructors_default_to_the_exact_fast_tier` in
`tests/speed_tier_fast_is_exact.rs` pins it. The exactness test does not
depend on which tier is the default.


### Units: raw `f64`, not `uom`
Unlike `outram-foam-basic-lib` (which uses `uom` for thermophysics), this crate uses
plain `f64` throughout the inner transport loop.  Monte Carlo simulates billions
of particle histories; a single neutron transport simulation may call
`distance_to_boundary` and `xs_at_energy` O(10⁸) times.  `uom` quantity wrappers
add zero-cost abstraction in principle, but in practice the compile-time overhead
and ergonomic friction in deeply nested loops is not worth it.

Documented unit conventions (enforced by naming, not types):
| Quantity | Unit |
|---|---|
| Length | cm (OpenMC default) |
| Energy | eV |
| Cross-section | barn = 1 × 10⁻²⁴ cm² |
| Macroscopic XS | cm⁻¹ |
| Atom density | atoms / barn·cm |
| Temperature | eV (1 eV ≈ 11604 K) |
| Particle weight | dimensionless (1.0 = fully weighted) |

**Public handoff types are `uom` (2026-10-17, gh:#951).** The raw-`f64`
rule is for the transport loop. A type that crosses into another crate and is
not on a hot path carries `uom` quantities, per the workspace rule: the
beginner `model` API, `thermal_profile`, and `inventory::RadionuclideInventory`
(activity as `Radioactivity`, atoms as `AmountOfSubstance` in `particle`s,
time and burnup).

### Radionuclide inventory: the handoff to `sembawang` (2026-10-17, gh:#951)

**Maintainer decision:** the inventory type comes **from outram-mc and goes to
sembawang**, and it is the one inventory type in the workspace.
`src/inventory/` holds `RadionuclideInventory`: nuclides by
`model::Isotope` (Z, A, metastable state; `zai`/`za` integers), amounts per
region (`Regions::{WholeCore, RadialRings, Named}`), the point
(`InventoryPoint`: step, time, burnup) and provenance (`InventorySource`:
prescribed with a reference, or depletion with code and run).

- **Not a port.** OpenMC has no single equivalent (its `deplete.Results`
  carries atoms per material); this is new work, and says so.
- **From depletion:** `from_burnup_step` / `from_burnup_result` turn a
  `BurnupStep`'s densities into atoms (`N * 1e24 * V`) and activities
  (`lambda * N`, `lambda` from the same chain). Every chain nuclide is kept,
  stable ones at zero activity; a negative density is refused, not clipped.
- **Waste rating from an inventory (2026-11-20, gh:#1391):** `waste` ports
  OpenMC's `openmc/waste.py` (Fetter and 10 CFR 61.55 tables, classification
  rules) and takes this inventory type through `WasteInventory::from_inventory`.
  Bit-identical to OpenMC on 90 classifications and 1020 ratios
  (`tests/waste_vs_openmc_1391.rs`, `verification_and_validation/waste_1391/`).
  Half-lives are a caller-supplied `HalfLifeTable`, not embedded. The decay-photon
  spectra of the same issue are **not here**: they are `punggol`'s (photons are
  not this crate's), which reads the chain through this crate's re-export
  `depletion::DepletionChainXml`.
- **Dependency direction:** `sembawang -> outram-mc-libs`. **This crate must
  never depend on `sembawang`.**
- `sembawang` reads it in TRISO-ATOPS terms (`sembawang::inventory`), and
  `sembawang/tests/inventory_handoff_fingerprints.rs` pins that the type change
  moved none of its numbers.

### No HDF5 dependency in this crate
Cross-section data is loaded externally and passed in by value or reference.
This crate is pure algorithmic: no file I/O, no XML, no HDF5.

**REFINED 2026-09-22 (maintainer direction).** This still holds *for the
transport loop*, and it is why the HDF5 codec was placed in
`njoy-outram-park-fork` rather than here (gh:#270). What changed is that the
workspace as a whole now does HDF5 **write** as well as read, and that this
crate will grow run-state output — track files, state points, particle restart
(gh:#271). The rule to keep is the seam: this crate produces and consumes
**structured data at the run boundary**, and something else turns that into
bytes on disk. `no file I/O in the inner loop` is the invariant; `no HDF5
anywhere in the workspace` never was one.

**One exception, noted 2026-09-25:** the geometry plotter
(~~`src/geometry/plot/`~~ `outram_blender::csg::plot` since 2026-10-02,
GitHub #486) encodes PNG/PPM itself — `ImageData::to_png_bytes` is
the pure path, and `ImageData::write_png` is a one-line `std::fs::write`
convenience at the end of a plot, never inside transport. The DEFLATE codec is
`miniz_oxide`, already in this crate's tree via `njoy-outram-park-fork`.

### Neutron-only
~~Photon and electron physics (`src/photon.cpp`) are deferred.~~ ~~**CORRECTED
2026-10-16:** photon physics is deferred but in scope; electron physics is not
this crate's (next section).~~ **CORRECTED 2026-10-20:** this crate transports
neutrons only, by design. Photon and electron physics belong to PUNGGOL (next
section). The `ParticleType` enum reserves slots for them,
but only `Neutron` transport is implemented.

### Particle split (maintainer decisions, 2026-10-16 and 2026-10-20)

**Current split, 2026-10-20 (maintainer):** "outramMC will take care of
neutrons, PUNGGOL takes care of gammas and other things".

| Particle | Crate |
|---|---|
| Neutrons | **this crate**, and only neutrons |
| Photons (gammas), electrons, positrons | **`punggol`** (PUNGGOL domain, `docs/ecosystem-naming.md`): the OpenMC photon port (gh:#975) and the EGSnrc electron/positron port as a module with provenance (gh:#976) |
| Ions: fission fragments, alphas, recoil knock-ons | ~~**`boon-lay`** (its RustBCA copy)~~ **`kembangan`** (the RustBCA copy, moved from boon-lay 2026-11-22, gh:#1699; `boon_lay::rustbca` re-exports it) |

- **Coupled neutron–photon transport:** this crate records where secondary
  photons are born in its collision loop (as OpenMC does), and `punggol`
  transports them. **`punggol` depends on this crate, never the reverse.**
- General numerics from those ports (alias tables, RANMAR/RANLUX, fast
  interpolation) go to `petir`.

The 2026-10-16 record below is kept as history. Where it says photons are
ported "here" or electrons go to `boon-lay`, the table above supersedes it.

#### 2026-10-16: uncharged here, charged in `boon-lay` (superseded in part)

> "Charged particles go thru boon lay, uncharged thru OutramMC."

- **This crate:** neutral particles, which means neutrons now and photons when
  OpenMC's photon transport is ported. Secondary photons from neutron
  collisions are born in this crate's collision loop, as in OpenMC.
- **`boon-lay`:** every charged particle. That covers fission fragments,
  alphas, recoil knock-ons and electrons, starting with the RustBCA copy
  (gh:#876, item 7).
- ~~**Electrons are the seam.** … Whether a photon port here keeps that local
  approximation, or hands every electron to `boon-lay`, is **not yet decided**.
  Ask the maintainer before porting it.~~ **DECIDED 2026-10-16 (maintainer):
  this crate carries its upstream.** A photon port brings OpenMC's
  thick-target bremsstrahlung (TTB) treatment with it (`photon.cpp`,
  `bremsstrahlung.cpp`). Electrons and positrons produced by photons are
  **not transported**. Their kinetic energy is deposited where they are born,
  and they emit only bremsstrahlung photons. A positron annihilates at its
  birth point into two 0.511 MeV photons. This is local deposition plus
  secondary-photon production, not charged-particle transport, so it does not
  break the split. It holds because a MeV electron's range (millimetres in
  graphite, a fraction of a millimetre in UO2) is short against photon mean
  free paths of centimetres. If electron tracks themselves are ever needed
  (dose at an interface, a thin detector), they go to `boon-lay`.

### Parallelism: per-particle RNG streams
OpenMC's reproducibility guarantee relies on each particle having a completely
independent LCG stream obtained by jump-ahead.  This Rust port preserves that
design: `init_seed(id, offset, master)` derives a unique starting seed for each
particle.  The jump-ahead in `future_seed(n, seed)` is O(log n), implemented in
~~`src/rng/lcg.rs`~~ `crates/petir/src/rng/lcg.rs` (**CORRECTED 2026-10-02**,
see below).

### The RNG lives in PETIR (2026-10-02, maintainer direction)

The LCG this crate ported (`random_lcg.cpp`) now lives in `petir`:
`petir::rng::lcg` for the Rust and `petir::wgsl::LCG` (`lcg.wgsl`) for the
WGSL state advance, with its CPU mirror in `petir::wgsl::mirror_lcg`. **Keep
using `crate::rng::lcg`** — it is a `pub use` of PETIR's module, so every call
site here, in `boon-lay` and in `nee_soon` is unchanged.

- **Why.** `raffles` used this crate only for the RNG and a CSG graph adapter.
  That edge closed a cycle once this crate depended on
  `outram-park-fork-liggghts` (whose default `gnn` feature depends on
  `raffles`). The RNG went to PETIR; the adapter went to
  `outram_blender::gnn_graph` (GitHub issue #486). **`raffles` must never
  depend on this crate again.** The reverse edge, this crate -> `raffles`, is
  **allowed** (maintainer, 2026-10-02: RAFFLES is a statistics crate that can
  speed up Monte Carlo) now that `raffles` depends only on `petir`, and it was
  added the same day with real consumers — see the next section.
- **No random number moved.** `petir::rng::lcg`'s `moved_stream_is_pinned`
  pins values printed by the pre-move file compiled standalone.
- **The GPU kernels compose, they do not copy.** `batched_flight.wgsl` and
  `batched_event.wgsl` no longer define the LCG; `gpu::batched_flight::shader_source()`
  and `gpu::batched_event::shader_source()` prepend `petir::wgsl::LCG` and the
  kernels call `petir_lcg_next`. Test probes must use `shader_source()`, not
  `include_str!` of the kernel file, which no longer compiles on its own.
- **`rng::distributions` did not go to PETIR**: ~~it calls `cos`/`sin` through
  this crate's `mathf` route (platform libm by default), which a `no_std`
  PETIR copy could not reproduce bit for bit.~~ **CORRECTED 2026-10-20 (gh:#985)**: `mathf` is PETIR's
  `RealMath` on every build now, so that reason no longer holds; the samplers
  simply have not moved. (Its generic samplers later went
  to RAFFLES instead, with the routing preserved — next section.)

### Geometry lives in outram-blender (2026-10-02, GitHub #486)

**The CSG description, its pure navigation kernel, the geometry plotter and
the tally-mesh description live in `outram-blender`; this crate keeps the
transport-state work and re-exports everything under the old paths.**
Maintainer decisions recorded on GitHub #486.

| moved to `outram_blender` | stays here |
|---|---|
| `csg::{position, surface, cell, universe, lattice, geometry, triso_particle}` (re-exported as `geometry::*`) | `geometry::crossing`: `GeometryExt` (`cross_surface`, `cross_surface_in_frame`, `distance_out_of_level`, `sigma_t_at`, `validate_boundary_conditions`), `SurfaceKindExt` (`diffuse_reflect`, `sphere_centre_radius`, `overlaps_voxel`), nudging and corner reflection |
| `csg::plot` (re-exported as `geometry::plot`; `ModelPlot` is generic over `MaterialIdentity`, implemented for `Material` in `geometry/plot.rs`) | the plot-parity V&V (`tests/*plot_parity.rs`, `verification_and_validation/geometry_plotting/`) |
| `spatial_mesh` (re-exported as `tally::mesh::*`) | `tally::mesh`: `RegularMeshExt`, `RectilinearMeshExt`, `CylindricalMeshExt`, `SphericalMeshExt`, `MeshKindExt` — bin lookup, `count_sites`, `shannon_entropy`, mesh-surface crossings |
| `unstructured::UnstructuredMesh` (2026-10-03, #492; re-exported as `tally::mesh_unstructured::UnstructuredMesh`, held by `MeshKind::Unstructured`) — the neutral FV/FE/MC mesh, its geometry and `CellLocator` | `tally::mesh_unstructured::UnstructuredMeshExt` — point location (winding number of each cell's bounding fan triangles), track-length `bins_crossed` (port of `MOABMesh::bins_crossed`), `sample_in_cell`; the split branch of `score_track_length`. V&V plan: `verification_and_validation/unstructured_mesh_tally/` (**NOT YET MEASURED**) |
| — | distribcell, `virtual_lattice`, `volume_calc`, GPU encoders and WGSL |

- **The `*Ext` traits are in the prelude.** Code that names `Geometry` or a
  mesh by path needs one more `use` (e.g. `use
  outram_mc_libs::geometry::crossing::GeometryExt;`); the compiler names the
  trait when it is missing.
- **outram-blender must never depend on this crate** (Cargo counts optional
  deps for cycles). The workspace entry is `default-features = false` (no
  wgpu); blender's mesh authoring and `faer` are still compiled, by
  maintainer decision — the cost is in the `cargo tree` count.
- **A change to the moved code is a change to this crate's transport.** The
  bit-identity gate is `tests/stats_move_fingerprints.rs` (three #486 cases:
  nested hex/rect-lattice TRISO navigation and crossings, a k run on it, and
  all four tally meshes); the plot-parity tests stay here.
- **Publishing:** a crates.io release of this crate needs `outram-blender`
  and `petir` published at compatible versions (accepted by the maintainer).

### Generic statistics live in RAFFLES (2026-10-02, GitHub #500)

**The maths on numbers lives in `raffles`; deciding what is counted stays
here.** Moved, byte for byte, and re-exported at the old paths:

| was | now | what stays here |
|---|---|---|
| `mean_and_stderr`, four identical private copies (`physics/keff.rs`, `physics/transport_csg.rs`, `physics/physics_mg.rs`, `pebble_beds/keff_delta.rs`) | `raffles::estimators::mean_and_stderr` | choice of active generations |
| `tally::mesh::RegularMesh::shannon_entropy`'s formula | `raffles::estimators::shannon_entropy_bits` | `count_sites` (binning the bank) |
| `vv::pooled` | `raffles::estimators::pooled` (re-exported) | `bench_seeds`, `bench_run_size`, `bench_speed` |
| `tally::trigger::{BinStats, bin_uncertainty, predict_batches}` | `raffles::estimators` (re-exported) | `Trigger`, `TriggerMetric`, `bin_ratio`, `limiting_ratio`, `satisfied` |
| `tally::arithmetic` propagation formulas | `raffles::estimators::{sigma_sum, product_with_sigma, quotient_with_sigma, sum_with_sigma}` | `DerivedTally` readout and selection |
| `rng::distributions::{uniform, sample_normal, sample_normal_3d, sample_exp}` | `raffles::distributions::seeded` (re-exported) | `maxwell`, `watt`, `isotropic_direction` |

- **Bit-identical, measured.** `tests/stats_move_fingerprints.rs` pins six
  fingerprints (Godiva `run_keff`; Godiva CSG with entropy mesh and a k
  trigger; a two-group MG sphere; the FHR explicit-TRISO delta-tracking
  pebble; pure statistics; Shannon entropy), printed before the move and
  unchanged after it, on the host that printed them. ~~The 900 K thermal
  cases (FHR delta pebble, #486's nested-lattice k) depend on the platform
  libm and give other bits on another host with no code change (#578).~~
  **CORRECTED 2026-10-20 (gh:#985)**: no platform libm is called any more; the gate was re-pinned
  once, one pin per case (see the test's docs).
- **`mean_and_stderr` and `pooled` are deliberately NOT merged**:
  `sqrt(var / n)` and `sqrt(var) / sqrt(n)` differ in the last bit.
- ~~**`deterministic-math` forwards to `raffles/deterministic-math`**, so
  `sample_normal`'s `cos` keeps this crate's routing.~~ **CORRECTED 2026-10-20 (gh:#985)**: both
  features were removed; `sample_normal`'s `cos` is `petir::real::cos` always.
- ~~**Not moved, because it does not exist:** a χ²/dof consistency check of
  seed values against their internal σ. `vv.rs` has no such function; it
  belongs with #494 when that lands.~~ **CORRECTED 2026-10-03** — #494 added
  it: `raffles::estimators::seed_consistency` (the maths) and
  `stats::ensemble` here (the seed runner, `EnsembleReport`). `vv.rs` still
  has no such function and keeps only the bench knobs.
- RAFFLES is Adolphus Lye's crate; the move was the workspace maintainer's
  direction and is recorded in `crates/raffles/CLAUDE.md` with their review
  outstanding.

### Statistics on top of RAFFLES: `stats` (2026-10-03, epic GitHub #493)

`src/stats/` holds the **drivers and adapters**; the maths is in
`raffles::estimators` / `raffles::surrogate`. **No driver calls anything in
`stats`**, so a default run is bit-identical with or without it. What is
there, and its V&V state (every gate **NOT YET MEASURED** — testing deferred by
the maintainer, 2026-10-03; protocols in
`verification_and_validation/stats_epic_493/`):

- `stats::ensemble` (#494) — `run_seeds` / `run_seeds_with_progress` (seeds
  chunked in order, worker-count independent), `EnsembleReport` (pooled
  mean/sd/sem exactly as `vv::pooled`, `χ²/dof` seed consistency, outlier
  seeds, disjoint-group `1/√N` check). `examples/godiva_keff_ensemble.rs` uses
  it; the remaining per-example ensembles (`OUTRAM_BENCH_SEEDS`) are not
  migrated yet.
- `stats::correlated_sigma` (#495) — `KeffUncertainty::from_result`: batch
  means and `τ_int`/ESS over the active generations, reported **beside** the
  run's own `k_std`, which is carried bit for bit and never replaced.
  `TallyBatchRecorder` differences a `Tally`'s running sums per batch; ~~no
  driver exposes a per-batch hook yet, so it serves caller-stepped loops only.~~
  **CORRECTED 2026-11-14 (gh:#506):** `KeffSettings::tally_batch_log` and
  `Settings::options.tally_batch_log` take an optional `TallyBatchLog`
  (default `None`) that the CSG eigenvalue and fixed-source drivers fill with
  each batch's tally bin sums before the flush; `TallyBatchRecorder::from_log`
  reads it. Report-only: `tests/tally_batch_log_506.rs` pins `k` and the tally
  bit-identical with and without it. Extra tallies of `CsgPowerIteration` are
  not logged.
- `stats::convergence` (#496) — `SourceConvergence::from_result`: MSER-5,
  Geweke and change-point on the entropy and `k` traces (all generations);
  recommends an inactive count only when every analysed trace has settled,
  otherwise says so. Complements `vv::report_source_convergence` (active-half
  drift), which it does not replace. Report-only.
- `stats::learned_importance` (#497) — `learned_weight_windows`: MAGIC where
  the early tally resolves the flux, a RAFFLES polynomial in `ln φ(x,y,z)`
  filling the cells MAGIC leaves without a window (extrapolation clamped,
  leave-one-out error reported); `VrArm` / `FomComparison` for
  `FOM = 1/(R²T)` and the unbiasedness gate (`|z| ≤ 2`). **Measured 2026-11-14:** no
  resolvable bias, but ~~FOM about 0.2x of analog and of MAGIC~~ **CORRECTED
  2026-11-17 (gh:#1582, weight windows now play upstream's game by default,
  re-measured): learned about 0.17-0.57x of analog, 0.8-2.9x of MAGIC, and MAGIC
  about 0.2x of analog (N = 5, ~100 % sigma)** on the shielded room
  (`stats_epic_493/497_learned_importance.md`). **Off by default**:
  it only builds a `WeightWindows`; transport changes only if a caller
  attaches it to a `VarianceReduction`, whose default stays analog. ~~Source
  biasing from the learned map is not implemented (CORRECTED 2026-11-14: OpenMC's
  user-specified source `bias` is ported in `source::distribution`, opt-in).~~
  **CORRECTED 2026-11-17 (gh:#1615):** `stats::learned_source_bias`
  (`with_learned_source_bias`, `learned_biased_spatial`, `learned_biased_energy`)
  biases births with `q ∝ p/lower` of the window set, weight `p/q`, built on the
  ported OpenMC `bias` machinery plus `SpatialDistribution::Cells`. Opt-in; a
  point source is one cell, so the bias is the identity. The unbiasedness gate
  `|z| ≤ 2` is **maintainer-decided (2026-11-17)**, no longer open.
- `stats::uq` (#498) — `UqDesign::{sampled, sobol, evaluate}` with
  `raffles` distributions / samplers, `UqReport::analyse` (total sd, the runs'
  own MC-noise variance separated out, quantiles, Pearson / Spearman /
  marginal least-squares slope per input, or Sobol indices), and
  `DirectPerturbation` for the #498 gate. Quantification only — no
  calibration.
- `stats::sweep` (#499) — `SweepSurrogate` (RAFFLES polynomial + leave-one-out
  refits), `predict` → `SurrogatePrediction` with a jackknife+ interval (its
  own type: **a surrogate value is never a transport result**), `loo_gate`
  (literal and noise-floor-aware readings — the literal one is expected to
  fail for a perfect surrogate; ~~flagged on #499~~ **DECIDED 2026-11-17
  (maintainer, gh:#499): the noise-floor-aware reading gates**
  (`LooGate::passes`), the literal one is reported but not gating; degree 2
  stays the gated degree, degree 3 a labelled study, and the degree-2 FAIL is
  the recorded finding, lack of fit of a quadratic; re-run 2026-11-17
  reproduces the 2026-10-07 numbers), `propose_next_runs`
  (active sampling heuristic). `examples/stats_sweep_loo.rs` runs the gate on
  the committed HTR-10 sweep CSV without transport. **Measured 2026-10-07
  (gh:#782), the one exception to "every gate NOT YET MEASURED" above:** on
  the `htr10_seker_2026_10_07_10k` record the gated degree-2 surrogate FAILS
  both readings on both libraries (LOO RMSE 352 / 330 pcm against rms σ
  107 / 106 pcm); see `stats_epic_493/499_surrogate_sweeps.md`.

### Beginner API diagnostics, report and `advanced` (2026-10-17, gh #940-#942)

`model::Diagnostics` (a `Vec<MCDiagnostic>`, presets `default()` and
`reactor_physics()`) **orchestrates existing tallies**; it adds no physics.
Read these before touching it:

- **Several tallies on one run** go through
  `transport_csg::ExtraScoring` and `CsgPowerIteration::step_scored`;
  scoring draws no random number, so k is the k of a run without them, and a
  diagnostic alone equals itself beside others **bit for bit**
  (`tests/model_diagnostics.rs`). Extras are scored under surface tracking
  only (the power iteration has no majorants).
- **IFP** (`physics::ifp`) is wired into `CsgPowerIteration::enable_ifp`
  (lineage beside the source, combed with it). Λ is OpenMC's
  `time / (denominator × k)`; `IfpTallies::generation_time` alone is the
  lifetime (doc corrected).
- **The six factors are undefined for a fast system** (no thermal
  absorption): NaN with `undefined_because`, never zeros.
- **Godiva against OpenMC** (β_eff, Λ, EALF, three-group rates, leakage):
  `verification_and_validation/diagnostics/README.md`, deck committed.
  Diagnostics cost 3.5× transport time on Godiva (measured, not optimised).
- **The report** (`report.md` + CSV + PNG in a zip) is built in memory; the
  zip writer is `model::report::zip` over `miniz_oxide`, the PNGs are
  outram-blender's encoder and 5×7 font. `examples/diagnostics_report_in_memory.rs`
  runs on `wasm32-wasip1`.
- **Physics ablation only through `model.advanced()`** (`without_dbrc`,
  `without_urr`, `without_thermal_scattering`); the run's
  `provenance.ablations` names each.

### Beginner repeated structures (2026-10-18, gh #926)

`model::{Cube, Cuboid, Boundary, Lattice, Census}` are a **shell over the
existing CSG**: a TRISO particle is concentric `Sphere`s, a unit cell a
`Cube` containing it (`.boundary(Boundary::Reflective)` on the outermost
shape only), a `Lattice` lowers each distinct tile once to a universe plus a
CSG `RectLattice` (lowering in `model/lower.rs`). Row order is named by the
constructor (`from_rows_top_down` vs `from_natural_order`).

- **Bit for bit** against `build_triso_particle` + `homogeneous_cube`'s
  planes + a hand-built `RectLattice`: `tests/model_repeated_structures.rs`
  (structure and per-generation k). Keep it passing on any lowering change.
- **Count from the assembled geometry**: `AssembledModel::census()` walks the
  universe/lattice graph (`DistribcellOffsets`, plus each lattice's `outer`
  once per placement). Never report a particle count from a constant (gh:#316).
- **Not yet**: ~~a lattice in a sphere (whole-particle rejection), random
  packing and `DhRegion` (tutorial 5), hex lattices,~~ **CORRECTED
  2026-11-10**: those three landed 2026-10-18 (`Lattice::covering`,
  `Packing`/`DhRegion`, `HexPrism` + `Lattice::hex`; see `model/mod.rs`
  "Not yet here"); still not here: per-lattice delta tracking (the
  beginner run carries no majorants).
- **Hexagonal subassembly** (2026-11-10, gh #1327):
  `model::HexSubassembly` builds a hex duct holding a triangular-pitch pin
  bundle of `r` rings (`3r(r-1)+1` pins; centres from the `HexLattice`
  port), each pin fuel / bond / clad as coaxial finite cylinders, with an
  optional helical wire wrap smeared into the coolant. Plain shapes, so
  `Model::assemble` checks it exactly. A `HexPrism`'s two z-planes are now
  shared through `Lowering::zplane` (as a finite cylinder's were), so the
  duct, the coolant prism and full-height pins end on one pair of planes
  instead of three coincident pairs (`tests/model_hex_subassembly.rs`:
  2 z-planes, 6 before). Pictures:
  `verification_and_validation/hex_subassembly/`.

### Collision tracks and MCPL files (2026-11-12, gh:#1392)

- **`physics::collision_track`** ports OpenMC's `<collision_track>`. The bank
  rides in `ExtraScoring::with_collision_track`, so only
  `CsgPowerIteration::step_scored`/`step_par` record; the CSG kernel builds a
  record only when a bank is attached and draws no random number, so every
  `k` and pin is unchanged (`tests/collision_track_output.rs`). Files are
  written at the run boundary (`write_collision_track_file`): HDF5 through
  `njoy_outram_park_fork::hdf5::collision_track` in OpenMC's layout (read back
  by `openmc.read_collision_track_hdf5`), or MCPL.
- **`source::mcpl`** is the MCPL format ported from `mcpl.c` (Apache-2.0) in
  pure Rust, no `libmcpl`, plus OpenMC's `mcpl_interface.cpp` uses. It
  round-trips upstream's `surface_source_true.mcpl` byte for byte.
- The record's `event_mt`, `n_collision` and `progeny_id` follow this
  kernel's reaction groups, not OpenMC's MT walk; differences listed in
  `verification_and_validation/collision_track_mcpl/README.md`.

### DEM pebble beds: `pebble_beds::dem_bed` (2026-10-02)

`outram-park-fork-liggghts` is a dependency (with none of its default
features) so a bed settled by granular DEM can be handed to transport.
`DemBed::from_granular_system` / `from_dem_simulation` / `from_particles`
convert to pebble centres in **cm**, refuse a polydisperse bed, and **report**
the soft-sphere overlap rather than hiding it. It does **not** build a CSG
geometry; whoever does must draw it (rule at the top of this file). Use
liggghts' `GranularSystem` to settle — it is the engine verified against
LIGGGHTS.

### RNG goal: statistical correctness, NOT particle-for-particle parity

**Maintainer's decision, 2026-08-06.** This crate does **not** need to reproduce
OpenMC's random number sequence draw-for-draw. What it needs is for the
**statistics to be right**.

That distinction decides how RNG work is justified and tested here:

- **Do not** treat "our uniforms differ from OpenMC's" as a defect in itself, and
  do not add tests that pin our output to OpenMC golden values as an end in
  itself. A converged result agreeing with OpenMC *within statistics* is the
  standard, not bitwise agreement.
- **Do** treat statistical quality as a hard requirement. The generator must
  behave like a good uniform source in the ways Monte Carlo transport actually
  depends on — equidistribution, and no exploitable structure in the *tuples* a
  history consumes (position, then direction, then energy come from consecutive
  draws, so k-tuple structure matters, not just single-draw uniformity).
- **Do** keep the *stream separation* guarantees. Independence between particle
  streams is a statistical property, not a parity one, and it is the thing that
  makes a reported uncertainty mean anything. See `op-rbo`: a defect there left
  neighbouring histories reading near-identical streams, which barely moved the
  central value but made the quoted sigma meaningless.

This does **not** relax the porting rule above. Mirroring OpenMC remains the
default for *physics* — geometry, kinematics, cross-section treatment — because
fidelity is this crate's whole value. The exemption is narrow and applies to the
**bit-level output of the RNG only**, where matching upstream is a means to
statistical quality rather than the goal itself.

**OpenMC-compatible seeding exists as a named option (2026-11-11, gh:#1386;
the default and only seeding since 2026-12-19, see below).**
`KeffSettings::with_seeding(SeedingMode::OpenMc { total_gen: 0 })` (now
`OpenMcSeeding { total_gen: 0 }`, the default) gives each
history of the CSG drivers OpenMC's own stream seeds
(`petir::rng::lcg::init_particle_seeds`, `rng::openmc_seeding`;
`tests/openmc_seeding_vs_openmc_code_to_code.rs`, bit-identical to OpenMC
`8f79d9d0`). **Extended 2026-11-11:** the mode now covers every stream OpenMC
uses for a k-eigenvalue run (tracking including the delayed-group draw, source,
URR, the `synchronize_bank` comb; volume always did) and the sequential
`outrammc::Model::run` / `CsgPowerIteration::step` as well as the parallel drivers
(scalar and parallel k bit-identical under it); ~~the GPU batched drivers and the
sphere drivers do not read it~~ **CORRECTED 2026-11-11:** the sphere drivers,
the GPU batched drivers (seed layout only) and `FixedSource` read it too. The OpenMC-faithful collision kernels
(`physics::scatter::{rotate_angle_openmc, inelastic_cm_to_lab_openmc,
level_inelastic_scatter_openmc, elastic_scatter_openmc}`) and
`physics::nbody::NBodyPhaseSpace` sit beside the older kernels, differential-tested
bit for bit (`tests/collision_kinematics_vs_openmc_code_to_code.rs`,
`verification_and_validation/upstream_openmc_samplers/`) ~~but are **not wired into
transport**~~ **CORRECTED 2026-11-11 (maintainer decision): they ARE the transport
default now** (~~`ScatterKernels::OpenMc`; legacy kernels via
`Nuclide::with_legacy_scatter_kernels` or `OUTRAM_MC_LEGACY_SCATTER_KERNELS=1`~~
**CHANGED 2026-12-22, gh:#2150:** the only kernels, see "Deleted legacy paths");
the pins that moved are re-pinned with old/new/sigma in their test docs. **Direction-norm guard
(2026-11-11, gh:#1497):** `rotate_angle_openmc` and `rotate_direction` renormalise
a direction whose `|u|^2 - 1` exceeds ~~`sqrt(f64::EPSILON)`~~ **1e-3 (CHANGED
2026-12-23, gh:#2201: the old value fired on healthy near-pole rotations and
broke bit parity with OpenMC)**
(`physics::scatter::renormalise_if_drifted`, new work: OpenMC never renormalises,
and a chain of S(alpha,beta) rotations grew the error to a NaN direction, then a
NaN energy, on the HTR-10 DH pebble); the plain translations are
`rotate_angle_openmc_unguarded` / `rotate_direction_unguarded`, still bit-identical
to upstream (`tests/direction_norm_drift_guard.rs`). **The GPU twin (2026-11-12,
gh:#1499):** the fused-event WGSL `rotate_direction` and its f32 mirror
(`gpu::batched_event::rotate_direction_f32`) carry the same guard at
`sqrt(f32::EPSILON)` (`DIRECTION_NORM_DRIFT_TOL_F32`); the old rotations stay
callable as `rotate_direction_unguarded` / `rotate_direction_f32_unguarded`
(`tests/gpu_direction_norm_drift_guard.rs`). ~~**The default stays `SeedingMode::Outram`**: the decision above
stands and every recorded k-eff and bit-identity pin was measured with it. The
option exists so one history can be compared with OpenMC's track file, not
because parity became a goal.~~ **CHANGED 2026-12-19 (maintainer: "Settings
default shld be openmc, we shouldn't need settings::openmc to run it. So
delete that enum option, make it the default"):** `SeedingMode` is gone;
`rng::openmc_seeding::OpenMcSeeding { total_gen }` is the only seeding and
the default of `KeffSettings` and of the fixed-source engine. A default run is
bit-identical to the old `SeedingMode::OpenMc { total_gen: 0 }`; every number
recorded under the old Outram default moves, and the pins that moved are
re-pinned with old/new values in their test docs. The delta-tracking, MG and
pebble-bed drivers never read the setting and keep their own seed layout.
`with_seeding` still takes the struct, for a non-zero `total_gen`.

**OpenMC's eigenvalue bookkeeping is the default too (2026-12-19, gh:#2150,
maintainer: "change the banking k to openmc's and re-pin ... our estimators
and fission bank codes to use OpenMC's algorithms by default ... as close to
bit identical as possible").** In the CSG drivers (`outrammc::Model::run`,
`outrammc::Model::run`, `CsgPowerIteration`), `transport_csg::OpenMcKeff` ports
`calculate_generation_keff` / `calculate_average_keff`: a generation's `k` is
the **track-length** estimate over ~~`n_particles`~~ the source weight
(equal to `n_particles` without uniform fission sites and with a full source;
under UFS
`n_particles` biased k by about -10 sigma, gh:#2152) (**CHANGED 2026-12-23:**
the default divides by `n_particles` again, as OpenMC does;
`KNormalisation::SourceWeight` gives the source weight) (was the collision
production over the source weight, which stays only for a generation with a
delta-tracked flight), fission sites are banked with OpenMC's `keff` (the
previous generation's `k` while inactive, the running mean once active), and
`k_mean` / `k_std` use OpenMC's sum and sum-of-squares formula (was
`raffles::estimators::mean_and_stderr`). Every CSG k pin moved; each moved
test records old and new values. On Godiva the fission banks of batches 1-3
now match OpenMC site for site (`tests/openmc_bank_parity_2150.rs`). ~~OpenMC's
combined (collision/absorption/track-length) estimator is not computed yet.~~
**CORRECTED 2026-12-20:** it is computed (`OpenMcKeff::combined`, a port of
`openmc_get_keff`, returned as `KeffResult::k_combined` and
`CsgPowerIteration::k_combined`). Two sampling defects found on the way are
fixed and now follow OpenMC by default: inside the URR tables a partial-fission
nuclide takes the first fission reaction without a draw (`src/physics.cpp:594`;
we drew one on U-234), and the extra neutrons of `(n,2n)`/`(n,3n)` are copies
of the primary (`src/physics.cpp:1195`; we drew them independently, ~~now opt-in
by `OUTRAM_MC_INDEPENDENT_NXN=1`~~ deleted 2026-12-22). With both, a 10-batch Godiva run (2
inactive) gives every generation's k within 10 ulp of OpenMC and the combined
k within 5e-15 (`godiva_k_generation_and_combined_k_match_openmc_over_10_batches`).

Practical consequence: where OpenMC's RNG design exists *for* statistical
quality — as the PCG output permutation does, see `op-jis` — port it, and gate it
with statistical tests rather than golden-value comparisons.

---

## Port reference (read on demand)

The full Rust-module → OpenMC C++ source map, the bottom-up porting order (with
per-module implementation status), and the prioritised test backlog all live in
**`docs/port-reference.md`**.

## GPU policy: CI is GPU-INDEPENDENT; detection is at run time (HARD RULE)

**Maintainer direction, 2026-09-19.** These are requirements, not preferences:

- **CI must never fail merely because no GPU is exposed** — Windows, Linux or
  macOS.
- **GPU availability is detected at RUN TIME**, by `gpu::probe()`, never by a
  build-time assumption.
- **CPU / reference tests are mandatory on every platform.** They are the
  trusted path and must run everywhere.
- **GPU tests are conditional** on an available, compatible adapter, and must
  `SKIP` cleanly without one.
- **`SplitPolicy::Auto` must fall back to CPU gracefully** when no GPU backend
  or device exists. `hybrid_without_a_gpu_runs_everything_on_the_cpu` is the
  test that pins this; do not weaken it.

Verified 2026-09-19 by running the suites with the Vulkan loader hidden
(`VK_ICD_FILENAMES=/nonexistent VK_DRIVER_FILES=/nonexistent`): every GPU test
prints `SKIP` and passes, and nothing else changes.

### A software ICD is a LOCAL convenience, never a CI requirement

Because every `gpu::*` test skips without an adapter, a host with no Vulkan
driver runs the whole GPU suite green while executing none of it. That is
correct for CI and useless for development — so when you want the shaders to
actually run *locally*, install Mesa's software rasteriser:

```bash
apt-get update && apt-get install -y mesa-vulkan-drivers   # provides lvp_icd.json
```

`gpu::probe()` then returns `llvmpipe (LLVM …)` and the WGSL genuinely
executes. **Do not make this a CI dependency** and do not write a test that
requires it.

**This is not hypothetical value.** Doing it on 2026-09-19 immediately exposed
`hybrid_splits_work_across_both_devices` as broken: it asserted
`SplitReason::Split` whenever *any* adapter existed, while `SplitPolicy::Auto`
correctly returns a zero GPU share for `DeviceClass::Cpu` — handing work to a
software rasteriser costs buffer copies to run the same arithmetic on the same
cores. The library was right and the test was wrong, and the test had **never
executed on any host**.

**Two things follow for anyone adding a GPU test here.**

- **Do not assert on `SplitPolicy::Auto`'s choice** unless the test also
  handles a CPU-class adapter. Force the share with
  `SplitPolicy::GpuFraction(..)` when the point is to exercise the split
  machinery rather than the heuristic.
- **A software adapter is `DeviceClass::Cpu`, not `Virtual`.** Code that
  branches on device class will take the CPU path on it, which is correct and
  is also why such a test can pass vacuously.

## Build and test

**Rule: always use `--release` for builds and tests.** Never run in debug mode.

```bash
cargo check --release -p outram-mc-libs --lib
cargo test  -p outram-mc-libs --lib --release
```

## Porting workflow (mandatory)

After implementing any module, update `src/prelude/mod.rs` with new public items,
then `cargo check -p outram-mc-libs` to verify.

## Avoid writing macros (workspace rule, 2026-11-05)

Maintainer direction: macros make code harder to read and review. Do not
write new `macro_rules!` or proc macros in this crate; use functions,
generics, enums and plain `match` arms. Using std and dependency macros
(`vec!`, `format!`, derives) is fine. Full rule: root `CLAUDE.md`, "Avoid
writing macros".

## Comparing with OpenMC: restart every batch from OpenMC's sites (HARD RULE)

**Maintainer direction, 2026-12-22.** A batch-by-batch comparison starts each
batch from the same point: **batch `n+1` is run from OpenMC's source sites**,
not from ours (`CsgPowerIteration::replace_source_site`). No difference then
carries from one batch into the next, so a mismatch belongs to the batch where
it shows, and round-off cannot be confused with a real difference that has
propagated.

Within each batch, check in this order:

1. **The flight path is the same**: every flight's position, direction, energy,
   cross section and distances.
2. **Absorption sites, leakage sites and the reaction chosen are the same.**
3. **The fission bank updates and the birth sites are the same.**
4. **The end states are the same.**
5. **The tallies are the same**, within that batch.

The first item that differs is where to look. Bit equality is the target. A
residual is called round-off only once its origin is located, under the root
`CLAUDE.md` bounds; with the starting point fixed, "it was propagated" is not
an explanation across batches.

OpenMC is run with PETIR answering its maths calls
(`reference-data/ace/openmc-bit-parity/shim/src/lib.rs`),
so the maths library is not a source of differences.

## The port is the oracle: speed work goes beside it, never into it (HARD RULE, 2026-11-05)

Maintainer direction (gh:#1296): "we want not to modify any NJOY code, but
keep it alongside the more efficient code as an oracle". In this crate that
means the OpenMC-derived transport, tallies and sampling are left as
they are.

- **Do not refactor, restructure or speed-edit the port itself**, not even a
  "small" change. It is the translation pinned to OpenMC's own outputs.
- **Faster code is new code beside it**: a separate module or route that
  callers can choose, e.g. OpenMC's own logarithmic energy-grid index
  (#1295) as a new lookup route beside the current per-reaction search.
  **Done 2026-11-24 (gh:#1295):** `material::log_grid` is that route, used by
  `SpeedTier::Fast`; ~~`Standard` keeps the per-reaction search~~
  **CHANGED 2026-12-21 (gh:#2154, maintainer: "Change to openmc method"):**
  every tier reads OpenMC's tabulated columns and `(1-f) y0 + f y1`;
  `Standard` finds the energy by a plain search instead of the log index, and
  `tests/log_grid_lookup_1295.rs` / `tests/log_grid_routes_1295.rs` pin them
  bit-identical (record: `docs/profiling/log_grid_index_1295.md` at the
  workspace root).
- **The port stays callable** as a named option, and every fast route is
  checked against it on the same inputs (AGENTS.md at the root,
  "Differential testing"): predict the agreement before running, require
  **bit-identical** outputs, and pin it with a test that runs both routes.
- **If bit-identity cannot be reached, stop and report** the difference and
  its cause to the maintainer. Never loosen a check to make a fast route pass.
- Fixing a genuine defect in the port is a separate matter: it follows the
  root `CLAUDE.md` rules ("read upstream first", and the closed-to-modification
  rule for kovan-reviewed functions), not this one.

## Anything ported from OpenMC follows its Python API (HARD RULE)

**Maintainer direction, 2026-12-25:** "anything ported from openmc must follow
python api as closely as possible." Binds `outram-mc-libs` and
`njoy-outram-park-fork`.

- **Names and shape follow `openmc` / `openmc.deplete` / `openmc.data`** (the
  pinned `upstream/openmc`): the same classes, methods, arguments, defaults and
  units as far as Rust allows. A script should read line for line like its
  Python original.
- **The algorithms still follow the C++ source** where OpenMC does the work in
  C++; this rule is about what a caller sees.
- **Where Rust forces a difference** (no keyword arguments, `uom` quantities,
  `Result`, no `dyn`), keep the upstream name and say in the doc comment what
  differs and why.
- **Ported tests are written through that API**, not through internal module
  paths.
- **Here that API is `outrammc`** (see "The short API: `outrammc`").

### The one exception: temperature is set on cells only

**Maintainer direction, 2026-12-27:** "I want material temperatures to be
defined in cell only, not in material", and "this is the only exception,
because I don't want two temperatures, it was confusing when I used OpenMC".

- `openmc::Material` takes no temperature. A region's temperature is
  `openmc::Cell::temperature`; a cell without one takes
  `settings.temperature.default_kelvin`.
- Do not add a second way to set it on the user-facing API. The index-based
  transport material keeps its `temperature_kelvin` field, which lowering
  fills from the cells.
- **In the XML input decks we produce it is the only documented difference**
  from OpenMC's (maintainer, same day: "no where else shld it differ ... in
  terms of the XML input decks produced, not the api"). A temperature is
  written on cells, never on materials; any other difference in a deck is a
  defect. A model the decks cannot express is refused, not written
  approximately.
- Status: being carried out under gh:#2234; `openmc::Material::temperature`
  still exists until its callers are moved.

## The short API: `outrammc` (2026-12-23)

Maintainer: trim the verbosity, make the API read like OpenMC's Python one, and
use it inside the crate too. Use these in new code:

- **Run a CSG k-eigenvalue problem only through `outrammc::Model`**
  (`new(geometry, settings)`, `from_xml` or `from_model_xml`, then `run`, `run_tallied`,
  `run_with_progress` or `run_full`). Every `run*` returns
  `Result<KeffResult, EmptyFissionBank>`; a dead fission source or too many
  lost particles is an `Err`, where OpenMC aborts. The old `run_keff_csg*`
  functions are deleted.
- **Delta tracking:** `run_keff_delta_in`; **bare sphere:** `run_keff`. The
  thread backend is `settings.compute`.
- **Tracking:** `settings.tracking` is `TrackingMode::Hybrid` (default: surface
  tracking, with delta tracking inside `Universe::dh` regions) or `Delta` (the
  whole geometry). Maintainer, 2026-12-23: no separate surface option, and
  every run mode (eigenvalue, fixed source, multigroup) follows it. **Delta
  is not yet fast:** flights still stop at every surface
  (`delta_tracking::handoff`). `set_dh_tracking` takes a `DhTreatment`; only
  `DeltaTracking` runs in the CSG transport, the rest return an error.
- ~~`Model::from_parts` / `from_geometry`~~ **are crate-private since
  2026-12-29 (gh:#2234).** Outside the crate a model is built from an
  `openmc.Geometry` or from XML; `model.materials` may then be replaced.
- **Fixed source and multigroup** also go through `Model`
  (`run_fixed_source`, `run_mg`).
- **Regions:** `inside(i) & outside(j)`, `|`, `!`, then `.tokens()`
  (`geometry::cell`), not hand-written `RegionToken` lists.
- **Constructors:** `SurfaceKind::{x,y,z}_plane / z_cylinder / sphere`,
  `Universe::new`, `RectLattice::new(..).outer(u)`, `HexLattice::new`,
  `Geometry::new`, `Tally::new` (sizes its bins), `KeffSettings::new(..).seed(s)`.

**Choices that depart from OpenMC are settings, off by default** (maintainer,
2026-12-23): `two_body_cap` (gh:#2195), `source_weighting`
(`UniformFissionSite(mesh)`) and `k_normalisation` (`SourceWeight`, OpenMC's
`TODO` at `src/eigenvalue.cpp:75`). The default `KNormalisation::OpenMc`
divides by `n_particles`, so a UFS run without `SourceWeight` carries OpenMC's
bias (gh:#692 measured -10 sigma).

## Deleted legacy paths (2026-12-22, gh:#2150)

Maintainer: once a path is replaced by one tested bit for bit against OpenMC,
delete the old one. Gone, with their environment variables: the legacy scatter
kernels, reaction order, fission-neutron order, at-fission banking (CPU
drivers), independent (n,2n)/(n,3n) secondaries, `sample_other_emission` and
the pre-#463 cross-section details (`OUTRAM_MC_LEGACY_SCATTER_KERNELS`,
`_REACTION_ORDER`, `_FISSION_NEUTRON_ORDER`, `_FISSION_BANKING`,
`_XS_DETAILS`, `OUTRAM_MC_INDEPENDENT_NXN`). Older test docs and V&V records
that say one of these "reproduces the old pin" describe the build they were run
on; to reproduce it now, check out a commit before the deletion.

**Kept:** the physics switches (~~`OUTRAM_MC_NO_TWO_BODY_CAP`~~,
`OUTRAM_MC_ISOTROPIC_CONTINUUM`); `OUTRAM_MC_LEGACY_WW_GAME` and the legacy
equiprobable thermal sampling, whose replacements have no bit-for-bit OpenMC
test; `SpeedTier::Standard`, the oracle for `Fast`; and
`EventFissionBanking::AtFission` on the GPU kernel entry points.

## The two-body energy cap is OFF by default (2026-12-22, gh:#690)

~~CM continuum emission is clamped to the two-body energy bound.~~ Maintainer:
"turn the cap off by default to match openmc". OpenMC applies no clamp, so a
continuum draw can exceed the two-body bound for the evaluation's continuum
`Q` (1.78 % of U-238 MT=91 draws at 1 MeV). No energy is created: the neutron
stays below the elastic limit, and the nucleus is left with less excitation
than the continuum's lower edge. Recorded as OpenMC finding gh:#2195 under
epic gh:#2194, not fixed here. Order of work (maintainer, 2026-12-22):
trustworthiness first, by matching OpenMC; each improvement is added later,
states how it was done, and gets a focused review. `OUTRAM_MC_TWO_BODY_CAP=1` switches the clamp on. This is a
deliberate, maintainer-made exception to "correct physics is the default".
Older V&V numbers for runs with fast neutrons on heavy nuclei were taken with
the clamp on; the ICSBEP residuals have **not** been re-measured.
