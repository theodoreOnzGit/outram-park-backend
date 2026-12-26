# Restart through `statepoint.h5` (gh:#2234, phase 5)

Research, education and V&V only.

`StatePoint::write_statepoint` writes OpenMC's layout (`VERSION_STATEPOINT`
18.2) and `StatePoint::from_statepoint` reads OpenMC's files or ours.

## Methodology

`openmc_inputs/make_reference.py` runs a bare HEU sphere (500 particles, 4
inactive + 6 active batches, ENDF/B-VIII.0, one thread, PETIR's maths shim)
with OpenMC v0.16.0 (`617d35a`), for one and two generations per batch, keeps
its state points at batches 2 (inactive) and 7, and restarts from them and from
the ones we wrote at batch 7 (`ours_*.h5`).
`tests/statepoint_restart_openmc.rs` does the same here. Compared bit for bit:
k by generation, combined k, tally sums, and at batch 7 the source bank and k
sums.

## Results, 2026-12-26

| Restart | gpb 1 | gpb 2 |
|---|---|---|
| ours from our file | = uninterrupted | = uninterrupted |
| ours from OpenMC's file, batch 2 or 7 | = uninterrupted | = uninterrupted |
| OpenMC from our batch-7 file | = OpenMC from its own | = OpenMC from its own |
| OpenMC from its own batch-7 file | = uninterrupted | **differs** (finding 2) |
| OpenMC from its own batch-2 file | k equal, **no tallies** (finding 1) | same |

Our uninterrupted runs equal OpenMC's.

## Findings in OpenMC v0.16.0

1. **A restart from an inactive batch scores no user tallies.**
   `initialize_batch` (`src/simulation.cpp`) tests `first_active` only on the
   first restarted batch, so tallies are never switched on; the final state
   point has `tallies_present = 0`.
2. **A restart with `generations_per_batch > 1` uses the wrong `keff`.**
   `restart_set_keff` (`src/state_point.cpp`) sums `k_generation[i]` for `i`
   from `n_inactive` to `restart_batch`, which are batch numbers, not
   generation indices. The first generation after the restart differs. Cause
   checked: giving our reader the same indexing reproduces OpenMC's combined k
   (`695a13e5305bf43b`) and tally digest (`db6aa4355fba69c0`) exactly.

Neither is copied here: our restart equals the uninterrupted run.

## Defect of ours fixed with this

`outrammc::Settings` passed `batches` and `inactive` on as generation counts,
so with `generations_per_batch = 2` a 10-batch run did 10 generations instead
of 20.

## Limits

Eigenvalue runs only. We write the tallies' results, not their definitions, so
`openmc.StatePoint` cannot describe our file's tallies (`openmc -r` takes the
definitions from the model). The leakage row of `global_tallies` is written as
zero.
