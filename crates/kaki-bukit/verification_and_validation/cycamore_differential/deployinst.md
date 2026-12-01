# DeployInst differential (gh:#2012)

SPDX-License-Identifier: AGPL-3.0-only

CYCAMORE `DeployInst` (`cycamore/src/deploy_inst.{h,cc}` at `fee8c80`) and the
CYCLUS kernel pieces it drives (`Context::AddPrototype/CreateAgent/SchedBuild`,
`Timer::DoBuild/DoDecom`, `Agent::lifetime`, `Institution::Tock`, at
`d4faab7`), against `kaki_bukit::agents::DeployInst`.

## Predictions (written 2026-12-01, before any case was run)

Every deck: `inputs/deployinst/<case>.xml`, start 2000-01 unless stated, a
`NullRegion` `R` over the institution(s). Prototypes: `S` is a `Source` of `u`
at 10 kg/step (recipe `r`, mass basis), `K` a `Sink` of `u` at 100 kg/step.
"enters t" is `AgentEntry.EnterTime`; "exits t" is `AgentExit.ExitTime`.

The upstream semantics the predictions rest on, read from source before the
runs:

* The deck is loaded once, then **re-initialised from the database**
  (`SimInit::Init`): `DeployInst::Build` (the scheduling) runs once at deck
  load with the clock at 0, and the build schedule is reloaded from the
  `BuildSchedule` table. So `Timer::SchedBuild`'s `t <= time_` check makes a
  build time of 0 a hard error.
* A facility trades on the step it is built (`DoBuild` is the first phase)
  and on its exit step: `Institution::Tock` schedules the decommission for the
  current step once `time >= enter + lifetime - 1`, and `DoDecom` is the last
  phase. A lifetime of 0 or any negative value other than -1 therefore exits
  on the entry step.
* A lifetime override registers a new prototype `<name>_life_<n>` (or
  `_life_forever`) once per `DeployInst` (a set local to `Build`), but the
  built agent keeps the original prototype name.

| Case | Predicted outcome | Why |
|---|---|---|
| `d01_basic` | `S` enters 1, `K` enters 2, neither exits; 6 transactions, 10 kg `S`->`K` at t=2..7 | one build each; `K` absent at t=1, so nothing trades |
| `d02_n_build` | 3 `S` and 2 `K` enter 1; 15 transactions (3 per step, 10 kg each) at t=1..5 | `n_build` repeats `SchedBuild`; each source's 10 kg goes to one sink |
| `d03_same_proto_many_times` | `S`,`K` enter 1; 2 `S` enter 3; 1 `S` enters 5; 1/3/3/4/4 sources trade per step (t=1..7) | the same prototype listed several times is scheduled independently |
| `d04_lifetimes` | `S` enters 1 exits 2; `K` enters 1 no exit (lifetime -1 equals the prototype's, so no new prototype); 2 `S` enter 4 exit 6 | exit = enter + lifetime - 1, decommissioned in the Tock of that step |
| `d05_lifetime_zero_negative` | `K` enters 1; `S` (lifetime 0) enters 2 exits 2; `S` (lifetime -2) enters 3 exits 3; one 10 kg transaction at t=2 and one at t=3 | any lifetime other than -1 with `time >= exit_time` is decommissioned at once |
| `d06_proto_lifetime_override` | prototype `S` has lifetime 5. `K` enters 1; `S` enters 1 exits 5 (override 5 equals the prototype's: plain `S`); `S` enters 2 never exits (`S_life_forever`); `S` enters 3 exits 4 and `S` enters 4 exits 5 (both `S_life_2`, registered once) | lifetime comparison against the prototype; local dedupe set |
| `d07_deployyear` | start 2000-03, `deployyear` 2001: offset `2001*12 - (2000*12 + 3) = 9`; `K` enters 10, `S` enters 11; 5 transactions t=11..15 | upstream adds `deployyear*12 - (12*y0 + m0)` to every build time (note: that is 9, not the 10 months from 2000-03 to 2001-01: upstream's arithmetic, reproduced) |
| `d08_build_time_zero` | **CYCLUS fails at load**: `Cannot schedule build for t < [current-time]` | `SchedBuild` at deck load with the clock at 0 |
| `d09_deployyear_before_start` | **fails at load**: `Deploy year is before simulation start. Adjust deployment time.` | `1999*12 - 24001 + 2 < 0` |
| `d10_beyond_sim_end` | initial `K` enters 0; `S` enters 5; the builds at 6 (= duration) and 9 never happen; one transaction at t=5 | a build at `t >= duration` is scheduled (a warning only) but the timer stops first |
| `d11_exit_beyond_end` | `S` enters 1 exits 5; `K` enters 1 with lifetime 10, no exit row; 5 transactions t=1..5 | exit step 10 is past the end |
| `d12_initial_facility_decommission` | initial `K` (prototype lifetime 3) enters 0 exits 2; initial `S` enters 0; deployed `S` enters 1; deployed `K` enters 4 exits 6. Transactions: 1 at t=0, 2 at t=1, 2 at t=2, none at t=3, 2 at t=4..6, none at t=7 | prototype lifetimes apply to initial facilities through `Institution::Tock` too |
| `d13_two_insts_same_lifetime_proto` | **fails at load**: `Prototype name S_life_2 has already been added and cannot be overwritten.` | the dedupe set is per `DeployInst`; the second one's `AddPrototype` of the same name throws. Upstream quirk, reproduced |
| `d14_missing_prototype` | **fails at t=2**: `Invalid prototype name X` | without `lifetimes`, `Build` never looks the prototype up; `CreateAgent` throws in `DoBuild` |
| `d15_exhausted_source_stays` | `S` (inventory 25) and `K` enter 1; transactions 10, 10, 5 at t=1..3, then none; **`S` never exits** | upstream `Source` does not override `CheckDecommissionCondition`, and nothing decommissions an exhausted source |
| `d16_zero_n_build_at_time_zero` | runs; `R`, `I`, initial `S` (enters 0), `K` (enters 1); 10 kg per step t=1..5 (deck edited after the first run only to add the initial `S`: `run_cyclus.sh` stops on a case with no `Transactions` table) | with `n_build` 0 the `SchedBuild` loop is empty, so build time 0 is never checked |
| `d17_two_deployinsts` | build order at t=1: `S`, `S` (from `I`, lifetime 3, exit 3), then `K`, `S` (from `J`, lifetime 4, exit 4) | `BuildSchedule` order is the order the institutions were loaded |

## Results

Pending: filled in after the runs.
