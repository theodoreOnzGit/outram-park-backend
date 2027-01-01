# ICSBEP suite: outram-mc against OpenMC, code to code

Every model in [`mit-crpg/benchmarks`](https://github.com/mit-crpg/benchmarks)
(MIT licence, submodule `upstream/mit-crpg-benchmarks` at `ba41bee5`) is run
on outram-mc and on OpenMC by `crates/outram-mc-libs/tests/icsbep/` and
compared **bit for bit**. Research, education and V&V only.

~~Each model is also one ignored test holding OpenMC's own result, passing
within 3 sigma (`heu.rs`, `ieu.rs`, `leu.rs`, `other.rs`, `pu.rs`,
`icsbep.yml`).~~ **REMOVED 2026-12-28** (maintainer): the full-length bit
parity below runs the same models with the same histories. Its method and
results are kept under "Statistical comparison" as the record against OpenMC
on the system `libm`, which the bit comparison does not use.

## Run it

```bash
git push -f origin develop:ci-run/icsbep-full/develop     # full length, 394 models
git push -f origin develop:ci-run/icsbep-parity/develop   # 10 x 100 histories
```

The target needs the `icsbep-suite` feature and every test is `#[ignore]`d, so
no ordinary test run builds or starts it. `OUTRAM_ICSBEP_PLOTS=<folder>` with
`every_model_translates` draws x-y and x-z slices of each model as built.

## Bit parity (gh:#2197)

The short form: `tests/icsbep/parity.rs`. Run it from any branch:

```bash
git push -f origin develop:ci-run/icsbep-parity/develop
```

### Method

| | |
|---|---|
| Models | 394: the 380 below, the 13 cases of the four benchmarks left out of them, and the archived deck `leu-comp-therm-008/openmc/case-1/original` |
| Histories | 10 batches of 100 particles, seed 1, one thread |
| Data | the HDF5 library below, on both sides |
| Maths | OpenMC run with PETIR answering its maths calls (`reference-data/ace/openmc-bit-parity/shim/src/lib.rs`, preloaded) |
| Restart | each of our batches starts from OpenMC's source sites |
| Compared, bit for bit | every track state (position, direction, energy); the fission bank (position, direction, energy, weight, delayed group, parent, order); `k`; the next source |
| Not compared | cross sections and distances along the path; tallies; reaction chosen, except through its effects above; the source before batch 1 (reported separately, not transport) |
| Pass | every compared number identical |

### Results (2026-12-23)

**394 of 394 identical**, commit `684a165e2`, GitHub Actions run 51353423562.
Per model: [`parity.tsv`](parity.tsv). Hardware: GitHub `ubuntu-latest`
runners, 4 logical cores, 15 GB RAM, CPU only.

~~393 of 393.~~ **CORRECTED 2026-12-23:** the archived deck had been left out
as having no geometry. It has one, `geometry_orig.xml`, and its water has no
S(a,b) table.

What this does not show: 1000 histories per model reach only part of each
code's branches, so a rarer difference can remain. It is a comparison with
OpenMC, not with experiment.

Differences found on the way to this result, all fixed:

| First seen in | Cause |
|---|---|
| angle tables, `C0`, densities | angle-table handling, carbon isotope order, density rounding |
| LAW=66 reactions | n-body phase space sampled from a table instead of analytically |
| 1 ulp in `k` | interpolation order of nu |
| `heu-comp-inter-003` case 3 | URR band redrawn for a secondary at a cached energy |
| `mix-comp-fast-001` | the angle drawn before choosing between two energy distributions |
| `heu-sol-therm-042` case 5 | fission bank not capped at 3 x particles |
| `pu-met-fast-021` case 2 | O-17 missing from the BeO thermal table in our translator |
| `pu-met-fast-023` case 1 | a near-pole elastic velocity renormalised, changing the energy |
| `pu-met-fast-008` | Th-232 correlated prompt fission sampled as uncorrelated (also Pa-231, Pa-233) |

~~One known departure that no model here has reached: OpenMC stops sampling sites
once the bank is full, we sample and then truncate.~~ **CORRECTED 2026-12-23:**
we now stop as OpenMC does. Checked by running 132 models with 20 particles,
where 6 filled the bank of 60: all 132 identical, the 6 included
(`physics::transport_csg::scored_step_tests::a_full_fission_bank_keeps_the_first_sites`
pins it). ~~Our source before batch 1
uses a fixed 2 MeV.~~ **CORRECTED 2026-12-23:** the initial source is now
OpenMC's (position, direction, Watt energy).

## Full-length bit parity, free-running (gh:#2201)

**Methodology.** 394 models (the four left out below included), 10 000 histories,
25 inactive + 100 active batches, seed 1. Nothing is handed from OpenMC to us:
each side samples its own source and runs all 125 batches. Compared per batch,
bit for bit: generation `k`, and a SHA-256 of every fission-bank and next-source
site. The reference is OpenMC v0.16.0 (`617d35a`), one thread, with PETIR
answering its maths calls, so the claim is parity with **that** build, not with
OpenMC on the system `libm`. Pass criterion: every batch identical. Code:
`tests/icsbep/full.rs`.

**Result, 2026-12-23, commit `6a07812b6`: 394 of 394 identical**
([run 51426890306](https://github.com/theodoreOnzGit/outram-park-backend/actions/runs/51426890306)).
GitHub `ubuntu-24.04` runners, 4 logical cores and 15 GB each (AMD EPYC
7763 / 9V45 / 9V74, Intel Xeon 6973P-C / 6975P-C), 12 shards. The first full run
had 38 models differing.

**What it does not show.** One seed; `k` and the fission sites only (no user
tallies); and it compares the two codes, not either with experiment.

**The stored references** (`reference-data/ace/openmc-bit-parity/references`)
hold per-batch `k`, the global tally sums and the combined `k`, so later
statistical V&V (optimisations, delta tracking) can be compared against them
without re-running OpenMC.

```bash
git push -f origin develop:ci-run/icsbep-full/develop   # all 394, on Actions
```

## Statistical comparison (test removed 2026-12-28)

### Which models

380 model folders. Left out because this crate already runs them elsewhere:
`heu-met-fast-001` (Godiva), `ieu-met-fast-002` (Jemima), `heu-sol-therm-009`,
`leu-comp-therm-008`. These are the upstream authors' models; they have not been
checked here against the ICSBEP handbook. **The suite compares the two codes,
not either code with experiment.**

## Method

Fixed before the full comparison was run.

| | both codes |
|---|---|
| Data | openmc.org ENDF/B-VIII.0 HDF5 library, `uhbxlrx7hvxqw27psymfbhi7bx7s6u6a.xz`, sha256 `200cc6b97aa8cacc3f70ebc169bb91cf39381875fc80fb91ec5d84292da9b970` |
| Histories | 10 000 per batch, 25 inactive + 100 active (not the models' own counts) |
| Temperature | 293.6 K, nearest table (294 K) |
| Geometry, materials, source box | the model's XML |
| Natural carbon (`C0`) | split into C12 0.9893 and C13 0.0107, since VIII.0 has no C0 |

| Resonance elastic scattering | on (`rvs`); this is outram-mc's default, and the driver sets it in OpenMC |

~~The pins were run with resonance scattering off in OpenMC.~~ **CORRECTED
2026-12-23:** all 380 were regenerated with it on. It is what had put two cases
outside 3 sigma (outram-mc against the old pins, then against OpenMC with it on):

| Model | OpenMC off (old pin) | OpenMC on (new pin) | outram-mc | outram-mc minus new pin |
|---|---|---|---|---|
| heu-sol-therm-042 case 4 | 0.99989 ± 0.00084 | 1.00264 ± 0.00077 | 1.00403 ± 0.00076 | +139 pcm, +1.3 sigma |
| heu-met-fast-003 case 4 | 0.99254 ± 0.00078 | 0.99515 ± 0.00076 | 0.99666 ± 0.00073 | +151 pcm, +1.4 sigma |

Across all 380, new pin minus old has mean +4 pcm and median -11 pcm; one model
differs by more than 3 sigma of the two runs (`pu-sol-therm-003` case 1, +397
pcm, +3.2 sigma), about what chance gives.

~~Where a model gives no `box` source, outram-mc samples over the extent of the
bounded surfaces and OpenMC uses its default point source.~~ **CORRECTED
2026-12-23:** both use OpenMC's default, a point source at the origin.

**Pass:** `|k - k_OpenMC| <= 3 * sqrt(sigma^2 + sigma_OpenMC^2)` on the combined
estimator. Over 380 cases about one is expected to exceed this by chance. A
failure is a finding to investigate, not a threshold to widen.

The pins (`pins.tsv`: combined, collision, track-length and absorption k, and
leakage) come from OpenMC v0.16.0, commit `617d35a`, the binary in
`upstream/openmc/prebuilt/`, seed 1. The driver is
[`openmc_inputs/run_openmc.py`](openmc_inputs/run_openmc.py). To regenerate:

```bash
python3 openmc_inputs/run_openmc.py run --openmc <openmc> --xs <cross_sections.xml> --work <dir>
```

The driver's core, inline:

```python
for tag, value in (("run_mode", "eigenvalue"), ("particles", 10000),
                   ("inactive", 25), ("batches", 125), ("seed", 1),
                   ("temperature_default", 293.6), ("temperature_method", "nearest")):
    ET.SubElement(root, tag).text = str(value)   # settings.xml
subprocess.run([openmc], cwd=work, env={"OPENMC_CROSS_SECTIONS": xs, ...})
```

## Geometry pictures

Drawn from the assembled outram-mc geometry, one x-z slice per benchmark:
`geometry/xz_sheet_1.png` to `_4.png`, plus the U233 pin lattice from above.
Dimensions were not checked against the handbook. IEU-MET-FAST-001 shows a few
overlap pixels, not yet traced.

## Defects the suite found while being built

1. **HDF5 totals included MT=901** (damage energy, flagged redundant), so H-1
   read 5.5e7 b at 0.0253 eV and histories barely moved. Fixed: flagged
   reactions are dropped as OpenMC drops them (`hdf5_read.rs`,
   `is_derived_quantity`). Affected `Nuclide::from_hdf5` with official
   libraries only.
2. **The HDF5 thermal reader had no elastic scattering**, so Be, graphite, BeO
   and polyethylene had none. Added: coherent (Bragg) and analytic incoherent
   elastic, after OpenMC's `secondary_thermal.cpp`.
3. **No neutron energy cutoff** (2026-12-23): `leu-sol-therm-003` cases 2 and 4
   hung. The continuous H-in-H2O law can give a negative outgoing energy, which
   OpenMC kills (`src/physics.cpp:79`); we carried it into the free-gas target
   sampler, whose rejection loop then never accepted (seen at E = -2.4e-6 eV on
   O-16). Fixed by porting the cutoff into every transport driver. With it both
   cases run in about 17 s: case 2 +85 pcm (+0.6 sigma), case 4 -194 pcm (-1.6
   sigma), Intel Xeon @ 2.30 GHz, 4 logical cores, 15 GB RAM.

## Results

**OpenMC side (2026-12-23): complete, 380 of 380 models ran**, with resonance
scattering on. Hardware: Intel Xeon @ 2.30 GHz, 4 logical cores, 15 GB RAM,
Ubuntu 24.04.5, CPU only.

**outram-mc side: 380 of 380 within 3 sigma** (commit `ca82b52bc`, GitHub
Actions run 51339606027, 2026-12-23; per model:
[`statistical.tsv`](statistical.tsv)). Hardware: GitHub `ubuntu-latest`
runners, Intel Xeon 6973P-C, 4 logical cores, 15 GB RAM, CPU only; 3.9 hours
of transport summed over the 12 jobs.

| outram-mc minus OpenMC, 380 models | |
|---|---|
| Mean | +16 pcm |
| Median | +12 pcm |
| Positive | 203 of 380 |
| Mean squared difference in sigmas | 1.04 (1 expected from noise) |
| Beyond 2 sigma | 18 (about 17 expected) |
| Largest | `leu-sol-therm-003` case 5, -326 pcm, -3.0 sigma |

The mean difference in sigmas is +0.14, about 2.8 standard errors from zero,
so a small positive offset of order 15 pcm is possible; it has not been
traced.

~~Eight cases run while building the suite had a mean squared difference in
sigmas of 2.1.~~ Those were against the pins without resonance scattering.
