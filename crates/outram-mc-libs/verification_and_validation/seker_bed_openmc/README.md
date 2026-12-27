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

**Rerun after the refactor (2026-12-26, gh:#2231, gh:#2234).** The same
example built at `2d20fd8f8` was run again on the 12 committed `model.xml`
files: all 560 `source`, `k`, `fission`, `next` and `gen` lines at every height
(N = 9..20) are identical to `records/Nxx/outrammc.txt`. Later library commits
up to `ef0374746` change only the Python-like API, the XML writer, a
bare-sphere helper and TUI presets; the XML runner reads none of them. Same
hardware as below, three runs at once and builds sharing the cores for N = 9..14,
so no timing from this rerun is compared.

**Rerun at `12237e6f1` (2026-12-27, gh:#2231, gh:#2234).** The
`seker_bed_xml_keff` example built at that commit was run on the 12 committed
`model.xml` files with ENDF/B-VIII.0 HDF5: all 560 `source`, `k`, `fission`,
`next` and `gen` lines at every height (N = 9..20) are identical to
`records/Nxx/outrammc.txt` (the trailing seconds on `gen` lines are not
compared). Intel Xeon @ 2.10 GHz cloud container, 4 logical cores (shared VM),
CPU only, one thread per run, four runs at once, so no timing is compared.

**Old against new, idle machine (2026-12-26).** N = 9 with 25 batches (5
inactive, 20 active), one run at a time in the order old, new, new, old; old is
`2b3c1c78c`, new is `ef0374746`. Transport seconds: old 340.3 and 365.0, new
384.7 and 337.6. The means are in the ratio 1.02 (new/old), inside the spread
of the runs, and all four records are identical. Hardware: Intel Xeon @
2.10 GHz cloud container, 4 logical cores, CPU only, one thread. The 1.17 to
1.29 seen at N = 9..11 above was from a shared machine.

### PETIR maths against system-libm maths (both OpenMC)

The same 12 models run with the system libm (no PETIR shim). The records
differ from the first source bank and the first generation on, so after that
the two runs are separate random walks and are compared statistically.
Combined `k`; errors and differences in pcm; σ is the difference over the two
errors added in quadrature.

| N | PETIR maths | system libm | libm − PETIR | σ |
|---|---|---|---|---|
| 9 | 0.88108 ± 93 | 0.88077 ± 77 | -31 | 0.3 |
| 10 | 0.92315 ± 90 | 0.92354 ± 73 | +39 | 0.3 |
| 11 | 0.95944 ± 85 | 0.96070 ± 87 | +126 | 1.0 |
| 12 | 0.99318 ± 85 | 0.99459 ± 80 | +141 | 1.2 |
| 13 | 1.02347 ± 86 | 1.02210 ± 86 | -137 | 1.1 |
| 14 | 1.04906 ± 83 | 1.04720 ± 88 | -187 | 1.5 |
| 15 | 1.07041 ± 83 | 1.07026 ± 88 | -16 | 0.1 |
| 16 | 1.09090 ± 90 | 1.08999 ± 93 | -91 | 0.7 |
| 17 | 1.10998 ± 97 | 1.11053 ± 94 | +55 | 0.4 |
| 18 | 1.12794 ± 81 | 1.12830 ± 84 | +36 | 0.3 |
| 19 | 1.14276 ± 87 | 1.14302 ± 88 | +26 | 0.2 |
| 20 | 1.15662 ± 85 | 1.15838 ± 83 | +176 | 1.5 |

The largest difference is 1.5 σ, and χ² is 9.4 over 12 heights: no
disagreement is resolved. The system-libm runs were made afterwards, two at
once, so their transport times are recorded but not compared.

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
