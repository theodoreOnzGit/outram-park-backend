# Tally arithmetic against `openmc.Tally` (gh:#2234, phase 5)

Research, education and V&V only.

## Methodology

`openmc_inputs/make_reference.py` runs four tallies of an HEU ball in water
(500 particles, 2 inactive + 10 active batches, ENDF/B-VIII.0) with OpenMC
v0.16.0 (`617d35a`), PETIR's maths shim and one thread, does arithmetic on
them in Python, and records the size and FNV-1a digest of each result's
(mean, std_dev). NumPy's X86_V4 and AVX-512 loops are switched off so that its
`log` and `power` are the shim's.

`tests/tally_arithmetic_openmc.rs` runs the same model, builds a
`tally::derived::DerivedTally` from each tally and does the same arithmetic.

Covered: `+ - * /` and `**` between tallies (matching and differing filters,
nuclides and scores), the same with numbers, negation, `abs`, `summation` and
`average` over a filter, nuclides and scores, `get_slice` and
`diagonalize_filter`.

## Results, 2026-12-26

All 36 results identical, bit for bit (38 with the two `diagonalize_filter`
cases added later the same day). Two things had to follow NumPy exactly:
its pairwise summation along a contiguous axis, and slice-by-slice addition
along any other.

Not ported: `sparse` (a storage choice that changes no number), a tensor
product of filters (OpenMC refuses it too), and slicing
or summing filter bins by value rather than by index.
