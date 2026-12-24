# OpenMC's lattice decks, run by both codes (gh:#2201)

Test: `tests/openmc_regression_decks.rs`. Map of all of OpenMC's regression
tests against ours: [`test_map.md`](test_map.md).

## Methodology

OpenMC v0.16.0's own `inputs_true.dat` for `lattice_multiple` and
`lattice_hex_coincident`, run through `libopenmc` on one thread with PETIR's
maths shim (`openmc_inputs/run_deck.py`), and rebuilt by hand in Rust. Both on
the ENDF/B-VIII.0 HDF5 library; natural carbon becomes C12 in both. Pass:
every generation's `k`, bit for bit.

## Results, 2026-12-23 (x86_64 Linux, 4 cores)

Both bit-identical. Neither was on the first attempt for the hex deck, and our
own TRISO-in-hex model was not either. What was wrong:

| defect | effect | fix |
|---|---|---|
| The analog absorption variate was drawn when the absorption cross section was zero (He-4); OpenMC skips it | random stream one draw off after such a collision | `scatter_ladder_xi` |
| A hex lattice distance rebuilt the position as tile-local plus offset | a few units in the last place at tile edges | call it as OpenMC does |
| The box source gave up after 10 000 rejections; OpenMC allows 10^6 | 383 of 400 source sites on the TRISO model, so `k` was biased low by the same fraction once `k` was divided by 400 again | OpenMC's limit |

The second changes only last digits. The first changes the random walk, not
the physics it samples. The third was wrong.

**2026-12-24:** the two decks in `tests/openmc_regression_decks.rs` are now
written with the `outrammc` API and are still bit-identical. The API needed
`Geometry::materials` (OpenMC's `materials.xml` order): without it nuclides are
numbered by first use in the cells, each nuclide's URR random stream moves, and
the hexagonal deck diverges from its first generation.
