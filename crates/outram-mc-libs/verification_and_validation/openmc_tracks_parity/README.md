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
across all states (including `SurfaceCrossing`):

| Case | Exact (`0.0`) | Near (`<= 1e-11`) | Worst near | Diverged (`> 1e-11`) | Notes |
|---|---:|---:|---:|---:|---|
| `godiva` | 12/20 | 8/20 | `9.08e-15` | 0/20 | Full track parity |
| `jemima` | 5/20 | 14/20 | `9.04e-14` | 1/20 | Gap 2 removed transmissive `NUDGE`; lone remaining particle (`id=[1,1,20]`) has 107/107 states matching through state 87 and hits `1.014e-11` at state 88 |
| `hst009` | 0/20 | 0/20 | — | 20/20 | `c_H_in_H2O.h5` now decoded in ~2.1 s (down from 48.6 s); `id=[1,1,4]` matches 14 consecutive states bit-for-bit (`dr = 0`) into the thermal region (`9.46 eV`), where `E_out` diverges (`9.083` vs `1.755 eV`); other histories still show `dr ~ 1.5e-6..2e-5` in the URR region (`du = 0, de = 0`) |
| `lct008` | 0/20 | 0/20 | — | 20/20 | Lattice crossings now emit `TrackEvent::SurfaceCrossing` (gap 4); `id=[1,1,4]` matches 39 states (`du = 0, de = 0`) with first `dr ~ 5.7e-11..4.7e-10` from the `NUDGE = 1e-9 cm` applied after recording a lattice crossing |

## Status of Track-Parity Gaps

- **Gap 1 (Thermal `S(α,β)` HDF5 reader — implemented):** `njoy_outram_park_fork::hdf5::thermal_read::read_thermal_selected` + `ThermalScattering::from_hdf5_thermal` decode `thermal/c_H_in_H2O.h5` (`incoherent_inelastic`, `294K`). Runtime dropped ~20× (`48.6 s -> 2.1 s` on `hst009`, `50.0 s -> 3.3 s` on `lct008`). Remaining thermal `E_out` mismatch at `state[14]` on `hst009` `id=[1,1,4]` is open for follow-up.
- **Gap 2 (Surface crossing `NUDGE` — closed for transmissive surfaces):** `BoundaryType::Transmissive` in `geometry/crossing/mod.rs` keeps `r` exact and relies on `on_surface` + the `TINY_BIT` retry in `transport_csg.rs`.
- **Gap 3 (`hst009` nuclide ordering — closed in `e3166ea53`):** `vv::hst009::NUCLIDES` follows OpenMC's first-appearance order (`U236` at index 2). The remaining `dr ~ 1.5e-6..2e-5` URR-range drift on `hst009` is open for follow-up.
- **Gap 4 (`lct008` lattice crossings — implemented):** `Crossing::Lattice` in `transport_csg.rs` now records `TrackEvent::SurfaceCrossing` at the exact lattice edge before nudging into the next tile. Removing the post-record `NUDGE` on `Crossing::Lattice` would clear the remaining `5.7e-11..4.7e-10` position offset.

## Reproduce Comparison

```bash
python3 crates/outram-mc-libs/verification_and_validation/openmc_tracks_parity/diff_tracks.py
```
