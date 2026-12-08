# ManagerInst differential (gh:#2012)

SPDX-License-Identifier: AGPL-3.0-only

CYCAMORE `ManagerInst` (`cycamore/src/manager_inst.{h,cc}` at `fee8c80`)
against `kaki_bukit::agents::ManagerInst`. A `ManagerInst` only registers
commodity producers (its built and initial facilities) and buildable
prototypes; it acts only through a `GrowthRegion`, so every case below runs
under one, and the reference is the **MILP build** of the pinned commits
(see `growthregion.md`: the default pinned build has no COIN and cannot run a
`GrowthRegion` at all).

## Predictions (written 2026-12-01, before any case was run)

Prototypes: `A` and `B` are `Source`s of commodity `c` (throughput = capacity
= cost: upstream `Source` registers `CommodInfo(throughput, throughput)`), `K`
a `Sink` of `c` with unlimited capacity. Demand curves are `GrowthRegion`
pieces. "unmet" is demand minus registered capacity at the region's Tick;
builds land on the next step. The build decision minimises total cost subject
to total capacity >= unmet demand, over integers: with cost = capacity that is
"the smallest achievable total capacity at or above the unmet demand".

| Case | Predicted outcome | Why |
|---|---|---|
| `m01_sink_prototype_ignored` | prototypes `[K, A]`, `A` = 1, demand 3: 3 `A` enter 1, none after; 3 transactions per step t=1..5 | `Sink` is not a `CommodityProducer`, so it never becomes a column |
| `m02_initial_facilities_counted` | `A` = 1, `B` = 2, 2 initial `B` (capacity 4), demand 5: one `A` enters 1, nothing else | `ManagerInst::EnterNotify` registers its initial children; unmet 1 is met uniquely by `A` |
| `m03_two_managers` | `A` = 3 in `I`, `B` = 5 in `J`, demand `4t+7`: t=1 `A`,`B`; t=2 `A`; t=3 `B`; t=4 `A`; t=5 `B`; t=6 `A` | unmet 7,3,4,3,4,3: each has a unique optimum (8 = A+B, 3 = A, 5 = B) |
| `m04_duplicate_prototype` | prototypes `[A, A]`, demand `t+3`: 3 `A` enter 1, then one per step at 2..5 | two identical columns; however the solver splits the count, the same agents are built |
| `m05_null_region` | under a `NullRegion` nothing is ever built: only `R`, `I`, `K`, `A` (initial); one transaction per step t=0..5 | nothing calls a `ManagerInst` but a `GrowthRegion` |
| `m06_missing_prototype` | **fails at load**: `Invalid prototype name X` | `EnterNotify` calls `CreateAgent` for every listed prototype |
| `m07_lifetime_decommission_rebuild` | `A` = 1 with lifetime 3, flat demand 2, duration 11: 2 `A` enter 1 exit 3; 2 enter 5 exit 7; 2 enter 9, no exit | `DecomNotify` unregisters the retired producers at the end of t=3, the Tick at t=4 sees supply 0 |
| `m08_deployinst_supply_counts` | upstream's own `input/growth/deploy_and_manager_insts.xml` content: `Source1` enters 1 (from the `DeployInst`), 4 `Source2` enter 6 | the `DeployInst` is a `CommodityProducerManager`, so its built `Source1` counts as supply (upstream's `TestGrowth2`) |
| `m09_deployinst_initial_not_counted` | `D` (a `DeployInst`) has an initial `A` (= 2) and schedules one `A` at 1; `M` builds; flat demand 4. t=0 unmet is **4**, so `M` builds **2** `A` at t=1 (not 1) | `DeployInst::EnterNotify`, unlike `ManagerInst`'s, does not register existing children; the registrations made while the deck loaded belong to the throw-away objects that `SimInit` replaces. Upstream quirk, reproduced |

## Results

Run 2026-12-01 against the MILP build (`build_pinned_milps.sh`); port =
`tests/cycamore_differential_managerinst.rs`.

**Every prediction held**, with one refinement: in `m03` CYCLUS builds `B`
before `A` at t=1 (predicted `A`, `B`). Same-step build order follows the
heap addresses in upstream's `std::set<Builder*>`/`std::set<CommodityProducer*>`
and carries no meaning, so agent tables are compared as multisets (id order
reported).

| Case | Transactions (port = CYCLUS) | Qty bit-identical | Comp bit-identical | Agents | Worst diff |
|---|---|---|---|---|---|
| m01 | 15 | 15 | 15 | 6, identical | 0 |
| m02 | 17 | 17 | 17 | 6, identical | 0 |
| m03 | 27 | 27 | 27 | 11, identical as multiset (B/A swapped at t=1) | 0 |
| m04 | 25 | 25 | 25 | 10, identical | 0 |
| m05 | 6 | 6 | 6 | 4, identical | 0 |
| m06 | fails before step 0 in both: `Invalid prototype name` | | | | |
| m07 | 16 | 16 | 16 | 9, identical | 0 |
| m08 | 25 | 25 | 25 | 9, identical | 0 |
| m09 | 17 | 17 | 17 | 8, identical | 0 |

Upstream quirk confirmed and reproduced: `m09`, a `DeployInst`'s initial
facilities are not supply (the region builds 2, not 1).
