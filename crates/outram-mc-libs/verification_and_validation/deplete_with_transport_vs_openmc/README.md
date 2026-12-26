# OpenMC's `deplete_with_transport` regression test (gh:#2201)

**Methodology.** The test's 3 x 3 array of segmented UO2 and UO2-Gd2O3 pins
(72 depletable materials), 100 particles, 10 active batches,
`CoupledOperator` with direct reaction rates and `round_number`, Predictor
with CRAM48, three 15-day steps on `chain_simple.xml`. The reference is
OpenMC v0.16.0 `617d35a` itself on ENDF/B-VIII.0 with PETIR's maths preloaded
(`openmc_inputs/dump_reference.py`, output in `openmc_outputs/`). Ours is
`tests/openmc_deplete_with_transport.rs`. `k` is compared bit for bit; atoms
and rates within 1e-9 relative.

**Results (2026-12-26): bit for bit.**

| quantity | compared | differing bits |
|---|---|---|
| `k` | 4 steps | 0 |
| atoms | 2592 | 0 |
| reaction rates | 5184 | 0 |

**The reference's maths is pinned**, so that it can be matched on any machine:
PETIR's libm preloaded, one thread, `NPY_DISABLE_CPU_FEATURES="X86_V3 X86_V4
AVX512_ICL AVX512_SPR"`, and reference-order BLAS preloaded
(`reference-data/superlu/ref_blas.c` for SuperLU's solves,
`openmc_inputs/ref_ddot.c` for the fission-energy `numpy.dot`). OpenBLAS's
own kernels add in a CPU-dependent order, so without this OpenMC's last bits
depend on the CPU.

~~**Results (2026-12-24).** atoms within 5.5e-15, reaction rates within
1.2e-15; "the atom differences come from CRAM's linear solver eliminating in a
different order from SciPy's".~~ **CORRECTED 2026-12-26 (gh:#2234):** the
solver was one of three causes. The others were OpenBLAS's `ddot` in the
reference, and our `(n,gamma)` under probability tables, taken as
`absorption - fission` where OpenMC in a depletion run reads the sampled
capture itself (`need_depletion_rx`). The reference was re-recorded.

**What it took** (each was a real difference in the tracks or rates):

1. A 17-digit lattice corner moved by one step through `uom`'s metres
   (`RectLattice::from_cm`).
2. OpenMC renormalises densities (`value / sum * sum`) when they are set.
3. Tally-only nuclides (`I135`, `Cs135`) must load before the S(a,b) copy of
   `H1`, or their probability-table streams shift (`Model::also_load`).
4. `openmc.lib.reset` keeps the generation counter and `k`, so each step draws
   new streams and starts from the last `k`
   (`CoupledOperator::with_upstream_seed`, `KeffSettings::initial_k`).
5. CRAM solves with SuperLU, as SciPy does (`petir::sparse::SuperLu`).
6. In a depletion run `(n,gamma)` under probability tables is the sampled
   capture value (`Tally::depletion_rx`).
