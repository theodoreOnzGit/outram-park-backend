# Transport-free depletion vs OpenMC's regression tests (gh:#2201)

Research, education and V&V only.

## Methodology

`tests/deplete_no_transport.rs` ports `tests/regression_tests/
deplete_no_transport` and the independent case of `deplete_decay_only`
(OpenMC v0.16.0 `617d35a`) to the `outrammc::deplete` API. Inputs
(`openmc_inputs/`, MIT, see `LICENSE-OpenMC`) are upstream's chain files and
`micro_xs_simple.csv`. The reference (`openmc_reference/`) is **upstream's
committed result files**, dumped by `openmc_inputs/dump_reference.py`.

The fuel is expanded **without O-18**: upstream's test library does not list
it, so OpenMC gives its abundance to O-16. Expanding with O-18 (the
ENDF/B-VIII.0 library) puts every uranium atom count 2.97e-5 low against the
reference, measured before this was corrected.

## Results (2026-12-24, x86_64 Linux)

| reference file | numbers bit-identical | worst atoms | worst rate |
|---|---|---|---|
| `source_rate` | 46 of 54 | 2.1e-15 | 0 |
| `fission_q` | 35 of 54 | 2.0e-15 | 4.0e-16 |
| `coupled_minutes` | 35 of 54 | 2.0e-15 | 4.0e-16 |
| `coupled_hours` | 46 of 54 | 1.2e-15 | 0 |
| `coupled_days` | 49 of 54 | 3.4e-16 | 0 |
| `coupled_months` | 34 of 54 | 1.2e-15 | 4.4e-16 |

Upstream's tolerances are 1e-14 (self) and 2e-3 to 9e-2 (coupled). The decay
assertions pass at upstream's 1e-14.

The differences are within the 1e-9 code-to-code allowance. Cause of the atom
differences: the CRAM-48 linear solves (dense elimination here, SuperLU in
SciPy). The one-ulp rate differences in `fission-q` were not traced; NumPy's
`dot` summing order is the likely source.

## Not covered

`deplete_decay_only` with the coupled operator, and the multiprocessing
variants (no equivalent here).
