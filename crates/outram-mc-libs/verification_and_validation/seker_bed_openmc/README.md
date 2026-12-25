# HTR-10 full model: OpenMC reference over the loading heights

**Scope.** `nee_soon`'s `assemble_explicit_triso` (zoned reflector, coolant,
control-rod, irradiation and absorber-ball channels, cone, discharge tube,
explicit TRISO) at N = 9..20, written as `model.xml` by
`htr10_openmc_xml_export` and run in OpenMC 0.16.0 (`617d35a`) twice: with
PETIR answering its maths calls, and with the system libm. Pictures of the
model: `crates/nee_soon/verification_and_validation/htr10_geometry_images/`.

**Method.** 10 000 particles, 5 inactive and 135 active generations, seed 1,
one thread, ENDF/B-VIII.0 HDF5, resonance scattering `rvs`, temperature
`nearest` at 300.15 K, the model's own materials and S(alpha,beta) tables.
Run by `.github/workflows/seker-fingerprint.yml`; the two runs of a height go
one after another on one runner. Per generation: `k`, the collision,
absorption and track-length estimators, the combined estimate (from the fourth
active generation), a SHA-256 of the fission bank and next source, and the
seconds. `openmc_inputs/tally_tap.c` reads the per-batch estimators before
OpenMC clears them in inactive batches.

**The export** is re-read and its material compared with the assembled model at
400 000 points on every run of the exporter.

~~**OutramMC does not yet match on this model**~~ **CORRECTED 2026-12-25:** it
matches bit for bit at N = 12
(`../pebble_ladder_2231/README.md`, step 4). The mismatch was an OpenMC defect:
it misreads `~(a | b c)`, which the exported `model.xml` used for the
control-rod and absorber-ball slots.

**The results below were computed on that misread geometry.** They are what
OpenMC gave for the old `model.xml`, not `k` of the assembled model, and they
are not a reference until the 24 runs are repeated with the fixed exporter.
(The exporter's 400 000-point check could not catch this: it re-reads the file
with our reader, not OpenMC's.)

The earlier uniform-reflector bed deck and its records were deleted on
2026-12-25 (maintainer); git history keeps them.

## Results (2026-12-25, Actions run 51697427834, commit 9624f629b)

Combined `k` of 135 active generations; errors and differences in pcm. All 24
runs completed. Runners: 4 logical cores, one thread used, 15 GB RAM, Linux,
CPU only (kernel in each `records/Nxx/hardware.txt`); the CPU model differs
between heights, so compare times only within a row.

| N | PETIR maths | system libm | libm − PETIR (σ) | transport s, PETIR | transport s, libm | CPU |
|---|---|---|---|---|---|---|
| 9 | 0.88133 ± 78 | 0.87916 ± 80 | -217 (-1.9) | 1532 | 1500 | AMD EPYC 9V74 80-Core Processor |
| 10 | 0.92285 ± 80 | 0.92351 ± 83 | +66 (+0.6) | 1501 | 1490 | AMD EPYC 9V45 96-Core Processor |
| 11 | 0.96001 ± 98 | 0.96022 ± 85 | +21 (+0.2) | 1318 | 1318 | AMD EPYC 9V45 96-Core Processor |
| 12 | 0.99405 ± 88 | 0.99322 ± 78 | -84 (-0.7) | 1381 | 1402 | Intel(R) Xeon(R) 6975P-C |
| 13 | 1.02260 ± 85 | 1.02464 ± 88 | +204 (+1.7) | 2036 | 2034 | AMD EPYC 7763 64-Core Processor |
| 14 | 1.04728 ± 86 | 1.04838 ± 90 | +110 (+0.9) | 1388 | 1408 | Intel(R) Xeon(R) 6975P-C |
| 15 | 1.07262 ± 79 | 1.07151 ± 90 | -110 (-0.9) | 1332 | 1295 | AMD EPYC 9V45 96-Core Processor |
| 16 | 1.09262 ± 85 | 1.09123 ± 72 | -139 (-1.2) | 1914 | 1911 | INTEL(R) XEON(R) PLATINUM 8573C |
| 17 | 1.11187 ± 87 | 1.11133 ± 83 | -54 (-0.4) | 1922 | 1919 | INTEL(R) XEON(R) PLATINUM 8573C |
| 18 | 1.12836 ± 91 | 1.12789 ± 90 | -47 (-0.4) | 1984 | 1946 | INTEL(R) XEON(R) PLATINUM 8573C |
| 19 | 1.14539 ± 86 | 1.14328 ± 86 | -211 (-1.7) | 1710 | 1706 | AMD EPYC 9V74 80-Core Processor |
| 20 | 1.15771 ± 83 | 1.15817 ± 92 | +47 (+0.4) | 2193 | 2045 | AMD EPYC 7763 64-Core Processor |

**PETIR maths against system libm.** The two are different random walks: the
initial source already differs (`source 0`), so no bank or generation line is
identical at any height. The `k` differences are within statistics
(χ² = 14.1 over 12 heights). ~~**The PETIR-maths values are the reference**,
because OutramMC uses PETIR's maths.~~ (Misread geometry, above.)

**Every value** is in `k_every_generation.csv` (all 140 generations of all 24
runs: `k`, collision, absorption, track length, combined from the fourth active
generation, seconds); the bank fingerprints are in `records/Nxx/`.
`openmc_reference.csv` is the summary. `model_xml.sha256` holds the SHA-256 of
`model.xml` for each N, exported in a cloud container from the same commit (the
runners' files were not kept). The N = 12 export reproduced the runner's source,
banks and `k` for the three batches rerun there.

**Pin:** `tests/htr10_full_openmc_reference.rs` holds the 12 PETIR-maths
combined `k` and checks the records against them. **It does not run OutramMC**, and
the values are those of the misread geometry (above; gh:#2231).
