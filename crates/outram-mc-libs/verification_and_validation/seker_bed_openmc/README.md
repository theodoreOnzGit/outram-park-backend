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
The 2026-12-25 results below were run in a cloud container
(`.github/workflows/seker-fingerprint.yml` ran the superseded ones). Per generation: `k`, the collision,
absorption and track-length estimators, the combined estimate (from the fourth
active generation), a SHA-256 of the fission bank and next source, and the
seconds. `openmc_inputs/tally_tap.c` reads the per-batch estimators before
OpenMC clears them in inactive batches.

**The export** is re-read and its material compared with the assembled model at
400 000 points on every run of the exporter. **Each height's `model.xml` is
committed** in `models/N09.model.xml.gz` to `N20` (hashes of the unpacked files
in `model_xml.sha256`), written by:

```bash
cargo run --release -p nee_soon --example htr10_openmc_xml_export -- model.xml N
```

Both codes read that one file. It is generated from the Rust geometry, not
written by hand, so this comparison tests the transport, tallies and data
handling, not the geometry model itself.

## Results (2026-12-25): OutramMC is bit for bit with OpenMC at all 12 heights

`model.xml` exported at `cca5d4f7d`; OutramMC is
`examples/seker_bed_xml_keff.rs` built at `2b3c1c78c`; OpenMC 0.16.0
`617d35a` with the PETIR shim. **Every `source`, `k`, `fission`, `next` and
`gen` line is identical (560 per height, 140 generations)**, so banks,
estimators and combined `k` agree to the last bit. Combined `k` of 135 active
generations; errors in pcm.

| N | OpenMC, PETIR maths | OutramMC | transport s, OpenMC | transport s, OutramMC | ratio |
|---|---|---|---|---|---|
| 9 | 0.88108 ± 93 | 0.88108 ± 93 | 2123 | 2157 | 1.016 |
| 10 | 0.92315 ± 90 | 0.92315 ± 90 | 2173 | 2198 | 1.011 |
| 11 | 0.95944 ± 85 | 0.95944 ± 85 | 2148 | 2362 | 1.100 |
| 12 | 0.99318 ± 85 | 0.99318 ± 85 | 2177 | 2335 | 1.073 |
| 13 | 1.02347 ± 86 | 1.02347 ± 86 | 2313 | 2252 | 0.973 |
| 14 | 1.04906 ± 83 | 1.04906 ± 83 | 2344 | 2266 | 0.967 |
| 15 | 1.07041 ± 83 | 1.07041 ± 83 | 2476 | 2569 | 1.038 |
| 16 | 1.09090 ± 90 | 1.09090 ± 90 | 2420 | 2620 | 1.083 |
| 17 | 1.10998 ± 97 | 1.10998 ± 97 | 2342 | 2467 | 1.053 |
| 18 | 1.12794 ± 81 | 1.12794 ± 81 | 2433 | 2421 | 0.995 |
| 19 | 1.14276 ± 87 | 1.14276 ± 87 | 2618 | 2593 | 0.991 |
| 20 | 1.15662 ± 85 | 1.15662 ± 85 | 2672 | 2500 | 0.936 |

Hardware: Intel Xeon @ 2.10 GHz cloud container, 4 logical cores (shared VM),
15 GB RAM, Linux 6.18, CPU only, one thread per run, up to four runs at once.
The timings are one run each on a loaded machine: OutramMC is 0.94 to 1.10
times OpenMC, within the 10 % at which no trace into upstream is needed.

**System libm:** the 12 OpenMC runs with the system libm on these models are
in progress; the earlier ones were on the misread geometry below and were
removed (git history keeps them).

## Superseded: the misread geometry

The first results (Actions run 51697427834, commit `9624f629b`) used a
`model.xml` that wrote the control-rod and absorber-ball slots as
`~(a | b c)`, which OpenMC misreads, so OpenMC solved a different geometry and
OutramMC did not match it (`../pebble_ladder_2231/README.md`, step 4). The
exporter's 400 000-point check could not catch this: it re-reads the file with
our reader, not OpenMC's. With the fixed exporter OpenMC's combined `k` moved
by -262 to +178 pcm.

**Every value** is in `k_every_generation.csv` and the summary in
`openmc_reference.csv`; bank fingerprints are in `records/Nxx/`.
`openmc_inputs/seker_compare.py records/N12` prints one height's comparison.

**Pin:** `tests/htr10_full_openmc_reference.rs` holds the 12 combined `k` and
checks the committed OutramMC records line for line against OpenMC's. It does
not run either code.
