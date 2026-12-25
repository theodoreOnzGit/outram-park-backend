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

## Not yet

Step 4 (the full bed, which did not match on 2026-12-25).
