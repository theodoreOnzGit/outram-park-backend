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
| `jemima` | 4/20 | 3/20 | `1.73e-14` | 13/20 | All 20/20 collisions match; `SurfaceCrossing` differs only by `NUDGE = 1e-9 cm` (`du = 0, de = 0`) |
| `hst009` | 0/20 | 0/20 | — | 20/20 | `du = 0, de = 0` down to `< 10 eV`; `U236` nuclide index order shifts `urr_xi` (`dr ~ 1e-6..2e-4 cm`), then thermal `S(α,β)` diverges |
| `lct008` | 0/20 | 0/20 | — | 20/20 | Fast/epithermal collisions match down to `< 10 eV`; lattice edge crossings not emitted as `SurfaceCrossing`, and thermal `S(α,β)` diverges |

## Known Remaining Gaps

1. **Thermal `S(α,β)` HDF5 reader:** `Nuclide::from_hdf5` does not yet decode `thermal/c_H_in_H2O.h5` (inelastic grid up to `10.0 eV`); the trace fell back to `reference-data/endf/tsl-HinH2O.endf`, causing divergence for `E < 10 eV` in `hst009` and `lct008`.
2. **Surface crossing nudge:** `transport_csg.rs` applies `NUDGE = 1.0e-9 cm` on surface crossings (`dr ~ 1e-9 cm` vs OpenMC exact surface coordinates).
3. **`hst009` nuclide ordering:** `vv::hst009::NUCLIDES` places `U236` at index `11`, while OpenMC `summary.h5` orders material 0 nuclides first (`U236` at index `6`), shifting `urr_xi(nuclide_idx, urr_seed)`.
4. **`lct008` lattice crossings:** OpenMC records `SurfaceCrossing` states at lattice tile edges (`Crossing::Lattice`); OutramMC does not emit `TrackState::SurfaceCrossing` for them.

## Reproduce Comparison

```bash
python3 crates/outram-mc-libs/verification_and_validation/openmc_tracks_parity/diff_tracks.py
```
