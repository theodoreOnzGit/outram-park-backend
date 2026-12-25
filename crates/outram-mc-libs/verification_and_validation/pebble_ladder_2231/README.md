# Pebble-bed ladder against OpenMC (gh:#2231)

Research, education and V&V only.

## Method

Each cell is built by the full HTR-10 core's own pebble code
(`nee_soon::htr10_mgxs::cells`), written as OpenMC's `model.xml`, and run by
OpenMC v0.16.0 (PETIR maths shim, one thread) and by the `outrammc` port, on
ENDF/B-VIII.0 HDF5 at 300.15 K (294 K / nearest tables), surface tracked, `rvs`
resonance scattering.

```bash
for c in fuel-pebble graphite-pebble seker-layer; do
  cargo run --release -p nee_soon --example htr10_cell_openmc_xml_export -- \
      $c DIR/$(echo $c | tr - _) 1000 <10 3 | 5 for the graphite pebble>
done
python openmc_regression_decks/openmc_inputs/gen_deck.py DIR <libopenmc.so> \
    <shim.so> ../tests/htr10_ladder_openmc.rs fuel_pebble graphite_pebble seker_layer
```

| case | model | run |
|---|---|---|
| fuel pebble | one explicit-TRISO pebble, reflective 6 cm cube | eigenvalue, 1000 x (3 + 7) |
| graphite pebble | one dummy pebble, same cube (no fuel) | fixed 2 MeV point source, 1000 x 5 |
| Şeker layer | 13-ball tile, reflective hexagonal prism, one layer high | eigenvalue, 1000 x (3 + 7) |

## Result (2026-12-25): all three bit-identical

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

## Not yet

Steps 3 (reflective lattice beds) and 4 (the full bed, which did not match on
2026-12-25). No timing comparison with OpenMC.
