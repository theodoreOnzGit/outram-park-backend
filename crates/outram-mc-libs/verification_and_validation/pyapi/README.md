# `outrammc` rewrite: no change to geometry or results (2026-12-23)

**Methodology.** The pin cell of `tests/openmc_notebooks/flux_spectrum.rs` was
built twice, by the old hand-indexed code and with `outrammc` (`src/pyapi.rs`).
A temporary program compared surfaces, cell regions and fills, and drew both
with `render_material_slice`. The test itself was run before and after.

**Results.** Surfaces, regions, fills and both rasters are identical
(`pincell_before_*.png`, `pincell_outrammc_*.png`). The test prints the same
line both times: `k_inf = 1.87006 ± 0.01643`, fast fraction 0.669, below
0.1 MeV 0.331, total track-length flux 1.6808e1, peak bin 44, rel-sd 0.021.
That is agreement to the printed digits on one short run, not a bit-for-bit
comparison of histories.

**Not covered.** Nested universes are checked only structurally
(`pyapi::tests`), with no transport run; lattices are not supported.
