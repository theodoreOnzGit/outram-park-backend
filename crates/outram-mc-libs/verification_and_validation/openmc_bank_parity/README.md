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

## Results (2026-12-22): bit-identical with the maths library held fixed

`openmc_inputs/petir_libm_shim.rs` (test-only, `LD_PRELOAD`) answers OpenMC's
`cos` / `sin` / `exp` / `log` / `pow` with PETIR. References:
`openmc_*_petir_libm.txt`. This crate now runs from the committed ACE files
through `Nuclide::from_ace`, each batch starting from OpenMC's source sites, so the test asserts by default (it
skips only when `reference-data/ace` is not fetched).

| quantity | bit-identical |
|---|---|
| source, fission banks of batches 1-3, combed sources | every site |
| `k_generation`, 10 batches, and the combined k | all |
| batch-1 collision / absorption / track-length k | all |
| batch-1 tally sum and sum_sq | all 16 (normalised as OpenMC does, `v * (1.0 / 200)`) |

Against OpenMC as built (glibc) the worst relative difference is at round-off
(1.1e-15 in batch 1, 3.0e-13 by batch 3).

**Three differences found and removed on the way**, each traced against an
OpenMC 0.16.0 build with its flights and absorptions printed:

1. Absorption: OpenMC adds the non-redundant reactions one at a time, so
   (n,p)/(n,a) come from their levels; the HDF5 route added the separately
   rounded lumps MT=103-107 (739 of 770 absorptions differed, up to 4e-14).
2. Unresolved range, competing inelastic: U-235 (`ILF=4`) now reads the MT=4
   table (was the sum of the levels, 6e-13 in the total), and U-238
   (`ILF=51`) interpolates as `(1-f) y0 + f y1` (1 ulp).
3. `from_ace` itself (160 bank sites against 178): it takes ESZ's total where
   OpenMC re-sums, drops the isotropic prompt-fission angle table OpenMC draws
   for, and evaluates levels from `awr` and Q. `from_ace` now follows
   OpenMC in all of these (maintainer, 2026-12-22: one algorithm), and shares
   `ace_cross_sections` with `from_hdf5`. Every ACE-route number moves.

The 2026-12-19 record below is history; its ~~ACE route does not agree~~ and
~~batch 2 and 3 differ~~ findings are resolved.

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

## OpenMC's k bookkeeping and combined estimator over 10 batches (gh:#2150, 2026-12-20)

**Question.** With OpenMC's eigenvalue bookkeeping as this crate's default
(track-length generation k, fission sites banked with OpenMC's `keff`, OpenMC's
mean and standard deviation), does a longer run stay on OpenMC's path, and does
the combined collision/absorption/track-length estimate agree?

### Methodology

- **Case, data, OpenMC build:** as above, but **10 batches, 2 inactive**.
- **OpenMC:** `openmc_inputs/dump_combined.py` writes `openmc_combined.txt`:
  each batch's `k_generation`, the raw global tallies, and the combined
  estimate from `openmc_get_keff` (through `openmc.lib`), all as bit patterns.
- **This crate:** `CsgPowerIteration::step` for 10 batches; each report's `k`
  and, at the end, `CsgPowerIteration::k_combined` (`OpenMcKeff::combined`, a
  port of `openmc_get_keff` with its operation order).
- **Test:** `godiva_k_generation_and_combined_k_match_openmc_over_10_batches`
  in `tests/openmc_bank_parity_2150.rs`. Gates: every generation's k within
  1e-12 relative and the combined k within 1e-12 (its σ within 1e-10); the
  per-batch ulp differences are pinned exactly.

### Results

| batch | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 |
|---|---|---|---|---|---|---|---|---|---|---|
| k_gen, ours − OpenMC (ulp) | 0 | 1 | 10 | 5 | 2 | 2 | 3 | 0 | 2 | 0 |

Worst relative difference 1.21e-15. Combined estimate:

| | k | σ |
|---|---|---|
| OpenMC | 0.973690089906957712 | 0.0336226605668110481 |
| ours | 0.973690089906952827 | 0.0336226605668090289 |
| relative difference | 5.0e-15 | 6.0e-14 |

The remaining ulps are the 1-2 ulp direction drift of PETIR `cos`/`sin`
against glibc, carried from batch to batch through the banks; they are
round-off and within the workspace's 1e-9 code-to-code allowance (flagged here
for review, as that rule asks).

**Two port defects found, each by tracing one history against OpenMC's track
file** (`settings.track`) at the first batch whose bank differed:

1. **Batch 4, U-234 at 73.2 keV.** Before the fix k_gen differed by 1.8e12
   ulp (0.11 relative). Our history matched OpenMC's track through 14
   collisions, then scattered elastically where OpenMC took MT=51. Both codes'
   URR cross sections agreed; the stream was one draw apart. Cause: OpenMC's
   `sample_fission` takes the first fission reaction **without a draw** when the
   nuclide is inside its probability tables (`use_ptable`,
   `src/physics.cpp:594`); ours always drew one for a partial-fission nuclide
   (U-234 carries MT=19/20/21/38). Fixed: no draw when `needs_urr_draw(e)`.
2. **Batch 5, U-235 (n,2n) at 7.40 MeV.** Same outgoing energy and direction
   on both sides; the next flight differed (9.56 cm against OpenMC's 0.97 cm).
   Cause: OpenMC makes the extra neutrons of an integer-yield reaction **copies
   of the primary** (`p.create_secondary(p.wgt(), p.u(), p.E(), ..)`,
   `src/physics.cpp:1195`) with no draw; ours drew each from the MF=6 law
   (gh:#192, 2026-09-13). OpenMC's copy is now the default for (n,2n) and
   (n,3n); `OUTRAM_MC_INDEPENDENT_NXN=1` restores the independent draws.

The predictions written before each fix (no draw on U-234 in the URR range;
copying the (n,2n) secondary) were that the trace would then follow OpenMC
past that collision. Both held, and after the second fix all 10 batches agree.

**Not covered:** MT=5 (non-integer yield; OpenMC scales the weight, this crate
emits a sampled count of independent neutrons) does not occur in this run and
is still this crate's own treatment.

## Long free runs (2026-12-22, gh:#2150)

No restart from OpenMC's sites: each code starts from the same source and
every fission site of every batch is compared (`OPENMC_FREERUN`, OpenMC
0.16.0 with PETIR's maths, this workspace's data, DBRC not compared).

| Case | Particles x batches | Result |
|---|---|---|
| Godiva | 20000 x 30 | every batch bit-identical |
| Jemima (IEU-MET-FAST-002) | 20000 x 30 | every batch bit-identical |
| LEU-COMP-THERM-008 case 1 | 5000 x 20 | every batch bit-identical |
| HEU-SOL-THERM-009 case 1 | 5000 x 20 | every batch bit-identical |
| FHR TRISO pebble | 500 x 12 | every batch bit-identical |

Godiva was run before the two fixes below and with the two-body cap switched
off; neither fix touches its reactions, but it has not been re-run.

What they found, which the 200-particle tests had not: a non-integral yield
(MT=5) must multiply the weight; an isotropic reaction (`LAND = 0`) spends two
draws, not one; and the surface is cleared at every collision.

