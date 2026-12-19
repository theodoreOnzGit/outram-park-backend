# Bank parity with OpenMC v0.16.0 after one batch (gh:#2150)

**Question.** After a k-eigenvalue batch, are this crate's source sites,
fission bank and combed source the ones OpenMC makes, bit for bit?

## Methodology

- **Case:** Godiva (HEU-MET-FAST-001), bare sphere r = 8.7407 cm, U-234/235/238
  at the ICSBEP atom densities (normalised as OpenMC does, `sum * ao/sum(ao)`),
  293.6 K, vacuum boundary.
- **Settings, both codes:** seed 1, 200 particles, 3 batches (1 inactive), 2 MeV
  source uniform in the bounding box kept where fissionable, ptables on,
  survival biasing off, one thread. This crate uses OpenMC seeding (the default).
- **Data, shared:** NJOY2016's 293.6 K ACE
  (`reference-data/ace/reference-njoy/endf-b-viii.0/293.6K`), converted to
  OpenMC `.h5` by `openmc_inputs/mklib.py` (`openmc.data.IncidentNeutron.from_ace`).
  OpenMC reads the `.h5`; this crate reads the same `.h5` with
  `Nuclide::from_hdf5`. No 0 K table, so no resonance scattering on either side.
- **OpenMC:** v0.16.0, commit `617d35a` (built from source, GCC, Release).
  `openmc_inputs/dump_banks.py` runs it through `openmc.lib` and writes
  `openmc_banks.txt`: the source bank before batch 1 and, after each batch,
  the fission bank (after `sort_bank`) and the source `synchronize_bank` combed
  from it. Floats are written as their bit patterns.
- **This crate:** `CsgPowerIteration::with_bank_capture`, `source_sites`,
  `fission_bank` (new, gh:#2150; capture draws no random number, checked).
- **Test:** `tests/openmc_bank_parity_2150.rs`, with
  `OPENMC_BANK_PARITY_LIB=<dir of mklib.py's lib/>`. Without it the test runs
  the ACE route, prints, and asserts nothing.

To regenerate: `python3 mklib.py <ACE dir>`, then
`OPENMC_CROSS_SECTIONS=lib/cross_sections.xml python3 dump_banks.py`.

**Prediction, written before the first run:** batch 1 identical; batch 2 site
counts differ because OpenMC banks with its track-length k (`simulation::keff`),
this crate with its previous-generation collision k.

## Results (2026-12-19, x86_64 Linux, one thread)

| bank | ours | OpenMC | bit-identical | worst relative difference |
|---|---|---|---|---|
| (2) source before batch 1 | 200 | 200 | 193 | 2.3e-16 |
| (5, 7) fission bank, batch 1, sorted | 178 | 178 | 145 | 8.9e-15 |
| (10, 11) combed source after batch 1 | 200 | 200 | 166 | 8.9e-15 |
| fission bank, batch 2 | 233 | 255 | — | — |
| fission bank, batch 3 | 219 | 189 | — | — |

- **Batch 1 agrees.** Every site has OpenMC's parent history, order within it
  and delayed group, and the comb picks the same sites. The sites that are not
  bit-identical start from a 1-2 ulp direction difference: PETIR's `cos`/`sin`
  against glibc's, the drift `tests/openmc_bit_drift_is_petir_vs_libm.rs` pins
  on the tracks. Library code stays on PETIR, so this is the expected floor.
- **Batch 2 disagrees, as predicted.** OpenMC's batch-1 k is 0.750437
  (track-length, `statepoint.3.h5`), ours 0.791534 (collision). OpenMC's
  `nu_t` is 5.5 % higher and its bank 255 against 233. Matching it means
  banking with OpenMC's `simulation::keff` (track-length k while inactive, the
  running mean once active), a change to kovan-reviewed drivers that waits for
  the maintainer.
- **The ACE route does not agree even in batch 1:** `Nuclide::from_ace` on the
  same ACE gives a batch-1 bank of 160 against 178. `from_ace` and
  `from_hdf5` build different transport nuclides from one evaluation; not yet
  located.

**Numbers to quote:** the batch-1 rows. Batches 2 and 3 measure the k
normalisation difference, not the banking.

## Batch-1 k estimators, tally sums and state point (gh:#2151, items 8, 12, 13)

**Method.** `openmc_inputs/dump_batch1.py` runs the same deck as one
batch with **0 inactive**, so batch 1 is accumulated, plus one tally (energy
filter `[1e-5, 1e5, 1e6, 1e7, 2e7]` eV; `flux`, `nu-fission`) and a state
point after batch 1. It writes `openmc_batch1.txt` (bit patterns): the raw
global tallies (`openmc_global_tallies`: `sum` is the batch value over the
source weight 200), the tally's `sum`/`sum_sq`, and from `statepoint.1.h5`
`k_generation`, the source bank and the tally read back. Ours:
`ExtraScoring::with_k_estimators()` (new, opt-in, mirrors OpenMC's
`keff_tally_collision` / `_absorption` / `_tracklength`, summed per history
and added at its end) and the same tally, through
`CsgPowerIteration::step_scored`; our `StatePoint` is filled from the run.
Test: `tests/openmc_bank_parity_2150.rs`,
`godiva_batch1_estimators_tallies_statepoint_match_openmc`.

**Prediction (before the run):** agreement to round-off, not every value
bit for bit; the absorption estimator (fewest terms) likeliest identical.

**Results (2026-12-19, OpenMC 0.16.0 `617d35a`, x86_64 Linux, one thread, `.h5` route):**

| quantity | OpenMC | ours | bit-identical |
|---|---|---|---|
| (8) k collision | 0.806564 | 0.806564 | yes |
| (8) k absorption | 0.914060 | 0.914060 | no, rel 2.7e-15 |
| (8) k track length | 0.750437 | 0.750437 | yes |
| (12) tally sum, sum_sq (16 values) | | | 12; flux in bins 0 and 2 off by 1-3e-16 |
| (13) `k_generation[0]` | 0.750437 | 0.750437 | yes |
| (13) state-point source (200) | | | 166, worst 8.9e-15 (the comb above) |
| (13) state-point tallies | | | equal OpenMC's in-memory tallies bit for bit |

The prediction held on the size and missed on which estimator: absorption
is the one not identical. Its cause is not located; the leading hypothesis
(not tested) is the 1-2 ulp direction drift above moving one absorption by
an ulp. Accumulating the estimators leaves `k` bit-identical (asserted).
Our `StatePoint` is compared field by field; its HDF5 bytes are not
compared with OpenMC's file. On the ACE route every quantity differs at
percent level, as the banks do.
