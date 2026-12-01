# Reactor deployed by DeployInst with kernel lifetimes (2026-12-01)

> Research, education and V&V only (`RESPONSIBLE_USE.md`). AI-assisted, unreviewed.

## Why

The Reactor port (gh:#2006) held its own lifetime (`Reactor::with_lifetime`)
because the kernel had no lifetime semantics then. After gh:#2012 the kernel
gives a built facility its prototype's (or DeployInst's) lifetime, but a
Reactor ignored it, so a Reactor deployed with a lifetime by an institution
would have been decommissioned at its exit step with fuel still in the core
(kernel default `decommission_condition` = true) and would never have run
its retired branch (core discharge). Fixed by `Facility::adopt_lifetime`
(the kernel hands the lifetime over in `build_prototype`) and a Reactor arm
for `decommission_condition` (upstream `CheckDecommissionCondition`: core
and spent empty).

## Decks (`inputs/reactor_deployed/`)

Source `S` -> `LWR` (r09's reactor: 3 x 100 kg core, cycle 4, refuel 1) ->
Sink `K` (100 kg/step), all built by one DeployInst at t=1, a second `LWR`
at t=3; 30 steps.

| case | lifetimes |
|---|---|
| q01 | first LWR 9 from DeployInst; second forever |
| q02 | LWR prototype `<lifetime>7</lifetime>`; ~~both LWRs inherit it~~ **CORRECTED after the CYCLUS run:** the DeployInst's `-1` entries override it to forever (upstream semantics, as gh:#2012 d06), so no LWR retires |
| q03 | prototype 5; the first LWR overridden to forever (`-1`), the second to 11 |
| q04 | added after q02's correction: prototype 7, no `<lifetimes>` element, both LWRs inherit it |

## Predictions (written before the port ran these decks; the CYCLUS
tables were already produced)

- All three: every transaction bit-identical, agent tables equal; each
  retiring LWR discharges and is decommissioned only once its spent fuel
  has gone to the Sink (q01: CYCLUS exit row at t=13 for a lifetime ending
  at t=9).
- Without the fix (counter-prediction, to show the case can fail): the
  first LWR would leave at t=9 and its spent fuel transactions after t=9
  would be missing.

## Results

| case | rows | qty / comp bit-identical | agents |
|---|---|---|---|
| q01 | 22 | 22 / 22 | equal (LWR exit 13 for a lifetime ending at 9) |
| q02 | 28 | 28 / 28 | equal (no exits) |
| q03 | 24 | 24 / 24 | equal |
| q04 | 16 | 16 / 16 | equal (exits 13 and 12) |

Predictions met for q01, q03, q04; q02's prediction was about a deck that
did not test what it was written for (see the table). Negative control:
with the hand-over disabled, q01, q03 and q04 fail and q02 passes, which is
what the corrected reading of q02 predicts.
