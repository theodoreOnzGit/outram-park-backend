# Pebble-bed ladder against OpenMC (gh:#2231)

Research, education and V&V only.

## Method

Each cell is built by the full HTR-10 core's own pebble code
(`nee_soon::htr10_mgxs::cells`), written as OpenMC's `model.xml`, and run by
OpenMC v0.16.0 (PETIR maths shim, one thread) and by the `outrammc` port, on
ENDF/B-VIII.0 HDF5 at 300.15 K (294 K / nearest tables), surface tracked, `rvs`
resonance scattering.

```bash
for c in fuel-pebble graphite-pebble seker-layer seker-bed-7 seker-bed-19; do
  cargo run --release -p nee_soon --example htr10_cell_openmc_xml_export -- \
      $c DIR/$(echo $c | tr - _) 1000 <10 3 | 5 for the graphite pebble>
done
python openmc_regression_decks/openmc_inputs/gen_deck.py DIR <libopenmc.so> \
    <shim.so> ../tests/htr10_ladder_openmc.rs fuel_pebble graphite_pebble seker_layer seker_bed_7 seker_bed_19
```

| case | model | run |
|---|---|---|
| fuel pebble | one explicit-TRISO pebble, reflective 6 cm cube | eigenvalue, 1000 x (3 + 7) |
| graphite pebble | one dummy pebble, same cube (no fuel) | fixed 2 MeV point source, 1000 x 5 |
| Şeker layer | 13-ball tile, reflective hexagonal prism, one layer high | eigenvalue, 1000 x (3 + 7) |
| Şeker bed, 7 and 19 tiles | hex lattice of tiles, reflective hexagonal prism, one tile (9.8 cm) high | eigenvalue, 1000 x (3 + 7) |

## Result (2026-12-25): all five bit-identical

Eigenvalue cases: `k` of every generation, combined `k`, the source bank after
every generation but the last, particle tracks, lost particles (none), and
flux, total, absorption, fission and nu-fission by material. Graphite pebble:
tracks, lost particles, flux, total and absorption. Tallies are compared as
sum and sum of squares over the batches, not batch by batch.

Found on the way, both in the test harness, not in transport: a fixed-source
deck's `resonance_scattering` was dropped (the port then ran without it and
left OpenMC's track at a 946 eV scatter off carbon), and the S(a,b) loader did
not try 300 K, the only low temperature of the SiC tables.

## Pictures

`*_xy.png`, `*_xz.png`: the assembled cell. `*_particles_xy.png`: a 0.8 cm
zoom through one particle layer of a fuel ball.

The beds' side faces cut through balls, so a reflective side is an
approximation of the periodic bed (documented in the cell builder). Both codes
get the same geometry.

Run the tests with `--test-threads=1`: in parallel they ran out of memory on a
15 GB host.

## Timing (2026-12-25): no gap resolved

19-tile bed, 5000 particles x (3 + 7), transport only, one thread. Hardware:
Intel Xeon @ 2.10 GHz, 4 logical cores (shared virtual machine, load from the
host unknown), 15 GB RAM, Linux 6.18, CPU only. Runs alternated between codes;
the last three pairs pinned to one core.

| code | transport [s], seven runs | median |
|---|---|---|
| port | 85.9, 88.3, 83.2, 90.2, 72.3, 102.7, 81.8 | 85.9 |
| OpenMC | 62.4, 72.3, 92.0, 86.9, 110.9, 91.0, 76.0 | 86.9 |

The spread (up to 1.8x between runs of one code) is far wider than the 5-10 %
criterion, so this shows no large gap and cannot resolve a small one. The port
was run by `seker_bed_xml_keff`, which also writes bank fingerprints; it reads
no `<resonance_scattering><nuclides>`, so that list was removed from its copy
of the model (it named every nuclide with 0 K data, the port's default). Its
last `k` equals OpenMC's.

## Step 4, the full bed (2026-12-25): bit-identical

`assemble_explicit_triso(8, 12)`: the whole HTR-10 model, with zoned reflector,
control-rod, irradiation and absorber-ball channels, cone and discharge tube.

| run | compared | result |
|---|---|---|
| 5000 particles, 5 inactive + 15 active | source and fission banks; collision, absorption, track-length and combined `k` per batch; 180 tally bins | 40/40 banks, 20/20 `k` lines, 180/180 bins identical; combined `k` 0.99564 ± 0.00589 |
| 500 particles, 3 + 5 (`tests/htr10_full_bed_openmc.rs`) | the same, and the track states of the first 1000 histories | identical: 16 banks, 8 `k` lines, 180 bins (107 non-zero), 1 662 012 states |

The pinned test restarts nothing from OpenMC's sites: every bank is already
identical, so each batch starts from OpenMC's source.

```bash
OUTRAM_ICSBEP_XS=<hdf5 dir> cargo test --release -p outram-mc-libs \
    --test htr10_full_bed_openmc -- --ignored
```

The OpenMC records in `full_bed/` were made on the `model.xml` there
(`model.xml.zz`, zlib) with
`seker_bed_openmc/openmc_inputs/seker_fingerprint.py`; the tallies are sum and
sum of squares from the statepoint of `run_deck.py`.

### What the mismatch was: an OpenMC defect

`Region::Region` (`src/cell.cpp`) removes a complement with De Morgan without
first parenthesising the intersections inside it, so `~(a | b c)` is read as
`(~a ~b) | ~c` instead of `~a (~b | ~c)`. The full model wrote its control-rod
and absorber-ball slots that way. OpenMC therefore transported a different
geometry, and the port, which reads the expression as written, was right.
`openmc_xml::write_geometry` now writes every complement out with explicit
parentheses and no `~`.

The port's reader still reads `~(a | b c)` as written, so on an OpenMC-authored
deck of that shape the two codes would differ.

### Pictures (from the assembled full model)

`full_bed/core_xz.png` (whole core), `bed_xy.png` (bed and channels),
`balls_xy.png` (pebbles), `particles_xy.png` (TRISO layers to the kernel).

### Timing: within the 5-10 % band

5000 particles x (3 + 5), transport only (sum of the per-batch seconds), one
thread pinned to one core. Hardware: Intel Xeon @ 2.10 GHz, 4 logical cores
(shared virtual machine), 15 GB RAM, Linux 6.18, CPU only.

| pair | 1 | 2 | 3 | 4 | 5 | 6 | median |
|---|---|---|---|---|---|---|---|
| port [s] | 79.7 | 76.4 | 64.5 | 66.9 | 75.7 | 68.2 | 72.0 |
| OpenMC [s] | 67.8 | 58.7 | 72.3 | 71.5 | 70.0 | 68.1 | 69.0 |
| ratio | 1.18 | 1.30 | 0.89 | 0.94 | 1.08 | 1.00 | 1.04 |

Banks and `k` lines were identical in the three pairs where they were compared.
Single pairs scatter by ±20 %, so only the median means anything.
