# OpenMC v0.16.0 Track-by-Track Parity (arXiv Part II v3 cases)

<!-- vv-unverified-banner -->
> ⚠️ **Unverified until validated.** All code in this workspace is **unverified and untrusted** unless a specific verification & validation (V&V) case demonstrates otherwise. V&V cases are human-reviewed and are intended for journal / arXiv publication — that is the trust workflow. See the workspace `VERIFICATION_AND_VALIDATION.md` and `RESPONSIBLE_USE.md`. Not for nuclear facility operation, reactor control, safety-critical, or licensing decisions.

**Generated:** 2026-12-19T06:49:00Z
**Crate version / commit:** `outram-mc-libs` on `develop` commit `c857ea89c`

## Methodology

Particle-by-particle differential track comparison between OutramMC (`outram-mc-libs`,
`SeedingMode::OpenMc`, the default and only seeding since 2026-12-19 as
`OpenMcSeeding`, `petir::rng::lcg`) and compiled OpenMC `v0.16.0` on the four
benchmark cases from Outram Park arXiv Part II v3 (`arXiv:2609.15258v3`):

1. **Godiva** (`HEU-MET-FAST-001`)
2. **Jemima** (`IEU-MET-FAST-002`)
3. **HST-009 case 1** (`HEU-SOL-THERM-009`)
4. **LCT-008 case 1** (`LEU-COMP-THERM-008`, 35-nuclide model)

For each case, both codes run 20 tracked histories with identical initial settings:

- `seed = 1`, `particles = 50`, `batches = 5`, `inactive = 2`, `generations_per_batch = 1`
- `temperature = {'default': 293.6, 'method': 'nearest'}`
- `ptables = True`, `survival_biasing = False`
- Monochromatic `2.0 MeV` source (`Discrete([2.0e6], [1.0])`), `constraints = {'fissionable': True}`

Each `<case>/openmc_tracks.json` and `<case>/outram_tracks.json` stores the sequence of
`(r, u, E, ev)` states per particle history `id`. `diff_tracks.py` compares each state
by maximum relative difference across position `r`, direction `u`, and energy `E`.

## Provenance

- **OpenMC:** `v0.16.0`, commit `617d35a5063c57796b43428bc401e627d2011046` (Release, GNU 13.3.0, Ninja)
- **Nuclear data:** ENDF/B-VIII.0 HDF5 (`endfb-viii.0-hdf5`, `https://anl.box.com/shared/static/uhbxlrx7hvxqw27psymfbhi7bx7s6u6a.xz`)
- **OpenMC input scripts:** verbatim snapshots under `<case>/openmc_inputs/run_<case>.py`

## Parity Fixes Applied in `c857ea89c`

1. Consume prompt fission `AngleDistribution` energy-bin `prn()` on HDF5 `MT=18`/`MT=19` tables when present (matches `UncorrelatedAngleEnergy::sample`).
2. Skip unused continuum branch-selection `prn()` in `continuum_evaluated_impl` when `branches.len() == 1`.
3. Preserve HDF5 `LevelInelastic` `threshold` and `mass_ratio` on `InelasticLevel` to compute `mass_ratio * (e - threshold)` directly without `awr`/`Q` rounding drift.
4. Call `Nuclide::sample_partial_fission_idx` before `create_fission_sites` (matches OpenMC draw order for multi-MT partial fission such as `U234`).
5. Exclude `S(α,β)` bound copies when advancing the OpenMC URR stream (`urr_seed`).

## Results

Running `python3 crates/outram-mc-libs/verification_and_validation/openmc_tracks_parity/diff_tracks.py`
across all states (including `SurfaceCrossing` and lattice tile edges) with exact
IEEE-754 round-trip formatting (`format!("{x}")` in `openmc_tracks_parity.rs`):

| Case | Exact (`0.0`) | Near (`<= 1e-11`) | Worst near | Above `1e-11` | Notes |
|---|---:|---:|---:|---:|---|
| `godiva` | 16/20 | 4/20 | `8.94e-15` | 0/20 | 20/20 state counts match |
| `jemima` | 9/20 | 10/20 | `9.04e-14` | 1/20 | 20/20 state counts match; `id=[1,1,20]` hits `1.014e-11` at state 88/107 (`de=3.15e-14`) |
| `hst009` | 0/20 | 19/20 | `3.02e-12` | 1/20 | 20/20 state counts match; `id=[1,1,19]` hits `1.065e-11` at state 145/173 (`dr=1.30e-15, de=0.00`) |
| `lct008` | 0/20 | 19/20 | `2.49e-12` | 1/20 | 20/20 state counts match; `id=[1,1,13]` hits `1.260e-11` at state 144/202 (`du=5.02e-15, de=4.85e-16`) |

**How "worst" is measured:** both `diff_tracks.py` and `tests/openmc_tracks_bit_identity_linux.rs`
compute the maximum component-wise relative error over `(r_x, r_y, r_z, u_x, u_y, u_z, E)`
across every state of all 20 histories, using `rel(a, b) = |a - b| / max(|a|, |b|, 1e-30)`.
The `1e-30` floor keeps exact zeros well-behaved, and dividing by an individual component
amplifies small absolute differences when that component is near zero:

- `hst009` worst (`1.067e-11`, `id=[1,1,19]` state 145/173) is on `u_x ≈ 0.000306`
  (`|Δu_x| ≈ 3.26e-15`), while `dr = 1.30e-15` and `de = 0.00`.
- `lct008` worst (`1.260e-11`, `id=[1,1,13]` state 144/202) is on `r_y ≈ 0.00210 cm`
  (`|Δr_y| ≈ 2.6e-14 cm`), while `du = 5.02e-15` and `de = 4.85e-16`.

Here `u = (u_x, u_y, u_z)` is the dimensionless unit flight direction vector (not speed;
speed comes from kinetic energy `E` in eV).

## Root Causes of Remaining 1–4 ULP Drifts

1. **`petir::mathf::RealMath` (`r_cos`, `r_sin`) vs Linux glibc `libm` (`cos`, `sin`):**
   - `godiva`/`hst009` `id=[1,1,8]` `st[0]` (`Start`): `u[1]` differs by **1 ULP**.
   - `jemima`/`lct008` `id=[1,1,3]` `st[0]` (`Start`): `u[2]` differs by **2 ULPs**.
   - Asserted bit-for-bit by the Linux-only test `tests/openmc_bit_drift_is_petir_vs_libm.rs` (OpenMC does not run on native Windows PowerShell).
   - `petir::r_ln` is bit-identical to Linux glibc `f64::ln` across all 20 gen-1 particles `id=1..=20` (also asserted by the same test).
2. **`hst009` `st[1]` (`1–4 ULP` in `d_col`):** OpenMC stores `density * (ao / sum(ao))`, which shifts `F19` and `H1` atom densities by 1 ULP each relative to the raw `ao` literals.
3. **`lct008` `st[2]` (`1–2 ULP` in `SurfaceCrossing` `r`):** IEEE-754 rounding in lattice-frame `r_local = r - offset` / `stream(r, u, d)`.

## Status of Track-Parity Gaps

- **Gap 1 (Thermal `S(α,β)` HDF5 reader + draw parity — closed):** `njoy_outram_park_fork::hdf5::thermal_read::read_thermal_selected` + `ThermalScattering::from_hdf5_thermal` decode `thermal/c_H_in_H2O.h5` (`incoherent_inelastic`, `294K`), and `ThermalScattering::sample` now unconditionally draws `prn(seed)` for the elastic/inelastic split (matching OpenMC `ThermalData::sample_dist`, `src/thermal.cpp:298`) and clamps `mu` to `[-1, 1]`. Runtime dropped ~20× (`48.6 s -> 2.1 s` on `hst009`, `50.0 s -> 3.3 s` on `lct008`).
- **Gap 2 (Surface crossing `NUDGE` — closed):** `BoundaryType::Transmissive` in `geometry/crossing/mod.rs` keeps `r` exact and relies on `on_surface` + the `TINY_BIT` retry in `transport_csg.rs`.
- **Gap 3 (`hst009` nuclide ordering — closed):** `vv::hst009::NUCLIDES` and `MATERIALS[0]` match OpenMC `model.xml` / `summary.h5` (`U234=0, U235=1, U238=2, F19=3, O16=4, H1=5, U236=6`). (Earlier `e3166ea53` had put `U236` at index 2.)
- **Gap 4 (`lct008` lattice crossings — closed):** `Crossing::Lattice` in `transport_csg.rs` emits `TrackEvent::SurfaceCrossing` at the exact lattice edge without a post-record `NUDGE`.

## Reproduce Comparison

```bash
python3 crates/outram-mc-libs/verification_and_validation/openmc_tracks_parity/diff_tracks.py
```
