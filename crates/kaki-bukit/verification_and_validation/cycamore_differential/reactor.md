# CYCAMORE `Reactor` differential (gh:#2006, parent gh:#1432)

Research, education and V&V only; not for facility operation, licensing or
safety decisions (see `RESPONSIBLE_USE.md`).

The port `src/agents/reactor.rs` against CYCLUS `d4faab7` + CYCAMORE `fee8c80`
built from source (`build_pinned.sh`), case by case, through the shared
comparator `tests/common/cycamore_diff.rs` and the test
`tests/cycamore_differential_reactor.rs`.

## Methodology

- **Decks.** `inputs/reactor/r*.xml`, one per configuration branch (table
  below). Every recipe is given in **mass basis**, so no atom/mass conversion
  (and no PyNE atomic-mass table) enters a composition on either side.
- **Reference run.** `run_cyclus.sh <pin> reactor` writes the transaction table
  `cyclus_output/reactor/<case>.csv` and `<case>.agents.csv` (unchanged
  format). `run_cyclus_reactor_extra.sh <pin>` additionally dumps, per case,
  `<case>.events.csv` (`ReactorEvents`: time, prototype, event, value, in
  record order), `<case>.power.csv` (`TimeSeriesPower`) and `<case>.side.csv`
  (`ReactorSideProducts`).
- **Port run.** The same configuration built through the public API, run for
  the same duration.
- **Pass criterion.** Transactions: same row count and every row identical
  after sorting (time, sender, receiver, commodity, quantity bit for bit,
  every mass fraction bit for bit) — `assert_identical(case, &o, 0.0)`.
  Events, power and side products: equal per reactor, in record order, values
  bit for bit. Decommissioning: the reactor is decommissioned in the port iff
  `agents.csv` gives it an exit time.

## PREDICTIONS (written 2026-12-01, before any case was run)

Recipes: `uox_fresh` (U235 0.04, U238 0.96), `uox_spent` (U235 0.01, U236
0.005, U238 0.94, Pu239 0.01, Cs137 0.035), `mox_fresh`, `mox_spent`,
`uox_fresh5`, `uox_spent5` (all mass basis).

| Case | Branch exercised | Prediction |
|---|---|---|
| r01_basic | 1 fuel, core 3 / batch 1, cycle 3, refuel 1, Source→Reactor→Sink | identical |
| r02_jit_refuel0 | `refuel_time` 0, `n_assem_fresh` 0 (just-in-time ordering) | identical |
| r03_fresh_buffer | `n_assem_fresh` 2, batch 2 of core 4, non-integer `assem_size` 50.5 | identical |
| r04_short_supply | source throughput 150 kg/step against exclusive 100 kg assemblies (one per step), a second source at 99.9 kg that can never fill an assembly; partial core start and fuel-shortage delay | identical; the 99.9 kg source never trades (an exclusive request cannot be part-filled) |
| r05_multi_fuel | two fuels (uox pref 1, mox pref 2) as mutual requests, two out commodities, mox supply limited | identical; named risk: when one step delivers from two suppliers, core-vs-fresh placement follows delivery order (CYCLUS: `Trader*` pointer order; port: agent index) |
| r06_pref_change | no `fuel_prefs` (defaults 1.0), `pref_change` to mox 2.0 at t=10 and uox −1 at t=25 | identical; named risks: before t=10 uox and mox tie at 1.0 and the winner is decided by arc order; a negative preference upstream keeps the request but drops its arcs, the port omits the request (same mutual average, since every request is one assembly) |
| r07_recipe_change | source with no recipe (supplies the requested composition), `recipe_change` at t=7 | identical; upstream quirk reproduced: an assembly loaded before t=7 and discharged after it carries the **new** out recipe, because the out recipe is looked up by fuel index at transmute time |
| r08_spent_full | `n_assem_spent` 3 and a sink that fills at 300 kg → `DISCHARGE failed`, reactor stalls | identical |
| r09_decom_half | `lifetime` 17 mid-cycle, `decom_transmute_all` false, sink takes one assembly per step | identical; ceil(3/2)=2 assemblies transmuted at retirement, the third leaves with its **fresh** composition on the spent commodity; decommission delayed until spent is empty |
| r10_decom_all | as r09 with `decom_transmute_all` true, `refuel_time` 0, fresh inventory 1 moved to spent at retirement | identical |
| r11_initial_inv | initial core (2 uox + 1 mox), fresh (1 mox), spent (2 mox_spent), two fuels | identical; upstream quirk reproduced: initial-inventory assemblies have no `res_indexes` entry and `std::map::operator[]` gives them fuel index 0, so the mox core assembly transmutes to `uox_spent` and the initial mox_spent is offered on `spent_uox` |
| r12_competing | two reactors, prefs 2 vs 1, one source at 300 kg/step | identical |
| r13_competing_tie | two identical reactors, equal prefs, one source at 200 kg/step | identical; named risk: which reactor wins a tie is decided by node order (upstream: pointer order of the trader set) |
| r14_once_through | 120 steps, two reactors with different cycle/batch/fresh, one with `lifetime` 90, sinks | identical |
| r15_cycle_step_power | initial full core, `cycle_step` 2, `power_cap` 500, a side product | identical trades; power and side-product series identical |
| r16_no_fuel_lifetime | `lifetime` 5, only a 50 kg/step source (never fills an assembly) | 0 transactions both; decommissioned at t=4 (Institution path: empty core and spent at exit time) |

Expected bit-identity basis: every quantity is `assem_size` (no arithmetic),
every composition is a mass-basis recipe normalised by the same
`compmath::Normalize` port, so any non-zero difference is a defect, not
round-off.

## Results (2026-12-01, first run, no port change needed)

`cargo test --release -p kaki-bukit --test cycamore_differential_reactor`.
Every prediction above held, including the four named risks.

| Case | Rows (port = CYCLUS) | Qty bit-identical | Comp bit-identical | Worst rel diff (qty / comp) | Reactor events identical | Decommissioned |
|---|---|---|---|---|---|---|
| r01_basic | 17 | 17 | 17 | 0 / 0 | 37 | no |
| r02_jit_refuel0 | 17 | 17 | 17 | 0 / 0 | 37 | no |
| r03_fresh_buffer | 26 | 26 | 26 | 0 / 0 | 27 | no |
| r04_short_supply | 28 | 28 | 28 | 0 / 0 | 64 | no |
| r05_multi_fuel | 26 | 26 | 26 | 0 / 0 | 51 | no |
| r06_pref_change | 24 | 24 | 24 | 0 / 0 | 51 | no |
| r07_recipe_change | 17 | 17 | 17 | 0 / 0 | 37 | no |
| r08_spent_full | 12 | 12 | 12 | 0 / 0 | 44 | no |
| r09_decom_half | 12 | 12 | 12 | 0 / 0 | 24 | yes (t=19), both |
| r10_decom_all | 14 | 14 | 14 | 0 / 0 | 28 | yes (t=18), both |
| r11_initial_inv | 16 | 16 | 16 | 0 / 0 | 36 | no |
| r12_competing | 46 | 46 | 46 | 0 / 0 | 99 | no |
| r13_competing_tie | 44 | 44 | 44 | 0 / 0 | 96 | no |
| r14_once_through | 66 | 66 | 66 | 0 / 0 | 97 | L2 yes (t=91), both |
| r15_cycle_step_power | 12 | 12 | 12 | 0 / 0 | 30 | no |
| r16_no_fuel_lifetime | 0 | 0 | 0 | 0 / 0 | 0 | yes (t=4), both |
| **Total** | **377** | **377** | **377** | **0 / 0** | **758** | |

Power (`TimeSeriesPower`) and side-product (`ReactorSideProducts`) series:
every row equal, values bit for bit, in every case.

**Upstream quirks reproduced, visible in CYCLUS's own tables:**

- r07: fuel loaded before the t=7 recipe change leaves with `uox_spent5`.
- r09: at retirement (t=17) 2 of 3 core assemblies are transmuted; the third
  is traded on `spent` at t=19 with the fresh composition `U235 0.04 / U238
  0.96`.
- r11: the initial `mox_spent` assemblies are offered on `spent_uox` (fuel
  index 0) and bought by the `spent_uox` sink at t=0; the initial mox core
  assembly burns to `uox_spent`.
- Composition normalisation: `uox_spent`'s fractions sum to
  `1.0000000000000002` in binary64, so both codes rescale it and record U238 as
  `0.9399999999999999`; bit-identical.

**Negative control.** With two quirks deliberately "fixed" in the port (whole
core transmuted at retirement; initial assemblies indexed as fuel 1), r09,
r11, r14 and r15 fail. The comparison does bite on those branches.

**Not compared.** The `demand*`/`supply*` time series and `CommodityProducer`
capacities (not ported; they feed only deployment decisions), packaging
(`keep_packaging`; this kernel does not package trades).

**Kernel note (finding, not changed here).** `AgentInfo::alive` drops an agent
from its exit step onward (`retired(now)` is `now >= exit_time`, pinned by
`agent.rs`'s `alive_covers_entry_decommissioning_and_retirement`). Upstream an
agent operates during its exit step and is decommissioned at the end of it
(`Institution::Tock`), and only if `CheckDecommissionCondition` holds. The
Reactor therefore holds its own lifetime (`Reactor::with_lifetime`) and
reports both upstream decommission routes through `check_decommission`.
`Simulation` has no lifetime setter, so no current simulation reaches the
kernel's lifetime path. It would need fixing before Source/Sink lifetimes are
differentially tested.

**Harness change.** `run_cyclus.sh` used to abort (`set -e`) on a case with
no trades, because CYCLUS then writes no `Transactions` table. It now writes
an empty transaction table for such a case; the output format is unchanged.
