# GrowthRegion differential (gh:#2012)

SPDX-License-Identifier: AGPL-3.0-only

CYCAMORE `GrowthRegion` (`cycamore/src/growth_region.{h,cc}` at `fee8c80`)
and the toolkit it drives (`supply_demand_manager`, `building_manager`,
`commodity_producer_manager`, `builder.h`, `symbolic_function*` at
`d4faab7`) against `kaki_bukit::agents::GrowthRegion`.

## The reference needs a MILP build

The pinned build made by `build_pinned.sh` has `CYCLUS_HAS_COIN 0`
(`DEFAULT_ALLOW_MILPS` is off by default in both upstream `install.py`s), and
in that build `GrowthRegion`'s constructor throws `Growth Region requires that
Cyclus & Cycamore be compiled with COIN support.` The reference for this file
and `managerinst.md` is therefore the **same two commits built again with
`-DDEFAULT_ALLOW_MILPS=TRUE`** against the conda-forge Cbc 2.10 already in
the build environment (`build_pinned_milps.sh`). `BuildingManager` solves its
build decision with Cbc (`OsiCbcSolverInterface`, branch and bound).

## Predictions (written 2026-12-01, before any case was run)

As in `managerinst.md`: `A`, `B` are `Source`s (capacity = cost =
throughput), `K` an unlimited `Sink`, one `ManagerInst` `I` unless stated.
The `GrowthRegion` evaluates each commodity's demand at its Tick (commodities
in name order), subtracts the capacity registered with its institutions, and
if positive schedules the cheapest integer set of builds covering it for the
next step.

| Case | Predicted outcome | Why |
|---|---|---|
| `g01_upstream_growth_xml` | upstream's `tests/input/growth.xml`: `Source2` enters 1; `Source1` enters 2 and 3; 3 `Source3` enter 2 | upstream's `TestGrowth1` asserts exactly this |
| `g02_exponential` | `exponential "1 0.5"`, `A` = 1: enters 1,1,1,2,3,5,8 at t=1..7 (21) | unmet `e^(t/2)` - supply: 1, 0.65, 0.72, 1.48, 2.39, 4.18, 7.09 |
| `g03_exponential_intercept` | `exp "2 0.3 1"`, `A` = 2: 2 at t=1, 1 at 3, 1 at 5, 1 at 6, 2 at 7 | demand 3, 3.70, 4.64, 5.92, 7.64, 9.96, 13.10 against supply 0,4,4,6,6,8,10 |
| `g04_piecewise_continuous` | pieces linear `1 1` at 0, `lin 2 0` at 3, `exponential 1 0.5` at 5, joined continuously (y offsets 4 and 7): one `A` at each of 1..4, 2 at 5, 2 at 6, 1 at 7, 1 at 8 | demand 1,2,3,4,6,8,8.65,9.72 |
| `g05_piecewise_late_start` | first piece starts at 2, flat 3, `A` = 2: nothing until 2 `A` enter 3 | a piecewise function is 0 before its first piece |
| `g06_two_prototypes_unique_optimum` | `[A=3, B=5]` in one institution, demand `4t+7`: t=1 `A`,`B`; 2 `A`; 3 `B`; 4 `A`; 5 `B`; 6 `A` | as `m03`, one builder |
| `g07_tie_between_prototypes` | `[A=1, B=2]`, flat demand 2 at t=0: two optima, `{B}` and `{A, A}`. **Cbc's choice is not predicted**; the port's exact solver keeps the first optimum its search finds, `{A, A}` | a genuine tie; the result is a statement about Cbc's search order, not about the model |
| `g08_two_commodities_two_managers` | `I` builds `A` (`c1`, = 2), `J` builds `B` (`c2`, = 3); demands `c1 = t+1`, `c2 = 5`: t=1 `A`, `B`, `B` (that order); `A` at 3 and 5 | each commodity is decided separately, `c1` first |
| `g09_no_builder` | only a `DeployInst` (no `Builder`): nothing is built beyond its own schedule (`A`, `K` at 1) | the build problem has no columns; predicted to return no orders (an empty Cbc problem; upstream passes `&v[0]` of empty vectors, so a crash is possible) |
| `g10_decreasing_demand` | demand `3 - t`: 3 `A` enter 1, nothing after | unmet <= 0 orders nothing |
| `g11_unknown_function_type` | **fails at load**: `quadratic is not a registered function type of the basic function factory.` | `BasicFunctionFactory` |
| `g12_piecewise_out_of_order` | **fails at load**: `Cannot append a function before the last registered function` | a second piece starting at the same time |
| `g13_noninteger_capacity_sum` | `A` = 0.7, demand `0.83t + 0.4`: one `A` at each of 1,2,3; 2 at 4; one at 5,6,7 | smallest distance from a build boundary is 0.04 (t=2), far above any solver tolerance |

## Results

Run 2026-12-01 against the MILP build; port =
`tests/cycamore_differential_growthregion.rs`. The MILP reference was built
by hand with the commands `build_pinned_milps.sh` records (that script, a
cleaned-up transcript, was not itself re-run end to end).

Every prediction held except the two that were not predictions: in `g06`
CYCLUS builds `B` before `A` at t=1 (heap-address order, as `m03`), and in
the `g07` tie **Cbc builds one `B`**, where the port keeps `{A, A}`.

| Case | Transactions (port = CYCLUS) | Qty bit-identical | Comp bit-identical | Agents | Worst diff |
|---|---|---|---|---|---|
| g01 | 12 | 12 | 12 | 9, identical | 0 |
| g02 | 53 | 53 | 53 | 24, identical | 0 |
| g03 | 26 | 26 | 26 | 10, identical | 0 |
| g04 | 43 | 43 | 43 | 13, identical | 0 |
| g05 | 6 | 6 | 6 | 5, identical | 0 |
| g06 | 27 | 27 | 27 | 10, identical as multiset (B/A swapped at t=1) | 0 |
| g07 | **differs (documented tie)**: CYCLUS 3 rows from one `B`; port two `A` | | | | |
| g08 | 19 | 19 | 19 | 9, identical | 0 |
| g09 | 4 | 4 | 4 | 4, identical | 0 |
| g10 | 15 | 15 | 15 | 6, identical | 0 |
| g11 | fails at load in both: `... is not a registered function type of the basic function factory.` | | | | |
| g12 | fails at load in both: `Cannot append a function before the last registered function` | | | | |
| g13 | 32 | 32 | 32 | 11, identical | 0 |

**The `g07` divergence.** Both answers are optimal (total capacity 2 at cost
2). The port's rule (first optimum found; columns in list order, larger
counts first) was fixed before the run and is not changed to match Cbc:
Cbc's choice among equal optima is a property of its simplex pivoting and
branching, which the port does not reproduce, and tuning a tie rule to one
observation would be fitting. A deck whose build problem has several optima
can therefore differ in which prototypes are built; one with a unique
optimum at every step (every other deck here) does not. Recorded as a known
limitation in `src/toolkit/building_manager.rs`.

`g09` confirms that an empty build problem (no `Builder`) orders nothing in
Cbc (no crash).
